use std::fs;
use std::path::PathBuf;

use rust_dbeaver_core::{CoreError, MAX_QUERY_HISTORY, QueryHistoryConfig};

use crate::paths::AppPaths;

/// Contrato de persistência do histórico de consultas (Query Manager).
pub trait HistoryStore {
    /// Carrega o histórico persistido, retornando `Default` se não existir.
    fn load(&self) -> Result<QueryHistoryConfig, CoreError>;

    /// Persiste o histórico de forma atômica.
    fn save(&self, config: &QueryHistoryConfig) -> Result<(), CoreError>;
}

/// Implementação JSON com escrita atômica (`.tmp` + `rename`).
#[derive(Debug, Clone)]
pub struct JsonHistoryStore {
    path: PathBuf,
}

impl JsonHistoryStore {
    /// Cria o store apontando para `query_history.json` dentro de `AppPaths`.
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            path: paths.history_file(),
        }
    }
}

impl HistoryStore for JsonHistoryStore {
    fn load(&self) -> Result<QueryHistoryConfig, CoreError> {
        if !self.path.exists() {
            return Ok(QueryHistoryConfig::default());
        }
        let raw = fs::read_to_string(&self.path).map_err(|err| {
            CoreError::Storage(format!("Falha ao ler {}: {err}", self.path.display()))
        })?;
        let mut parsed: QueryHistoryConfig = serde_json::from_str(&raw).map_err(|err| {
            CoreError::Storage(format!(
                "JSON inválido em {}: {err}",
                self.path.display()
            ))
        })?;
        parsed.entries.truncate(MAX_QUERY_HISTORY);
        Ok(parsed)
    }

    fn save(&self, config: &QueryHistoryConfig) -> Result<(), CoreError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                CoreError::Storage(format!(
                    "Falha ao criar diretório {}: {err}",
                    parent.display()
                ))
            })?;
        }
        let mut trimmed = config.clone();
        trimmed.entries.truncate(MAX_QUERY_HISTORY);
        let payload = serde_json::to_string_pretty(&trimmed).map_err(|err| {
            CoreError::Storage(format!("Falha ao serializar histórico: {err}"))
        })?;
        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, payload).map_err(|err| {
            CoreError::Storage(format!(
                "Falha ao gravar arquivo temporário {}: {err}",
                tmp_path.display()
            ))
        })?;
        fs::rename(&tmp_path, &self.path).map_err(|err| {
            CoreError::Storage(format!(
                "Falha ao atualizar {}: {err}",
                self.path.display()
            ))
        })?;
        Ok(())
    }
}
