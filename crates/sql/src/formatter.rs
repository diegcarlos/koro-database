use crate::SqlDialect;
use crate::lexer::{TokenKind, is_keyword, tokenize_line};

const BREAK_BEFORE: &[&str] = &[
    "FROM",
    "WHERE",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "FULL",
    "CROSS",
    "JOIN",
    "GROUP",
    "HAVING",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "VALUES",
    "SET",
    "UNION",
    "RETURNING",
];

/// Formata SQL capitalizando keywords fora de strings/comentários e quebrando
/// cláusulas principais em linhas legíveis.
pub fn format_sql(sql: &str) -> String {
    let normalized_lines: Vec<String> = sql
        .lines()
        .map(|line| {
            tokenize_line(line, SqlDialect::PostgreSql)
                .into_iter()
                .map(|tok| match tok.kind {
                    TokenKind::Keyword if is_keyword(&tok.text) => tok.text.to_ascii_uppercase(),
                    _ => tok.text,
                })
                .collect::<String>()
        })
        .collect();

    let joined = normalized_lines.join(" ");
    let mut out = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_space = false;

    let chars: Vec<char> = joined.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\'' && !in_double {
            in_single = !in_single;
            out.push(ch);
            prev_space = false;
            i += 1;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            out.push(ch);
            prev_space = false;
            i += 1;
            continue;
        }
        if !in_single && !in_double && ch.is_whitespace() {
            if !prev_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
                prev_space = true;
            }
            i += 1;
            continue;
        }
        if !in_single && !in_double && (ch.is_ascii_alphabetic() || ch == '_') {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let upper = word.to_ascii_uppercase();
            if BREAK_BEFORE.contains(&upper.as_str())
                && !out.is_empty()
                && !ends_with_join_modifier(&out)
            {
                let trimmed_len = out.trim_end_matches(' ').len();
                out.truncate(trimmed_len);
                out.push('\n');
            }
            out.push_str(&word);
            prev_space = false;
            continue;
        }
        if !in_single && !in_double && ch == ';' {
            out.push(';');
            if i + 1 < chars.len() {
                out.push_str("\n\n");
            }
            prev_space = true;
            i += 1;
            continue;
        }
        out.push(ch);
        prev_space = false;
        i += 1;
    }

    out.trim().to_string()
}

fn ends_with_join_modifier(text: &str) -> bool {
    let trimmed = text.trim_end();
    ["LEFT", "RIGHT", "INNER", "OUTER", "FULL", "CROSS"]
        .iter()
        .any(|m| trimmed.ends_with(m))
}
