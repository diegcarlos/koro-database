use std::collections::HashMap;
use std::sync::Mutex;

use uuid::Uuid;

use crate::error::CoreError;

/// Contrato de armazenamento seguro de credenciais (senhas de conexão).
///
/// Perfis salvos em `connections.json` nunca armazenam senhas em texto claro;
/// elas são persistidas e consultadas exclusivamente via `SecretStore`.
pub trait SecretStore: Send + Sync {
    /// Salva ou substitui a senha associada a uma conexão.
    fn set_password(&self, connection_id: Uuid, password: &str) -> Result<(), CoreError>;

    /// Recupera a senha associada a uma conexão, se existir.
    fn get_password(&self, connection_id: Uuid) -> Result<Option<String>, CoreError>;

    /// Remove a senha associada a uma conexão.
    fn delete_password(&self, connection_id: Uuid) -> Result<(), CoreError>;
}

/// Implementação em memória do `SecretStore` destinada a testes unitários.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    secrets: Mutex<HashMap<Uuid, String>>,
}

impl InMemorySecretStore {
    /// Cria um cofre vazio em memória.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for InMemorySecretStore {
    fn set_password(&self, connection_id: Uuid, password: &str) -> Result<(), CoreError> {
        let mut guard = self
            .secrets
            .lock()
            .map_err(|_| CoreError::SecretStore("Mutex corrompido".into()))?;
        guard.insert(connection_id, password.to_string());
        Ok(())
    }

    fn get_password(&self, connection_id: Uuid) -> Result<Option<String>, CoreError> {
        let guard = self
            .secrets
            .lock()
            .map_err(|_| CoreError::SecretStore("Mutex corrompido".into()))?;
        Ok(guard.get(&connection_id).cloned())
    }

    fn delete_password(&self, connection_id: Uuid) -> Result<(), CoreError> {
        let mut guard = self
            .secrets
            .lock()
            .map_err(|_| CoreError::SecretStore("Mutex corrompido".into()))?;
        guard.remove(&connection_id);
        Ok(())
    }
}
