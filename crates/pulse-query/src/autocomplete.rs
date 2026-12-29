use serde::{Deserialize, Serialize};

use crate::lexer::{tokenize, RawKind};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SchemaContext {
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub levels: Vec<String>,
    #[serde(default)]
    pub operations: Vec<String>,
    #[serde(default)]
    pub attribute_keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SuggestionKind {
    Field,
    Operator,
    Value,
    Function,
    Keyword,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub label: String,
    pub insert_text: String,
    pub kind: SuggestionKind,
    pub detail: String,
    pub replace_start: usize,
    pub replace_end: usize,
}

const KNOWN_FIELDS: &[(&str, &str)] = &[
    ("service", "Service name (string)"),
    ("level", "Log level: DEBUG, INFO, WARN, ERROR"),
    ("duration_ms", "Span duration in ms (number)"),
    ("status_code", "HTTP/RPC status code (number)"),
    ("region", "Deployment region (string)"),
    ("operation", "Operation / endpoint name (string)"),
    ("message", "Log message text (string)"),
    ("trace_id", "Distributed trace ID (string)"),
];

const GROUPABLE_FIELDS: &[(&str, &str)] = &[
    ("service", "Group by service"),
    ("region", "Group by region"),
    ("level", "Group by log level"),
    ("operation", "Group by operation"),
    ("status_code", "Group by status code"),
];

const AGG_FUNCTIONS: &[(&str, &str, &str)] = &[
    ("count()", "count()", "Count matched events"),
    ("error_rate()", "error_rate()", "Percentage of error events"),
    ("p50(duration_ms)", "p50(duration_ms)", "50th percentile latency"),
    ("p95(duration_ms)", "p95(duration_ms)", "95th percentile latency"),
    ("p99(duration_ms)", "p99(duration_ms)", "99th percentile latency"),
    ("avg(duration_ms)", "avg(duration_ms)", "Average duration"),
    ("min(duration_ms)", "min(duration_ms)", "Minimum duration"),
    ("max(duration_ms)", "max(duration_ms)", "Maximum duration"),
];

pub fn autocomplete_query_native(
    input: &str,
    cursor_utf16: usize,
    schema: &SchemaContext,
) -> Vec<Suggestion> {
    let prefix = slice_to_utf16(input, cursor_utf16);
    let prefix_utf16_len = prefix.encode_utf16().count();
    let ends_with_space = prefix.chars().last().is_some_and(char::is_whitespace);
    let tokens = tokenize(prefix);

    // Check if cursor is in pipeline section (after `|`).
    if let Some(pipe_idx) = tokens.iter().rposition(|t| matches!(t.kind, RawKind::Pipe)) {
        let after_pipe = &tokens[pipe_idx + 1..];
        let by_idx = after_pipe
            .iter()
            .position(|t| matches!(&t.kind, RawKind::Word(w) if w.eq_ignore_ascii_case("by")));

        if let Some(bi) = by_idx {
            let after_by = &after_pipe[bi + 1..];
            let (partial, rep_start) = extract_partial(after_by, ends_with_space, prefix_utf16_len);
            return suggest_group_fields(&partial, rep_start, prefix_utf16_len, schema);
        }

        // Before `by`: if last token was `)` and user typed whitespace, suggest `by ` + `, `
        if ends_with_space
            && after_pipe
                .last()
                .is_some_and(|t| matches!(t.kind, RawKind::RParen))
        {
            return vec![Suggestion {
                label: "by".into(),
                insert_text: "by ".into(),
                kind: SuggestionKind::Keyword,
                detail: "Group aggregation results by field".into(),
                replace_start: prefix_utf16_len,
                replace_end: prefix_utf16_len,
            }];
        }

        let (partial, rep_start) = extract_partial(after_pipe, ends_with_space, prefix_utf16_len);
        return suggest_agg_functions(&partial, rep_start, prefix_utf16_len);
    }

    // Filter context.
    if tokens.is_empty() {
        return suggest_fields("", 0, 0, schema);
    }

    let last = tokens.last().unwrap();
    let prev = if tokens.len() >= 2 {
        Some(&tokens[tokens.len() - 2])
    } else {
        None
    };

    // Case 1: Immediately after `field:` or `field=` or `field!=` (with or without partial value)
    if is_value_op(&last.kind) {
        if let Some(p) = prev {
            if let RawKind::Word(field) = &p.kind {
                return suggest_values_for_field(field, "", prefix_utf16_len, prefix_utf16_len, schema);
            }
        }
    }
    if !ends_with_space {
        if let (Some(op_tok), RawKind::Word(partial)) = (prev, &last.kind) {
            if is_value_op(&op_tok.kind) && tokens.len() >= 3 {
                if let RawKind::Word(field) = &tokens[tokens.len() - 3].kind {
                    return suggest_values_for_field(
                        field,
                        partial,
                        last.start_utf16,
                        prefix_utf16_len,
                        schema,
                    );
                }
            }
        }
    }

    // Case 2: Immediately after a field name + space -> suggest operators
    if ends_with_space {
        if let RawKind::Word(w) = &last.kind {
            if is_known_field(w, schema) {
                return suggest_operators_for_field(w, prefix_utf16_len);
            }
            if !w.eq_ignore_ascii_case("AND")
                && !w.eq_ignore_ascii_case("OR")
                && !w.eq_ignore_ascii_case("NOT")
            {
                // After a completed predicate value, suggest combinators & fields
                let mut out = vec![
                    Suggestion {
                        label: "AND".into(),
                        insert_text: "AND ".into(),
                        kind: SuggestionKind::Keyword,
                        detail: "Logical AND".into(),
                        replace_start: prefix_utf16_len,
                        replace_end: prefix_utf16_len,
                    },
                    Suggestion {
                        label: "OR".into(),
                        insert_text: "OR ".into(),
                        kind: SuggestionKind::Keyword,
                        detail: "Logical OR".into(),
                        replace_start: prefix_utf16_len,
                        replace_end: prefix_utf16_len,
                    },
                    Suggestion {
                        label: "|".into(),
                        insert_text: "| ".into(),
                        kind: SuggestionKind::Operator,
                        detail: "Pipe into aggregation".into(),
                        replace_start: prefix_utf16_len,
                        replace_end: prefix_utf16_len,
                    },
                ];
                out.extend(suggest_fields("", prefix_utf16_len, prefix_utf16_len, schema));
                return out;
            }
        }
        return suggest_fields("", prefix_utf16_len, prefix_utf16_len, schema);
    }

    // Case 3: Typing a partial word -> filter known fields
    if let RawKind::Word(partial) = &last.kind {
        return suggest_fields(partial, last.start_utf16, prefix_utf16_len, schema);
    }

    suggest_fields("", prefix_utf16_len, prefix_utf16_len, schema)
}

fn slice_to_utf16(input: &str, cursor_utf16: usize) -> &str {
    let mut u16_count = 0;
    for (byte_idx, ch) in input.char_indices() {
        if u16_count >= cursor_utf16 {
            return &input[..byte_idx];
        }
        u16_count += ch.len_utf16();
    }
    input
}

fn extract_partial(
    tokens: &[crate::lexer::LexToken],
    ends_with_space: bool,
    cursor: usize,
) -> (String, usize) {
    if ends_with_space {
        return (String::new(), cursor);
    }
    if let Some(last) = tokens.last() {
        if let RawKind::Word(w) = &last.kind {
            return (w.clone(), last.start_utf16);
        }
    }
    (String::new(), cursor)
}

fn is_value_op(kind: &RawKind) -> bool {
    matches!(kind, RawKind::Colon | RawKind::Eq | RawKind::Neq)
}

fn is_known_field(name: &str, schema: &SchemaContext) -> bool {
    KNOWN_FIELDS.iter().any(|(f, _)| *f == name)
        || name
            .strip_prefix("attr.")
            .is_some_and(|k| schema.attribute_keys.iter().any(|ak| ak == k) || !k.is_empty())
}

fn suggest_fields(
    partial: &str,
    rep_start: usize,
    rep_end: usize,
    schema: &SchemaContext,
) -> Vec<Suggestion> {
    let lower = partial.to_ascii_lowercase();
    let mut results = Vec::new();

    for (name, detail) in KNOWN_FIELDS {
        if lower.is_empty() || name.to_ascii_lowercase().starts_with(&lower) {
            results.push(Suggestion {
                label: (*name).into(),
                insert_text: (*name).into(),
                kind: SuggestionKind::Field,
                detail: (*detail).into(),
                replace_start: rep_start,
                replace_end: rep_end,
            });
        }
    }

    for attr_key in &schema.attribute_keys {
        let full = format!("attr.{attr_key}");
        if lower.is_empty() || full.to_ascii_lowercase().starts_with(&lower) {
            results.push(Suggestion {
                label: full.clone(),
                insert_text: full,
                kind: SuggestionKind::Field,
                detail: "Structured event attribute".into(),
                replace_start: rep_start,
                replace_end: rep_end,
            });
        }
    }

    results
}

fn suggest_group_fields(
    partial: &str,
    rep_start: usize,
    rep_end: usize,
    schema: &SchemaContext,
) -> Vec<Suggestion> {
    let lower = partial.to_ascii_lowercase();
    let mut out = Vec::new();
    for (name, detail) in GROUPABLE_FIELDS {
        if lower.is_empty() || name.to_ascii_lowercase().starts_with(&lower) {
            out.push(Suggestion {
                label: (*name).into(),
                insert_text: (*name).into(),
                kind: SuggestionKind::Field,
                detail: (*detail).into(),
                replace_start: rep_start,
                replace_end: rep_end,
            });
        }
    }
    for attr_key in &schema.attribute_keys {
        let full = format!("attr.{attr_key}");
        if lower.is_empty() || full.to_ascii_lowercase().starts_with(&lower) {
            out.push(Suggestion {
                label: full.clone(),
                insert_text: full,
                kind: SuggestionKind::Field,
                detail: "Group by attribute".into(),
                replace_start: rep_start,
                replace_end: rep_end,
            });
        }
    }
    out
}

fn suggest_agg_functions(partial: &str, rep_start: usize, rep_end: usize) -> Vec<Suggestion> {
    let lower = partial.to_ascii_lowercase();
    AGG_FUNCTIONS
        .iter()
        .filter(|(label, _, _)| lower.is_empty() || label.to_ascii_lowercase().starts_with(&lower))
        .map(|(label, insert, detail)| Suggestion {
            label: (*label).into(),
            insert_text: (*insert).into(),
            kind: SuggestionKind::Function,
            detail: (*detail).into(),
            replace_start: rep_start,
            replace_end: rep_end,
        })
        .collect()
}

fn suggest_operators_for_field(field: &str, cursor: usize) -> Vec<Suggestion> {
    let ops: &[(&str, &str)] = if matches!(field, "duration_ms" | "status_code") {
        &[
            (">", "Greater than"),
            (">=", "Greater than or equal"),
            ("<", "Less than"),
            ("<=", "Less than or equal"),
            ("=", "Equal to"),
            ("!=", "Not equal to"),
        ]
    } else {
        &[
            (":", "Match value"),
            ("=", "Exact match"),
            ("!=", "Not equal"),
            ("~", "Regex match"),
        ]
    };

    ops.iter()
        .map(|(op, detail)| Suggestion {
            label: (*op).into(),
            insert_text: format!("{op} "),
            kind: SuggestionKind::Operator,
            detail: (*detail).into(),
            replace_start: cursor,
            replace_end: cursor,
        })
        .collect()
}

fn suggest_values_for_field(
    field: &str,
    partial: &str,
    rep_start: usize,
    rep_end: usize,
    schema: &SchemaContext,
) -> Vec<Suggestion> {
    let lower = partial.to_ascii_lowercase();
    let pool: &[String] = match field {
        "service" => &schema.services,
        "region" => &schema.regions,
        "level" => &schema.levels,
        "operation" => &schema.operations,
        _ => return Vec::new(),
    };

    pool.iter()
        .filter(|v| lower.is_empty() || v.to_ascii_lowercase().contains(&lower))
        .map(|v| {
            let insert_text = if v.contains(' ') {
                format!("\"{v}\"")
            } else {
                v.clone()
            };
            Suggestion {
                label: v.clone(),
                insert_text,
                kind: SuggestionKind::Value,
                detail: format!("{field} value"),
                replace_start: rep_start,
                replace_end: rep_end,
            }
        })
        .collect()
}
