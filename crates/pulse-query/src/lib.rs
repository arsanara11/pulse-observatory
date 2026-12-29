//! Shared Pulse Query Language (PQL) lexer, parser, evaluator, and autocomplete core.

pub mod ast;
pub mod autocomplete;
pub mod eval;
pub mod lexer;
pub mod parser;
#[cfg(feature = "wasm")]
pub mod wasm;

use serde::{Deserialize, Serialize};

pub use ast::{AggCall, AggFunc, CompareOp, FilterExpr, Pipeline, Predicate, Query, Value};
pub use autocomplete::{autocomplete_query_native, SchemaContext, Suggestion, SuggestionKind};
pub use eval::{nearest_rank_percentile, AggregationTable, Aggregator, CompiledQuery, QueryError};
pub use lexer::{TokenKind, TokenSpan};
pub use parser::{parse_query, Diagnostic, ParseResult};

pub const MAX_QUERY_LEN: usize = 1024;

pub trait EventView {
    fn field_str(&self, name: &str) -> Option<&str>;
    fn field_num(&self, name: &str) -> Option<f64>;
    fn attr_str(&self, key: &str) -> Option<String>;
    fn attr_num(&self, key: &str) -> Option<f64>;
    fn is_error(&self) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisOutput {
    pub tokens: Vec<TokenSpan>,
    pub diagnostics: Vec<Diagnostic>,
    pub has_pipeline: bool,
    pub parse_time_us: u64,
}

pub fn analyze_query_native(input: &str) -> AnalysisOutput {
    let parsed = parse_query(input);
    let mut diagnostics = parsed.diagnostics;
    let mut has_pipeline = false;

    if let Some(ref query) = parsed.query {
        has_pipeline = query.pipeline.is_some();
        if let Err(err) = CompiledQuery::compile(query) {
            diagnostics.push(Diagnostic {
                start_utf16: 0,
                end_utf16: input.encode_utf16().count(),
                message: err.0,
            });
        }
    }

    AnalysisOutput {
        tokens: parsed.tokens,
        diagnostics,
        has_pipeline,
        parse_time_us: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_boots() {
        assert_eq!(MAX_QUERY_LEN, 1024);
    }
}
