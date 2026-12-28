use gpui::{SharedString, Stateful, div, prelude::*, px};

use crate::assets::{IconName, icon};
use crate::theme::ThemePalette;

/// Botão primário padrão (fundo laranja de destaque).
pub fn primary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let primary_hover = palette.primary_hover;
    div()
        .id(id.into())
        .px_3()
        .py(px(6.0))
        .rounded(px(4.0))
        .bg(palette.primary)
        .hover(move |h| h.bg(primary_hover))
        .cursor_pointer()
        .text_xs()
        .text_color(palette.text_on_primary)
        .flex()
        .items_center()
        .gap_1()
        .child(label.into())
}

/// Botão secundário padrão (borda neutra sobre superfície).
pub fn secondary_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let bg_hover = palette.background;
    div()
        .id(id.into())
        .px_3()
        .py(px(6.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .hover(move |h| h.bg(bg_hover))
        .cursor_pointer()
        .text_xs()
        .text_color(palette.text_primary)
        .flex()
        .items_center()
        .gap_1()
        .child(label.into())
}

#[allow(dead_code)]
/// Botão de ação destrutiva (cor de erro).
pub fn danger_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let hover_bg = palette.primary_tint(0.16);
    div()
        .id(id.into())
        .px_3()
        .py(px(6.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(palette.error)
        .bg(palette.surface)
        .hover(move |h| h.bg(hover_bg))
        .cursor_pointer()
        .text_xs()
        .text_color(palette.error)
        .flex()
        .items_center()
        .gap_1()
        .child(label.into())
}

#[allow(dead_code)]
/// Botão compacto apenas com ícone e hover padronizado.
pub fn icon_button(
    id: impl Into<SharedString>,
    icon_name: IconName,
    size: f32,
    color: gpui::Rgba,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let hover_bg = palette.surface_elevated;
    div()
        .id(id.into())
        .p(px(2.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .hover(move |h| h.bg(hover_bg))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(icon_name, size, color))
}
