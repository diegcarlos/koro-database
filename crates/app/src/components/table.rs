#![allow(dead_code)]
use gpui::{SharedString, Stateful, div, prelude::*, px};

use crate::theme::ThemePalette;

/// Container externo padrão para tabelas e grids de dados.
pub fn data_table_container(palette: &ThemePalette) -> gpui::Div {
    div()
        .flex_1()
        .min_h_0()
        .rounded(px(6.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.background)
        .overflow_hidden()
        .flex()
        .flex_col()
}

/// Linha de cabeçalho padrão de tabela.
pub fn table_header_row(palette: &ThemePalette) -> gpui::Div {
    div()
        .h(px(28.0))
        .w_full()
        .bg(palette.surface_elevated)
        .border_b_1()
        .border_color(palette.border)
        .flex()
        .items_center()
}

/// Linha de dados com zebra striping, destaque de seleção e hover.
pub fn table_data_row(
    id: impl Into<SharedString>,
    striped: bool,
    selected: bool,
    palette: &ThemePalette,
) -> Stateful<gpui::Div> {
    let hover_bg = palette.surface_elevated;
    div()
        .id(id.into())
        .h(px(26.0))
        .w_full()
        .border_b_1()
        .border_color(palette.border)
        .bg(if selected {
            palette.primary_tint(0.14)
        } else if striped {
            gpui::Hsla::from(palette.surface)
        } else {
            gpui::Hsla::from(palette.background)
        })
        .hover(move |h| h.bg(hover_bg))
        .flex()
        .items_center()
}

/// Célula de numeração de linha à esquerda da tabela.
pub fn table_row_num_cell(width: f32, row_num: usize, palette: &ThemePalette) -> gpui::Div {
    div()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .px_2()
        .border_r_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .flex()
        .items_center()
        .justify_end()
        .text_xs()
        .text_color(palette.text_secondary)
        .child(row_num.to_string())
}

/// Célula de dado padrão com truncamento e estilo diferenciado para `NULL`.
pub fn table_cell(
    width: f32,
    text: impl Into<SharedString>,
    is_null: bool,
    palette: &ThemePalette,
) -> gpui::Div {
    div()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .px_2()
        .border_r_1()
        .border_color(palette.border)
        .flex()
        .items_center()
        .text_xs()
        .text_color(if is_null {
            palette.text_secondary
        } else {
            palette.text_primary
        })
        .child(div().w_full().truncate().child(text.into()))
}
