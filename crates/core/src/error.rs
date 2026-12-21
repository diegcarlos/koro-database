use thiserror::Error;

/// Erros de domínio produzidos pela camada `core`, storage e drivers.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Falha ao ler ou gravar dados persistidos localmente.
    #[error("Erro de armazenamento: {0}")]
    Storage(String),

    /// Valor de configuração inválido recebido ou carregado.
    #[error("Configuração inválida: {0}")]
    InvalidSetting(String),

    /// Erro de validação de entrada (ex.: perfil de conexão incompleto).
    #[error("Validação falhou: {0}")]
    Validation(String),

    /// Driver solicitado não está registrado no `DriverRegistry`.
    #[error("Driver não encontrado: {0}")]
    DriverNotFound(String),

    /// Falha de rede ou protocolo ao conectar com o servidor de banco.
    #[error("Erro de conexão: {0}")]
    Connection(String),

    /// Credenciais inválidas ou recusadas pelo servidor.
    #[error("Falha de autenticação: {0}")]
    Authentication(String),

    /// Falha ao consultar metadados/catálogo do banco de dados.
    #[error("Erro ao carregar metadados: {0}")]
    Metadata(String),

    /// Falha ao acessar ou atualizar o cofre seguro de credenciais.
    #[error("Erro no cofre de senhas: {0}")]
    SecretStore(String),

    /// Operação planejada para uma fase posterior do roadmap.
    #[error("Recurso ainda não implementado: {0}")]
    NotImplemented(String),
}
