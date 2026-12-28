
use gpui::{
    AnyElement, Context, SharedString, div, prelude::*, px,
    uniform_list,
};
use rust_dbeaver_core::{
    BottomPanelTab, LogLevel, QueryResultSet, WorkspaceTab,
};

use crate::app_view::{
    PaletteCommand,
    RESULTS_COL_WIDTH, RESULTS_ROW_NUM_WIDTH, RootView, ScrollbarTarget,
};
use crate::assets::{IconName, icon};
use crate::theme::ThemePalette;

impl RootView {
    pub(crate) fn render_results_view(
        &self,
        result: Option<&QueryResultSet>,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(res) = result else {
            return div()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Nenhum resultado na aba ativa. Execute uma consulta SQL com Ctrl+Enter.")
                .into_any_element();
        };

        if res.columns.is_empty() {
            return div()
                .text_xs()
                .text_color(palette.success)
                .child(format!(
                    "Comando executado com sucesso em {} ms · {} linha(s) afetada(s).",
                    res.elapsed_ms,
                    res.rows_affected.unwrap_or(0)
                ))
                .into_any_element();
        }

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(palette.primary)
                    .child(format!(
                        "{} linha(s) · {} ms{}",
                        res.rows.len(),
                        res.elapsed_ms,
                        if res.truncated { " (truncado)" } else { "" }
                    )),
            )
            .child({
                let total_results_width_f32 =
                    RESULTS_ROW_NUM_WIDTH + (res.columns.len() as f32) * RESULTS_COL_WIDTH;
                let total_results_width = px(total_results_width_f32);
                let rows_clone = res.rows.clone();
                let row_count = rows_clone.len();
                let palette_copy = *palette;
                let x_scrollbar = self.render_horizontal_scrollbar(
                    "res-scroll-x",
                    &self.results_x_scroll_handle,
                    total_results_width_f32,
                    ScrollbarTarget::ResultsX,
                    palette,
                    cx,
                );

                div()
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(palette.border)
                    .rounded(px(4.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("sql-results-scroll-x")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_x_scroll()
                            .track_scroll(&self.results_x_scroll_handle)
                            .on_scroll(cx.listener(|_, _, _, cx| {
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .min_w(total_results_width)
                                    .w_full()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .h(px(26.0))
                                            .w_full()
                                            .bg(palette.surface_elevated)
                                            .border_b_1()
                                            .border_color(palette.border)
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(RESULTS_ROW_NUM_WIDTH))
                                                    .flex_shrink_0()
                                                    .px_2()
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child("#"),
                                            )
                                            .children(res.columns.iter().map(|col| {
                                                div()
                                                    .w(px(RESULTS_COL_WIDTH))
                                                    .flex_shrink_0()
                                                    .px_2()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.primary)
                                                            .truncate()
                                                            .child(col.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.text_secondary)
                                                            .child(col.type_name.clone()),
                                                    )
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h(px(90.0))
                                            .w_full()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                uniform_list(
                                                    "sql-results-virtual-list",
                                                    row_count,
                                                    move |range, _, _| {
                                                        range
                                                            .map(|r_idx| {
                                                                let row = &rows_clone[r_idx];
                                                                div()
                                                                    .h(px(24.0))
                                                                    .w_full()
                                                                    .border_b_1()
                                                                    .border_color(
                                                                        palette_copy
                                                                            .surface_elevated,
                                                                    )
                                                                    .bg(if r_idx % 2 == 1 {
                                                                        palette_copy.background
                                                                    } else {
                                                                        palette_copy.surface
                                                                    })
                                                                    .flex()
                                                                    .items_center()
                                                                    .child(
                                                                        div()
                                                                            .w(px(
                                                                                RESULTS_ROW_NUM_WIDTH,
                                                                            ))
                                                                            .flex_shrink_0()
                                                                            .px_2()
                                                                            .text_xs()
                                                                            .text_color(
                                                                                palette_copy
                                                                                    .text_secondary,
                                                                            )
                                                                            .child(format!(
                                                                                "{}",
                                                                                r_idx + 1
                                                                            )),
                                                                    )
                                                                    .children(row.iter().map(
                                                                        |cell| {
                                                                            div()
                                                                                .w(px(
                                                                                    RESULTS_COL_WIDTH,
                                                                                ))
                                                                                .flex_shrink_0()
                                                                                .px_2()
                                                                                .text_xs()
                                                                                .truncate()
                                                                                .text_color(
                                                                                    if cell
                                                                                        .is_null()
                                                                                    {
                                                                                        palette_copy
                                                                                            .warning
                                                                                    } else {
                                                                                        palette_copy
                                                                                            .text_primary
                                                                                    },
                                                                                )
                                                                                .child(
                                                                                    Self::truncate_grid_cell(
                                                                                        &cell.display_text(),
                                                                                        120,
                                                                                    ),
                                                                                )
                                                                        },
                                                                    ))
                                                            })
                                                            .collect()
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                    ),
                            ),
                    )
                    .child(x_scrollbar)
            })
            .into_any_element()
    }

    pub(crate) fn render_bottom_panel(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let height = self.state.settings.layout.bottom_panel_height;
        let active_tab = self.state.settings.layout.active_bottom_tab;
        let tabs = [
            (BottomPanelTab::Results, IconName::Table),
            (BottomPanelTab::Logs, IconName::TerminalBox),
            (BottomPanelTab::Messages, IconName::Message),
            (BottomPanelTab::History, IconName::History),
        ];
        let active_result = match self.state.active_tab_ref() {
            Some(WorkspaceTab::SqlEditor { last_result, .. }) => last_result.as_ref(),
            _ => None,
        };

        div()
            .h(px(height))
            .w_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.0))
                    .px_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h_full()
                            .gap_1()
                            .children(tabs.iter().map(|(tab, tab_icon)| {
                                let selected = *tab == active_tab;
                                let tab_value = *tab;
                                div()
                                    .id(SharedString::from(format!("bp-{}", tab.label())))
                                    .h_full()
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .cursor_pointer()
                                    .when(selected, |s| {
                                        s.border_b_2().border_color(palette.primary)
                                    })
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.select_bottom_tab(tab_value);
                                        this.persist_settings();
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        *tab_icon,
                                        13.0,
                                        if selected {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(if selected {
                                                palette.text_primary
                                            } else {
                                                palette.text_secondary
                                            })
                                            .child(tab.label()),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(active_tab == BottomPanelTab::Logs, |s| {
                                s.child(
                                    div()
                                        .id("bp-clear-logs")
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(palette.surface_elevated))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.execute_command(PaletteCommand::ClearLogs, cx);
                                        }))
                                        .child(icon(
                                            IconName::DeleteBin,
                                            12.0,
                                            palette.text_secondary,
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child("Limpar"),
                                        ),
                                )
                            })
                            .when(active_tab == BottomPanelTab::History, |s| {
                                s.child(
                                    div()
                                        .id("bp-clear-history")
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(palette.surface_elevated))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state.clear_query_history();
                                            this.persist_history();
                                            cx.notify();
                                        }))
                                        .child(icon(
                                            IconName::DeleteBin,
                                            12.0,
                                            palette.text_secondary,
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child("Limpar"),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("bp-close")
                                    .p(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_command(PaletteCommand::ToggleBottomPanel, cx);
                                    }))
                                    .child(icon(IconName::Close, 13.0, palette.text_secondary)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("bottom-panel-scroll")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .when(active_tab != BottomPanelTab::Results, |s| {
                        s.overflow_y_scroll()
                    })
                    .when(active_tab == BottomPanelTab::Results, |s| {
                        s.overflow_hidden()
                    })
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(match active_tab {
                        BottomPanelTab::Results => {
                            self.render_results_view(active_result, palette, cx)
                        }
                        BottomPanelTab::Messages => {
                            if self.state.messages.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Sem mensagens do servidor ainda.")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(self.state.messages.iter().rev().map(|m| {
                                        div()
                                            .text_xs()
                                            .text_color(if m.is_error {
                                                palette.error
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(format!("#{} · {}", m.sequence, m.text))
                                    }))
                                    .into_any_element()
                            }
                        }
                        BottomPanelTab::History => {
                            if self.state.query_history.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Nenhuma consulta executada ainda.")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(self.state.query_history.iter().enumerate().map(
                                        |(idx, entry)| {
                                            let sql_copy = entry.sql.clone();
                                            let conn_id = entry.connection_id;
                                            let preview: String = entry
                                                .sql
                                                .replace('\n', " ")
                                                .chars()
                                                .take(90)
                                                .collect();
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .px_2()
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .bg(palette.background)
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .child(
                                                            div()
                                                                .text_color(if entry.success {
                                                                    palette.success
                                                                } else {
                                                                    palette.error
                                                                })
                                                                .child(if entry.success {
                                                                    "OK"
                                                                } else {
                                                                    "ERRO"
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_color(palette.primary)
                                                                .child(
                                                                    entry.connection_name.clone(),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_color(palette.text_secondary)
                                                                .child(format!(
                                                                    "{} ms · {} lin.",
                                                                    entry.elapsed_ms,
                                                                    entry.row_count
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_color(palette.text_primary)
                                                                .truncate()
                                                                .child(preview),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "hist-open-{idx}"
                                                        )))
                                                        .px_2()
                                                        .py(px(2.0))
                                                        .rounded(px(3.0))
                                                        .border_1()
                                                        .border_color(palette.border)
                                                        .cursor_pointer()
                                                        .hover(|h| h.border_color(palette.primary))
                                                        .text_xs()
                                                        .text_color(palette.text_primary)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.state
                                                                    .open_sql_tab_with_content(
                                                                        "Histórico.sql".into(),
                                                                        sql_copy.clone(),
                                                                        conn_id,
                                                                    );
                                                                this.editor_focused = true;
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child("Abrir"),
                                                )
                                        },
                                    ))
                                    .into_any_element()
                            }
                        }
                        BottomPanelTab::Logs => div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(self.state.logs.iter().map(|entry| {
                                let level_color = match entry.level {
                                    LogLevel::Info => palette.success,
                                    LogLevel::Warning => palette.warning,
                                    LogLevel::Error => palette.error,
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(palette.text_secondary)
                                            .child(format!("#{}", entry.sequence)),
                                    )
                                    .child(div().text_color(level_color).child(entry.level.label()))
                                    .child(
                                        div()
                                            .text_color(palette.primary)
                                            .child(format!("[{}]", entry.source)),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.text_primary)
                                            .child(entry.message.clone()),
                                    )
                            }))
                            .into_any_element(),
                    }),
            )
    }

}
