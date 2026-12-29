use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::model::{ChaosState, IngestEvent, TelemetryEvent};
use crate::simulator::ChaosController;
use crate::store::TelemetryStore;

const INGEST_CHANNEL_CAPACITY: usize = 256;
const MAX_IN_FLIGHT_EVENTS: usize = 10_000;
const MICRO_BATCH_MAX_EVENTS: usize = 500;
const MICRO_BATCH_FLUSH_MS: u64 = 50;
const BROADCAST_CAPACITY: usize = 32;
const MAX_TRACKED_IPS: usize = 4_096;

#[derive(Debug, Clone, Serialize)]
pub struct StreamStats {
    pub stored_events: usize,
    pub max_events: usize,
    pub ingest_rate_eps: f64,
    pub chaos: ChaosState,
}

#[derive(Debug, Clone)]
pub struct StreamCommit {
    pub events: Arc<Vec<TelemetryEvent>>,
    pub stats: StreamStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestError {
    QueueFull,
    ChannelClosed,
}

struct IngestMessage {
    events: Vec<IngestEvent>,
    ack: Option<oneshot::Sender<u64>>,
}

struct RateTracker {
    window: VecDeque<(Instant, usize)>,
    total_in_window: usize,
}

impl RateTracker {
    fn new() -> Self {
        Self {
            window: VecDeque::new(),
            total_in_window: 0,
        }
    }

    fn record(&mut self, count: usize) {
        let now = Instant::now();
        self.window.push_back((now, count));
        self.total_in_window += count;
        self.prune(now);
    }

    fn eps(&mut self) -> f64 {
        let now = Instant::now();
        self.prune(now);
        ((self.total_in_window as f64 / 5.0) * 10.0).round() / 10.0
    }

    fn prune(&mut self, now: Instant) {
        let cutoff = now - Duration::from_secs(5);
        while let Some(&(ts, c)) = self.window.front() {
            if ts < cutoff {
                self.window.pop_front();
                self.total_in_window = self.total_in_window.saturating_sub(c);
            } else {
                break;
            }
        }
    }
}

#[derive(Clone)]
pub struct IngestHandle {
    tx: mpsc::Sender<IngestMessage>,
    in_flight_events: Arc<AtomicUsize>,
    broadcast_tx: broadcast::Sender<StreamCommit>,
    store: Arc<RwLock<TelemetryStore>>,
    chaos: Arc<ChaosController>,
    rate: Arc<Mutex<RateTracker>>,
}

impl IngestHandle {
    fn try_reserve_events(&self, count: usize) -> bool {
        let mut cur = self.in_flight_events.load(Ordering::Relaxed);
        loop {
            if cur.saturating_add(count) > MAX_IN_FLIGHT_EVENTS {
                return false;
            }
            match self.in_flight_events.compare_exchange_weak(
                cur,
                cur + count,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(next) => cur = next,
            }
        }
    }

    pub fn try_submit_background(&self, events: Vec<IngestEvent>) {
        let count = events.len();
        if count == 0 || !self.try_reserve_events(count) {
            return;
        }
        if self
            .tx
            .try_send(IngestMessage { events, ack: None })
            .is_err()
        {
            self.in_flight_events.fetch_sub(count, Ordering::AcqRel);
        }
    }

    pub async fn submit_external(&self, events: Vec<IngestEvent>) -> Result<u64, IngestError> {
        let count = events.len();
        if !self.try_reserve_events(count) {
            return Err(IngestError::QueueFull);
        }
        let (ack_tx, ack_rx) = oneshot::channel();
        if let Err(err) = self.tx.try_send(IngestMessage {
            events,
            ack: Some(ack_tx),
        }) {
            self.in_flight_events.fetch_sub(count, Ordering::AcqRel);
            return Err(match err {
                mpsc::error::TrySendError::Full(_) => IngestError::QueueFull,
                mpsc::error::TrySendError::Closed(_) => IngestError::ChannelClosed,
            });
        }

        ack_rx.await.map_err(|_| IngestError::ChannelClosed)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<StreamCommit> {
        self.broadcast_tx.subscribe()
    }

    pub fn ingest_rate_eps(&self) -> f64 {
        self.rate.lock().unwrap().eps()
    }

    pub fn broadcast_chaos_update(&self) {
        let (stored_events, max_events) = {
            let guard = self.store.read().unwrap();
            (guard.len(), guard.capacity())
        };
        let stats = StreamStats {
            stored_events,
            max_events,
            ingest_rate_eps: self.ingest_rate_eps(),
            chaos: self.chaos.current_state(),
        };
        let _ = self.broadcast_tx.send(StreamCommit {
            events: Arc::new(Vec::new()),
            stats,
        });
    }
}

pub struct IngestPipeline;

impl IngestPipeline {
    pub fn start(
        store: Arc<RwLock<TelemetryStore>>,
        chaos: Arc<ChaosController>,
        shutdown: CancellationToken,
    ) -> IngestHandle {
        let (tx, mut rx) = mpsc::channel::<IngestMessage>(INGEST_CHANNEL_CAPACITY);
        let in_flight_events = Arc::new(AtomicUsize::new(0));
        let (broadcast_tx, _) = broadcast::channel::<StreamCommit>(BROADCAST_CAPACITY);
        let rate = Arc::new(Mutex::new(RateTracker::new()));

        let handle = IngestHandle {
            tx,
            in_flight_events: in_flight_events.clone(),
            broadcast_tx: broadcast_tx.clone(),
            store: store.clone(),
            chaos: chaos.clone(),
            rate: rate.clone(),
        };

        tokio::spawn(async move {
            let mut flush_tick = tokio::time::interval(Duration::from_millis(MICRO_BATCH_FLUSH_MS));
            let mut pending_events: Vec<IngestEvent> = Vec::with_capacity(MICRO_BATCH_MAX_EVENTS);
            let mut pending_acks: Vec<(usize, oneshot::Sender<u64>)> = Vec::new();

            let flush = |pending: &mut Vec<IngestEvent>,
                         acks: &mut Vec<(usize, oneshot::Sender<u64>)>| {
                if pending.is_empty() {
                    return;
                }
                let batch = std::mem::take(pending);
                let batch_len = batch.len();
                in_flight_events.fetch_sub(batch_len, Ordering::AcqRel);

                let (committed, stored_events, max_events) = {
                    let mut guard = store.write().unwrap();
                    let committed = guard.append_batch(batch);
                    (committed, guard.len(), guard.capacity())
                };

                for (offset, ack_tx) in acks.drain(..) {
                    if let Some(ev) = committed.get(offset) {
                        let _ = ack_tx.send(ev.seq_id);
                    }
                }

                let eps = {
                    let mut r = rate.lock().unwrap();
                    r.record(batch_len);
                    r.eps()
                };

                let commit = StreamCommit {
                    events: Arc::new(committed),
                    stats: StreamStats {
                        stored_events,
                        max_events,
                        ingest_rate_eps: eps,
                        chaos: chaos.current_state(),
                    },
                };
                let _ = broadcast_tx.send(commit);
            };

            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => {
                        flush(&mut pending_events, &mut pending_acks);
                        break;
                    }
                    maybe_msg = rx.recv() => {
                        match maybe_msg {
                            Some(msg) => {
                                let start_offset = pending_events.len();
                                pending_events.extend(msg.events);
                                if let Some(ack_tx) = msg.ack {
                                    pending_acks.push((start_offset, ack_tx));
                                }
                                if pending_events.len() >= MICRO_BATCH_MAX_EVENTS {
                                    flush(&mut pending_events, &mut pending_acks);
                                }
                            }
                            None => {
                                flush(&mut pending_events, &mut pending_acks);
                                break;
                            }
                        }
                    }
                    _ = flush_tick.tick() => {
                        flush(&mut pending_events, &mut pending_acks);
                    }
                }
            }
        });

        handle
    }
}

struct LimiterState {
    buckets: HashMap<IpAddr, VecDeque<Instant>>,
    last_prune: Instant,
}

pub struct IpRateLimiter {
    rpm: u32,
    state: Mutex<LimiterState>,
}

impl IpRateLimiter {
    pub fn new(rpm: u32) -> Self {
        Self {
            rpm: rpm.max(1),
            state: Mutex::new(LimiterState {
                buckets: HashMap::new(),
                last_prune: Instant::now(),
            }),
        }
    }

    pub fn check(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let cutoff = now - Duration::from_secs(60);
        let mut st = self.state.lock().unwrap();

        if now.duration_since(st.last_prune) >= Duration::from_secs(10) {
            st.buckets
                .retain(|_, dq| dq.back().is_some_and(|&t| t >= cutoff));
            st.last_prune = now;
        }

        if !st.buckets.contains_key(&ip) && st.buckets.len() >= MAX_TRACKED_IPS {
            // Hard bound against cardinality flooding
            return false;
        }

        let dq = st.buckets.entry(ip).or_default();
        while let Some(&front) = dq.front() {
            if front < cutoff {
                dq.pop_front();
            } else {
                break;
            }
        }

        if dq.len() >= self.rpm as usize {
            false
        } else {
            dq.push_back(now);
            true
        }
    }
}
