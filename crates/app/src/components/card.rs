use gpui::{SharedString, Stateful, div, prelude::*, px};

use crate::theme::ThemePalette;

/// Card padrão de superfície com borda e espaçamento interno.
pub fn surface_card(palette: &ThemePalette) -> gpui::Div {
    div()
        .p_3()
        .rounded(px(6.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.background)
        .flex()
        .flex_col()
        .gap_2()
}

#[allow(dead_code)]
/// Card interativo com destaque de borda quando ativo/selecionado.
pub fn interactive_card(
    id: impl Into<SharedString>,
    active: bool,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let hover_bg = palette.surface_elevated;
    div()
        .id(id.into())
        .w_full()
        .overflow_hidden()
        .rounded(px(6.0))
        .border_1()
        .border_color(if active {
            palette.primary
        } else {
            palette.border
        })
        .bg(palette.background)
        .hover(move |h| h.bg(hover_bg))
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
}

#[allow(dead_code)]
/// Card de seção com cabeçalho (título + subtítulo opcional).
pub fn section_card(
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    palette: &ThemePalette,
) -> gpui::Div {
    surface_card(palette).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(palette.text_primary)
                    .child(title.into()),
            )
            .when_some(subtitle, |s, sub| {
                s.child(
                    div()
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .child(sub),
                )
            }),
    )
}
