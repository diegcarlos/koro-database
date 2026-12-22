use std::fs;
use std::path::PathBuf;

use rust_dbeaver_core::{CoreError, SessionSnapshot};

use crate::paths::AppPaths;

/// Contrato de persistência da sessão de abas abertas para recuperação entre reinícios.
pub trait SessionStore {
    /// Carrega o último snapshot de sessão salvo, ou `None` se inexistente.
    fn load(&self) -> Result<Option<SessionSnapshot>, CoreError>;

    /// Salva o snapshot atual de sessão de forma atômica.
    fn save(&self, snapshot: &SessionSnapshot) -> Result<(), CoreError>;

    /// Remove o arquivo de sessão salvo, caso exista.
    fn clear(&self) -> Result<(), CoreError>;
}

/// Implementação JSON atômica (`.tmp` + `rename`) de `SessionStore`.
#[derive(Debug, Clone)]
pub struct JsonSessionStore {
    path: PathBuf,
}

impl JsonSessionStore {
    /// Cria o store apontando para `session.json` dentro de `AppPaths`.
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            path: paths.session_file(),
        }
    }

    /// Retorna o caminho do arquivo de sessão gerenciado.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }
}

impl SessionStore for JsonSessionStore {
    fn load(&self) -> Result<Option<SessionSnapshot>, CoreError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&self.path).map_err(|err| {
            CoreError::Storage(format!("Falha ao ler {}: {err}", self.path.display()))
        })?;
        let snapshot: SessionSnapshot = serde_json::from_str(&raw).map_err(|err| {
            CoreError::Storage(format!("JSON inválido em {}: {err}", self.path.display()))
        })?;
        Ok(Some(snapshot))
    }

    fn save(&self, snapshot: &SessionSnapshot) -> Result<(), CoreError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                CoreError::Storage(format!(
                    "Falha ao criar diretório {}: {err}",
                    parent.display()
                ))
            })?;
        }
        let payload = serde_json::to_string_pretty(snapshot)
            .map_err(|err| CoreError::Storage(format!("Falha ao serializar sessão: {err}")))?;
        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, payload).map_err(|err| {
            CoreError::Storage(format!(
                "Falha ao gravar arquivo temporário {}: {err}",
                tmp_path.display()
            ))
        })?;
        fs::rename(&tmp_path, &self.path).map_err(|err| {
            CoreError::Storage(format!(
                "Falha ao substituir {}: {err}",
                self.path.display()
            ))
        })?;
        Ok(())
    }

    fn clear(&self) -> Result<(), CoreError> {
        if self.path.exists() {
            fs::remove_file(&self.path).map_err(|err| {
                CoreError::Storage(format!(
                    "Falha ao remover sessão {}: {err}",
                    self.path.display()
                ))
            })?;
        }
        Ok(())
    }
}
