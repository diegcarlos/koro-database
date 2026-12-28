use rust_dbeaver_core::CellValue;

/// Estado de edição inline da célula selecionada no Data Grid.
#[derive(Debug, Clone)]
pub struct InlineEditState {
    pub row_index: usize,
    pub col_index: usize,
    pub buffer: String,
    pub set_null: bool,
}

impl InlineEditState {
    /// Abre edição carregando o valor atual da célula.
    pub fn from_cell(row_index: usize, col_index: usize, value: &CellValue) -> Self {
        Self {
            row_index,
            col_index,
            buffer: if value.is_null() {
                String::new()
            } else {
                value.display_text()
            },
            set_null: value.is_null(),
        }
    }

    /// Converte o buffer atual no `CellValue` correspondente.
    pub fn into_cell_value(&self) -> CellValue {
        if self.set_null {
            CellValue::Null
        } else {
            CellValue::Text(self.buffer.clone())
        }
    }
}

/// Formata um valor para o inspetor de célula (com pretty-print automático para JSON/JSONB).
pub fn pretty_inspect_value(cell: &CellValue, type_name: &str) -> String {
    if cell.is_null() {
        return "NULL".to_string();
    }
    let raw = cell.display_text();
    let lower_type = type_name.to_ascii_lowercase();
    if lower_type.contains("json")
        || raw.trim_start().starts_with('{')
        || raw.trim_start().starts_with('[')
    {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw)
            && let Ok(pretty) = serde_json::to_string_pretty(&parsed)
        {
            return pretty;
        }
    }
    raw
}
