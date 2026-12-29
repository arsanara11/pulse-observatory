use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenKind {
    Field,
    Operator,
    Value,
    Keyword,
    Pipe,
    Func,
    String,
    Number,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenSpan {
    #[serde(rename = "start")]
    pub start_utf16: usize,
    #[serde(rename = "end")]
    pub end_utf16: usize,
    pub kind: TokenKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RawKind {
    Word(String),
    String(String),
    Number(f64, String),
    LParen,
    RParen,
    Comma,
    Pipe,
    Colon,
    Eq,
    Neq,
    Gt,
    Gte,
    Lt,
    Lte,
    Regex,
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct LexToken {
    pub kind: RawKind,
    pub start_utf16: usize,
    pub end_utf16: usize,
}

pub fn tokenize(input: &str) -> Vec<LexToken> {
    let mut tokens = Vec::new();
    let chars: Vec<(usize, char)> = input.char_indices().collect();
    let mut i = 0;
    let mut utf16_pos = 0;

    let advance_one = |idx: &mut usize, u16_pos: &mut usize| -> Option<char> {
        if *idx < chars.len() {
            let ch = chars[*idx].1;
            *idx += 1;
            *u16_pos += ch.len_utf16();
            Some(ch)
        } else {
            None
        }
    };

    while i < chars.len() {
        let ch = chars[i].1;
        if ch.is_whitespace() {
            advance_one(&mut i, &mut utf16_pos);
            continue;
        }

        let start_u16 = utf16_pos;

        match ch {
            '(' => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::LParen,
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            ')' => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::RParen,
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            ',' => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::Comma,
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            '|' => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::Pipe,
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            ':' => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::Colon,
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            '=' => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::Eq,
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            '~' => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::Regex,
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            '!' => {
                advance_one(&mut i, &mut utf16_pos);
                if i < chars.len() && chars[i].1 == '=' {
                    advance_one(&mut i, &mut utf16_pos);
                    tokens.push(LexToken {
                        kind: RawKind::Neq,
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                } else {
                    tokens.push(LexToken {
                        kind: RawKind::Error("Unexpected `!`; did you mean `!=` or `NOT`?".into()),
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                }
            }
            '>' => {
                advance_one(&mut i, &mut utf16_pos);
                if i < chars.len() && chars[i].1 == '=' {
                    advance_one(&mut i, &mut utf16_pos);
                    tokens.push(LexToken {
                        kind: RawKind::Gte,
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                } else {
                    tokens.push(LexToken {
                        kind: RawKind::Gt,
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                }
            }
            '<' => {
                advance_one(&mut i, &mut utf16_pos);
                if i < chars.len() && chars[i].1 == '=' {
                    advance_one(&mut i, &mut utf16_pos);
                    tokens.push(LexToken {
                        kind: RawKind::Lte,
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                } else {
                    tokens.push(LexToken {
                        kind: RawKind::Lt,
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                }
            }
            '"' => {
                advance_one(&mut i, &mut utf16_pos);
                let mut content = String::new();
                let mut closed = false;
                while i < chars.len() {
                    let c = advance_one(&mut i, &mut utf16_pos).unwrap();
                    if c == '\\' {
                        if let Some(esc) = advance_one(&mut i, &mut utf16_pos) {
                            match esc {
                                'n' => content.push('\n'),
                                't' => content.push('\t'),
                                '"' => content.push('"'),
                                '\\' => content.push('\\'),
                                other => {
                                    content.push('\\');
                                    content.push(other);
                                }
                            }
                        } else {
                            break;
                        }
                    } else if c == '"' {
                        closed = true;
                        break;
                    } else {
                        content.push(c);
                    }
                }
                if closed {
                    tokens.push(LexToken {
                        kind: RawKind::String(content),
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                } else {
                    tokens.push(LexToken {
                        kind: RawKind::Error("Unterminated string literal".into()),
                        start_utf16: start_u16,
                        end_utf16: utf16_pos,
                    });
                }
            }
            c if is_word_char(c) => {
                let mut raw = String::new();
                while i < chars.len() && is_word_char(chars[i].1) {
                    raw.push(advance_one(&mut i, &mut utf16_pos).unwrap());
                }
                if let Ok(num) = raw.parse::<f64>() {
                    if num.is_finite() {
                        tokens.push(LexToken {
                            kind: RawKind::Number(num, raw),
                            start_utf16: start_u16,
                            end_utf16: utf16_pos,
                        });
                        continue;
                    }
                }
                tokens.push(LexToken {
                    kind: RawKind::Word(raw),
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
            other => {
                advance_one(&mut i, &mut utf16_pos);
                tokens.push(LexToken {
                    kind: RawKind::Error(format!("Unexpected character `{other}`")),
                    start_utf16: start_u16,
                    end_utf16: utf16_pos,
                });
            }
        }
    }

    tokens
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')
}
