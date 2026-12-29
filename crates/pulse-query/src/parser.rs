use serde::{Deserialize, Serialize};

use crate::ast::{AggCall, AggFunc, CompareOp, FilterExpr, Pipeline, Predicate, Query, Value};
use crate::lexer::{tokenize, LexToken, RawKind, TokenKind, TokenSpan};
use crate::MAX_QUERY_LEN;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    #[serde(rename = "start")]
    pub start_utf16: usize,
    #[serde(rename = "end")]
    pub end_utf16: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseResult {
    pub query: Option<Query>,
    pub tokens: Vec<TokenSpan>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse_query(input: &str) -> ParseResult {
    if input.chars().count() > MAX_QUERY_LEN {
        let end_utf16 = input.encode_utf16().count();
        return ParseResult {
            query: None,
            tokens: vec![TokenSpan {
                start_utf16: 0,
                end_utf16,
                kind: TokenKind::Error,
            }],
            diagnostics: vec![Diagnostic {
                start_utf16: 0,
                end_utf16,
                message: format!("Query exceeds maximum length of {MAX_QUERY_LEN} characters"),
            }],
        };
    }

    let raw_tokens = tokenize(input);
    let end_u16 = input.encode_utf16().count();
    let mut parser = Parser {
        raw: raw_tokens,
        pos: 0,
        end_u16,
        spans: Vec::new(),
        diagnostics: Vec::new(),
    };

    // Collect lexical errors up front while still allowing semantic tokens for highlighting.
    for tok in &parser.raw {
        if let RawKind::Error(msg) = &tok.kind {
            parser.diagnostics.push(Diagnostic {
                start_utf16: tok.start_utf16,
                end_utf16: tok.end_utf16,
                message: msg.clone(),
            });
        }
    }

    if !parser.diagnostics.is_empty() {
        parser.emit_fallback_spans();
        return ParseResult {
            query: None,
            tokens: parser.spans,
            diagnostics: parser.diagnostics,
        };
    }

    let query = parser.parse_top();
    if parser.diagnostics.is_empty() {
        ParseResult {
            query: Some(query),
            tokens: parser.spans,
            diagnostics: parser.diagnostics,
        }
    } else {
        ParseResult {
            query: None,
            tokens: parser.spans,
            diagnostics: parser.diagnostics,
        }
    }
}

struct Parser {
    raw: Vec<LexToken>,
    pos: usize,
    end_u16: usize,
    spans: Vec<TokenSpan>,
    diagnostics: Vec<Diagnostic>,
}

impl Parser {
    fn peek(&self) -> Option<&LexToken> {
        self.raw.get(self.pos)
    }

    fn peek_next(&self) -> Option<&LexToken> {
        self.raw.get(self.pos + 1)
    }

    fn bump(&mut self) -> Option<LexToken> {
        if self.pos < self.raw.len() {
            let tok = self.raw[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn push_span(&mut self, tok: &LexToken, kind: TokenKind) {
        self.spans.push(TokenSpan {
            start_utf16: tok.start_utf16,
            end_utf16: tok.end_utf16,
            kind,
        });
    }

    fn push_diag(&mut self, start_utf16: usize, end_utf16: usize, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            start_utf16,
            end_utf16,
            message: message.into(),
        });
    }

    fn emit_fallback_spans(&mut self) {
        for tok in self.raw.clone() {
            let kind = match tok.kind {
                RawKind::String(_) => TokenKind::String,
                RawKind::Number(_, _) => TokenKind::Number,
                RawKind::Pipe => TokenKind::Pipe,
                RawKind::Colon
                | RawKind::Eq
                | RawKind::Neq
                | RawKind::Gt
                | RawKind::Gte
                | RawKind::Lt
                | RawKind::Lte
                | RawKind::Regex => TokenKind::Operator,
                RawKind::Error(_) => TokenKind::Error,
                RawKind::Word(ref w) if is_bool_keyword(w) || w.eq_ignore_ascii_case("by") => {
                    TokenKind::Keyword
                }
                RawKind::Word(_) => TokenKind::Value,
                RawKind::LParen | RawKind::RParen | RawKind::Comma => TokenKind::Operator,
            };
            self.push_span(&tok, kind);
        }
    }

    fn parse_top(&mut self) -> Query {
        let mut filter = None;
        if let Some(tok) = self.peek() {
            if !matches!(tok.kind, RawKind::Pipe) {
                filter = self.parse_or();
            }
        }

        let mut pipeline = None;
        if let Some(tok) = self.peek() {
            if matches!(tok.kind, RawKind::Pipe) {
                let pipe_tok = self.bump().unwrap();
                self.push_span(&pipe_tok, TokenKind::Pipe);
                pipeline = self.parse_pipeline(pipe_tok.end_utf16);
            }
        }

        if let Some(extra) = self.peek().cloned() {
            self.push_span(&extra, TokenKind::Error);
            self.push_diag(
                extra.start_utf16,
                extra.end_utf16,
                "Unexpected token after query expression",
            );
            while let Some(rem) = self.bump() {
                self.push_span(&rem, TokenKind::Error);
            }
        }

        Query { filter, pipeline }
    }

    fn parse_or(&mut self) -> Option<FilterExpr> {
        let first = self.parse_and()?;
        let mut items = vec![first];

        while let Some(tok) = self.peek() {
            if is_word_eq(tok, "OR") {
                let kw = self.bump().unwrap();
                self.push_span(&kw, TokenKind::Keyword);
                match self.parse_and() {
                    Some(rhs) => items.push(rhs),
                    None => {
                        self.push_diag(
                            kw.start_utf16,
                            self.end_u16.max(kw.end_utf16),
                            "Expected expression after `OR`",
                        );
                        break;
                    }
                }
            } else {
                break;
            }
        }

        if items.len() == 1 {
            items.pop()
        } else {
            Some(FilterExpr::Or(items))
        }
    }

    fn parse_and(&mut self) -> Option<FilterExpr> {
        let first = self.parse_not()?;
        let mut items = vec![first];

        while let Some(tok) = self.peek() {
            if is_word_eq(tok, "AND") {
                let kw = self.bump().unwrap();
                self.push_span(&kw, TokenKind::Keyword);
                match self.parse_not() {
                    Some(rhs) => items.push(rhs),
                    None => {
                        self.push_diag(
                            kw.start_utf16,
                            self.end_u16.max(kw.end_utf16),
                            "Expected expression after `AND`",
                        );
                        break;
                    }
                }
            } else if self.can_start_primary(tok) {
                if let Some(rhs) = self.parse_not() {
                    items.push(rhs);
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        if items.len() == 1 {
            items.pop()
        } else {
            Some(FilterExpr::And(items))
        }
    }

    fn can_start_primary(&self, tok: &LexToken) -> bool {
        match &tok.kind {
            RawKind::LParen | RawKind::String(_) | RawKind::Number(_, _) => true,
            RawKind::Word(w) => !w.eq_ignore_ascii_case("OR") && !w.eq_ignore_ascii_case("AND"),
            _ => false,
        }
    }

    fn parse_not(&mut self) -> Option<FilterExpr> {
        if let Some(tok) = self.peek() {
            if is_word_eq(tok, "NOT") {
                let kw = self.bump().unwrap();
                self.push_span(&kw, TokenKind::Keyword);
                return match self.parse_not() {
                    Some(inner) => Some(FilterExpr::Not(Box::new(inner))),
                    None => {
                        self.push_diag(
                            kw.start_utf16,
                            self.end_u16.max(kw.end_utf16),
                            "Expected expression after `NOT`",
                        );
                        None
                    }
                };
            }
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Option<FilterExpr> {
        let tok = self.peek()?.clone();
        match &tok.kind {
            RawKind::LParen => {
                let open = self.bump().unwrap();
                self.push_span(&open, TokenKind::Operator);
                let inner = self.parse_or();
                if let Some(next) = self.peek() {
                    if matches!(next.kind, RawKind::RParen) {
                        let close = self.bump().unwrap();
                        self.push_span(&close, TokenKind::Operator);
                        return inner;
                    }
                }
                self.push_diag(
                    open.start_utf16,
                    self.end_u16.max(open.end_utf16),
                    "Unclosed parenthesis `(`",
                );
                None
            }
            RawKind::Word(w) if !is_bool_keyword(w) => {
                if let Some(next) = self.peek_next() {
                    if let Some(op) = token_to_compare_op(&next.kind) {
                        let field_tok = self.bump().unwrap();
                        let op_tok = self.bump().unwrap();
                        self.push_span(&field_tok, TokenKind::Field);
                        self.push_span(&op_tok, TokenKind::Operator);

                        let field = match field_tok.kind {
                            RawKind::Word(f) => f,
                            _ => unreachable!(),
                        };

                        if !is_valid_field_name(&field) {
                            self.push_diag(
                                field_tok.start_utf16,
                                field_tok.end_utf16,
                                format!("Invalid field name `{field}`"),
                            );
                        }

                        let val_tok = match self.peek() {
                            Some(t)
                                if matches!(
                                    t.kind,
                                    RawKind::String(_) | RawKind::Number(_, _) | RawKind::Word(_)
                                ) =>
                            {
                                self.bump().unwrap()
                            }
                            _ => {
                                self.push_diag(
                                    op_tok.start_utf16,
                                    self.end_u16.max(op_tok.end_utf16),
                                    format!("Expected value after operator for `{field}`"),
                                );
                                return None;
                            }
                        };

                        let value = match val_tok.kind {
                            RawKind::String(ref s) => {
                                self.push_span(&val_tok, TokenKind::String);
                                Value::Str(s.clone())
                            }
                            RawKind::Number(n, _) => {
                                self.push_span(&val_tok, TokenKind::Number);
                                Value::Num(n)
                            }
                            RawKind::Word(ref s) => {
                                self.push_span(&val_tok, TokenKind::Value);
                                Value::Str(s.clone())
                            }
                            _ => unreachable!(),
                        };

                        return Some(FilterExpr::Predicate(Predicate { field, op, value }));
                    }
                }

                // Bare word -> free text search
                let word_tok = self.bump().unwrap();
                self.push_span(&word_tok, TokenKind::Value);
                if let RawKind::Word(text) = word_tok.kind {
                    Some(FilterExpr::FreeText(text))
                } else {
                    None
                }
            }
            RawKind::String(s) => {
                let s = s.clone();
                let str_tok = self.bump().unwrap();
                self.push_span(&str_tok, TokenKind::String);
                Some(FilterExpr::FreeText(s))
            }
            RawKind::Number(_, raw) => {
                let raw = raw.clone();
                let num_tok = self.bump().unwrap();
                self.push_span(&num_tok, TokenKind::Number);
                Some(FilterExpr::FreeText(raw))
            }
            _ => {
                let bad = self.bump().unwrap();
                self.push_span(&bad, TokenKind::Error);
                self.push_diag(
                    bad.start_utf16,
                    bad.end_utf16,
                    "Unexpected token in filter expression",
                );
                None
            }
        }
    }

    fn parse_pipeline(&mut self, pipe_end: usize) -> Option<Pipeline> {
        let mut aggregations = Vec::new();
        if self.peek().is_none() {
            self.push_diag(pipe_end, pipe_end, "Expected aggregation function after `|`");
            return None;
        }

        loop {
            let agg = self.parse_agg_call()?;
            aggregations.push(agg);
            if let Some(tok) = self.peek() {
                if matches!(tok.kind, RawKind::Comma) {
                    let comma = self.bump().unwrap();
                    self.push_span(&comma, TokenKind::Operator);
                    continue;
                }
            }
            break;
        }

        let mut group_by = Vec::new();
        if let Some(tok) = self.peek() {
            if is_word_eq(tok, "by") {
                let by_tok = self.bump().unwrap();
                self.push_span(&by_tok, TokenKind::Keyword);
                if self.peek().is_none() {
                    self.push_diag(
                        by_tok.start_utf16,
                        self.end_u16.max(by_tok.end_utf16),
                        "Expected field name after `by`",
                    );
                    return None;
                }
                loop {
                    match self.peek() {
                        Some(t) if matches!(t.kind, RawKind::Word(_)) => {
                            let f_tok = self.bump().unwrap();
                            self.push_span(&f_tok, TokenKind::Field);
                            if let RawKind::Word(f) = f_tok.kind {
                                group_by.push(f);
                            }
                        }
                        Some(other) => {
                            let bad = other.clone();
                            self.bump();
                            self.push_span(&bad, TokenKind::Error);
                            self.push_diag(
                                bad.start_utf16,
                                bad.end_utf16,
                                "Expected field name in `by` clause",
                            );
                            return None;
                        }
                        None => {
                            self.push_diag(
                                self.end_u16,
                                self.end_u16,
                                "Expected field name after `,` in `by` clause",
                            );
                            return None;
                        }
                    }

                    if let Some(t) = self.peek() {
                        if matches!(t.kind, RawKind::Comma) {
                            let comma = self.bump().unwrap();
                            self.push_span(&comma, TokenKind::Operator);
                            continue;
                        }
                    }
                    break;
                }
            }
        }

        Some(Pipeline {
            aggregations,
            group_by,
        })
    }

    fn parse_agg_call(&mut self) -> Option<AggCall> {
        let name_tok = match self.peek() {
            Some(t) if matches!(t.kind, RawKind::Word(_)) => self.bump().unwrap(),
            Some(other) => {
                let bad = other.clone();
                self.bump();
                self.push_span(&bad, TokenKind::Error);
                self.push_diag(bad.start_utf16, bad.end_utf16, "Expected aggregation function");
                return None;
            }
            None => {
                self.push_diag(self.end_u16, self.end_u16, "Expected aggregation function");
                return None;
            }
        };

        let name = match &name_tok.kind {
            RawKind::Word(w) => w.clone(),
            _ => unreachable!(),
        };

        let func = match AggFunc::from_name(&name) {
            Some(f) => {
                self.push_span(&name_tok, TokenKind::Func);
                f
            }
            None => {
                self.push_span(&name_tok, TokenKind::Error);
                self.push_diag(
                    name_tok.start_utf16,
                    name_tok.end_utf16,
                    format!(
                        "Unknown aggregation `{name}`. Supported: count, error_rate, avg, min, max, p50, p95, p99"
                    ),
                );
                return None;
            }
        };

        // Expect `(`
        match self.peek() {
            Some(t) if matches!(t.kind, RawKind::LParen) => {
                let lp = self.bump().unwrap();
                self.push_span(&lp, TokenKind::Operator);
            }
            _ => {
                self.push_diag(
                    name_tok.start_utf16,
                    name_tok.end_utf16,
                    format!("Expected `(` after `{name}`"),
                );
                return None;
            }
        }

        let field = if func.requires_field() {
            match self.peek() {
                Some(t) if matches!(t.kind, RawKind::Word(_)) => {
                    let arg_tok = self.bump().unwrap();
                    self.push_span(&arg_tok, TokenKind::Field);
                    if let RawKind::Word(f) = arg_tok.kind {
                        Some(f)
                    } else {
                        None
                    }
                }
                _ => {
                    self.push_diag(
                        name_tok.start_utf16,
                        self.end_u16.max(name_tok.end_utf16),
                        format!("Aggregation `{name}(...)` requires a numeric field argument"),
                    );
                    return None;
                }
            }
        } else {
            None
        };

        match self.peek() {
            Some(t) if matches!(t.kind, RawKind::RParen) => {
                let rp = self.bump().unwrap();
                self.push_span(&rp, TokenKind::Operator);
            }
            _ => {
                self.push_diag(
                    name_tok.start_utf16,
                    self.end_u16.max(name_tok.end_utf16),
                    format!("Expected closing `)` for `{name}`"),
                );
                return None;
            }
        }

        Some(AggCall { func, field })
    }
}

fn is_bool_keyword(w: &str) -> bool {
    w.eq_ignore_ascii_case("AND") || w.eq_ignore_ascii_case("OR") || w.eq_ignore_ascii_case("NOT")
}

fn is_word_eq(tok: &LexToken, expected: &str) -> bool {
    matches!(&tok.kind, RawKind::Word(w) if w.eq_ignore_ascii_case(expected))
}

fn token_to_compare_op(kind: &RawKind) -> Option<CompareOp> {
    match kind {
        RawKind::Colon => Some(CompareOp::Colon),
        RawKind::Eq => Some(CompareOp::Eq),
        RawKind::Neq => Some(CompareOp::Neq),
        RawKind::Gt => Some(CompareOp::Gt),
        RawKind::Gte => Some(CompareOp::Gte),
        RawKind::Lt => Some(CompareOp::Lt),
        RawKind::Lte => Some(CompareOp::Lte),
        RawKind::Regex => Some(CompareOp::Regex),
        _ => None,
    }
}

fn is_valid_field_name(field: &str) -> bool {
    let mut parts = field.split('.');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(a), None, None) => !a.is_empty(),
        (Some(a), Some(b), None) => a == "attr" && !b.is_empty(),
        _ => false,
    }
}
