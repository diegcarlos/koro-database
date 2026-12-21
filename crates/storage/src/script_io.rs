use std::fs;
use std::path::Path;

use rust_dbeaver_core::CoreError;

/// Salva o conteúdo de um script SQL em disco criando diretórios pai se necessário.
pub fn save_sql_script(path: &Path, content: &str) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            CoreError::Storage(format!(
                "Falha ao criar diretório {}: {err}",
                parent.display()
            ))
        })?;
    }
    fs::write(path, content).map_err(|err| {
        CoreError::Storage(format!("Falha ao salvar script {}: {err}", path.display()))
    })
}

/// Carrega o conteúdo UTF-8 de um arquivo `.sql`.
pub fn load_sql_script(path: &Path) -> Result<String, CoreError> {
    fs::read_to_string(path).map_err(|err| {
        CoreError::Storage(format!("Falha ao abrir script {}: {err}", path.display()))
    })
}
