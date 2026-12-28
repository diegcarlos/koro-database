#![allow(dead_code)]
use gpui::{SharedString, Stateful, div, prelude::*, px};

use crate::theme::ThemePalette;

/// Barra horizontal padrão para abas.
pub fn tab_strip(id: impl Into<SharedString>, palette: &ThemePalette) -> Stateful<gpui::Div> {
    div()
        .id(id.into())
        .h(px(32.0))
        .w_full()
        .bg(palette.surface)
        .border_b_1()
        .border_color(palette.border)
        .px_2()
        .flex()
        .items_center()
        .gap_1()
}

/// Item de aba com destaque laranja inferior quando ativo.
pub fn tab_item(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let hover_bg = palette.surface_elevated;
    div()
        .id(id.into())
        .h(px(26.0))
        .px_2()
        .rounded(px(4.0))
        .border_1()
        .border_color(if active {
            palette.primary
        } else {
            palette.border
        })
        .bg(if active {
            palette.background
        } else {
            palette.surface
        })
        .hover(move |h| h.bg(hover_bg))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(if active {
            palette.text_primary
        } else {
            palette.text_secondary
        })
        .child(label.into())
}

/// Sub-aba compacta em estilo pílula para painéis e ferramentas internas.
pub fn subtab_pill(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let hover_bg = palette.surface_elevated;
    div()
        .id(id.into())
        .px_2()
        .py(px(3.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(if active {
            palette.primary
        } else {
            palette.border
        })
        .bg(if active {
            palette.primary_tint(0.16)
        } else {
            gpui::Hsla::from(palette.surface)
        })
        .hover(move |h| h.bg(hover_bg))
        .cursor_pointer()
        .text_xs()
        .text_color(if active {
            palette.primary
        } else {
            palette.text_secondary
        })
        .child(label.into())
}
