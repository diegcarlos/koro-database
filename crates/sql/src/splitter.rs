/// Instrução SQL individual delimitada por `;` com seus offsets em bytes no script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlStatement {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// Divide um script SQL em múltiplas instruções respeitando strings `'...'`,
/// identificadores `"..."`, comentários `--` / `/* ... */` e blocos dollar-quoted (`$$...$$`).
pub fn split_statements(sql: &str) -> Vec<SqlStatement> {
    let bytes = sql.as_bytes();
    let mut statements = Vec::new();
    let mut stmt_start = 0;
    let mut i = 0;

    let mut in_single_quote = false;
    let mut in_double_quote = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut dollar_tag: Option<String> = None;

    while i < bytes.len() {
        let b = bytes[i];

        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }

        if in_block_comment {
            if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if let Some(tag) = &dollar_tag {
            if sql[i..].starts_with(tag.as_str()) {
                i += tag.len();
                dollar_tag = None;
            } else {
                i += 1;
            }
            continue;
        }

        if in_single_quote {
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                } else {
                    in_single_quote = false;
                    i += 1;
                }
            } else {
                i += 1;
            }
            continue;
        }

        if in_double_quote {
            if b == b'"' {
                in_double_quote = false;
            }
            i += 1;
            continue;
        }

        if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            in_line_comment = true;
            i += 2;
            continue;
        }

        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            in_block_comment = true;
            i += 2;
            continue;
        }

        if b == b'\'' {
            in_single_quote = true;
            i += 1;
            continue;
        }

        if b == b'"' {
            in_double_quote = true;
            i += 1;
            continue;
        }

        if b == b'$' {
            if let Some(tag) = read_dollar_tag(&sql[i..]) {
                i += tag.len();
                dollar_tag = Some(tag);
                continue;
            }
        }

        if b == b';' {
            push_trimmed(&mut statements, sql, stmt_start, i);
            i += 1;
            stmt_start = i;
            continue;
        }

        i += 1;
    }

    push_trimmed(&mut statements, sql, stmt_start, bytes.len());
    statements
}

/// Retorna a instrução SQL que contém o offset de cursor informado (ou a mais próxima).
///
/// Quando não há `;` separando instruções, também reconhece linhas em branco
/// (`\n\s*\n`) como delimitador de bloco, como no DBeaver CE.
pub fn statement_at_offset(sql: &str, byte_offset: usize) -> Option<SqlStatement> {
    let clamped = byte_offset.min(sql.len());
    let statements = split_statements(sql);
    if statements.is_empty() {
        return None;
    }

    let found = statements
        .iter()
        .find(|s| clamped >= s.start && clamped <= s.end + 1)
        .or_else(|| statements.iter().rev().find(|s| s.start <= clamped))
        .or_else(|| statements.first())?;

    // Se o bloco encontrado não tiver `;` e contiver múltiplas instruções separadas
    // por linha em branco, extrai apenas o bloco sob o cursor.
    let rel_offset = clamped.saturating_sub(found.start).min(found.text.len());
    let block_parts = split_by_blank_lines(&found.text, found.start);
    if block_parts.len() > 1 {
        if let Some(sub) = block_parts
            .iter()
            .find(|s| clamped >= s.start && clamped <= s.end)
            .or_else(|| block_parts.iter().rev().find(|s| s.start <= clamped))
            .or_else(|| block_parts.first())
        {
            return Some(sub.clone());
        }
    }
    let _ = rel_offset;
    Some(found.clone())
}

fn split_by_blank_lines(text: &str, base_offset: usize) -> Vec<SqlStatement> {
    let mut out = Vec::new();
    let mut block_start = 0usize;
    let mut pos = 0usize;

    for line in text.split_inclusive('\n') {
        let trimmed_line = line.trim();
        if trimmed_line.is_empty() {
            push_trimmed_with_base(&mut out, text, block_start, pos, base_offset);
            block_start = pos + line.len();
        }
        pos += line.len();
    }
    push_trimmed_with_base(&mut out, text, block_start, text.len(), base_offset);
    out
}

fn push_trimmed_with_base(
    out: &mut Vec<SqlStatement>,
    sql: &str,
    start: usize,
    end: usize,
    base_offset: usize,
) {
    if start >= end {
        return;
    }
    let slice = &sql[start..end];
    let trimmed = slice.trim();
    if trimmed.is_empty() {
        return;
    }
    let leading_ws = slice.len() - slice.trim_start().len();
    let real_start = base_offset + start + leading_ws;
    let real_end = real_start + trimmed.len();
    out.push(SqlStatement {
        start: real_start,
        end: real_end,
        text: trimmed.to_string(),
    });
}

fn push_trimmed(out: &mut Vec<SqlStatement>, sql: &str, start: usize, end: usize) {
    let slice = &sql[start..end];
    let trimmed = slice.trim();
    if trimmed.is_empty() {
        return;
    }
    let leading_ws = slice.len() - slice.trim_start().len();
    let real_start = start + leading_ws;
    let real_end = real_start + trimmed.len();
    out.push(SqlStatement {
        start: real_start,
        end: real_end,
        text: trimmed.to_string(),
    });
}

fn read_dollar_tag(s: &str) -> Option<String> {
    if !s.starts_with('$') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'$' {
            return Some(s[..=i].to_string());
        }
        if !(b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        i += 1;
    }
    None
}
