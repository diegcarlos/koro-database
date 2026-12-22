use gpui::{Hsla, Rgba, rgb};
use rust_dbeaver_core::ThemeMode;

/// Paleta visual completa derivada da Seção 3 do `IMPLEMENTAÇÃO.md`.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub primary: Rgba,
    pub primary_hover: Rgba,
    #[allow(dead_code)]
    pub primary_soft: Rgba,
    pub background: Rgba,
    pub surface: Rgba,
    pub surface_elevated: Rgba,
    pub border: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_on_primary: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
}

impl ThemePalette {
    /// Constrói a paleta correspondente ao modo de tema ativo.
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    /// Paleta escura padrão com identidade laranja (`#F97316`).
    pub fn dark() -> Self {
        Self {
            primary: rgb(0xf97316),
            primary_hover: rgb(0xea580c),
            primary_soft: rgb(0xfff0e5),
            background: rgb(0x111111),
            surface: rgb(0x191919),
            surface_elevated: rgb(0x222222),
            border: rgb(0x303030),
            text_primary: rgb(0xf5f5f5),
            text_secondary: rgb(0xa3a3a3),
            text_on_primary: rgb(0xffffff),
            success: rgb(0x22c55e),
            warning: rgb(0xeab308),
            error: rgb(0xef4444),
        }
    }

    /// Paleta clara mantendo a mesma identidade laranja (`#F97316`).
    pub fn light() -> Self {
        Self {
            primary: rgb(0xf97316),
            primary_hover: rgb(0xea580c),
            primary_soft: rgb(0xfff0e5),
            background: rgb(0xf8f8f8),
            surface: rgb(0xffffff),
            surface_elevated: rgb(0xf0f0f2),
            border: rgb(0xe2e2e6),
            text_primary: rgb(0x171717),
            text_secondary: rgb(0x525252),
            text_on_primary: rgb(0xffffff),
            success: rgb(0x16a34a),
            warning: rgb(0xca8a04),
            error: rgb(0xdc2626),
        }
    }

    /// Cor de destaque suave baseada em `primary` para itens ativos e seleção.
    pub fn primary_tint(&self, alpha: f32) -> Hsla {
        let mut color: Hsla = self.primary.into();
        color.a = alpha;
        color
    }

    /// Fundo translúcido para backdrop de overlays modais.
    pub fn backdrop(&self) -> Hsla {
        Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 0.52,
        }
    }

    /// Destaque sutil para hover em botões e linhas da interface.
    pub fn subtle_hover(&self) -> Hsla {
        let mut color: Hsla = self.surface_elevated.into();
        color.a = 0.9;
        color
    }
}
