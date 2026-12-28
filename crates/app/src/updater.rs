use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

pub const GITHUB_OWNER: &str = "diegcarlos";
pub const GITHUB_REPO: &str = "rust-dbeaver";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Artefato individual publicado em um GitHub Release.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

/// Informações resumidas do release mais recente no GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub title: String,
    pub notes: String,
    pub html_url: String,
    pub published_at: String,
    pub assets: Vec<ReleaseAsset>,
    pub recommended_asset: Option<ReleaseAsset>,
}

/// Resultado da verificação de atualização no GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate {
        current_version: String,
        latest_version: String,
    },
    UpdateAvailable {
        current_version: String,
        release: ReleaseInfo,
    },
}

/// Resultado da transferência/instalação de uma atualização.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    /// O executável/AppImage em uso foi substituído no disco; basta reiniciar o app.
    ReplacedNeedsRestart(PathBuf),
    /// O instalador ou pacote foi baixado e aberto para o usuário concluir.
    DownloadedAndLaunched(PathBuf),
    /// O arquivo foi baixado com sucesso para o caminho indicado.
    DownloadedOnly(PathBuf),
}

#[derive(Debug, Deserialize)]
struct GitHubReleasePayload {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

/// Versão semântica simplificada (`major.minor.patch[-pre]`) para comparação entre tags.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<String>,
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next()?.trim();
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string()).filter(|s| !s.is_empty())),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        prerelease: pre,
    })
}

/// Retorna `true` quando `latest` representa uma versão estritamente mais recente que `current`.
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => {
            if (l.major, l.minor, l.patch) != (c.major, c.minor, c.patch) {
                return (l.major, l.minor, l.patch) > (c.major, c.minor, c.patch);
            }
            match (&l.prerelease, &c.prerelease) {
                (None, Some(_)) => true,
                (Some(_), None) => false,
                (Some(lp), Some(cp)) => lp > cp,
                (None, None) => false,
            }
        }
        _ => {
            let l = latest.trim().trim_start_matches(['v', 'V']);
            let c = current.trim().trim_start_matches(['v', 'V']);
            !l.is_empty() && l != c
        }
    }
}

/// Seleciona o artefato mais adequado para o sistema operacional atual.
pub fn select_platform_asset(assets: &[ReleaseAsset]) -> Option<ReleaseAsset> {
    let preferred_suffixes: &[&str] = if cfg!(target_os = "windows") {
        // Em Windows portátil preferimos o executável portátil; caso contrário o instalador .exe/.msi
        &["-portable.exe", "-setup.exe", ".exe", ".msi"]
    } else if cfg!(target_os = "macos") {
        &[".dmg", ".app.tar.gz", ".tar.gz"]
    } else {
        // Linux: AppImage funciona universalmente e suporta auto-substituição quando em $APPIMAGE
        &[".AppImage", ".deb", ".rpm", ".tar.gz"]
    };

    for suffix in preferred_suffixes {
        if let Some(found) = assets.iter().find(|a| {
            a.name
                .to_ascii_lowercase()
                .ends_with(&suffix.to_ascii_lowercase())
        }) {
            return Some(found.clone());
        }
    }
    None
}

/// Consulta a API pública de Releases do GitHub para verificar se há versão mais nova.
pub async fn check_for_updates() -> Result<UpdateCheckOutcome, String> {
    let url = format!("https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest");
    let body =
        https_get_bytes(&url, "application/vnd.github+json", Duration::from_secs(15)).await?;

    let payload: GitHubReleasePayload = serde_json::from_slice(&body)
        .map_err(|err| format!("Resposta inválida da API do GitHub: {err}"))?;

    let latest_version = payload.tag_name.trim_start_matches(['v', 'V']).to_string();
    if payload.prerelease || !is_newer_version(&payload.tag_name, CURRENT_VERSION) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current_version: CURRENT_VERSION.to_string(),
            latest_version,
        });
    }

    let recommended_asset = select_platform_asset(&payload.assets);
    let title = payload
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("KORO - Database Studio {}", payload.tag_name));
    let notes = payload
        .body
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Nenhuma nota de lançamento informada.".to_string());
    let published_at = payload.published_at.unwrap_or_default();

    Ok(UpdateCheckOutcome::UpdateAvailable {
        current_version: CURRENT_VERSION.to_string(),
        release: ReleaseInfo {
            tag_name: payload.tag_name,
            version: latest_version,
            title,
            notes,
            html_url: payload.html_url,
            published_at,
            assets: payload.assets,
            recommended_asset,
        },
    })
}

/// Baixa o artefato selecionado do GitHub e aplica a atualização ou abre o instalador.
pub async fn download_and_install_asset(asset: ReleaseAsset) -> Result<InstallOutcome, String> {
    let bytes = https_get_bytes(
        &asset.browser_download_url,
        "application/octet-stream",
        Duration::from_secs(180),
    )
    .await?;

    if bytes.is_empty() {
        return Err("O arquivo baixado está vazio.".to_string());
    }

    // Caso 1: Linux AppImage em execução via $APPIMAGE -> substituição atômica direta
    #[cfg(target_os = "linux")]
    if asset.name.ends_with(".AppImage") {
        if let Some(appimage_env) = std::env::var_os("APPIMAGE") {
            let target_path = PathBuf::from(appimage_env);
            if target_path.exists() {
                let staged = target_path.with_extension("AppImage.new");
                std::fs::write(&staged, &bytes).map_err(|e| {
                    format!("Falha ao gravar nova AppImage em {}: {e}", staged.display())
                })?;
                make_executable(&staged)?;
                std::fs::rename(&staged, &target_path)
                    .map_err(|e| format!("Falha ao substituir AppImage atual: {e}"))?;
                return Ok(InstallOutcome::ReplacedNeedsRestart(target_path));
            }
        }
    }

    // Caso 2: Windows executável portátil -> renomeia o atual para .old e grava o novo no lugar
    #[cfg(target_os = "windows")]
    if asset.name.to_ascii_lowercase().ends_with("-portable.exe") {
        if let Ok(current_exe) = std::env::current_exe() {
            let backup = current_exe.with_extension("exe.old");
            let _ = std::fs::remove_file(&backup);
            if std::fs::rename(&current_exe, &backup).is_ok() {
                match std::fs::write(&current_exe, &bytes) {
                    Ok(()) => return Ok(InstallOutcome::ReplacedNeedsRestart(current_exe)),
                    Err(err) => {
                        let _ = std::fs::rename(&backup, &current_exe);
                        return Err(format!("Falha ao gravar novo executável: {err}"));
                    }
                }
            }
        }
    }

    // Caso 3: Salvar em Downloads (ou diretório temporário) e abrir instalador/arquivo
    let target_dir =
        dirs::download_dir().unwrap_or_else(|| std::env::temp_dir().join("koro-updates"));
    std::fs::create_dir_all(&target_dir).map_err(|e| {
        format!(
            "Falha ao criar pasta de downloads {}: {e}",
            target_dir.display()
        )
    })?;

    let safe_name = Path::new(&asset.name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("koro-update.bin");
    let dest_path = target_dir.join(safe_name);
    std::fs::write(&dest_path, &bytes).map_err(|e| {
        format!(
            "Falha ao salvar atualização em {}: {e}",
            dest_path.display()
        )
    })?;

    #[cfg(unix)]
    if safe_name.ends_with(".AppImage") {
        make_executable(&dest_path)?;
    }

    if launch_downloaded_file(&dest_path).is_ok() {
        Ok(InstallOutcome::DownloadedAndLaunched(dest_path))
    } else {
        Ok(InstallOutcome::DownloadedOnly(dest_path))
    }
}

/// Reinicia a aplicação executando o binário (ou `$APPIMAGE`) atualizado.
pub fn relaunch_updated_app(replaced_path: Option<&Path>) -> Result<(), String> {
    let exe_to_run = if let Some(path) = replaced_path {
        path.to_path_buf()
    } else {
        #[cfg(target_os = "linux")]
        if let Some(appimage) = std::env::var_os("APPIMAGE") {
            PathBuf::from(appimage)
        } else {
            std::env::current_exe()
                .map_err(|e| format!("Não foi possível localizar o executável: {e}"))?
        }
        #[cfg(not(target_os = "linux"))]
        std::env::current_exe()
            .map_err(|e| format!("Não foi possível localizar o executável: {e}"))?
    };

    std::process::Command::new(&exe_to_run)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            format!(
                "Falha ao iniciar versão atualizada ({}): {e}",
                exe_to_run.display()
            )
        })?;
    Ok(())
}

/// Indica se o arquivo aberto é um executável ou instalador que substitui a sessão atual.
pub fn should_close_after_launch(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    lower.ends_with(".appimage") || lower.ends_with(".exe") || lower.ends_with(".msi")
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)
        .map_err(|e| format!("Falha ao ler permissões: {e}"))?
        .permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms)
        .map_err(|e| format!("Falha ao marcar arquivo como executável: {e}"))
}

fn launch_downloaded_file(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if path.extension().and_then(|e| e.to_str()) == Some("AppImage") {
            std::process::Command::new(path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[allow(unreachable_code)]
    Err("Abertura automática não suportada nesta plataforma.".to_string())
}

fn build_tls_connector() -> Result<TlsConnector, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls_config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| format!("Falha ao configurar TLS: {err}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(tls_config)))
}

fn parse_https_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("URL não utiliza HTTPS: {url}"))?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !h.contains(']') => {
            let parsed = p
                .parse::<u16>()
                .map_err(|_| format!("Porta inválida na URL: {url}"))?;
            (h.to_string(), parsed)
        }
        _ => (host_port.to_string(), 443),
    };
    Ok((host, port, path.to_string()))
}

async fn https_get_bytes(
    initial_url: &str,
    accept: &str,
    total_timeout: Duration,
) -> Result<Vec<u8>, String> {
    let connector = build_tls_connector()?;
    let mut current_url = initial_url.to_string();

    for _redirect in 0..6 {
        let (host, port, path) = parse_https_url(&current_url)?;
        let addr = format!("{host}:{port}");
        let server_name = ServerName::try_from(host.clone())
            .map_err(|_| format!("Nome de host TLS inválido: {host}"))?;

        let raw_response = tokio::time::timeout(total_timeout, async {
            let stream = TcpStream::connect(&addr)
                .await
                .map_err(|e| format!("Falha de conexão com {host}: {e}"))?;
            let mut tls_stream = connector
                .connect(server_name, stream)
                .await
                .map_err(|e| format!("Falha TLS ao conectar em {host}: {e}"))?;

            let req = format!(
                "GET {path} HTTP/1.1\r\n\
                 Host: {host}\r\n\
                 User-Agent: KORO-Database-Studio/{CURRENT_VERSION}\r\n\
                 Accept: {accept}\r\n\
                 Accept-Encoding: identity\r\n\
                 Connection: close\r\n\r\n"
            );
            tls_stream
                .write_all(req.as_bytes())
                .await
                .map_err(|e| format!("Falha ao enviar requisição HTTPS: {e}"))?;
            tls_stream
                .flush()
                .await
                .map_err(|e| format!("Falha ao finalizar envio HTTPS: {e}"))?;

            let mut buf = Vec::new();
            tls_stream
                .read_to_end(&mut buf)
                .await
                .map_err(|e| format!("Falha ao ler resposta HTTPS: {e}"))?;
            Ok::<Vec<u8>, String>(buf)
        })
        .await
        .map_err(|_| "Tempo limite excedido ao consultar.".to_string())??;

        let header_end = raw_response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| "Resposta HTTP malformada do servidor.".to_string())?;
        let header_text = String::from_utf8_lossy(&raw_response[..header_end]);
        let body_bytes = &raw_response[header_end + 4..];

        let mut lines = header_text.lines();
        let status_line = lines.next().unwrap_or_default();
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| format!("Status HTTP inválido: {status_line}"))?;

        let mut location: Option<String> = None;
        let mut is_chunked = false;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                if key == "location" {
                    location = Some(val.to_string());
                } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked")
                {
                    is_chunked = true;
                }
            }
        }

        if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
            if let Some(next_url) = location {
                current_url = next_url;
                continue;
            }
        }

        if status_code == 404 {
            return Err("Nenhum release publicado encontrado ainda.".to_string());
        }
        if !(200..300).contains(&status_code) {
            return Err(format!("Update retornou status HTTP {status_code}."));
        }

        return if is_chunked {
            decode_chunked_body(body_bytes)
        } else {
            Ok(body_bytes.to_vec())
        };
    }

    Err("Muitos redirecionamentos ao baixar atualização.".to_string())
}

fn decode_chunked_body(mut input: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(crlf_pos) = input.windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_str = std::str::from_utf8(&input[..crlf_pos])
            .map_err(|_| "Cabeçalho chunked inválido.".to_string())?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let chunk_len = usize::from_str_radix(size_str, 16)
            .map_err(|_| format!("Tamanho de chunk inválido: {size_str}"))?;
        input = &input[crlf_pos + 2..];
        if chunk_len == 0 {
            break;
        }
        if input.len() < chunk_len {
            return Err("Resposta HTTP chunked truncada.".to_string());
        }
        out.extend_from_slice(&input[..chunk_len]);
        input = &input[chunk_len..];
        if input.starts_with(b"\r\n") {
            input = &input[2..];
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_tags_and_prereleases() {
        assert!(is_newer_version("v0.2.0", "0.1.0"));
        assert!(is_newer_version("0.1.1", "0.1.0"));
        assert!(is_newer_version("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer_version("0.2.0-beta.1", "0.2.0"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.0.9", "0.1.0"));
    }

    #[test]
    fn chunked_decoder_reassembles_payload() {
        let raw = b"5\r\nHello\r\n7\r\n, KORO!\r\n0\r\n\r\n";
        let decoded = decode_chunked_body(raw).expect("decode chunked");
        assert_eq!(decoded, b"Hello, KORO!");
    }

    #[test]
    fn platform_asset_selection_picks_expected_package() {
        let assets = vec![
            ReleaseAsset {
                name: "koro-database-studio-0.2.0-x86_64.rpm".into(),
                browser_download_url: "https://example.com/rpm".into(),
                size: 10,
            },
            ReleaseAsset {
                name: "koro-database-studio-0.2.0-x86_64.AppImage".into(),
                browser_download_url: "https://example.com/appimage".into(),
                size: 10,
            },
            ReleaseAsset {
                name: "koro-database-studio-0.2.0-x86_64-portable.exe".into(),
                browser_download_url: "https://example.com/exe".into(),
                size: 10,
            },
        ];

        let selected = select_platform_asset(&assets).expect("asset selected");
        if cfg!(target_os = "windows") {
            assert!(selected.name.ends_with("-portable.exe"));
        } else {
            assert!(selected.name.ends_with(".AppImage"));
        }
    }
}
