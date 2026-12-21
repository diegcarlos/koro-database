//! Motor SQL do RustDBeaver (independente de GPUI).
//!
//! Fornece tokenização para syntax highlighting, divisão de múltiplas
//! instruções (com suporte a blocos `$$...$$`), formatação básica,
//! autocomplete/IntelliSense e utilitários de edição.

pub mod autocomplete;
pub mod editor_ops;
pub mod formatter;
pub mod lexer;
pub mod splitter;

pub use autocomplete::{CatalogHints, CompletionItem, CompletionKind, suggest_completions};
pub use editor_ops::{line_col_to_byte_offset, toggle_line_comment};
pub use formatter::format_sql;
pub use lexer::{SqlToken, TokenKind, is_keyword, tokenize_line};
pub use splitter::{SqlStatement, split_statements, statement_at_offset};

/// Dialetos SQL suportados pelo motor de análise e formatação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SqlDialect {
    #[default]
    PostgreSql,
    Firebird,
    Sqlite,
    MySql,
    Generic,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexer_classifies_sql_tokens_correctly() {
        let tokens = tokenize_line("SELECT count(id), 'a;b', 42 -- nota", SqlDialect::PostgreSql);
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword && t.text == "SELECT"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Function && t.text == "count"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::String && t.text == "'a;b'"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Number && t.text == "42"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment && t.text == "-- nota"));
    }

    #[test]
    fn splitter_respects_strings_comments_and_dollar_quotes() {
        let sql = "SELECT 'a;b'; -- ; ignorado\nCREATE FUNCTION f() AS $$ BEGIN SELECT 1; END; $$ LANGUAGE plpgsql; SELECT 2;";
        let stmts = split_statements(sql);
        assert_eq!(stmts.len(), 3);
        assert_eq!(stmts[0].text, "SELECT 'a;b'");
        assert!(stmts[1].text.contains("$$ BEGIN SELECT 1; END; $$"));
        assert_eq!(stmts[2].text, "SELECT 2");
    }

    #[test]
    fn statement_at_offset_selects_expected_query() {
        let sql = "SELECT 1; SELECT 2; SELECT 3;";
        let stmt = statement_at_offset(sql, 12).expect("deve encontrar instrução");
        assert_eq!(stmt.text, "SELECT 2");
    }

    #[test]
    fn formatter_uppercases_keywords_and_breaks_clauses() {
        let raw = "select id, name from users left join orders on orders.user_id = users.id where active = true limit 10;";
        let formatted = format_sql(raw);
        assert!(formatted.contains("SELECT id, name\nFROM users\nLEFT JOIN orders"));
        assert!(formatted.contains("\nWHERE active = TRUE\nLIMIT 10;"));
    }

    #[test]
    fn autocomplete_prioritizes_catalog_and_matches_keywords() {
        let catalog = CatalogHints {
            schemas: vec!["public".into()],
            tables: vec!["users".into(), "user_roles".into()],
            columns: vec![("user_id".into(), "int4".into())],
        };
        let suggestions = suggest_completions("SELECT * FROM us", 16, &catalog);
        assert!(suggestions.iter().any(|s| s.kind == CompletionKind::Table && s.label == "users"));
        assert!(suggestions.iter().any(|s| s.kind == CompletionKind::Column && s.label == "user_id"));

        let kw = suggest_completions("sel", 3, &CatalogHints::default());
        assert!(kw.iter().any(|s| s.kind == CompletionKind::Keyword && s.label == "SELECT"));
    }

    #[test]
    fn toggle_line_comment_adds_and_removes_prefix() {
        let commented = toggle_line_comment("SELECT 1;\nSELECT 2;", 1);
        assert_eq!(commented, "SELECT 1;\n-- SELECT 2;");
        let uncommented = toggle_line_comment(&commented, 1);
        assert_eq!(uncommented, "SELECT 1;\nSELECT 2;");
    }
}
