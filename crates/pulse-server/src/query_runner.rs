use std::collections::{HashMap, HashSet};
use std::time::Instant;

use pulse_query::{
    nearest_rank_percentile, parse_query, Aggregator, CompiledQuery, Diagnostic, EventView,
};

use crate::model::{
    HistogramBucket, Level, QueryRequest, QueryResponse, TelemetryEvent, TraceResponse,
    TraceSpanNode,
};
use crate::store::{current_unix_ms, TelemetryStore, MAX_TRACE_SPANS};

const DEFAULT_LIMIT: usize = 200;
const MAX_LIMIT: usize = 1000;
const DEFAULT_BUCKETS: usize = 60;
const MAX_BUCKETS: usize = 240;

#[derive(Debug, Clone)]
pub enum QueryExecError {
    InvalidQuery {
        message: String,
        diagnostics: Vec<Diagnostic>,
    },
}

struct BucketAcc {
    count: u64,
    error_count: u64,
    durations: Vec<f64>,
}

impl BucketAcc {
    fn new() -> Self {
        Self {
            count: 0,
            error_count: 0,
            durations: Vec::new(),
        }
    }
}

pub fn execute_query(
    store: &TelemetryStore,
    req: &QueryRequest,
) -> Result<QueryResponse, QueryExecError> {
    let started = Instant::now();
    let parsed = parse_query(&req.query);
    if !parsed.diagnostics.is_empty() {
        return Err(QueryExecError::InvalidQuery {
            message: parsed
                .diagnostics
                .first()
                .map(|d| d.message.clone())
                .unwrap_or_else(|| "Invalid query".into()),
            diagnostics: parsed.diagnostics,
        });
    }

    let query = parsed.query.ok_or_else(|| QueryExecError::InvalidQuery {
        message: "Failed to parse query".into(),
        diagnostics: Vec::new(),
    })?;

    let compiled = CompiledQuery::compile(&query).map_err(|err| QueryExecError::InvalidQuery {
        message: err.0.clone(),
        diagnostics: vec![Diagnostic {
            start_utf16: 0,
            end_utf16: req.query.encode_utf16().count(),
            message: err.0,
        }],
    })?;

    let from_ms = req.from_ms.min(req.to_ms);
    let to_ms = req.to_ms.max(req.from_ms);
    let window_span_ms: i128 = ((to_ms as i128) - (from_ms as i128)).max(1);
    let limit = req.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let num_buckets = req
        .buckets
        .unwrap_or(DEFAULT_BUCKETS)
        .clamp(1, MAX_BUCKETS);

    let mut buckets: Vec<BucketAcc> = (0..num_buckets).map(|_| BucketAcc::new()).collect();
    let mut aggregator = compiled.pipeline().map(Aggregator::new);
    let mut page: Vec<TelemetryEvent> = Vec::with_capacity(limit + 1);
    let mut total_matched: u64 = 0;
    let mut scanned_events: u64 = 0;

    store.visit_window_rev(from_ms, to_ms, |ev_ref| {
        scanned_events += 1;
        if !compiled.matches(&ev_ref) {
            return;
        }

        total_matched += 1;

        if let Some(agg) = aggregator.as_mut() {
            agg.push(&ev_ref);
        }

        let rel: i128 = ((ev_ref.timestamp_ms() as i128) - (from_ms as i128)).max(0);
        let idx = ((rel as f64 / window_span_ms as f64) * num_buckets as f64) as usize;
        let b = &mut buckets[idx.min(num_buckets - 1)];
        b.count += 1;
        if ev_ref.is_error() {
            b.error_count += 1;
        }
        b.durations.push(ev_ref.duration_ms());

        let passes_cursor = req
            .cursor_seq_id
            .is_none_or(|cursor| ev_ref.seq_id() < cursor);
        if passes_cursor && page.len() < limit + 1 {
            page.push(ev_ref.to_telemetry_event());
        }
    });

    let next_cursor_seq_id = if page.len() > limit {
        page.truncate(limit);
        page.last().map(|e| e.seq_id)
    } else {
        None
    };

    let bucket_width_ms = (window_span_ms as f64) / (num_buckets as f64);
    let histogram: Vec<HistogramBucket> = buckets
        .into_iter()
        .enumerate()
        .map(|(i, mut acc)| {
            let offset_i128 = (i as f64 * bucket_width_ms).round() as i128;
            let bucket_start_ms = ((from_ms as i128).saturating_add(offset_i128))
                .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
            let p50 = nearest_rank_percentile(&mut acc.durations, 50.0);
            let p95 = nearest_rank_percentile(&mut acc.durations, 95.0);
            let p99 = nearest_rank_percentile(&mut acc.durations, 99.0);
            HistogramBucket {
                bucket_start_ms,
                count: acc.count,
                error_count: acc.error_count,
                p50,
                p95,
                p99,
            }
        })
        .collect();

    let aggregation = aggregator.map(Aggregator::finish);
    let execution_time_us = started.elapsed().as_micros() as u64;

    Ok(QueryResponse {
        events: page,
        next_cursor_seq_id,
        total_matched,
        scanned_events,
        execution_time_us,
        server_time_ms: current_unix_ms(),
        histogram,
        aggregation,
    })
}

pub fn assemble_trace(trace_id: &str, mut spans: Vec<TelemetryEvent>) -> TraceResponse {
    if spans.is_empty() {
        return TraceResponse {
            trace_id: trace_id.to_string(),
            root_start_ms: 0,
            total_duration_ms: 0.0,
            span_count: 0,
            error_count: 0,
            spans: Vec::new(),
        };
    }

    if spans.len() > MAX_TRACE_SPANS {
        spans.truncate(MAX_TRACE_SPANS);
    }

    spans.sort_by(|a, b| {
        a.timestamp_ms
            .cmp(&b.timestamp_ms)
            .then_with(|| a.seq_id.cmp(&b.seq_id))
    });

    let root_start_ms = spans.iter().map(|s| s.timestamp_ms).min().unwrap_or(0);
    let max_end_ms = spans
        .iter()
        .map(|s| s.timestamp_ms as f64 + s.duration_ms.max(0.0))
        .fold(root_start_ms as f64, f64::max);
    let total_duration_ms = (max_end_ms - root_start_ms as f64).max(0.01);
    let error_count = spans
        .iter()
        .filter(|s| s.level == Level::Error || s.status_code.is_some_and(|c| c >= 500))
        .count();

    let present_ids: HashSet<String> = spans.iter().map(|s| s.span_id.clone()).collect();
    let mut children_map: HashMap<String, Vec<usize>> = HashMap::new();
    let mut roots: Vec<usize> = Vec::new();

    for (idx, span) in spans.iter().enumerate() {
        match &span.parent_span_id {
            Some(pid) if present_ids.contains(pid) && pid != &span.span_id => {
                children_map.entry(pid.clone()).or_default().push(idx);
            }
            _ => roots.push(idx),
        }
    }

    // Iterative DFS stack avoids stack overflow on arbitrarily deep span chains.
    let mut ordered: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    let mut visited = vec![false; spans.len()];
    let mut stack: Vec<(usize, usize)> = Vec::new();

    let run_iterative_dfs = |start_idx: usize,
                             visited: &mut [bool],
                             ordered: &mut Vec<(usize, usize)>,
                             stack: &mut Vec<(usize, usize)>| {
        stack.push((start_idx, 0));
        while let Some((idx, depth)) = stack.pop() {
            if visited[idx] {
                continue;
            }
            visited[idx] = true;
            ordered.push((idx, depth));
            if let Some(children) = children_map.get(&spans[idx].span_id) {
                for &child_idx in children.iter().rev() {
                    if !visited[child_idx] {
                        stack.push((child_idx, depth + 1));
                    }
                }
            }
        }
    };

    for root_idx in roots {
        if !visited[root_idx] {
            run_iterative_dfs(root_idx, &mut visited, &mut ordered, &mut stack);
        }
    }

    for idx in 0..spans.len() {
        if !visited[idx] {
            run_iterative_dfs(idx, &mut visited, &mut ordered, &mut stack);
        }
    }

    let nodes: Vec<TraceSpanNode> = ordered
        .into_iter()
        .map(|(idx, depth)| {
            let span = &spans[idx];
            let offset_ms = (span.timestamp_ms.saturating_sub(root_start_ms)).max(0) as f64;
            let self_time_ms = compute_self_time_ms(idx, &spans, &children_map);
            TraceSpanNode {
                event: span.clone(),
                depth,
                offset_ms,
                self_time_ms,
            }
        })
        .collect();

    TraceResponse {
        trace_id: trace_id.to_string(),
        root_start_ms,
        total_duration_ms: (total_duration_ms * 100.0).round() / 100.0,
        span_count: nodes.len(),
        error_count,
        spans: nodes,
    }
}

fn compute_self_time_ms(
    idx: usize,
    spans: &[TelemetryEvent],
    children_map: &HashMap<String, Vec<usize>>,
) -> f64 {
    let parent = &spans[idx];
    let p_start = parent.timestamp_ms as f64;
    let p_end = p_start + parent.duration_ms.max(0.0);

    let Some(children) = children_map.get(&parent.span_id) else {
        return (parent.duration_ms.max(0.0) * 100.0).round() / 100.0;
    };

    let mut intervals: Vec<(f64, f64)> = children
        .iter()
        .filter_map(|&c_idx| {
            let c = &spans[c_idx];
            let s = (c.timestamp_ms as f64).max(p_start);
            let e = (c.timestamp_ms as f64 + c.duration_ms.max(0.0)).min(p_end);
            if e > s { Some((s, e)) } else { None }
        })
        .collect();

    if intervals.is_empty() {
        return (parent.duration_ms.max(0.0) * 100.0).round() / 100.0;
    }

    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut covered = 0.0;
    let mut cur_s = intervals[0].0;
    let mut cur_e = intervals[0].1;
    for (s, e) in intervals.into_iter().skip(1) {
        if s <= cur_e {
            cur_e = cur_e.max(e);
        } else {
            covered += cur_e - cur_s;
            cur_s = s;
            cur_e = e;
        }
    }
    covered += cur_e - cur_s;

    let self_time = (parent.duration_ms - covered).max(0.0);
    (self_time * 100.0).round() / 100.0
}
