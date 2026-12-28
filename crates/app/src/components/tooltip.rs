use gpui::{AnyView, App, Context, SharedString, Window, div, prelude::*, px};

use crate::theme::ThemePalette;

/// Tooltip reutilizável com título e descrição para ações e ícones da interface.
pub struct ActionTooltip {
    pub title: SharedString,
    pub description: SharedString,
    pub palette: ThemePalette,
}

impl Render for ActionTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(270.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(self.palette.border)
            .bg(self.palette.surface_elevated)
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(self.palette.text_primary)
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(self.palette.text_secondary)
                    .child(self.description.clone()),
            )
    }
}

/// Constrói um closure de tooltip para elementos interativos do GPUI.
pub fn action_tooltip(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    palette: &ThemePalette,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let title = title.into();
    let description = description.into();
    let palette = *palette;
    move |_, cx| {
        cx.new(|_| ActionTooltip {
            title: title.clone(),
            description: description.clone(),
            palette,
        })
        .into()
    }
}
