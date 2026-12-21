use std::fs;
use std::path::PathBuf;

use rust_dbeaver_core::{AppSettings, CoreError};

use crate::paths::AppPaths;

/// Contrato de persistência de configurações da aplicação.
pub trait SettingsStore {
    /// Carrega as configurações persistidas, retornando `Default` se não existirem.
    fn load(&self) -> Result<AppSettings, CoreError>;

    /// Persiste as configurações de forma segura.
    fn save(&self, settings: &AppSettings) -> Result<(), CoreError>;
}

/// Implementação baseada em arquivo JSON com escrita atômica (`.tmp` + `rename`).
#[derive(Debug, Clone)]
pub struct JsonSettingsStore {
    path: PathBuf,
}

impl JsonSettingsStore {
    /// Cria o store apontando para o arquivo `settings.json` dentro de `AppPaths`.
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            path: paths.settings_file(),
        }
    }

    /// Retorna o caminho do arquivo utilizado pelo store.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }
}

impl SettingsStore for JsonSettingsStore {
    fn load(&self) -> Result<AppSettings, CoreError> {
        if !self.path.exists() {
            return Ok(AppSettings::default());
        }

        let raw = fs::read_to_string(&self.path).map_err(|err| {
            CoreError::Storage(format!(
                "Falha ao ler {}: {err}",
                self.path.display()
            ))
        })?;

        let parsed: AppSettings = serde_json::from_str(&raw).map_err(|err| {
            CoreError::Storage(format!(
                "JSON inválido em {}: {err}",
                self.path.display()
            ))
        })?;

        Ok(parsed.sanitized())
    }

    fn save(&self, settings: &AppSettings) -> Result<(), CoreError> {
        let sanitized = settings.clone().sanitized();

        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                CoreError::Storage(format!(
                    "Falha ao criar diretório {}: {err}",
                    parent.display()
                ))
            })?;
        }

        let payload = serde_json::to_string_pretty(&sanitized).map_err(|err| {
            CoreError::Storage(format!("Falha ao serializar configurações: {err}"))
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
                "Falha ao substituir {}: {err}",
                self.path.display()
            ))
        })?;

        Ok(())
    }
}
