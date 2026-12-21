use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use rust_dbeaver_core::{CoreError, SecretStore};
use uuid::Uuid;

use crate::paths::AppPaths;

/// Cofre local de credenciais isolado do `connections.json`.
///
/// No Unix, aplica permissão restrita `0o600` (somente leitura/escrita pelo
/// usuário atual) e grava de forma atômica. Serve como fallback confiável em
/// ambientes sem daemon D-Bus Secret Service ativo.
#[derive(Debug)]
pub struct LocalSecretStore {
    path: PathBuf,
    guard: Mutex<()>,
}

impl LocalSecretStore {
    /// Cria o cofre apontando para `secrets.json` dentro de `AppPaths`.
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            path: paths.secrets_file(),
            guard: Mutex::new(()),
        }
    }

    /// Retorna o caminho do arquivo do cofre local.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    fn read_map(&self) -> Result<BTreeMap<String, String>, CoreError> {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }
        let raw = fs::read_to_string(&self.path).map_err(|err| {
            CoreError::SecretStore(format!(
                "Falha ao ler cofre {}: {err}",
                self.path.display()
            ))
        })?;
        serde_json::from_str(&raw).map_err(|err| {
            CoreError::SecretStore(format!(
                "Formato inválido no cofre {}: {err}",
                self.path.display()
            ))
        })
    }

    fn write_map(&self, map: &BTreeMap<String, String>) -> Result<(), CoreError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                CoreError::SecretStore(format!(
                    "Falha ao criar diretório {}: {err}",
                    parent.display()
                ))
            })?;
        }

        let payload = serde_json::to_string_pretty(map).map_err(|err| {
            CoreError::SecretStore(format!("Falha ao serializar credenciais: {err}"))
        })?;

        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, payload).map_err(|err| {
            CoreError::SecretStore(format!(
                "Falha ao gravar arquivo temporário {}: {err}",
                tmp_path.display()
            ))
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(0o600);
            fs::set_permissions(&tmp_path, perms).map_err(|err| {
                CoreError::SecretStore(format!(
                    "Falha ao aplicar permissão 0600 em {}: {err}",
                    tmp_path.display()
                ))
            })?;
        }

        fs::rename(&tmp_path, &self.path).map_err(|err| {
            CoreError::SecretStore(format!(
                "Falha ao atualizar cofre {}: {err}",
                self.path.display()
            ))
        })?;

        Ok(())
    }
}

impl SecretStore for LocalSecretStore {
    fn set_password(&self, connection_id: Uuid, password: &str) -> Result<(), CoreError> {
        let _lock = self
            .guard
            .lock()
            .map_err(|_| CoreError::SecretStore("Mutex corrompido".into()))?;
        let mut map = self.read_map()?;
        map.insert(connection_id.to_string(), password.to_string());
        self.write_map(&map)
    }

    fn get_password(&self, connection_id: Uuid) -> Result<Option<String>, CoreError> {
        let _lock = self
            .guard
            .lock()
            .map_err(|_| CoreError::SecretStore("Mutex corrompido".into()))?;
        let map = self.read_map()?;
        Ok(map.get(&connection_id.to_string()).cloned())
    }

    fn delete_password(&self, connection_id: Uuid) -> Result<(), CoreError> {
        let _lock = self
            .guard
            .lock()
            .map_err(|_| CoreError::SecretStore("Mutex corrompido".into()))?;
        let mut map = self.read_map()?;
        if map.remove(&connection_id.to_string()).is_some() {
            self.write_map(&map)?;
        }
        Ok(())
    }
}
