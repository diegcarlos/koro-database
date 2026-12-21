use std::sync::Arc;
use std::time::Duration;

use rust_dbeaver_core::{ConnectionProfile, CoreError, SslMode};
use rustls::{ClientConfig, RootCertStore};
use tokio_postgres::{Client, Config, NoTls};
use tokio_postgres_rustls::MakeRustlsConnect;

/// Constrói o `tokio_postgres::Config` a partir de um `ConnectionProfile`.
pub fn build_pg_config(
    profile: &ConnectionProfile,
    password: Option<&str>,
    database_override: Option<&str>,
) -> Config {
    let mut cfg = Config::new();
    cfg.host(profile.host.trim());
    if let Some(port) = profile.port {
        cfg.port(port);
    }
    cfg.user(profile.username.trim());
    cfg.dbname(database_override.unwrap_or_else(|| profile.database.trim()));
    if let Some(pwd) = password {
        cfg.password(pwd);
    }
    let timeout_secs = profile.connect_timeout_secs.max(1);
    cfg.connect_timeout(Duration::from_secs(timeout_secs));
    cfg
}

/// Constrói o conector TLS baseado em `rustls` e `webpki-roots`.
fn build_rustls_connector() -> Result<MakeRustlsConnect, CoreError> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls_config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| CoreError::Connection(format!("Falha ao configurar TLS: {err}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(MakeRustlsConnect::new(tls_config))
}

/// Abre uma conexão `tokio_postgres::Client` respeitando o modo SSL configurado.
pub async fn open_pg_client(
    profile: &ConnectionProfile,
    password: Option<&str>,
    database_override: Option<&str>,
) -> Result<(Arc<Client>, tokio::task::JoinHandle<()>), CoreError> {
    let cfg = build_pg_config(profile, password, database_override);

    match profile.ssl_mode {
        SslMode::Disable => connect_no_tls(cfg).await,
        SslMode::Prefer => match build_rustls_connector() {
            Ok(tls) => match connect_with_tls(cfg.clone(), tls).await {
                Ok(pair) => Ok(pair),
                Err(err) if is_tls_fallback_eligible(&err) => connect_no_tls(cfg).await,
                Err(err) => Err(err),
            },
            Err(_) => connect_no_tls(cfg).await,
        },
        SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull => {
            let tls = build_rustls_connector()?;
            connect_with_tls(cfg, tls).await
        }
    }
}

async fn connect_no_tls(
    cfg: Config,
) -> Result<(Arc<Client>, tokio::task::JoinHandle<()>), CoreError> {
    let (client, connection) = cfg.connect(NoTls).await.map_err(map_pg_error)?;
    let handle = tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok((Arc::new(client), handle))
}

async fn connect_with_tls(
    cfg: Config,
    tls: MakeRustlsConnect,
) -> Result<(Arc<Client>, tokio::task::JoinHandle<()>), CoreError> {
    let (client, connection) = cfg.connect(tls).await.map_err(map_pg_error)?;
    let handle = tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok((Arc::new(client), handle))
}

/// Identifica erros de handshake TLS elegíveis para fallback quando `SslMode::Prefer`.
fn is_tls_fallback_eligible(err: &CoreError) -> bool {
    match err {
        CoreError::Connection(msg) => {
            let lower = msg.to_lowercase();
            lower.contains("tls") || lower.contains("ssl") || lower.contains("certificate")
        }
        _ => false,
    }
}

/// Converte erros do `tokio_postgres` em variantes tipadas de `CoreError`.
pub fn map_pg_error(err: tokio_postgres::Error) -> CoreError {
    if let Some(db_err) = err.as_db_error() {
        let code = db_err.code().code();
        if code == "28P01" || code == "28000" {
            return CoreError::Authentication(format!("{} (código {code})", db_err.message()));
        }
        return CoreError::Metadata(format!("{} (código {code})", db_err.message()));
    }
    CoreError::Connection(err.to_string())
}
