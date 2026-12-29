use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use pulse_query::EventView;
use rand::Rng;

use crate::model::{AttrValue, IngestEvent, Level, SchemaResponse, TelemetryEvent};

const MAX_TRACKED_SCHEMA_ITEMS: usize = 200;
const BLOCK_SIZE: usize = 1024;
pub const MAX_TRACE_SPANS: usize = 2_000;

#[derive(Debug)]
struct InternEntry {
    text: String,
    refs: u32,
}

#[derive(Debug, Default)]
pub struct StringInterner {
    to_id: HashMap<String, u32>,
    slots: Vec<Option<InternEntry>>,
    free_list: Vec<u32>,
}

impl StringInterner {
    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.to_id.get(s) {
            if let Some(entry) = self.slots.get_mut(id as usize).and_then(Option::as_mut) {
                entry.refs = entry.refs.saturating_add(1);
                return id;
            }
        }
        let id = if let Some(reused) = self.free_list.pop() {
            self.slots[reused as usize] = Some(InternEntry {
                text: s.to_string(),
                refs: 1,
            });
            reused
        } else {
            let new_id = self.slots.len() as u32;
            self.slots.push(Some(InternEntry {
                text: s.to_string(),
                refs: 1,
            }));
            new_id
        };
        self.to_id.insert(s.to_string(), id);
        id
    }

    pub fn release(&mut self, id: u32) {
        if let Some(slot) = self.slots.get_mut(id as usize) {
            let remove_key = if let Some(entry) = slot.as_mut() {
                entry.refs = entry.refs.saturating_sub(1);
                if entry.refs == 0 {
                    Some(entry.text.clone())
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(key) = remove_key {
                self.to_id.remove(&key);
                *slot = None;
                self.free_list.push(id);
            }
        }
    }

    pub fn resolve(&self, id: u32) -> &str {
        self.slots
            .get(id as usize)
            .and_then(Option::as_ref)
            .map(|e| e.text.as_str())
            .unwrap_or("")
    }

    pub fn active_len(&self) -> usize {
        self.to_id.len()
    }
}

#[derive(Debug, Clone)]
pub struct CompactEvent {
    pub seq_id: u64,
    pub timestamp_ms: i64,
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub service_id: u32,
    pub operation_id: u32,
    pub region_id: u32,
    pub level: Level,
    pub status_code: Option<u16>,
    pub duration_ms: f64,
    pub message: String,
    pub attributes: BTreeMap<String, AttrValue>,
}

pub struct StoredEventRef<'a> {
    event: &'a CompactEvent,
    interner: &'a StringInterner,
}

impl<'a> StoredEventRef<'a> {
    pub fn seq_id(&self) -> u64 {
        self.event.seq_id
    }

    pub fn timestamp_ms(&self) -> i64 {
        self.event.timestamp_ms
    }

    pub fn duration_ms(&self) -> f64 {
        self.event.duration_ms
    }

    pub fn to_telemetry_event(&self) -> TelemetryEvent {
        TelemetryEvent {
            seq_id: self.event.seq_id,
            timestamp_ms: self.event.timestamp_ms,
            trace_id: self.event.trace_id.clone(),
            span_id: self.event.span_id.clone(),
            parent_span_id: self.event.parent_span_id.clone(),
            service: self.interner.resolve(self.event.service_id).to_string(),
            operation: self.interner.resolve(self.event.operation_id).to_string(),
            level: self.event.level,
            status_code: self.event.status_code,
            duration_ms: self.event.duration_ms,
            region: self.interner.resolve(self.event.region_id).to_string(),
            message: self.event.message.clone(),
            attributes: self.event.attributes.clone(),
        }
    }
}

impl<'a> EventView for StoredEventRef<'a> {
    fn field_str(&self, name: &str) -> Option<&str> {
        match name {
            "service" => Some(self.interner.resolve(self.event.service_id)),
            "operation" => Some(self.interner.resolve(self.event.operation_id)),
            "region" => Some(self.interner.resolve(self.event.region_id)),
            "level" => Some(self.event.level.as_str()),
            "message" => Some(&self.event.message),
            "trace_id" => Some(&self.event.trace_id),
            "span_id" => Some(&self.event.span_id),
            _ => None,
        }
    }

    fn field_num(&self, name: &str) -> Option<f64> {
        match name {
            "duration_ms" => Some(self.event.duration_ms),
            "status_code" => self.event.status_code.map(f64::from),
            "timestamp_ms" => Some(self.event.timestamp_ms as f64),
            "seq_id" => Some(self.event.seq_id as f64),
            _ => None,
        }
    }

    fn attr_str(&self, key: &str) -> Option<String> {
        self.event.attributes.get(key).map(AttrValue::as_string)
    }

    fn attr_num(&self, key: &str) -> Option<f64> {
        self.event.attributes.get(key).and_then(AttrValue::as_num)
    }

    fn is_error(&self) -> bool {
        self.event.level == Level::Error || self.event.status_code.is_some_and(|s| s >= 500)
    }
}

#[derive(Debug, Clone)]
struct BlockBound {
    start_seq: u64,
    end_seq: u64,
    count: usize,
    min_ts: i64,
    max_ts: i64,
}

pub struct TelemetryStore {
    max_events: usize,
    events: VecDeque<CompactEvent>,
    blocks: VecDeque<BlockBound>,
    next_seq_id: u64,
    interner: StringInterner,
    trace_index: HashMap<String, VecDeque<u64>>,
    services: BTreeSet<String>,
    regions: BTreeSet<String>,
    operations: BTreeSet<String>,
    attribute_keys: BTreeSet<String>,
}

impl TelemetryStore {
    pub fn new(max_events: usize) -> Self {
        let cap = max_events.max(1);
        Self {
            max_events: cap,
            events: VecDeque::with_capacity(cap.min(65_536)),
            blocks: VecDeque::new(),
            next_seq_id: 1,
            interner: StringInterner::default(),
            trace_index: HashMap::new(),
            services: BTreeSet::new(),
            regions: BTreeSet::new(),
            operations: BTreeSet::new(),
            attribute_keys: BTreeSet::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.max_events
    }

    pub fn trace_index_len(&self) -> usize {
        self.trace_index.len()
    }

    pub fn interner_active_len(&self) -> usize {
        self.interner.active_len()
    }

    pub fn append_batch(&mut self, batch: Vec<IngestEvent>) -> Vec<TelemetryEvent> {
        let now_ms = current_unix_ms();
        let mut rng = rand::thread_rng();
        let mut committed = Vec::with_capacity(batch.len());

        for item in batch {
            if self.events.len() >= self.max_events {
                if let Some(evicted) = self.events.pop_front() {
                    self.prune_trace_index(&evicted.trace_id, evicted.seq_id);
                    self.interner.release(evicted.service_id);
                    self.interner.release(evicted.operation_id);
                    self.interner.release(evicted.region_id);
                    self.evict_from_front_block(evicted.seq_id);
                }
            }

            let seq_id = self.next_seq_id;
            self.next_seq_id += 1;

            let timestamp_ms = item.timestamp_ms.unwrap_or(now_ms);
            let trace_id = item
                .trace_id
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| random_hex_16(&mut rng));
            let span_id = item
                .span_id
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| random_hex_16(&mut rng));
            let duration_ms = if item.duration_ms.is_finite() && item.duration_ms >= 0.0 {
                item.duration_ms
            } else {
                0.0
            };

            let service_id = self.interner.intern(&item.service);
            let operation_id = self.interner.intern(&item.operation);
            let region_id = self.interner.intern(&item.region);

            if self.services.len() < MAX_TRACKED_SCHEMA_ITEMS {
                self.services.insert(item.service.clone());
            }
            if self.regions.len() < MAX_TRACKED_SCHEMA_ITEMS {
                self.regions.insert(item.region.clone());
            }
            if self.operations.len() < MAX_TRACKED_SCHEMA_ITEMS {
                self.operations.insert(item.operation.clone());
            }
            for key in item.attributes.keys() {
                if self.attribute_keys.len() < MAX_TRACKED_SCHEMA_ITEMS {
                    self.attribute_keys.insert(key.clone());
                }
            }

            self.trace_index
                .entry(trace_id.clone())
                .or_default()
                .push_back(seq_id);

            self.push_to_back_block(seq_id, timestamp_ms);

            let compact = CompactEvent {
                seq_id,
                timestamp_ms,
                trace_id: trace_id.clone(),
                span_id: span_id.clone(),
                parent_span_id: item.parent_span_id.clone(),
                service_id,
                operation_id,
                region_id,
                level: item.level,
                status_code: item.status_code,
                duration_ms,
                message: item.message.clone(),
                attributes: item.attributes.clone(),
            };
            self.events.push_back(compact);

            committed.push(TelemetryEvent {
                seq_id,
                timestamp_ms,
                trace_id,
                span_id,
                parent_span_id: item.parent_span_id,
                service: item.service,
                operation: item.operation,
                level: item.level,
                status_code: item.status_code,
                duration_ms,
                region: item.region,
                message: item.message,
                attributes: item.attributes,
            });
        }

        committed
    }

    fn push_to_back_block(&mut self, seq_id: u64, ts: i64) {
        if let Some(back) = self.blocks.back_mut() {
            if back.count < BLOCK_SIZE {
                back.end_seq = seq_id;
                back.count += 1;
                if ts < back.min_ts {
                    back.min_ts = ts;
                }
                if ts > back.max_ts {
                    back.max_ts = ts;
                }
                return;
            }
        }
        self.blocks.push_back(BlockBound {
            start_seq: seq_id,
            end_seq: seq_id,
            count: 1,
            min_ts: ts,
            max_ts: ts,
        });
    }

    fn evict_from_front_block(&mut self, evicted_seq_id: u64) {
        if let Some(front) = self.blocks.front_mut() {
            if evicted_seq_id >= front.end_seq {
                self.blocks.pop_front();
            } else {
                front.start_seq = evicted_seq_id.saturating_add(1);
                front.count = front.count.saturating_sub(1);
                if front.count == 0 {
                    self.blocks.pop_front();
                }
            }
        }
    }

    fn prune_trace_index(&mut self, trace_id: &str, evicted_seq_id: u64) {
        if let Some(seq_ids) = self.trace_index.get_mut(trace_id) {
            if seq_ids.front() == Some(&evicted_seq_id) {
                seq_ids.pop_front();
            } else if let Some(pos) = seq_ids.iter().position(|&id| id == evicted_seq_id) {
                seq_ids.remove(pos);
            }
            if seq_ids.is_empty() {
                self.trace_index.remove(trace_id);
            }
        }
    }

    pub fn get_trace_events(&self, trace_id: &str) -> Vec<TelemetryEvent> {
        let Some(seq_ids) = self.trace_index.get(trace_id) else {
            return Vec::new();
        };
        let Some(front) = self.events.front() else {
            return Vec::new();
        };
        let base_seq = front.seq_id;

        let mut out = Vec::with_capacity(seq_ids.len().min(MAX_TRACE_SPANS));
        for &seq in seq_ids.iter().take(MAX_TRACE_SPANS) {
            if seq >= base_seq {
                let idx = (seq - base_seq) as usize;
                if let Some(ev) = self.events.get(idx) {
                    if ev.seq_id == seq {
                        out.push(
                            StoredEventRef {
                                event: ev,
                                interner: &self.interner,
                            }
                            .to_telemetry_event(),
                        );
                    }
                }
            }
        }
        out
    }

    /// Visits matching events in `[from_ms, to_ms]` newest-first, using per-block
    /// `[min_ts, max_ts]` pruning to skip non-overlapping 1024-event chunks in O(1)
    /// while safely inspecting blocks containing out-of-order timestamps.
    pub fn visit_window_rev<F>(&self, from_ms: i64, to_ms: i64, mut visitor: F)
    where
        F: FnMut(StoredEventRef<'_>),
    {
        let Some(front) = self.events.front() else {
            return;
        };
        let base_seq = front.seq_id;
        let len = self.events.len();

        for block in self.blocks.iter().rev() {
            if block.max_ts < from_ms || block.min_ts > to_ms {
                continue;
            }
            let start_idx = block.start_seq.saturating_sub(base_seq) as usize;
            let end_idx = (block.end_seq.saturating_sub(base_seq) as usize).min(len - 1);
            if start_idx > end_idx || start_idx >= len {
                continue;
            }
            for idx in (start_idx..=end_idx).rev() {
                if let Some(ev) = self.events.get(idx) {
                    if ev.timestamp_ms >= from_ms && ev.timestamp_ms <= to_ms {
                        visitor(StoredEventRef {
                            event: ev,
                            interner: &self.interner,
                        });
                    }
                }
            }
        }
    }

    pub fn schema(&self) -> SchemaResponse {
        SchemaResponse {
            services: self.services.iter().cloned().collect(),
            regions: self.regions.iter().cloned().collect(),
            levels: vec![
                "DEBUG".into(),
                "INFO".into(),
                "WARN".into(),
                "ERROR".into(),
            ],
            operations: self.operations.iter().cloned().collect(),
            attribute_keys: self.attribute_keys.iter().cloned().collect(),
        }
    }
}

pub fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn random_hex_16(rng: &mut impl Rng) -> String {
    let v: u64 = rng.gen();
    format!("{v:016x}")
}
