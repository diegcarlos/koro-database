/// Alterna o comentário SQL (`-- `) na linha informada.
pub fn toggle_line_comment(text: &str, line_index: usize) -> String {
    let mut lines: Vec<String> = text.split('\n').map(ToOwned::to_owned).collect();
    if let Some(line) = lines.get_mut(line_index) {
        let trimmed = line.trim_start();
        if trimmed.starts_with("-- ") {
            let leading = line.len() - trimmed.len();
            line.replace_range(leading..leading + 3, "");
        } else if trimmed.starts_with("--") {
            let leading = line.len() - trimmed.len();
            line.replace_range(leading..leading + 2, "");
        } else {
            line.insert_str(0, "-- ");
        }
    }
    lines.join("\n")
}

/// Converte posição `(line, col)` em offset de bytes no texto UTF-8.
pub fn line_col_to_byte_offset(text: &str, target_line: usize, target_col: usize) -> usize {
    let mut offset = 0;
    for (idx, line) in text.split('\n').enumerate() {
        if idx == target_line {
            let col_bytes: usize = line.chars().take(target_col).map(char::len_utf8).sum();
            return offset + col_bytes;
        }
        offset += line.len() + 1;
    }
    text.len()
}
