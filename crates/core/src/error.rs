use thiserror::Error;

/// Erros de domínio produzidos pela camada `core` e persistência.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Falha ao ler ou gravar dados persistidos localmente.
    #[error("Erro de armazenamento: {0}")]
    Storage(String),

    /// Valor de configuração inválido recebido ou carregado.
    #[error("Configuração inválida: {0}")]
    InvalidSetting(String),

    /// Driver solicitado não está registrado no `DriverRegistry`.
    #[error("Driver não encontrado: {0}")]
    DriverNotFound(String),

    /// Operação planejada para uma fase posterior do roadmap.
    #[error("Recurso ainda não implementado: {0}")]
    NotImplemented(String),
}
