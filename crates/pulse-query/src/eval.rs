use std::collections::BTreeMap;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::ast::{AggCall, AggFunc, CompareOp, FilterExpr, Pipeline, Predicate, Query, Value};
use crate::EventView;

const REGEX_SIZE_LIMIT_BYTES: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError(pub String);

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for QueryError {}

#[derive(Debug, Clone)]
pub struct CompiledQuery {
    filter: Option<CompiledFilter>,
    pipeline: Option<Pipeline>,
}

#[derive(Debug, Clone)]
enum CompiledFilter {
    Or(Vec<CompiledFilter>),
    And(Vec<CompiledFilter>),
    Not(Box<CompiledFilter>),
    Predicate(CompiledPredicate),
    FreeText(String), // pre-lowercased
}

#[derive(Debug, Clone)]
struct CompiledPredicate {
    field: String,
    op: CompareOp,
    value: Value,
    value_lower: Option<String>,
    regex: Option<Regex>,
}

impl CompiledQuery {
    pub fn compile(query: &Query) -> Result<Self, QueryError> {
        let filter = match &query.filter {
            Some(f) => Some(compile_filter(f)?),
            None => None,
        };
        Ok(Self {
            filter,
            pipeline: query.pipeline.clone(),
        })
    }

    pub fn matches(&self, ev: &impl EventView) -> bool {
        match &self.filter {
            Some(f) => eval_filter(f, ev),
            None => true,
        }
    }

    pub fn has_pipeline(&self) -> bool {
        self.pipeline.is_some()
    }

    pub fn pipeline(&self) -> Option<&Pipeline> {
        self.pipeline.as_ref()
    }
}

fn compile_filter(expr: &FilterExpr) -> Result<CompiledFilter, QueryError> {
    match expr {
        FilterExpr::Or(items) => Ok(CompiledFilter::Or(
            items.iter().map(compile_filter).collect::<Result<Vec<_>, _>>()?,
        )),
        FilterExpr::And(items) => Ok(CompiledFilter::And(
            items.iter().map(compile_filter).collect::<Result<Vec<_>, _>>()?,
        )),
        FilterExpr::Not(inner) => Ok(CompiledFilter::Not(Box::new(compile_filter(inner)?))),
        FilterExpr::FreeText(text) => Ok(CompiledFilter::FreeText(text.to_ascii_lowercase())),
        FilterExpr::Predicate(pred) => Ok(CompiledFilter::Predicate(compile_predicate(pred)?)),
    }
}

fn compile_predicate(pred: &Predicate) -> Result<CompiledPredicate, QueryError> {
    let regex = if pred.op == CompareOp::Regex {
        let pat = match &pred.value {
            Value::Str(s) => s.clone(),
            Value::Num(n) => n.to_string(),
        };
        let compiled = RegexBuilder::new(&pat)
            .size_limit(REGEX_SIZE_LIMIT_BYTES)
            .build()
            .map_err(|e| QueryError(format!("Invalid or oversized regex `{pat}`: {e}")))?;
        Some(compiled)
    } else {
        None
    };

    let value_lower = match &pred.value {
        Value::Str(s) => Some(s.to_ascii_lowercase()),
        Value::Num(n) => Some(n.to_string()),
    };

    Ok(CompiledPredicate {
        field: pred.field.clone(),
        op: pred.op,
        value: pred.value.clone(),
        value_lower,
        regex,
    })
}

fn eval_filter(filter: &CompiledFilter, ev: &impl EventView) -> bool {
    match filter {
        CompiledFilter::Or(items) => items.iter().any(|f| eval_filter(f, ev)),
        CompiledFilter::And(items) => items.iter().all(|f| eval_filter(f, ev)),
        CompiledFilter::Not(inner) => !eval_filter(inner, ev),
        CompiledFilter::FreeText(needle) => {
            ["message", "operation", "service"].iter().any(|field| {
                ev.field_str(field)
                    .is_some_and(|hay| contains_ascii_case_insensitive(hay, needle))
            })
        }
        CompiledFilter::Predicate(pred) => eval_predicate(pred, ev),
    }
}

fn eval_predicate(pred: &CompiledPredicate, ev: &impl EventView) -> bool {
    let (ev_str, ev_num): (Option<std::borrow::Cow<'_, str>>, Option<f64>) =
        if let Some(attr_key) = pred.field.strip_prefix("attr.") {
            (ev.attr_str(attr_key).map(std::borrow::Cow::Owned), ev.attr_num(attr_key))
        } else {
            (
                ev.field_str(&pred.field).map(std::borrow::Cow::Borrowed),
                ev.field_num(&pred.field),
            )
        };

    match pred.op {
        CompareOp::Regex => {
            let Some(re) = &pred.regex else {
                return false;
            };
            if let Some(s) = ev_str {
                re.is_match(s.as_ref())
            } else if let Some(n) = ev_num {
                re.is_match(&n.to_string())
            } else {
                false
            }
        }
        CompareOp::Gt | CompareOp::Gte | CompareOp::Lt | CompareOp::Lte => {
            let target = match &pred.value {
                Value::Num(n) => *n,
                Value::Str(s) => match s.parse::<f64>() {
                    Ok(n) => n,
                    Err(_) => return false,
                },
            };
            let Some(actual) = ev_num else {
                return false;
            };
            match pred.op {
                CompareOp::Gt => actual > target,
                CompareOp::Gte => actual >= target,
                CompareOp::Lt => actual < target,
                CompareOp::Lte => actual <= target,
                _ => unreachable!(),
            }
        }
        CompareOp::Colon => {
            if let Some(actual_num) = ev_num {
                if let Value::Num(target) = pred.value {
                    return (actual_num - target).abs() < f64::EPSILON;
                }
            }
            let Some(s) = ev_str else {
                return false;
            };
            let needle = pred.value_lower.as_deref().unwrap_or("");
            if pred.field == "message" {
                contains_ascii_case_insensitive(s.as_ref(), needle)
            } else {
                s.as_ref().eq_ignore_ascii_case(needle)
            }
        }
        CompareOp::Eq => {
            if let (Some(actual_num), Value::Num(target)) = (ev_num, &pred.value) {
                return (actual_num - target).abs() < f64::EPSILON;
            }
            let Some(s) = ev_str else {
                return false;
            };
            let needle = pred.value_lower.as_deref().unwrap_or("");
            s.as_ref().eq_ignore_ascii_case(needle)
        }
        CompareOp::Neq => {
            if let (Some(actual_num), Value::Num(target)) = (ev_num, &pred.value) {
                return (actual_num - target).abs() >= f64::EPSILON;
            }
            let Some(s) = ev_str else {
                return true;
            };
            let needle = pred.value_lower.as_deref().unwrap_or("");
            !s.as_ref().eq_ignore_ascii_case(needle)
        }
    }
}

fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    haystack.to_ascii_lowercase().contains(needle_lower)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregationTable {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<JsonValue>>,
}

struct GroupAcc {
    count: u64,
    error_count: u64,
    field_values: Vec<Vec<f64>>, // parallel to pipeline.aggregations
}

pub struct Aggregator {
    pipeline: Pipeline,
    groups: BTreeMap<Vec<String>, GroupAcc>,
}

impl Aggregator {
    pub fn new(pipeline: &Pipeline) -> Self {
        Self {
            pipeline: pipeline.clone(),
            groups: BTreeMap::new(),
        }
    }

    pub fn push(&mut self, ev: &impl EventView) {
        let key: Vec<String> = self
            .pipeline
            .group_by
            .iter()
            .map(|f| resolve_group_value(ev, f))
            .collect();

        let agg_count = self.pipeline.aggregations.len();
        let entry = self.groups.entry(key).or_insert_with(|| GroupAcc {
            count: 0,
            error_count: 0,
            field_values: (0..agg_count).map(|_| Vec::new()).collect(),
        });

        entry.count += 1;
        if ev.is_error() {
            entry.error_count += 1;
        }

        for (idx, call) in self.pipeline.aggregations.iter().enumerate() {
            if let Some(field) = &call.field {
                if let Some(val) = resolve_numeric_value(ev, field) {
                    if val.is_finite() {
                        entry.field_values[idx].push(val);
                    }
                }
            }
        }
    }

    pub fn finish(self) -> AggregationTable {
        let mut columns = self.pipeline.group_by.clone();
        for call in &self.pipeline.aggregations {
            columns.push(call.label());
        }

        let mut rows = Vec::with_capacity(self.groups.len());
        for (group_keys, mut acc) in self.groups {
            let mut row: Vec<JsonValue> =
                group_keys.into_iter().map(JsonValue::String).collect();

            for (idx, call) in self.pipeline.aggregations.iter().enumerate() {
                let val = compute_agg_value(call, acc.count, acc.error_count, &mut acc.field_values[idx]);
                row.push(JsonValue::from(val));
            }
            rows.push(row);
        }

        AggregationTable { columns, rows }
    }
}

fn resolve_group_value(ev: &impl EventView, field: &str) -> String {
    if let Some(attr_key) = field.strip_prefix("attr.") {
        ev.attr_str(attr_key)
            .or_else(|| ev.attr_num(attr_key).map(|n| n.to_string()))
            .unwrap_or_else(|| "(none)".into())
    } else if let Some(s) = ev.field_str(field) {
        s.to_string()
    } else if let Some(n) = ev.field_num(field) {
        if (n - n.trunc()).abs() < f64::EPSILON {
            (n as i64).to_string()
        } else {
            n.to_string()
        }
    } else {
        "(none)".into()
    }
}

fn resolve_numeric_value(ev: &impl EventView, field: &str) -> Option<f64> {
    if let Some(attr_key) = field.strip_prefix("attr.") {
        ev.attr_num(attr_key)
    } else {
        ev.field_num(field)
    }
}

fn compute_agg_value(call: &AggCall, count: u64, error_count: u64, values: &mut [f64]) -> f64 {
    match call.func {
        AggFunc::Count => count as f64,
        AggFunc::ErrorRate => {
            if count == 0 {
                0.0
            } else {
                ((error_count as f64 / count as f64) * 10000.0).round() / 100.0
            }
        }
        AggFunc::Avg => {
            if values.is_empty() {
                0.0
            } else {
                let sum: f64 = values.iter().sum();
                ((sum / values.len() as f64) * 100.0).round() / 100.0
            }
        }
        AggFunc::Min => values
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min)
            .min(if values.is_empty() { 0.0 } else { f64::INFINITY }),
        AggFunc::Max => {
            if values.is_empty() {
                0.0
            } else {
                values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            }
        }
        AggFunc::P50 => nearest_rank_percentile(values, 50.0),
        AggFunc::P95 => nearest_rank_percentile(values, 95.0),
        AggFunc::P99 => nearest_rank_percentile(values, 99.0),
    }
}

pub fn nearest_rank_percentile(values: &mut [f64], pct: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let rank = ((pct / 100.0) * values.len() as f64).ceil() as usize;
    let idx = rank.saturating_sub(1).min(values.len() - 1);
    ((values[idx] * 100.0).round()) / 100.0
}
