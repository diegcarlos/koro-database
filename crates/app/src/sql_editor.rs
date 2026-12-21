use rust_dbeaver_core::{MetadataNode, MetadataNodeKind};
use rust_dbeaver_sql::{CatalogHints, line_col_to_byte_offset};

/// Coleta schemas, tabelas e colunas já carregados na árvore de metadados para autocomplete.
pub fn collect_catalog_hints(roots: &[MetadataNode]) -> CatalogHints {
    let mut hints = CatalogHints::default();
    for node in roots {
        visit_node(node, &mut hints);
    }
    hints.schemas.sort();
    hints.schemas.dedup();
    hints.tables.sort();
    hints.tables.dedup();
    hints
}

fn visit_node(node: &MetadataNode, hints: &mut CatalogHints) {
    match node.kind {
        MetadataNodeKind::Schema => hints.schemas.push(node.name.clone()),
        MetadataNodeKind::Table
        | MetadataNodeKind::View
        | MetadataNodeKind::MaterializedView => hints.tables.push(node.name.clone()),
        MetadataNodeKind::Column => {
            hints.columns.push((
                node.name.clone(),
                node.detail.clone().unwrap_or_else(|| "col".into()),
            ));
        }
        _ => {}
    }
    for child in &node.children {
        visit_node(child, hints);
    }
}

/// Insere texto na posição `(line, col)` do editor e retorna o novo cursor.
pub fn insert_text_at(content: &mut String, line: &mut usize, col: &mut usize, text: &str) {
    let offset = line_col_to_byte_offset(content, *line, *col);
    content.insert_str(offset, text);
    for ch in text.chars() {
        if ch == '\n' {
            *line += 1;
            *col = 0;
        } else {
            *col += 1;
        }
    }
}

/// Remove o caractere imediatamente antes do cursor e retorna o novo cursor.
pub fn backspace_at(content: &mut String, line: &mut usize, col: &mut usize) {
    let offset = line_col_to_byte_offset(content, *line, *col);
    if offset == 0 {
        return;
    }
    let prev_ch = content[..offset].chars().next_back().unwrap();
    let prev_len = prev_ch.len_utf8();
    content.drain(offset - prev_len..offset);

    if prev_ch == '\n' {
        if *line > 0 {
            *line -= 1;
        }
        *col = content
            .split('\n')
            .nth(*line)
            .map(|l| l.chars().count())
            .unwrap_or(0);
    } else if *col > 0 {
        *col -= 1;
    }
}

/// Remove o caractere imediatamente após o cursor.
pub fn delete_at(content: &mut String, line: usize, col: usize) {
    let offset = line_col_to_byte_offset(content, line, col);
    if offset >= content.len() {
        return;
    }
    let ch = content[offset..].chars().next().unwrap();
    content.drain(offset..offset + ch.len_utf8());
}

/// Insere quebra de linha preservando a indentação da linha atual.
pub fn insert_newline_with_indent(content: &mut String, line: &mut usize, col: &mut usize) {
    let indent: String = content
        .split('\n')
        .nth(*line)
        .map(|l| l.chars().take_while(|c| c.is_whitespace()).collect())
        .unwrap_or_default();
    let mut to_insert = String::with_capacity(1 + indent.len());
    to_insert.push('\n');
    to_insert.push_str(&indent);
    insert_text_at(content, line, col, &to_insert);
}

/// Mantém a posição do cursor dentro dos limites válidos do texto.
pub fn clamp_cursor(content: &str, line: &mut usize, col: &mut usize) {
    let lines: Vec<&str> = content.split('\n').collect();
    if *line >= lines.len() {
        *line = lines.len().saturating_sub(1);
    }
    let line_len = lines.get(*line).map(|l| l.chars().count()).unwrap_or(0);
    if *col > line_len {
        *col = line_len;
    }
}

/// Insere a sugestão selecionada do autocomplete substituindo o prefixo atual.
pub fn apply_completion(content: &mut String, line: &mut usize, col: &mut usize, label: &str) {
    let offset = line_col_to_byte_offset(content, *line, *col);
    let prefix = rust_dbeaver_sql::autocomplete::extract_prefix(&content[..offset]);
    let prefix_len = prefix.len();
    let prefix_chars = prefix.chars().count();
    content.drain(offset - prefix_len..offset);
    *col = col.saturating_sub(prefix_chars);
    insert_text_at(content, line, col, label);
}
