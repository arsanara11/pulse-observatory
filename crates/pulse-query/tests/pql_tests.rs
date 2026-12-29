use std::collections::BTreeMap;

use pulse_query::{
    analyze_query_native, autocomplete_query_native, parse_query, Aggregator, CompiledQuery,
    EventView, SchemaContext, TokenKind,
};

struct MockEvent {
    service: String,
    operation: String,
    level: String,
    region: String,
    message: String,
    trace_id: String,
    duration_ms: f64,
    status_code: Option<u16>,
    attrs_str: BTreeMap<String, String>,
    attrs_num: BTreeMap<String, f64>,
}

impl MockEvent {
    fn new(service: &str, level: &str, region: &str, duration_ms: f64, status: Option<u16>) -> Self {
        Self {
            service: service.to_string(),
            operation: "POST /api/checkout".to_string(),
            level: level.to_string(),
            region: region.to_string(),
            message: "processed checkout order".to_string(),
            trace_id: "0123456789abcdef".to_string(),
            duration_ms,
            status_code: status,
            attrs_str: BTreeMap::new(),
            attrs_num: BTreeMap::new(),
        }
    }
}

impl EventView for MockEvent {
    fn field_str(&self, name: &str) -> Option<&str> {
        match name {
            "service" => Some(&self.service),
            "operation" => Some(&self.operation),
            "level" => Some(&self.level),
            "region" => Some(&self.region),
            "message" => Some(&self.message),
            "trace_id" => Some(&self.trace_id),
            _ => None,
        }
    }

    fn field_num(&self, name: &str) -> Option<f64> {
        match name {
            "duration_ms" => Some(self.duration_ms),
            "status_code" => self.status_code.map(f64::from),
            _ => None,
        }
    }

    fn attr_str(&self, key: &str) -> Option<String> {
        self.attrs_str.get(key).cloned()
    }

    fn attr_num(&self, key: &str) -> Option<f64> {
        self.attrs_num.get(key).copied()
    }

    fn is_error(&self) -> bool {
        self.level.eq_ignore_ascii_case("ERROR") || self.status_code.is_some_and(|s| s >= 500)
    }
}

#[test]
fn test_utf16_offsets_for_multibyte_unicode() {
    // '🔥' is 4 UTF-8 bytes but 2 UTF-16 code units.
    let input = r#"message ~ "🔥 timeout" AND service:checkout"#;
    let analysis = analyze_query_native(input);
    assert!(analysis.diagnostics.is_empty(), "unexpected diagnostics: {:?}", analysis.diagnostics);

    let utf16: Vec<u16> = input.encode_utf16().collect();
    let slice_utf16 = |start: usize, end: usize| String::from_utf16(&utf16[start..end]).unwrap();

    let string_tok = analysis
        .tokens
        .iter()
        .find(|t| t.kind == TokenKind::String)
        .expect("string token");
    assert_eq!(slice_utf16(string_tok.start_utf16, string_tok.end_utf16), r#""🔥 timeout""#);

    let service_tok = analysis
        .tokens
        .iter()
        .find(|t| t.kind == TokenKind::Field && slice_utf16(t.start_utf16, t.end_utf16) == "service")
        .expect("service field token");
    assert_eq!(slice_utf16(service_tok.start_utf16, service_tok.end_utf16), "service");
}

#[test]
fn test_operator_precedence_and_implicit_and() {
    let parsed = parse_query("service:checkout level:ERROR OR NOT region:us-east");
    assert!(parsed.diagnostics.is_empty(), "diagnostics: {:?}", parsed.diagnostics);
    let compiled = CompiledQuery::compile(&parsed.query.unwrap()).unwrap();

    let ev_match_left = MockEvent::new("checkout", "ERROR", "us-east", 50.0, Some(500));
    let ev_match_right = MockEvent::new("auth", "INFO", "eu-west", 10.0, Some(200));
    let ev_no_match = MockEvent::new("checkout", "INFO", "us-east", 50.0, Some(200));

    assert!(compiled.matches(&ev_match_left));
    assert!(compiled.matches(&ev_match_right));
    assert!(!compiled.matches(&ev_no_match));
}

#[test]
fn test_all_predicates_and_attr_lookup() {
    let mut ev = MockEvent::new("checkout", "ERROR", "ap-southeast", 320.5, Some(504));
    ev.message = "SQL timeout on orders table".to_string();
    ev.attrs_str.insert("error_type".into(), "Deadlock".into());
    ev.attrs_num.insert("retry_count".into(), 3.0);

    let cases = [
        ("", true),
        ("service:checkout", true),
        ("service = checkout", true),
        ("service != auth", true),
        ("duration_ms > 300", true),
        ("duration_ms >= 320.5", true),
        ("duration_ms < 320.5", false),
        ("status_code <= 504", true),
        (r#"message ~ "timeout.*orders""#, true),
        (r#"attr.error_type = "Deadlock""#, true),
        ("attr.retry_count >= 3", true),
        ("attr.missing_key = foo", false),
        ("attr.missing_key != foo", true),
        (r#""orders table""#, true),
        ("deadbeef", false),
    ];

    for (q, expected) in cases {
        let parsed = parse_query(q);
        assert!(parsed.diagnostics.is_empty(), "query `{q}` failed: {:?}", parsed.diagnostics);
        let compiled = CompiledQuery::compile(&parsed.query.unwrap()).unwrap();
        assert_eq!(compiled.matches(&ev), expected, "query `{q}` mismatch");
    }
}

#[test]
fn test_regex_size_limit_and_invalid_regex() {
    let parsed_bad = parse_query(r#"message ~ "[unclosed""#);
    assert!(parsed_bad.diagnostics.is_empty());
    let err = CompiledQuery::compile(&parsed_bad.query.unwrap());
    assert!(err.is_err(), "expected invalid regex error");

    let parsed_huge = parse_query(r#"message ~ "a{1000000}""#);
    assert!(parsed_huge.diagnostics.is_empty());
    let err_huge = CompiledQuery::compile(&parsed_huge.query.unwrap());
    assert!(err_huge.is_err(), "expected regex size limit error");
}

#[test]
fn test_pipeline_aggregations() {
    let parsed = parse_query(
        "service:checkout | count(), error_rate(), avg(duration_ms), min(duration_ms), max(duration_ms), p50(duration_ms), p95(duration_ms), p99(duration_ms) by region",
    );
    assert!(parsed.diagnostics.is_empty(), "diagnostics: {:?}", parsed.diagnostics);
    let query = parsed.query.unwrap();
    let pipeline = query.pipeline.as_ref().expect("pipeline");
    let mut agg = Aggregator::new(pipeline);

    // 100 events in us-east with duration 1.0..=100.0, 10 of them ERROR
    for i in 1..=100 {
        let level = if i <= 10 { "ERROR" } else { "INFO" };
        let ev = MockEvent::new("checkout", level, "us-east", i as f64, Some(200));
        agg.push(&ev);
    }

    let table = agg.finish();
    assert_eq!(table.rows.len(), 1);
    let row = &table.rows[0];
    assert_eq!(row[0], serde_json::json!("us-east"));
    assert_eq!(row[1], serde_json::json!(100.0)); // count
    assert_eq!(row[2], serde_json::json!(10.0));  // error_rate (%)
    assert_eq!(row[3], serde_json::json!(50.5));  // avg
    assert_eq!(row[4], serde_json::json!(1.0));   // min
    assert_eq!(row[5], serde_json::json!(100.0)); // max
    assert_eq!(row[6], serde_json::json!(50.0));  // p50 nearest-rank
    assert_eq!(row[7], serde_json::json!(95.0));  // p95 nearest-rank
    assert_eq!(row[8], serde_json::json!(99.0));  // p99 nearest-rank
}

#[test]
fn test_autocomplete_contexts() {
    let schema = SchemaContext {
        services: vec!["api-gateway".into(), "checkout".into(), "postgres".into()],
        regions: vec!["us-east".into(), "eu-west".into()],
        levels: vec!["DEBUG".into(), "INFO".into(), "WARN".into(), "ERROR".into()],
        operations: vec!["POST /api/checkout".into()],
        attribute_keys: vec!["error_type".into()],
    };

    let at_start = autocomplete_query_native("", 0, &schema);
    assert!(at_start.iter().any(|s| s.label == "service"));
    assert!(at_start.iter().any(|s| s.label == "duration_ms"));

    let after_field = autocomplete_query_native("duration_ms ", 12, &schema);
    assert!(after_field.iter().any(|s| s.label == ">"));

    let after_colon = autocomplete_query_native("service:ch", 10, &schema);
    assert!(after_colon.iter().any(|s| s.label == "checkout"));

    let after_pipe = autocomplete_query_native("service:checkout | ", 19, &schema);
    assert!(after_pipe.iter().any(|s| s.label.starts_with("p95")));
    assert!(after_pipe.iter().any(|s| s.label == "count()"));

    let after_by = autocomplete_query_native("service:checkout | count() by ", 30, &schema);
    assert!(after_by.iter().any(|s| s.label == "region"));
}

#[test]
fn test_query_max_length_1024() {
    let long_query = "a".repeat(1025);
    let parsed = parse_query(&long_query);
    assert!(parsed.query.is_none());
    assert!(!parsed.diagnostics.is_empty());
    assert!(parsed.diagnostics[0].message.contains("1024"));
}

#[test]
fn test_aggregator_caps_high_cardinality_groups() {
    let parsed = parse_query("| count(), p95(duration_ms) by message");
    let query = parsed.query.unwrap();
    let mut agg = Aggregator::new(query.pipeline.as_ref().unwrap());
    for i in 0..1500 {
        let mut ev = MockEvent::new("checkout", "INFO", "us-east", (i % 100) as f64, Some(200));
        ev.message = format!("unique_group_{i}");
        agg.push(&ev);
    }
    let table = agg.finish();
    assert!(
        table.rows.len() <= 1001,
        "expected <= 1001 groups (1000 + (other)), got {}",
        table.rows.len()
    );
    assert!(
        table.rows.iter().any(|r| r[0] == serde_json::json!("(other)")),
        "expected overflow rolled into (other)"
    );
}
