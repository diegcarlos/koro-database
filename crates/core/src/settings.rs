use serde::{Deserialize, Serialize};

use crate::state::BottomPanelTab;

/// Limites válidos para redimensionamento da barra lateral (Database Navigator).
pub const SIDEBAR_WIDTH_MIN: f32 = 180.0;
pub const SIDEBAR_WIDTH_MAX: f32 = 480.0;

/// Limites válidos para redimensionamento do painel inferior.
pub const BOTTOM_PANEL_HEIGHT_MIN: f32 = 120.0;
pub const BOTTOM_PANEL_HEIGHT_MAX: f32 = 420.0;

/// Limites válidos para o tamanho da fonte do editor SQL.
pub const EDITOR_FONT_SIZE_MIN: u16 = 10;
pub const EDITOR_FONT_SIZE_MAX: u16 = 28;

/// Tema visual ativo na aplicação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    /// Alterna entre os temas escuro e claro.
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Rótulo amigável exibido na interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Escuro",
            Self::Light => "Claro",
        }
    }
}

/// Preferências de layout e dimensão dos painéis principais.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutSettings {
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
    pub bottom_panel_visible: bool,
    pub bottom_panel_height: f32,
    pub active_bottom_tab: BottomPanelTab,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            sidebar_visible: true,
            sidebar_width: 260.0,
            bottom_panel_visible: true,
            bottom_panel_height: 190.0,
            active_bottom_tab: BottomPanelTab::Logs,
        }
    }
}

/// Preferências base do editor SQL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub font_size: u16,
    pub tab_size: u8,
    pub show_line_numbers: bool,
    pub word_wrap: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_size: 13,
            tab_size: 4,
            show_line_numbers: true,
            word_wrap: false,
        }
    }
}

/// Conjunto raiz de configurações persistidas localmente entre sessões.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub layout: LayoutSettings,
    pub editor: EditorSettings,
}

impl AppSettings {
    /// Garante que dimensões e parâmetros numéricos permaneçam em faixas válidas.
    pub fn sanitized(mut self) -> Self {
        if !self.layout.sidebar_width.is_finite() {
            self.layout.sidebar_width = LayoutSettings::default().sidebar_width;
        }
        self.layout.sidebar_width = self
            .layout
            .sidebar_width
            .clamp(SIDEBAR_WIDTH_MIN, SIDEBAR_WIDTH_MAX);

        if !self.layout.bottom_panel_height.is_finite() {
            self.layout.bottom_panel_height = LayoutSettings::default().bottom_panel_height;
        }
        self.layout.bottom_panel_height = self
            .layout
            .bottom_panel_height
            .clamp(BOTTOM_PANEL_HEIGHT_MIN, BOTTOM_PANEL_HEIGHT_MAX);

        self.editor.font_size = self
            .editor
            .font_size
            .clamp(EDITOR_FONT_SIZE_MIN, EDITOR_FONT_SIZE_MAX);

        if self.editor.tab_size == 0 || self.editor.tab_size > 8 {
            self.editor.tab_size = EditorSettings::default().tab_size;
        }

        self
    }
}
