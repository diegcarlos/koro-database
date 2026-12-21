use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, Rgba, SharedString, Svg, Styled, px, svg};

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
    ];
}

/// Fonte de assets estáticos do GPUI contendo os SVGs oficiais do Remix Icon.
pub struct RemixAssets;

impl AssetSource for RemixAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: Option<&'static [u8]> = match path {
            "icons/remix/add-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/add-line.svg"))
            }
            "icons/remix/close-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/close-line.svg"))
            }
            "icons/remix/refresh-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/refresh-line.svg"))
            }
            "icons/remix/search-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/search-line.svg"))
            }
            "icons/remix/settings-3-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/settings-3-line.svg"))
            }
            "icons/remix/delete-bin-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/delete-bin-line.svg"))
            }
            "icons/remix/database-2-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/database-2-line.svg"))
            }
            "icons/remix/play-fill.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/play-fill.svg"))
            }
            "icons/remix/stop-fill.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/stop-fill.svg"))
            }
            "icons/remix/file-code-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/file-code-line.svg"))
            }
            "icons/remix/folder-3-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/folder-3-line.svg"))
            }
            "icons/remix/table-2.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/table-2.svg"))
            }
            "icons/remix/terminal-box-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/terminal-box-line.svg"))
            }
            "icons/remix/command-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/command-line.svg"))
            }
            "icons/remix/message-2-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/message-2-line.svg"))
            }
            "icons/remix/sun-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/sun-line.svg"))
            }
            "icons/remix/moon-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/moon-line.svg"))
            }
            "icons/remix/layout-left-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/layout-left-line.svg"))
            }
            "icons/remix/layout-bottom-line.svg" => {
                Some(include_bytes!("../../../assets/icons/remix/layout-bottom-line.svg"))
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
