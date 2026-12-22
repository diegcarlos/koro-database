use std::path::PathBuf;

/// Resolve os caminhos de armazenamento local da aplicação seguindo o padrão XDG.
#[derive(Debug, Clone)]
pub struct AppPaths {
    config_dir: PathBuf,
}

impl AppPaths {
    /// Constrói caminhos padrão a partir de `dirs::config_dir()`.
    pub fn default_xdg() -> Self {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            config_dir: base.join("rust-dbeaver"),
        }
    }

    /// Constrói caminhos a partir de um diretório raiz arbitrário (útil em testes).
    pub fn from_root(root: PathBuf) -> Self {
        Self { config_dir: root }
    }

    /// Diretório raiz de configurações.
    pub fn config_dir(&self) -> &PathBuf {
        &self.config_dir
    }

    /// Caminho completo do arquivo JSON de configurações.
    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    /// Caminho completo do arquivo JSON de conexões (sem senhas).
    pub fn connections_file(&self) -> PathBuf {
        self.config_dir.join("connections.json")
    }

    /// Caminho completo do cofre local restrito (`0o600`) de credenciais.
    pub fn secrets_file(&self) -> PathBuf {
        self.config_dir.join("secrets.json")
    }

    /// Caminho completo do histórico persistido do Query Manager.
    pub fn history_file(&self) -> PathBuf {
        self.config_dir.join("query_history.json")
    }

    /// Diretório padrão para salvamento de scripts `.sql`.
    pub fn scripts_dir(&self) -> PathBuf {
        self.config_dir.join("scripts")
    }

    /// Diretório padrão para exportações/importações de Data Transfer.
    pub fn exports_dir(&self) -> PathBuf {
        self.config_dir.join("exports")
    }

    /// Caminho completo do arquivo JSON de recuperação de sessão.
    pub fn session_file(&self) -> PathBuf {
        self.config_dir.join("session.json")
    }
}
