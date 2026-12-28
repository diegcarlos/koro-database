use gpui::{SharedString, Stateful, div, prelude::*, px};

use crate::assets::{IconName, icon};
use crate::theme::ThemePalette;

#[allow(dead_code)]
/// Campo de entrada de texto em linha única com suporte a estado focado e placeholder.
pub fn text_input_box(
    id: impl Into<SharedString>,
    value: impl Into<String>,
    placeholder: impl Into<String>,
    focused: bool,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let value = value.into();
    let placeholder = placeholder.into();
    let is_empty = value.is_empty();

    div()
        .id(id.into())
        .h(px(26.0))
        .px_2()
        .rounded(px(4.0))
        .border_1()
        .border_color(if focused {
            palette.primary
        } else {
            palette.border
        })
        .bg(palette.background)
        .cursor_text()
        .flex()
        .items_center()
        .child(
            div()
                .w_full()
                .text_xs()
                .truncate()
                .text_color(if is_empty {
                    palette.text_secondary
                } else {
                    palette.text_primary
                })
                .child(if is_empty { placeholder } else { value }),
        )
}

/// Campo de busca compacto com ícone de lupa integrado.
pub fn search_input_box(
    id: impl Into<SharedString>,
    value: impl Into<String>,
    placeholder: impl Into<String>,
    focused: bool,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let value = value.into();
    let placeholder = placeholder.into();
    let is_empty = value.is_empty();

    div()
        .id(id.into())
        .flex_1()
        .h(px(26.0))
        .px_2()
        .rounded(px(4.0))
        .border_1()
        .border_color(if focused {
            palette.primary
        } else {
            palette.border
        })
        .bg(palette.background)
        .cursor_text()
        .flex()
        .items_center()
        .gap_1()
        .child(icon(IconName::Search, 12.0, palette.text_secondary))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .truncate()
                .text_color(if is_empty {
                    palette.text_secondary
                } else {
                    palette.text_primary
                })
                .child(if is_empty { placeholder } else { value }),
        )
}

#[allow(dead_code)]
/// Campo de formulário composto por rótulo superior e caixa de texto.
pub fn labeled_input_field(
    label: impl Into<SharedString>,
    id: impl Into<SharedString>,
    value: impl Into<String>,
    placeholder: impl Into<String>,
    focused: bool,
    palette: &ThemePalette,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(palette.text_secondary)
                .child(label.into()),
        )
        .child(text_input_box(id, value, placeholder, focused, palette))
}
