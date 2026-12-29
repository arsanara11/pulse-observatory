use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use tokio_util::sync::CancellationToken;

use crate::ingest::IngestHandle;
use crate::model::{AttrValue, ChaosMode, ChaosState, IngestEvent, Level};
use crate::store::{current_unix_ms, random_hex_16};

const REGIONS: &[&str] = &["us-east", "eu-west", "ap-southeast"];
const TIERS: &[&str] = &["free", "pro", "enterprise"];

struct ChaosInner {
    mode: ChaosMode,
    expires_at: Option<Instant>,
}

pub struct ChaosController {
    ttl: Duration,
    inner: Mutex<ChaosInner>,
}

impl ChaosController {
    pub fn new(ttl_secs: u64) -> Self {
        Self {
            ttl: Duration::from_secs(ttl_secs.max(1)),
            inner: Mutex::new(ChaosInner {
                mode: ChaosMode::Normal,
                expires_at: None,
            }),
        }
    }

    pub fn set_mode(&self, mode: ChaosMode) {
        let mut guard = self.inner.lock().unwrap();
        guard.mode = mode;
        guard.expires_at = if mode == ChaosMode::Normal {
            None
        } else {
            Some(Instant::now() + self.ttl)
        };
    }

    pub fn active_mode(&self) -> ChaosMode {
        self.current_state().mode
    }

    pub fn current_state(&self) -> ChaosState {
        let mut guard = self.inner.lock().unwrap();
        if let Some(exp) = guard.expires_at {
            let now = Instant::now();
            if now >= exp {
                guard.mode = ChaosMode::Normal;
                guard.expires_at = None;
                return ChaosState {
                    mode: ChaosMode::Normal,
                    remaining_secs: 0,
                };
            }
            let rem = exp.saturating_duration_since(now).as_secs().max(1);
            return ChaosState {
                mode: guard.mode,
                remaining_secs: rem,
            };
        }
        ChaosState {
            mode: guard.mode,
            remaining_secs: 0,
        }
    }
}

pub fn generate_trace(mode: ChaosMode, start_ms: i64, rng: &mut impl Rng) -> Vec<IngestEvent> {
    let trace_id = random_hex_16(rng);
    let region = REGIONS[rng.gen_range(0..REGIONS.len())].to_string();
    let tier = TIERS[rng.gen_range(0..TIERS.len())].to_string();
    let order_id = format!("ord_{:06}", rng.gen_range(100_000..999_999));

    let gw_span = random_hex_16(rng);
    let auth_span = random_hex_16(rng);
    let checkout_span = random_hex_16(rng);
    let inv_span = random_hex_16(rng);
    let pay_span = random_hex_16(rng);
    let pg_span = random_hex_16(rng);

    // Child timing math guarantees parent_start <= child_start and child_end <= parent_end.
    let auth_offset = rng.gen_range(2..=6) as i64;
    let auth_dur: f64 = rng.gen_range(6.0..28.0);
    let auth_start = start_ms + auth_offset;

    let checkout_start = auth_start + auth_dur.ceil() as i64 + rng.gen_range(1..=4);

    let inv_offset = rng.gen_range(2..=6) as i64;
    let inv_start = checkout_start + inv_offset;
    let (inv_dur, inv_err): (f64, bool) = match mode {
        ChaosMode::CascadingFailure => (rng.gen_range(280.0..820.0), rng.gen_bool(0.60)),
        ChaosMode::TrafficSurge => (rng.gen_range(25.0..95.0), rng.gen_bool(0.04)),
        _ => (rng.gen_range(8.0..32.0), rng.gen_bool(0.005)),
    };

    let pay_start = inv_start + inv_dur.ceil() as i64 + rng.gen_range(1..=4);
    let (pay_dur, pay_err, pay_retries): (f64, bool, u32) = match mode {
        ChaosMode::Payment5xx => (
            rng.gen_range(110.0..390.0),
            rng.gen_bool(0.45),
            rng.gen_range(1..=3),
        ),
        ChaosMode::CascadingFailure => (
            rng.gen_range(160.0..520.0),
            rng.gen_bool(0.35),
            rng.gen_range(1..=2),
        ),
        _ => (rng.gen_range(18.0..65.0), rng.gen_bool(0.01), 0),
    };

    let pg_start = pay_start + pay_dur.ceil() as i64 + rng.gen_range(1..=3);
    let (pg_dur, pg_err): (f64, bool) = match mode {
        ChaosMode::SlowDb => (rng.gen_range(400.0..1200.0), rng.gen_bool(0.12)),
        ChaosMode::CascadingFailure => (rng.gen_range(240.0..700.0), rng.gen_bool(0.25)),
        ChaosMode::TrafficSurge => (rng.gen_range(30.0..140.0), rng.gen_bool(0.03)),
        _ => (rng.gen_range(6.0..38.0), rng.gen_bool(0.005)),
    };

    let checkout_end = (pg_start as f64 + pg_dur) + rng.gen_range(3.0..12.0);
    let checkout_dur = (checkout_end - checkout_start as f64).max(1.0);

    let gw_end = checkout_end + rng.gen_range(3.0..10.0);
    let gw_dur = (gw_end - start_ms as f64).max(1.0);

    let any_err = inv_err || pay_err || pg_err;
    let gw_status = if pay_err {
        502
    } else if pg_err {
        504
    } else if inv_err {
        503
    } else {
        200
    };

    let mut spans = Vec::with_capacity(7);

    // 1. api-gateway (root)
    let mut gw_attrs = BTreeMap::new();
    gw_attrs.insert("customer_tier".into(), AttrValue::Str(tier.clone()));
    gw_attrs.insert("order_id".into(), AttrValue::Str(order_id.clone()));
    if any_err {
        gw_attrs.insert("error_type".into(), AttrValue::Str("UpstreamFailure".into()));
    }
    spans.push(IngestEvent {
        timestamp_ms: Some(start_ms),
        trace_id: Some(trace_id.clone()),
        span_id: Some(gw_span.clone()),
        parent_span_id: None,
        service: "api-gateway".into(),
        operation: "POST /api/v1/checkout".into(),
        level: if any_err {
            Level::Error
        } else if gw_dur > 300.0 {
            Level::Warn
        } else {
            Level::Info
        },
        status_code: Some(gw_status),
        duration_ms: round2(gw_dur),
        region: region.clone(),
        message: if any_err {
            format!("Checkout request failed with HTTP {gw_status} for {order_id}")
        } else {
            format!("Completed checkout request {order_id} in {:.1}ms", gw_dur)
        },
        attributes: gw_attrs,
    });

    // 2. auth
    let mut auth_attrs = BTreeMap::new();
    auth_attrs.insert("customer_tier".into(), AttrValue::Str(tier.clone()));
    spans.push(IngestEvent {
        timestamp_ms: Some(auth_start),
        trace_id: Some(trace_id.clone()),
        span_id: Some(auth_span),
        parent_span_id: Some(gw_span.clone()),
        service: "auth".into(),
        operation: "verify_jwt".into(),
        level: Level::Info,
        status_code: Some(200),
        duration_ms: round2(auth_dur),
        region: region.clone(),
        message: "Verified bearer JWT session token".into(),
        attributes: auth_attrs,
    });

    // 3. checkout
    let mut co_attrs = BTreeMap::new();
    co_attrs.insert("order_id".into(), AttrValue::Str(order_id.clone()));
    co_attrs.insert("customer_tier".into(), AttrValue::Str(tier.clone()));
    if any_err {
        co_attrs.insert(
            "error_type".into(),
            AttrValue::Str(if pg_err {
                "DbTimeout"
            } else if pay_err {
                "PaymentGateway5xx"
            } else {
                "LockContention"
            }
            .into()),
        );
    }
    spans.push(IngestEvent {
        timestamp_ms: Some(checkout_start),
        trace_id: Some(trace_id.clone()),
        span_id: Some(checkout_span.clone()),
        parent_span_id: Some(gw_span),
        service: "checkout".into(),
        operation: "POST /api/checkout".into(),
        level: if any_err {
            Level::Error
        } else if checkout_dur > 250.0 {
            Level::Warn
        } else {
            Level::Info
        },
        status_code: Some(gw_status),
        duration_ms: round2(checkout_dur),
        region: region.clone(),
        message: if any_err {
            format!("Checkout pipeline aborted for {order_id}")
        } else {
            format!("Checkout pipeline finalized {order_id}")
        },
        attributes: co_attrs,
    });

    // 4. inventory
    let mut inv_attrs = BTreeMap::new();
    inv_attrs.insert("order_id".into(), AttrValue::Str(order_id.clone()));
    if inv_err {
        inv_attrs.insert("error_type".into(), AttrValue::Str("LockContention".into()));
    }
    spans.push(IngestEvent {
        timestamp_ms: Some(inv_start),
        trace_id: Some(trace_id.clone()),
        span_id: Some(inv_span),
        parent_span_id: Some(checkout_span.clone()),
        service: "inventory".into(),
        operation: "reserve_stock".into(),
        level: if inv_err {
            Level::Error
        } else if inv_dur > 150.0 {
            Level::Warn
        } else {
            Level::Info
        },
        status_code: Some(if inv_err { 503 } else { 200 }),
        duration_ms: round2(inv_dur),
        region: region.clone(),
        message: if inv_err {
            format!("Inventory lock contention exhausted worker pool for {order_id}")
        } else {
            format!("Reserved SKU inventory for {order_id}")
        },
        attributes: inv_attrs,
    });

    // 5. payment (+ optional retry child span on Payment5xx)
    let mut pay_attrs = BTreeMap::new();
    pay_attrs.insert("retry_count".into(), AttrValue::Num(pay_retries as f64));
    if pay_err {
        pay_attrs.insert("error_type".into(), AttrValue::Str("PaymentGateway5xx".into()));
    }
    let pay_status = if pay_err {
        if rng.gen_bool(0.5) { 502 } else { 503 }
    } else {
        200
    };
    spans.push(IngestEvent {
        timestamp_ms: Some(pay_start),
        trace_id: Some(trace_id.clone()),
        span_id: Some(pay_span.clone()),
        parent_span_id: Some(checkout_span.clone()),
        service: "payment".into(),
        operation: "charge_card".into(),
        level: if pay_err { Level::Error } else { Level::Info },
        status_code: Some(pay_status),
        duration_ms: round2(pay_dur),
        region: region.clone(),
        message: if pay_err {
            format!("Payment provider returned HTTP {pay_status} after {pay_retries} retries")
        } else {
            format!("Captured payment authorization for {order_id}")
        },
        attributes: pay_attrs,
    });

    if pay_retries > 0 && pay_dur > 25.0 {
        let retry_dur = (pay_dur * 0.45).max(5.0);
        let retry_start = pay_start + ((pay_dur - retry_dur) * 0.5) as i64;
        let mut retry_attrs = BTreeMap::new();
        retry_attrs.insert("retry_count".into(), AttrValue::Num(pay_retries as f64));
        spans.push(IngestEvent {
            timestamp_ms: Some(retry_start),
            trace_id: Some(trace_id.clone()),
            span_id: Some(random_hex_16(rng)),
            parent_span_id: Some(pay_span),
            service: "payment".into(),
            operation: "charge_card_retry".into(),
            level: if pay_err { Level::Error } else { Level::Warn },
            status_code: Some(pay_status),
            duration_ms: round2(retry_dur),
            region: region.clone(),
            message: format!("Retrying upstream payment gateway attempt #{pay_retries}"),
            attributes: retry_attrs,
        });
    }

    // 6. postgres
    let mut pg_attrs = BTreeMap::new();
    pg_attrs.insert(
        "db_pool_wait_ms".into(),
        AttrValue::Num(round2(if pg_dur > 300.0 {
            pg_dur * 0.35
        } else {
            rng.gen_range(0.5..4.0)
        })),
    );
    if pg_err {
        pg_attrs.insert("error_type".into(), AttrValue::Str("Deadlock".into()));
    }
    spans.push(IngestEvent {
        timestamp_ms: Some(pg_start),
        trace_id: Some(trace_id),
        span_id: Some(pg_span),
        parent_span_id: Some(checkout_span),
        service: "postgres".into(),
        operation: if rng.gen_bool(0.5) {
            "INSERT orders".into()
        } else {
            "SELECT inventory".into()
        },
        level: if pg_err {
            Level::Error
        } else if pg_dur > 350.0 {
            Level::Warn
        } else {
            Level::Info
        },
        status_code: Some(if pg_err { 504 } else { 200 }),
        duration_ms: round2(pg_dur),
        region,
        message: if pg_err {
            format!("SQL statement timeout on orders table ({:.0}ms)", pg_dur)
        } else if pg_dur > 350.0 {
            format!("Slow SQL query detected ({:.0}ms)", pg_dur)
        } else {
            format!("Executed SQL query for {order_id}")
        },
        attributes: pg_attrs,
    });

    spans
}

pub fn generate_seed_events(target_count: usize, now_ms: i64) -> Vec<IngestEvent> {
    if target_count == 0 {
        return Vec::new();
    }
    let window_ms: i64 = 300_000; // 5 minutes
    let start_ms = now_ms - window_ms;
    let estimated_traces = (target_count / 6).max(1);
    let mut rng = StdRng::from_entropy();
    let mut events = Vec::with_capacity(target_count + 16);

    for i in 0..estimated_traces {
        let frac = i as f64 / estimated_traces as f64;
        let ts = start_ms + (frac * window_ms as f64) as i64;
        // Inject one realistic historical latency blip ~2 minutes ago (55%..65% of window)
        let mode = if (0.56..=0.64).contains(&frac) {
            ChaosMode::SlowDb
        } else {
            ChaosMode::Normal
        };
        events.extend(generate_trace(mode, ts, &mut rng));
        if events.len() >= target_count {
            break;
        }
    }

    events.sort_by_key(|e| e.timestamp_ms.unwrap_or(now_ms));
    events
}

pub fn spawn_simulator(
    ingest: IngestHandle,
    chaos: Arc<ChaosController>,
    shutdown: CancellationToken,
) {
    tokio::spawn(async move {
        let mut rng = StdRng::from_entropy();
        let mut ticker = tokio::time::interval(Duration::from_millis(100));

        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    let mode = chaos.active_mode();
                    // Each trace produces ~6 spans -> 2 traces/100ms = ~120 ev/s
                    let traces_per_tick = match mode {
                        ChaosMode::Normal | ChaosMode::SlowDb | ChaosMode::Payment5xx => 2,
                        ChaosMode::CascadingFailure => 3,
                        ChaosMode::TrafficSurge => 10,
                    };
                    let now = current_unix_ms();
                    let mut batch = Vec::with_capacity(traces_per_tick * 7);
                    for i in 0..traces_per_tick {
                        let jitter = (i as i64) * 8;
                        batch.extend(generate_trace(mode, now - 90 + jitter, &mut rng));
                    }
                    ingest.try_submit_background(batch);
                }
            }
        }
    });
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
