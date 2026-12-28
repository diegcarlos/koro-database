use std::fs;
use std::path::{Path, PathBuf};

use rust_dbeaver_core::{ConnectionsConfig, CoreError};

use crate::paths::AppPaths;

/// Contrato de persistência de perfis de conexão, pastas e histórico.
pub trait ConnectionsStore {
    /// Carrega a configuração de conexões, retornando `Default` se não existir.
    fn load(&self) -> Result<ConnectionsConfig, CoreError>;

    /// Persiste a configuração de conexões de forma atômica (sem senhas).
    fn save(&self, config: &ConnectionsConfig) -> Result<(), CoreError>;
}

/// Implementação baseada em arquivo JSON com escrita atômica (`.tmp` + `rename`).
#[derive(Debug, Clone)]
pub struct JsonConnectionsStore {
    path: PathBuf,
}

impl JsonConnectionsStore {
    /// Cria o store apontando para `connections.json` dentro de `AppPaths`.
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            path: paths.connections_file(),
        }
    }

    /// Retorna o caminho do arquivo utilizado pelo store.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// Exporta a configuração de conexões (sem senhas) para um arquivo externo.
    pub fn export_to_path(
        &self,
        config: &ConnectionsConfig,
        target: &Path,
    ) -> Result<(), CoreError> {
        write_json_atomic(target, config)
    }

    /// Importa uma configuração de conexões a partir de um arquivo externo.
    pub fn import_from_path(&self, source: &Path) -> Result<ConnectionsConfig, CoreError> {
        read_json(source)
    }
}

impl ConnectionsStore for JsonConnectionsStore {
    fn load(&self) -> Result<ConnectionsConfig, CoreError> {
        if !self.path.exists() {
            return Ok(ConnectionsConfig::default());
        }
        read_json(&self.path)
    }

    fn save(&self, config: &ConnectionsConfig) -> Result<(), CoreError> {
        write_json_atomic(&self.path, config)
    }
}

fn read_json(path: &Path) -> Result<ConnectionsConfig, CoreError> {
    let raw = fs::read_to_string(path)
        .map_err(|err| CoreError::Storage(format!("Falha ao ler {}: {err}", path.display())))?;

    serde_json::from_str(&raw)
        .map_err(|err| CoreError::Storage(format!("JSON inválido em {}: {err}", path.display())))
}

fn write_json_atomic(path: &Path, config: &ConnectionsConfig) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            CoreError::Storage(format!(
                "Falha ao criar diretório {}: {err}",
                parent.display()
            ))
        })?;
    }

    let payload = serde_json::to_string_pretty(config)
        .map_err(|err| CoreError::Storage(format!("Falha ao serializar conexões: {err}")))?;

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, payload).map_err(|err| {
        CoreError::Storage(format!(
            "Falha ao gravar arquivo temporário {}: {err}",
            tmp_path.display()
        ))
    })?;

    fs::rename(&tmp_path, path).map_err(|err| {
        CoreError::Storage(format!("Falha ao substituir {}: {err}", path.display()))
    })?;

    Ok(())
}
