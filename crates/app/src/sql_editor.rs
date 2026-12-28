use rust_dbeaver_core::{ErdDiagram, MetadataNode, MetadataNodeKind};
use rust_dbeaver_sql::{CatalogHints, line_col_to_byte_offset};
use std::collections::HashMap;
use uuid::Uuid;

/// Snapshot imutável de texto e cursor para histórico de Desfazer/Refazer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorSnapshot {
    pub content: String,
    pub cursor_line: usize,
    pub cursor_col: usize,
}

/// Pilha de Undo/Redo por aba do SQL Editor.
#[derive(Debug, Clone, Default)]
pub struct EditorHistory {
    undo_stack: Vec<EditorSnapshot>,
    redo_stack: Vec<EditorSnapshot>,
}

impl EditorHistory {
    const MAX_ENTRIES: usize = 200;

    /// Registra o estado atual antes de uma alteração e limpa a pilha de Redo.
    pub fn record(&mut self, content: &str, cursor_line: usize, cursor_col: usize) {
        if let Some(last) = self.undo_stack.last()
            && last.content == content
        {
            return;
        }
        self.undo_stack.push(EditorSnapshot {
            content: content.to_string(),
            cursor_line,
            cursor_col,
        });
        if self.undo_stack.len() > Self::MAX_ENTRIES {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Desfaz a última alteração retornando o snapshot anterior.
    pub fn undo(
        &mut self,
        current_content: &str,
        current_line: usize,
        current_col: usize,
    ) -> Option<EditorSnapshot> {
        let prev = self.undo_stack.pop()?;
        self.redo_stack.push(EditorSnapshot {
            content: current_content.to_string(),
            cursor_line: current_line,
            cursor_col: current_col,
        });
        Some(prev)
    }

    /// Refaz uma alteração desfeita retornando o snapshot restaurado.
    pub fn redo(
        &mut self,
        current_content: &str,
        current_line: usize,
        current_col: usize,
    ) -> Option<EditorSnapshot> {
        let next = self.redo_stack.pop()?;
        self.undo_stack.push(EditorSnapshot {
            content: current_content.to_string(),
            cursor_line: current_line,
            cursor_col: current_col,
        });
        Some(next)
    }
}

/// Gerenciador de históricos de Undo/Redo indexado pelo `Uuid` da aba SQL.
#[derive(Debug, Clone, Default)]
pub struct EditorHistoryMap {
    by_tab: HashMap<Uuid, EditorHistory>,
}

impl EditorHistoryMap {
    pub fn record(&mut self, tab_id: Uuid, content: &str, cursor_line: usize, cursor_col: usize) {
        self.by_tab
            .entry(tab_id)
            .or_default()
            .record(content, cursor_line, cursor_col);
    }

    pub fn undo(
        &mut self,
        tab_id: Uuid,
        content: &str,
        cursor_line: usize,
        cursor_col: usize,
    ) -> Option<EditorSnapshot> {
        self.by_tab
            .get_mut(&tab_id)?
            .undo(content, cursor_line, cursor_col)
    }

    pub fn redo(
        &mut self,
        tab_id: Uuid,
        content: &str,
        cursor_line: usize,
        cursor_col: usize,
    ) -> Option<EditorSnapshot> {
        self.by_tab
            .get_mut(&tab_id)?
            .redo(content, cursor_line, cursor_col)
    }
}

/// Converte tabelas, colunas e schema de um `ErdDiagram` em dicas de autocomplete.
pub fn catalog_hints_from_erd(erd: &ErdDiagram) -> CatalogHints {
    let mut hints = CatalogHints::default();
    let sch_name = erd.schema.trim();
    if !sch_name.is_empty() {
        hints.schemas.push(sch_name.to_string());
    }
    let sch_key = sch_name.to_ascii_lowercase();
    for tbl in &erd.tables {
        hints.tables.push(tbl.name.clone());
        if !sch_key.is_empty() {
            hints
                .schema_tables
                .entry(sch_key.clone())
                .or_default()
                .push(tbl.name.clone());
        }
        let tbl_key = tbl.name.to_ascii_lowercase();
        for col in &tbl.columns {
            hints
                .columns
                .push((col.name.clone(), col.data_type.clone()));
            hints
                .table_columns
                .entry(tbl_key.clone())
                .or_default()
                .push((col.name.clone(), col.data_type.clone()));
        }
    }
    hints.schemas.sort();
    hints.schemas.dedup();
    hints.tables.sort();
    hints.tables.dedup();
    for list in hints.schema_tables.values_mut() {
        list.sort();
        list.dedup();
    }
    hints
}

/// Mescla duas fontes de `CatalogHints` sem duplicar schemas, tabelas ou funções.
pub fn merge_catalog_hints(base: &CatalogHints, extra: &CatalogHints) -> CatalogHints {
    let mut out = base.clone();
    out.schemas.extend(extra.schemas.iter().cloned());
    out.schemas.sort();
    out.schemas.dedup();
    out.tables.extend(extra.tables.iter().cloned());
    out.tables.sort();
    out.tables.dedup();
    out.functions.extend(extra.functions.iter().cloned());
    out.functions.sort();
    out.functions.dedup();
    out.columns.extend(extra.columns.iter().cloned());
    for (k, v) in &extra.schema_tables {
        let entry = out.schema_tables.entry(k.clone()).or_default();
        entry.extend(v.iter().cloned());
        entry.sort();
        entry.dedup();
    }
    for (k, v) in &extra.table_columns {
        let entry = out.table_columns.entry(k.clone()).or_default();
        for item in v {
            if !entry.contains(item) {
                entry.push(item.clone());
            }
        }
    }
    out
}

/// Coleta schemas, tabelas, colunas (agrupadas por schema/tabela) e funções
/// já carregados na árvore de metadados para autocomplete contextual.
pub fn collect_catalog_hints(roots: &[MetadataNode]) -> CatalogHints {
    let mut hints = CatalogHints::default();
    for node in roots {
        visit_node(node, None, None, &mut hints);
    }
    hints.schemas.sort();
    hints.schemas.dedup();
    hints.tables.sort();
    hints.tables.dedup();
    hints.functions.sort();
    hints.functions.dedup();
    for list in hints.schema_tables.values_mut() {
        list.sort();
        list.dedup();
    }
    hints
}

fn visit_node(
    node: &MetadataNode,
    current_schema: Option<&str>,
    current_table: Option<&str>,
    hints: &mut CatalogHints,
) {
    let mut next_schema = current_schema;
    let mut next_table = current_table;

    match node.kind {
        MetadataNodeKind::Schema => {
            hints.schemas.push(node.name.clone());
            next_schema = Some(node.name.as_str());
        }
        MetadataNodeKind::Table | MetadataNodeKind::View | MetadataNodeKind::MaterializedView => {
            hints.tables.push(node.name.clone());
            if let Some(sch) = current_schema.or(node.schema.as_deref()) {
                hints
                    .schema_tables
                    .entry(sch.to_ascii_lowercase())
                    .or_default()
                    .push(node.name.clone());
            }
            next_table = Some(node.name.as_str());
        }
        MetadataNodeKind::Column => {
            let ty = node.detail.clone().unwrap_or_else(|| "col".into());
            hints.columns.push((node.name.clone(), ty.clone()));
            if let Some(tbl) = current_table {
                hints
                    .table_columns
                    .entry(tbl.to_ascii_lowercase())
                    .or_default()
                    .push((node.name.clone(), ty));
            }
        }
        MetadataNodeKind::Function | MetadataNodeKind::Procedure => {
            hints.functions.push(node.name.clone());
        }
        _ => {}
    }

    for child in &node.children {
        visit_node(child, next_schema, next_table, hints);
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

/// Remove a palavra imediatamente após o cursor (`Ctrl+Delete`).
pub fn delete_word_at(content: &mut String, line: usize, col: usize) {
    let offset = line_col_to_byte_offset(content, line, col);
    if offset >= content.len() {
        return;
    }
    let after = &content[offset..];
    let mut end = offset;
    for ch in after.chars() {
        if ch.is_whitespace() && ch != '\n' {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    for ch in content[end..].chars() {
        if ch.is_alphanumeric() || ch == '_' {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    if end == offset {
        delete_at(content, line, col);
    } else {
        content.drain(offset..end);
    }
}

/// Duplica a linha atual logo abaixo e move o cursor para a linha duplicada (`Ctrl+D`).
pub fn duplicate_line_at(content: &mut String, line: &mut usize, col: &mut usize) {
    let mut lines: Vec<String> = content.split('\n').map(ToOwned::to_owned).collect();
    if let Some(current) = lines.get(*line).cloned() {
        lines.insert(*line + 1, current);
        *content = lines.join("\n");
        *line += 1;
        clamp_cursor(content, line, col);
    }
}

/// Remove até 4 espaços no início da linha atual (`Shift+Tab`).
pub fn dedent_line_at(content: &mut String, line: usize, col: &mut usize) {
    let mut lines: Vec<String> = content.split('\n').map(ToOwned::to_owned).collect();
    if let Some(l) = lines.get_mut(line) {
        let spaces = l.chars().take(4).take_while(|c| *c == ' ').count();
        if spaces > 0 {
            l.drain(..spaces);
            *content = lines.join("\n");
            *col = col.saturating_sub(spaces);
        }
    }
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

/// Ordena `(anchor, cursor)` para que o primeiro par seja sempre anterior ao segundo.
pub fn ordered_selection(
    anchor: (usize, usize),
    cursor: (usize, usize),
) -> ((usize, usize), (usize, usize)) {
    if anchor <= cursor {
        (anchor, cursor)
    } else {
        (cursor, anchor)
    }
}

/// Retorna o texto contido entre `anchor` e `cursor`.
pub fn selected_text(content: &str, anchor: (usize, usize), cursor: (usize, usize)) -> String {
    let (start, end) = ordered_selection(anchor, cursor);
    let s_off = line_col_to_byte_offset(content, start.0, start.1);
    let e_off = line_col_to_byte_offset(content, end.0, end.1);
    if e_off <= s_off {
        String::new()
    } else {
        content[s_off..e_off].to_string()
    }
}

/// Remove o intervalo selecionado entre `anchor` e `(cursor_line, cursor_col)` e reposiciona o cursor.
pub fn delete_selection(
    content: &mut String,
    anchor: (usize, usize),
    cursor_line: &mut usize,
    cursor_col: &mut usize,
) {
    let (start, end) = ordered_selection(anchor, (*cursor_line, *cursor_col));
    let s_off = line_col_to_byte_offset(content, start.0, start.1);
    let e_off = line_col_to_byte_offset(content, end.0, end.1);
    if e_off > s_off {
        content.drain(s_off..e_off);
    }
    *cursor_line = start.0;
    *cursor_col = start.1;
    clamp_cursor(content, cursor_line, cursor_col);
}

/// Retorna a posição `(linha, coluna)` do último caractere do conteúdo.
pub fn end_position(content: &str) -> (usize, usize) {
    let lines: Vec<&str> = content.split('\n').collect();
    let last_line = lines.len().saturating_sub(1);
    let last_col = lines.get(last_line).map(|l| l.chars().count()).unwrap_or(0);
    (last_line, last_col)
}

/// Remove a palavra imediatamente anterior ao cursor (`Ctrl+Backspace`).
pub fn backspace_word_at(content: &mut String, line: &mut usize, col: &mut usize) {
    let offset = line_col_to_byte_offset(content, *line, *col);
    if offset == 0 {
        return;
    }
    let before = &content[..offset];
    let mut trim_end = offset;
    for ch in before.chars().rev() {
        if ch.is_whitespace() {
            trim_end -= ch.len_utf8();
        } else {
            break;
        }
    }
    let mut start = trim_end;
    for ch in content[..trim_end].chars().rev() {
        if ch.is_alphanumeric() || ch == '_' {
            start -= ch.len_utf8();
        } else {
            break;
        }
    }
    if start == offset {
        backspace_at(content, line, col);
        return;
    }
    let removed = content[start..offset].to_string();
    content.drain(start..offset);
    for ch in removed.chars().rev() {
        if ch == '\n' {
            if *line > 0 {
                *line -= 1;
            }
            *col = content
                .split('\n')
                .nth(*line)
                .map(|l| l.chars().count())
                .unwrap_or(0);
        } else {
            *col = col.saturating_sub(1);
        }
    }
    clamp_cursor(content, line, col);
}

/// Move o cursor para o início da palavra anterior (`Ctrl+Left` / `Ctrl+Shift+Left`).
pub fn move_word_left(content: &str, line: &mut usize, col: &mut usize) {
    let lines: Vec<&str> = content.split('\n').collect();
    if *line >= lines.len() {
        *line = lines.len().saturating_sub(1);
    }
    let current_line = lines.get(*line).copied().unwrap_or("");
    let chars: Vec<char> = current_line.chars().collect();
    let mut pos = (*col).min(chars.len());

    if pos == 0 {
        if *line > 0 {
            *line -= 1;
            *col = lines.get(*line).map(|l| l.chars().count()).unwrap_or(0);
        }
        return;
    }

    while pos > 0 && chars[pos - 1].is_whitespace() {
        pos -= 1;
    }
    if pos > 0 && (chars[pos - 1].is_alphanumeric() || chars[pos - 1] == '_') {
        while pos > 0 && (chars[pos - 1].is_alphanumeric() || chars[pos - 1] == '_') {
            pos -= 1;
        }
    } else if pos > 0 {
        while pos > 0
            && !chars[pos - 1].is_whitespace()
            && !chars[pos - 1].is_alphanumeric()
            && chars[pos - 1] != '_'
        {
            pos -= 1;
        }
    }
    *col = pos;
}

/// Move o cursor para o fim da próxima palavra (`Ctrl+Right` / `Ctrl+Shift+Right`).
pub fn move_word_right(content: &str, line: &mut usize, col: &mut usize) {
    let lines: Vec<&str> = content.split('\n').collect();
    if *line >= lines.len() {
        *line = lines.len().saturating_sub(1);
    }
    let current_line = lines.get(*line).copied().unwrap_or("");
    let chars: Vec<char> = current_line.chars().collect();
    let mut pos = (*col).min(chars.len());

    if pos >= chars.len() {
        if *line + 1 < lines.len() {
            *line += 1;
            *col = 0;
        }
        return;
    }

    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    if pos < chars.len() && (chars[pos].is_alphanumeric() || chars[pos] == '_') {
        while pos < chars.len() && (chars[pos].is_alphanumeric() || chars[pos] == '_') {
            pos += 1;
        }
    } else if pos < chars.len() {
        while pos < chars.len()
            && !chars[pos].is_whitespace()
            && !chars[pos].is_alphanumeric()
            && chars[pos] != '_'
        {
            pos += 1;
        }
    }
    *col = pos;
}

/// Retorna os limites `(start_col, end_col)` da palavra sob `col` (para duplo clique).
pub fn word_bounds_at(line_text: &str, col: usize) -> (usize, usize) {
    let chars: Vec<char> = line_text.chars().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let idx = col.min(chars.len().saturating_sub(1));
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    if is_word(chars[idx]) {
        let mut start = idx;
        while start > 0 && is_word(chars[start - 1]) {
            start -= 1;
        }
        let mut end = idx + 1;
        while end < chars.len() && is_word(chars[end]) {
            end += 1;
        }
        (start, end)
    } else if chars[idx].is_whitespace() {
        let mut start = idx;
        while start > 0 && chars[start - 1].is_whitespace() {
            start -= 1;
        }
        let mut end = idx + 1;
        while end < chars.len() && chars[end].is_whitespace() {
            end += 1;
        }
        (start, end)
    } else {
        (idx, idx + 1)
    }
}

/// Calcula o intervalo de colunas `(start_col, end_col)` selecionado em uma linha.
pub fn line_selection_columns(
    line_idx: usize,
    line_len: usize,
    sel: ((usize, usize), (usize, usize)),
) -> Option<(usize, usize)> {
    let (start, end) = sel;
    if line_idx < start.0 || line_idx > end.0 {
        return None;
    }
    let s = if line_idx == start.0 {
        start.1.min(line_len)
    } else {
        0
    };
    let e = if line_idx == end.0 {
        end.1.min(line_len)
    } else {
        line_len
    };
    if s < e { Some((s, e)) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_and_word_backspace_work() {
        let mut text = "SELECT * FROM users".to_string();
        assert_eq!(selected_text(&text, (0, 0), (0, 6)), "SELECT");
        assert_eq!(selected_text(&text, (0, 6), (0, 0)), "SELECT");

        let mut line = 0;
        let mut col = 19;
        backspace_word_at(&mut text, &mut line, &mut col);
        assert_eq!(text, "SELECT * FROM ");
        assert_eq!((line, col), (0, 14));

        delete_selection(&mut text, (0, 0), &mut line, &mut col);
        assert_eq!(text, "");
        assert_eq!((line, col), (0, 0));
    }

    #[test]
    fn word_navigation_and_selection_columns_work() {
        let text = "SELECT id, name\nFROM users_table";
        let mut line = 0;
        let mut col = 0;
        move_word_right(text, &mut line, &mut col);
        assert_eq!((line, col), (0, 6));
        move_word_right(text, &mut line, &mut col);
        assert_eq!((line, col), (0, 9));
        move_word_left(text, &mut line, &mut col);
        assert_eq!((line, col), (0, 7));

        // Cruzando quebra de linha
        line = 1;
        col = 0;
        move_word_left(text, &mut line, &mut col);
        assert_eq!((line, col), (0, 15));
        move_word_right(text, &mut line, &mut col);
        assert_eq!((line, col), (1, 0));

        assert_eq!(word_bounds_at("SELECT users_table", 10), (7, 18));
        assert_eq!(
            line_selection_columns(0, 15, ((0, 7), (0, 10))),
            Some((7, 10))
        );
        assert_eq!(
            line_selection_columns(0, 15, ((0, 7), (1, 4))),
            Some((7, 15))
        );
        assert_eq!(
            line_selection_columns(1, 16, ((0, 7), (1, 4))),
            Some((0, 4))
        );
        assert_eq!(line_selection_columns(2, 10, ((0, 7), (1, 4))), None);
    }

    #[test]
    fn undo_redo_and_basic_editor_ops_work() {
        let mut hist = EditorHistoryMap::default();
        let tab_id = Uuid::new_v4();
        let mut content = "SELECT 1".to_string();
        let (mut line, mut col) = (0usize, 8usize);

        hist.record(tab_id, &content, line, col);
        insert_text_at(&mut content, &mut line, &mut col, "\nSELECT 2");
        assert_eq!(content, "SELECT 1\nSELECT 2");

        hist.record(tab_id, &content, line, col);
        duplicate_line_at(&mut content, &mut line, &mut col);
        assert_eq!(content, "SELECT 1\nSELECT 2\nSELECT 2");

        let snap1 = hist.undo(tab_id, &content, line, col).unwrap();
        content = snap1.content;
        line = snap1.cursor_line;
        col = snap1.cursor_col;
        assert_eq!(content, "SELECT 1\nSELECT 2");

        let snap2 = hist.undo(tab_id, &content, line, col).unwrap();
        content = snap2.content;
        assert_eq!(content, "SELECT 1");

        let redo1 = hist
            .redo(tab_id, &content, snap2.cursor_line, snap2.cursor_col)
            .unwrap();
        assert_eq!(redo1.content, "SELECT 1\nSELECT 2");
    }
}
