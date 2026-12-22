use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, Img, ObjectFit, Rgba, SharedString, Styled, StyledImage, Svg, img, px, svg};
use rust_dbeaver_core::DriverKind;

/// Caminho lógico do ícone oficial do app dentro de `RemixAssets`.
pub const BRAND_ICON_PATH: &str = "logos/ico.png";

/// Caminho lógico do logo oficial do app dentro de `RemixAssets`.
pub const BRAND_LOGO_PATH: &str = "logos/logo.png";

/// Caminho lógico do logo de um SGBD dentro de `RemixAssets`.
pub fn driver_logo_path(kind: DriverKind) -> &'static str {
    match kind {
        DriverKind::PostgreSql | DriverKind::CockroachDb => "logos/database/postgress.png",
        DriverKind::MySql => "logos/database/mysql.png",
        DriverKind::MariaDb => "logos/database/mariadb.png",
        DriverKind::Sqlite | DriverKind::DuckDb => "logos/database/sqlite.png",
        DriverKind::Firebird => "logos/database/firebird.png",
        DriverKind::SqlServer => "logos/database/sqlserver.png",
        DriverKind::Oracle | DriverKind::H2 => "logos/database/oracle.png",
    }
}

/// Nomes tipados dos ícones oficiais do Remix Icon embutidos no binário.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconName {
    Add,
    Close,
    Refresh,
    Search,
    Settings,
    DeleteBin,
    Database,
    Play,
    Stop,
    FileCode,
    Folder,
    Table,
    TerminalBox,
    Command,
    Message,
    Sun,
    Moon,
    LayoutLeft,
    LayoutBottom,
    ArrowRight,
    ArrowDown,
    Star,
    StarFill,
    Edit,
    FileCopy,
    Plug,
    Plug2,
    Lock,
    ShieldCheck,
    Eye,
    Functions,
    ListOrdered,
    Flashlight,
    User,
    Key,
    Filter,
    Save,
    FolderOpen,
    History,
    Magic,
}

impl IconName {
    /// Caminho lógico do ícone dentro do `RemixAssets`.
    pub fn path(self) -> &'static str {
        match self {
            Self::Add => "icons/remix/add-line.svg",
            Self::Close => "icons/remix/close-line.svg",
            Self::Refresh => "icons/remix/refresh-line.svg",
            Self::Search => "icons/remix/search-line.svg",
            Self::Settings => "icons/remix/settings-3-line.svg",
            Self::DeleteBin => "icons/remix/delete-bin-line.svg",
            Self::Database => "icons/remix/database-2-line.svg",
            Self::Play => "icons/remix/play-fill.svg",
            Self::Stop => "icons/remix/stop-fill.svg",
            Self::FileCode => "icons/remix/file-code-line.svg",
            Self::Folder => "icons/remix/folder-3-line.svg",
            Self::Table => "icons/remix/table-2.svg",
            Self::TerminalBox => "icons/remix/terminal-box-line.svg",
            Self::Command => "icons/remix/command-line.svg",
            Self::Message => "icons/remix/message-2-line.svg",
            Self::Sun => "icons/remix/sun-line.svg",
            Self::Moon => "icons/remix/moon-line.svg",
            Self::LayoutLeft => "icons/remix/layout-left-line.svg",
            Self::LayoutBottom => "icons/remix/layout-bottom-line.svg",
            Self::ArrowRight => "icons/remix/arrow-right-s-line.svg",
            Self::ArrowDown => "icons/remix/arrow-down-s-line.svg",
            Self::Star => "icons/remix/star-line.svg",
            Self::StarFill => "icons/remix/star-fill.svg",
            Self::Edit => "icons/remix/edit-line.svg",
            Self::FileCopy => "icons/remix/file-copy-line.svg",
            Self::Plug => "icons/remix/plug-line.svg",
            Self::Plug2 => "icons/remix/plug-2-line.svg",
            Self::Lock => "icons/remix/lock-line.svg",
            Self::ShieldCheck => "icons/remix/shield-check-line.svg",
            Self::Eye => "icons/remix/eye-line.svg",
            Self::Functions => "icons/remix/functions.svg",
            Self::ListOrdered => "icons/remix/list-ordered.svg",
            Self::Flashlight => "icons/remix/flashlight-line.svg",
            Self::User => "icons/remix/user-line.svg",
            Self::Key => "icons/remix/key-2-line.svg",
            Self::Filter => "icons/remix/filter-3-line.svg",
            Self::Save => "icons/remix/save-line.svg",
            Self::FolderOpen => "icons/remix/folder-open-line.svg",
            Self::History => "icons/remix/history-line.svg",
            Self::Magic => "icons/remix/magic-line.svg",
        }
    }

    const ALL: &'static [IconName] = &[
        Self::Add,
        Self::Close,
        Self::Refresh,
        Self::Search,
        Self::Settings,
        Self::DeleteBin,
        Self::Database,
        Self::Play,
        Self::Stop,
        Self::FileCode,
        Self::Folder,
        Self::Table,
        Self::TerminalBox,
        Self::Command,
        Self::Message,
        Self::Sun,
        Self::Moon,
        Self::LayoutLeft,
        Self::LayoutBottom,
        Self::ArrowRight,
        Self::ArrowDown,
        Self::Star,
        Self::StarFill,
        Self::Edit,
        Self::FileCopy,
        Self::Plug,
        Self::Plug2,
        Self::Lock,
        Self::ShieldCheck,
        Self::Eye,
        Self::Functions,
        Self::ListOrdered,
        Self::Flashlight,
        Self::User,
        Self::Key,
        Self::Filter,
        Self::Save,
        Self::FolderOpen,
        Self::History,
        Self::Magic,
    ];
}

/// Fonte de assets estáticos do GPUI contendo os SVGs oficiais do Remix Icon.
pub struct RemixAssets;

impl AssetSource for RemixAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: Option<&'static [u8]> = match path {
            "icons/remix/add-line.svg" => Some(include_bytes!("../../../assets/icons/remix/add-line.svg")),
            "icons/remix/close-line.svg" => Some(include_bytes!("../../../assets/icons/remix/close-line.svg")),
            "icons/remix/refresh-line.svg" => Some(include_bytes!("../../../assets/icons/remix/refresh-line.svg")),
            "icons/remix/search-line.svg" => Some(include_bytes!("../../../assets/icons/remix/search-line.svg")),
            "icons/remix/settings-3-line.svg" => Some(include_bytes!("../../../assets/icons/remix/settings-3-line.svg")),
            "icons/remix/delete-bin-line.svg" => Some(include_bytes!("../../../assets/icons/remix/delete-bin-line.svg")),
            "icons/remix/database-2-line.svg" => Some(include_bytes!("../../../assets/icons/remix/database-2-line.svg")),
            "icons/remix/play-fill.svg" => Some(include_bytes!("../../../assets/icons/remix/play-fill.svg")),
            "icons/remix/stop-fill.svg" => Some(include_bytes!("../../../assets/icons/remix/stop-fill.svg")),
            "icons/remix/file-code-line.svg" => Some(include_bytes!("../../../assets/icons/remix/file-code-line.svg")),
            "icons/remix/folder-3-line.svg" => Some(include_bytes!("../../../assets/icons/remix/folder-3-line.svg")),
            "icons/remix/table-2.svg" => Some(include_bytes!("../../../assets/icons/remix/table-2.svg")),
            "icons/remix/terminal-box-line.svg" => Some(include_bytes!("../../../assets/icons/remix/terminal-box-line.svg")),
            "icons/remix/command-line.svg" => Some(include_bytes!("../../../assets/icons/remix/command-line.svg")),
            "icons/remix/message-2-line.svg" => Some(include_bytes!("../../../assets/icons/remix/message-2-line.svg")),
            "icons/remix/sun-line.svg" => Some(include_bytes!("../../../assets/icons/remix/sun-line.svg")),
            "icons/remix/moon-line.svg" => Some(include_bytes!("../../../assets/icons/remix/moon-line.svg")),
            "icons/remix/layout-left-line.svg" => Some(include_bytes!("../../../assets/icons/remix/layout-left-line.svg")),
            "icons/remix/layout-bottom-line.svg" => Some(include_bytes!("../../../assets/icons/remix/layout-bottom-line.svg")),
            "icons/remix/arrow-right-s-line.svg" => Some(include_bytes!("../../../assets/icons/remix/arrow-right-s-line.svg")),
            "icons/remix/arrow-down-s-line.svg" => Some(include_bytes!("../../../assets/icons/remix/arrow-down-s-line.svg")),
            "icons/remix/star-line.svg" => Some(include_bytes!("../../../assets/icons/remix/star-line.svg")),
            "icons/remix/star-fill.svg" => Some(include_bytes!("../../../assets/icons/remix/star-fill.svg")),
            "icons/remix/edit-line.svg" => Some(include_bytes!("../../../assets/icons/remix/edit-line.svg")),
            "icons/remix/file-copy-line.svg" => Some(include_bytes!("../../../assets/icons/remix/file-copy-line.svg")),
            "icons/remix/plug-line.svg" => Some(include_bytes!("../../../assets/icons/remix/plug-line.svg")),
            "icons/remix/plug-2-line.svg" => Some(include_bytes!("../../../assets/icons/remix/plug-2-line.svg")),
            "icons/remix/lock-line.svg" => Some(include_bytes!("../../../assets/icons/remix/lock-line.svg")),
            "icons/remix/shield-check-line.svg" => Some(include_bytes!("../../../assets/icons/remix/shield-check-line.svg")),
            "icons/remix/eye-line.svg" => Some(include_bytes!("../../../assets/icons/remix/eye-line.svg")),
            "icons/remix/functions.svg" => Some(include_bytes!("../../../assets/icons/remix/functions.svg")),
            "icons/remix/list-ordered.svg" => Some(include_bytes!("../../../assets/icons/remix/list-ordered.svg")),
            "icons/remix/flashlight-line.svg" => Some(include_bytes!("../../../assets/icons/remix/flashlight-line.svg")),
            "icons/remix/user-line.svg" => Some(include_bytes!("../../../assets/icons/remix/user-line.svg")),
            "icons/remix/key-2-line.svg" => Some(include_bytes!("../../../assets/icons/remix/key-2-line.svg")),
            "icons/remix/filter-3-line.svg" => Some(include_bytes!("../../../assets/icons/remix/filter-3-line.svg")),
            "icons/remix/save-line.svg" => Some(include_bytes!("../../../assets/icons/remix/save-line.svg")),
            "icons/remix/folder-open-line.svg" => Some(include_bytes!("../../../assets/icons/remix/folder-open-line.svg")),
            "icons/remix/history-line.svg" => Some(include_bytes!("../../../assets/icons/remix/history-line.svg")),
            "icons/remix/magic-line.svg" => Some(include_bytes!("../../../assets/icons/remix/magic-line.svg")),
            BRAND_ICON_PATH => Some(include_bytes!("../../../assets/logos/ico.png")),
            BRAND_LOGO_PATH => Some(include_bytes!("../../../assets/logos/logo.png")),
            "logos/database/postgress.png" => {
                Some(include_bytes!("../../../assets/logos/database/postgress.png"))
            }
            "logos/database/mysql.png" => {
                Some(include_bytes!("../../../assets/logos/database/mysql.png"))
            }
            "logos/database/mariadb.png" => {
                Some(include_bytes!("../../../assets/logos/database/mariadb.png"))
            }
            "logos/database/sqlite.png" => {
                Some(include_bytes!("../../../assets/logos/database/sqlite.png"))
            }
            "logos/database/firebird.png" => {
                Some(include_bytes!("../../../assets/logos/database/firebird.png"))
            }
            "logos/database/sqlserver.png" => {
                Some(include_bytes!("../../../assets/logos/database/sqlserver.png"))
            }
            "logos/database/oracle.png" => {
                Some(include_bytes!("../../../assets/logos/database/oracle.png"))
            }
            _ => None,
        };
        Ok(bytes.map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(IconName::ALL
            .iter()
            .map(|name| name.path())
            .filter(|entry| entry.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

/// Cria um elemento SVG do Remix Icon com tamanho e cor consistentes.
pub fn icon(name: IconName, size_px: f32, color: Rgba) -> Svg {
    svg()
        .path(name.path())
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

/// Renderiza o ícone da marca KORO mantendo a proporção original (`461x400`).
pub fn brand_icon(height_px: f32) -> Img {
    img(SharedString::from(BRAND_ICON_PATH))
        .h(px(height_px))
        .w(px(height_px * (461.0 / 400.0)))
        .flex_shrink_0()
}

/// Renderiza o logo completo da marca KORO mantendo a proporção original (`1536x473`).
pub fn brand_logo(height_px: f32) -> Img {
    img(SharedString::from(BRAND_LOGO_PATH))
        .h(px(height_px))
        .w(px(height_px * (1536.0 / 473.0)))
        .flex_shrink_0()
}

/// Renderiza o ícone/logo oficial do SGBD ajustado sem distorção.
pub fn driver_logo(kind: DriverKind, size_px: f32) -> Img {
    img(SharedString::from(driver_logo_path(kind)))
        .size(px(size_px))
        .object_fit(ObjectFit::Contain)
        .flex_shrink_0()
}
