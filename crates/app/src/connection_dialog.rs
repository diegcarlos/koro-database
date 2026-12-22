use rust_dbeaver_core::{ConnectionProfile, DriverKind, SslMode};
use uuid::Uuid;

/// Campos editáveis do formulário de Nova / Editar Conexão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionField {
    Name,
    Host,
    Port,
    Database,
    Username,
    Password,
    Timeout,
}

impl ConnectionField {
    pub const ALL: &'static [ConnectionField] = &[
        Self::Name,
        Self::Host,
        Self::Port,
        Self::Database,
        Self::Username,
        Self::Password,
        Self::Timeout,
    ];

    pub const FILE_BASED: &'static [ConnectionField] =
        &[Self::Name, Self::Database, Self::Timeout];

    /// Retorna apenas os campos aplicáveis ao driver selecionado.
    pub fn visible_for(driver: DriverKind) -> &'static [ConnectionField] {
        if driver.is_file_based() {
            Self::FILE_BASED
        } else {
            Self::ALL
        }
    }

    /// Rótulo adaptado ao SGBD selecionado.
    pub fn label_for(self, driver: DriverKind) -> &'static str {
        match (self, driver) {
            (Self::Name, _) => "Nome",
            (Self::Host, _) => "Host",
            (Self::Port, _) => "Porta",
            (Self::Database, d) if d.is_file_based() => "Arquivo (.db / :memory:)",
            (Self::Database, DriverKind::Firebird) => "Arquivo / Alias (.fdb)",
            (Self::Database, DriverKind::Oracle) => "Service Name / SID",
            (Self::Database, _) => "Database",
            (Self::Username, _) => "Usuário",
            (Self::Password, _) => "Senha",
            (Self::Timeout, _) => "Timeout (s)",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        if idx == 0 {
            Self::ALL[Self::ALL.len() - 1]
        } else {
            Self::ALL[idx - 1]
        }
    }
}

/// Estado do modal de criação e edição de conexões.
#[derive(Debug, Clone)]
pub struct ConnectionDialogState {
    pub editing_id: Option<Uuid>,
    pub driver: DriverKind,
    pub name: String,
    pub host: String,
    pub port: String,
    pub database: String,
    pub username: String,
    pub password: String,
    pub timeout_secs: String,
    pub ssl_mode: SslMode,
    pub favorite: bool,
    pub active_field: ConnectionField,
    pub testing: bool,
    pub test_feedback: Option<(bool, String)>,
    pub error_message: Option<String>,
}

impl ConnectionDialogState {
    /// Abre o diálogo preenchido com padrões PostgreSQL para uma nova conexão.
    pub fn new_postgres() -> Self {
        Self::new_for_driver(DriverKind::PostgreSql)
    }

    /// Abre o diálogo preenchido com os padrões do SGBD escolhido.
    pub fn new_for_driver(driver: DriverKind) -> Self {
        let p = ConnectionProfile::new_for_driver(driver);
        Self {
            editing_id: None,
            driver,
            name: p.name,
            host: p.host,
            port: p.port.map(|v| v.to_string()).unwrap_or_default(),
            database: p.database,
            username: p.username,
            password: String::new(),
            timeout_secs: p.connect_timeout_secs.to_string(),
            ssl_mode: p.ssl_mode,
            favorite: false,
            active_field: ConnectionField::Name,
            testing: false,
            test_feedback: None,
            error_message: None,
        }
    }

    /// Alterna o SGBD selecionado ao criar uma nova conexão, atualizando os padrões.
    pub fn set_driver(&mut self, driver: DriverKind) {
        if self.editing_id.is_some() || self.driver == driver {
            return;
        }
        let defaults = ConnectionProfile::new_for_driver(driver);
        self.driver = driver;
        self.name = defaults.name;
        self.host = defaults.host;
        self.port = defaults.port.map(|v| v.to_string()).unwrap_or_default();
        self.database = defaults.database;
        self.username = defaults.username;
        self.test_feedback = None;
        self.error_message = None;
        if !ConnectionField::visible_for(driver).contains(&self.active_field) {
            self.active_field = ConnectionField::Name;
        }
    }

    /// Abre o diálogo carregando um perfil existente e sua senha do `SecretStore`.
    pub fn from_profile(profile: &ConnectionProfile, password: Option<String>) -> Self {
        Self {
            editing_id: Some(profile.id),
            driver: profile.driver,
            name: profile.name.clone(),
            host: profile.host.clone(),
            port: profile.port.map(|v| v.to_string()).unwrap_or_default(),
            database: profile.database.clone(),
            username: profile.username.clone(),
            password: password.unwrap_or_default(),
            timeout_secs: profile.connect_timeout_secs.to_string(),
            ssl_mode: profile.ssl_mode,
            favorite: profile.favorite,
            active_field: ConnectionField::Name,
            testing: false,
            test_feedback: None,
            error_message: None,
        }
    }

    /// Retorna referência mutável para o texto do campo em foco.
    pub fn active_value_mut(&mut self) -> &mut String {
        match self.active_field {
            ConnectionField::Name => &mut self.name,
            ConnectionField::Host => &mut self.host,
            ConnectionField::Port => &mut self.port,
            ConnectionField::Database => &mut self.database,
            ConnectionField::Username => &mut self.username,
            ConnectionField::Password => &mut self.password,
            ConnectionField::Timeout => &mut self.timeout_secs,
        }
    }

    /// Retorna o valor exibível de um campo (mascarando a senha).
    pub fn display_value(&self, field: ConnectionField) -> String {
        match field {
            ConnectionField::Name => self.name.clone(),
            ConnectionField::Host => self.host.clone(),
            ConnectionField::Port => self.port.clone(),
            ConnectionField::Database => self.database.clone(),
            ConnectionField::Username => self.username.clone(),
            ConnectionField::Password => "•".repeat(self.password.chars().count()),
            ConnectionField::Timeout => self.timeout_secs.clone(),
        }
    }

    /// Constrói e valida o `ConnectionProfile` a partir dos campos do formulário.
    pub fn build_profile(&self) -> Result<ConnectionProfile, String> {
        let port = if self.driver.is_file_based() {
            None
        } else {
            let parsed = self
                .port
                .trim()
                .parse::<u16>()
                .map_err(|_| "Porta inválida. Informe um número entre 1 e 65535.".to_string())?;
            Some(parsed)
        };
        let timeout = self
            .timeout_secs
            .trim()
            .parse::<u64>()
            .map_err(|_| "Timeout inválido. Informe um número em segundos.".to_string())?;

        let mut profile = ConnectionProfile::new_for_driver(self.driver);
        if let Some(id) = self.editing_id {
            profile.id = id;
        }
        profile.name = self.name.trim().to_string();
        profile.host = self.host.trim().to_string();
        profile.port = port;
        profile.database = self.database.trim().to_string();
        profile.username = self.username.trim().to_string();
        profile.ssl_mode = self.ssl_mode;
        profile.connect_timeout_secs = timeout;
        profile.favorite = self.favorite;

        profile.validate().map_err(|e| e.to_string())?;
        Ok(profile)
    }

    /// Retorna a senha atual (ou `None` se estiver vazia).
    pub fn password_opt(&self) -> Option<String> {
        if self.password.is_empty() {
            None
        } else {
            Some(self.password.clone())
        }
    }
}
