use std::collections::BTreeMap;

use pulse_server::model::{AttrValue, IngestEvent, Level, QueryRequest};
use pulse_server::query_runner::{assemble_trace, execute_query};
use pulse_server::store::TelemetryStore;

fn make_ingest(
    ts: i64,
    trace_id: &str,
    span_id: &str,
    parent_span_id: Option<&str>,
    service: &str,
    region: &str,
    level: Level,
    duration_ms: f64,
    status_code: Option<u16>,
) -> IngestEvent {
    IngestEvent {
        timestamp_ms: Some(ts),
        trace_id: Some(trace_id.to_string()),
        span_id: Some(span_id.to_string()),
        parent_span_id: parent_span_id.map(str::to_string),
        service: service.to_string(),
        operation: format!("op_{service}"),
        level,
        status_code,
        duration_ms,
        region: region.to_string(),
        message: format!("event from {service}"),
        attributes: BTreeMap::from([(
            "customer_tier".to_string(),
            AttrValue::Str("pro".to_string()),
        )]),
    }
}

#[test]
fn test_eviction_prunes_trace_index_completely() {
    let mut store = TelemetryStore::new(100);
    for t in 0..100 {
        let mut batch = Vec::new();
        for s in 0..5 {
            batch.push(make_ingest(
                1000 + (t * 5 + s) as i64,
                &format!("trace_{t:04}"),
                &format!("span_{t:04}_{s}"),
                None,
                "checkout",
                "us-east",
                Level::Info,
                42.0,
                Some(200),
            ));
        }
        store.append_batch(batch);
    }

    assert_eq!(store.len(), 100);
    assert!(
        store.trace_index_len() <= 20,
        "expected <= 20 surviving traces for 100 events (5 spans/trace), got {}",
        store.trace_index_len()
    );
    assert!(store.get_trace_events("trace_0000").is_empty());
    assert_eq!(store.get_trace_events("trace_0099").len(), 5);
}

#[test]
fn test_query_finds_out_of_order_ingested_timestamps() {
    let mut store = TelemetryStore::new(500);
    let mut batch = Vec::new();
    for i in 0..100 {
        batch.push(make_ingest(
            1000 + i * 10,
            &format!("t_{i}"),
            &format!("s_{i}"),
            None,
            "api-gateway",
            "us-east",
            Level::Info,
            15.0,
            Some(200),
        ));
    }
    store.append_batch(batch);

    // Append a backdated external event at the tail (out of timestamp order)
    store.append_batch(vec![make_ingest(
        1200,
        "backdated_trace",
        "backdated_span",
        None,
        "my-custom-app",
        "ap-southeast",
        Level::Error,
        512.0,
        Some(500),
    )]);

    let res = execute_query(
        &store,
        &QueryRequest {
            query: "service:my-custom-app".into(),
            from_ms: 1150,
            to_ms: 1250,
            limit: Some(50),
            cursor_seq_id: None,
            buckets: Some(10),
        },
    )
    .expect("query succeeds");

    assert_eq!(res.total_matched, 1);
    assert_eq!(res.events.len(), 1);
    assert_eq!(res.events[0].trace_id, "backdated_trace");
}

#[test]
fn test_query_pagination_histogram_and_aggregation() {
    let mut store = TelemetryStore::new(1000);
    let mut batch = Vec::new();
    for i in 0..120 {
        let region = if i % 2 == 0 { "us-east" } else { "eu-west" };
        let level = if i % 10 == 0 { Level::Error } else { Level::Info };
        batch.push(make_ingest(
            10_000 + i * 1000,
            &format!("tr_{i}"),
            &format!("sp_{i}"),
            None,
            "checkout",
            region,
            level,
            (i as f64 + 1.0) * 10.0,
            Some(if level == Level::Error { 500 } else { 200 }),
        ));
    }
    store.append_batch(batch);

    let req1 = QueryRequest {
        query: "service:checkout | count(), p95(duration_ms) by region".into(),
        from_ms: 10_000,
        to_ms: 130_000,
        limit: Some(50),
        cursor_seq_id: None,
        buckets: Some(60),
    };
    let page1 = execute_query(&store, &req1).expect("page1");
    assert_eq!(page1.total_matched, 120);
    assert_eq!(page1.events.len(), 50);
    assert_eq!(page1.histogram.len(), 60);
    assert!(page1.events[0].seq_id > page1.events[49].seq_id, "newest-first order");

    let agg = page1.aggregation.expect("aggregation table");
    assert_eq!(agg.rows.len(), 2);

    let req2 = QueryRequest {
        cursor_seq_id: page1.next_cursor_seq_id,
        ..req1
    };
    let page2 = execute_query(&store, &req2).expect("page2");
    assert_eq!(page2.events.len(), 50);
    assert!(page2.events[0].seq_id < page1.events[49].seq_id);
}

#[test]
fn test_trace_assembly_handles_orphan_spans_gracefully() {
    let mut store = TelemetryStore::new(100);
    let committed = store.append_batch(vec![
        make_ingest(
            2050,
            "orphan_trace",
            "child_a",
            Some("evicted_root"),
            "checkout",
            "us-east",
            Level::Info,
            120.0,
            Some(200),
        ),
        make_ingest(
            2080,
            "orphan_trace",
            "child_b",
            Some("evicted_root"),
            "postgres",
            "us-east",
            Level::Error,
            80.0,
            Some(500),
        ),
    ]);

    let trace = assemble_trace("orphan_trace", committed);
    assert_eq!(trace.span_count, 2);
    assert_eq!(trace.error_count, 1);
    assert_eq!(trace.root_start_ms, 2050);
    assert!(trace.total_duration_ms >= 120.0);
    for node in &trace.spans {
        assert_eq!(node.depth, 0);
        assert!(node.offset_ms >= 0.0);
    }
}

#[test]
fn test_250k_store_query_benchmark() {
    let mut store = TelemetryStore::new(250_000);
    let services = ["api-gateway", "auth", "checkout", "inventory", "payment", "postgres"];
    let regions = ["us-east", "eu-west", "ap-southeast"];
    let mut batch = Vec::with_capacity(5000);

    for i in 0..250_000usize {
        batch.push(make_ingest(
            1_000_000 + (i as i64) * 2,
            &format!("t{:06}", i / 5),
            &format!("s{:06}", i),
            None,
            services[i % services.len()],
            regions[(i / services.len()) % regions.len()],
            if i % 20 == 0 { Level::Error } else { Level::Info },
            ((i % 500) + 10) as f64,
            Some(200),
        ));
        if batch.len() == 5000 {
            store.append_batch(std::mem::take(&mut batch));
        }
    }
    assert_eq!(store.len(), 250_000);

    let res = execute_query(
        &store,
        &QueryRequest {
            query: "service:checkout AND duration_ms > 200 | p95(duration_ms) by region".into(),
            from_ms: 1_000_000,
            to_ms: 1_600_000,
            limit: Some(200),
            cursor_seq_id: None,
            buckets: Some(60),
        },
    )
    .expect("250k query");

    assert!(res.total_matched > 20_000);
    assert_eq!(res.events.len(), 200);
    assert_eq!(res.aggregation.unwrap().rows.len(), 3);
    eprintln!(
        "250k query (debug build) scanned {} events, matched {} in {} us",
        res.scanned_events, res.total_matched, res.execution_time_us
    );
}

#[test]
fn test_string_interner_releases_evicted_strings() {
    let mut store = TelemetryStore::new(50);
    for i in 0..300 {
        store.append_batch(vec![make_ingest(
            1000 + i as i64,
            &format!("tr_{i}"),
            &format!("sp_{i}"),
            None,
            &format!("svc_{i}"),
            "us-east",
            Level::Info,
            10.0,
            Some(200),
        )]);
    }
    assert_eq!(store.len(), 50);
    assert!(
        store.interner_active_len() <= 160,
        "interner leaked evicted strings: active_len={}",
        store.interner_active_len()
    );
}

#[test]
fn test_deep_span_chain_does_not_stack_overflow() {
    let mut store = TelemetryStore::new(20_000);
    let mut batch = Vec::with_capacity(6_000);
    for i in 0..6_000 {
        let parent = if i == 0 {
            None
        } else {
            Some(format!("s_{}", i - 1))
        };
        batch.push(make_ingest(
            10_000 + i as i64,
            "deep_trace",
            &format!("s_{i}"),
            parent.as_deref(),
            "checkout",
            "us-east",
            Level::Info,
            1.0,
            Some(200),
        ));
    }
    store.append_batch(batch);
    let spans = store.get_trace_events("deep_trace");
    assert!(spans.len() <= 2_000, "trace lookup should be capped at 2000 spans");
    let trace = assemble_trace("deep_trace", spans);
    assert_eq!(trace.span_count, 2_000);
}

#[test]
fn test_extreme_i64_window_timestamps_do_not_overflow() {
    let mut store = TelemetryStore::new(100);
    store.append_batch(vec![make_ingest(
        5_000,
        "t1",
        "s1",
        None,
        "checkout",
        "us-east",
        Level::Info,
        12.0,
        Some(200),
    )]);
    let res = execute_query(
        &store,
        &QueryRequest {
            query: "".into(),
            from_ms: -100,
            to_ms: i64::MAX,
            limit: Some(10),
            cursor_seq_id: None,
            buckets: Some(10),
        },
    )
    .expect("extreme timestamps must not panic or overflow");
    assert_eq!(res.total_matched, 1);
    assert_eq!(res.histogram.len(), 10);
}
