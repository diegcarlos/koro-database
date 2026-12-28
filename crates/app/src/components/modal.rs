use gpui::{SharedString, Stateful, div, prelude::*, px};

use crate::assets::{IconName, icon};
use crate::theme::ThemePalette;

/// Backdrop modal centralizado cobrindo toda a janela.
pub fn modal_backdrop(id: impl Into<SharedString>, palette: &ThemePalette) -> Stateful<gpui::Div> {
    div()
        .id(id.into())
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .bg(palette.backdrop())
        .flex()
        .items_center()
        .justify_center()
}

/// Cabeçalho padrão de modal com ícone, título e subtítulo opcional à direita.
pub fn modal_header(
    icon_name: IconName,
    icon_color: gpui::Rgba,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    palette: &ThemePalette,
) -> gpui::Div {
    div()
        .h(px(42.0))
        .px_4()
        .border_b_1()
        .border_color(palette.border)
        .bg(palette.surface_elevated)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon(icon_name, 15.0, icon_color))
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child(title.into()),
                ),
        )
        .when_some(subtitle, |s, sub| {
            s.child(
                div()
                    .text_xs()
                    .text_color(palette.text_secondary)
                    .child(sub),
            )
        })
}

/// Rodapé padrão de modal alinhado à direita.
pub fn modal_footer(palette: &ThemePalette) -> gpui::Div {
    div()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(palette.border)
        .bg(palette.surface_elevated)
        .flex()
        .items_center()
        .justify_end()
        .gap_2()
}
