//! Shared Pulse Query Language (PQL) lexer, parser, evaluator, and autocomplete core.

pub const MAX_QUERY_LEN: usize = 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_boots() {
        assert_eq!(MAX_QUERY_LEN, 1024);
    }
}
