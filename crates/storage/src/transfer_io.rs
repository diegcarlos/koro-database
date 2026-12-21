use std::fs;
use std::path::{Path, PathBuf};

use rust_dbeaver_core::CoreError;

/// Escreve o conteúdo de uma exportação de forma atômica (`tmp` + `rename`).
pub fn write_transfer_file(path: &Path, content: &str) -> Result<PathBuf, CoreError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                CoreError::Storage(format!(
                    "Falha ao criar diretório '{}': {e}",
                    parent.display()
                ))
            })?;
        }
    }

    let tmp_name = format!(
        "{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("transfer")
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, content).map_err(|e| {
        CoreError::Storage(format!(
            "Falha ao gravar arquivo temporário '{}': {e}",
            tmp_path.display()
        ))
    })?;
    fs::rename(&tmp_path, path).map_err(|e| {
        CoreError::Storage(format!(
            "Falha ao finalizar gravação de '{}': {e}",
            path.display()
        ))
    })?;

    Ok(path.to_path_buf())
}

/// Lê o conteúdo textual de um arquivo para importação no Data Transfer.
pub fn read_transfer_file(path: &Path) -> Result<String, CoreError> {
    fs::read_to_string(path).map_err(|e| {
        CoreError::Storage(format!(
            "Falha ao ler arquivo '{}': {e}",
            path.display()
        ))
    })
}
