use gpui::{Context, MouseButton, SharedString, Window, WindowControlArea, div, prelude::*, px};
use rust_dbeaver_core::{ThemeMode, WorkspaceTab};

use crate::app_view::{
    MenuEntry, MenuEntryAction, MenuKind, PaletteCommand, ResizeState, ResizeTarget, RootView,
};
use crate::assets::{IconName, brand_icon, brand_logo, icon};
use crate::theme::ThemePalette;

impl RootView {
    pub(crate) fn menu_entries(menu: MenuKind) -> Vec<MenuEntry> {
        match menu {
            MenuKind::Arquivo => vec![
                MenuEntry {
                    label: "Nova Conexão...",
                    shortcut: "",
                    icon_name: IconName::Database,
                    kind: MenuEntryAction::Command(PaletteCommand::NewConnection),
                },
                MenuEntry {
                    label: "Nova aba SQL",
                    shortcut: "Ctrl+T",
                    icon_name: IconName::FileCode,
                    kind: MenuEntryAction::Command(PaletteCommand::NewSqlTab),
                },
                MenuEntry {
                    label: "Salvar script SQL",
                    shortcut: "Ctrl+S",
                    icon_name: IconName::Save,
                    kind: MenuEntryAction::Command(PaletteCommand::SaveSqlScript),
                },
                MenuEntry {
                    label: "Fechar aba ativa",
                    shortcut: "Ctrl+W",
                    icon_name: IconName::Close,
                    kind: MenuEntryAction::Command(PaletteCommand::CloseActiveTab),
                },
                MenuEntry {
                    label: "Sair",
                    shortcut: "Ctrl+Q",
                    icon_name: IconName::Stop,
                    kind: MenuEntryAction::Command(PaletteCommand::Quit),
                },
            ],
            MenuKind::Exibir => vec![
                MenuEntry {
                    label: "Alternar Database Navigator",
                    shortcut: "Ctrl+B",
                    icon_name: IconName::LayoutLeft,
                    kind: MenuEntryAction::Command(PaletteCommand::ToggleSidebar),
                },
                MenuEntry {
                    label: "Alternar Painel Inferior",
                    shortcut: "Ctrl+J",
                    icon_name: IconName::LayoutBottom,
                    kind: MenuEntryAction::Command(PaletteCommand::ToggleBottomPanel),
                },
                MenuEntry {
                    label: "Alternar Tema Claro/Escuro",
                    shortcut: "Ctrl+Shift+T",
                    icon_name: IconName::Sun,
                    kind: MenuEntryAction::Command(PaletteCommand::ToggleTheme),
                },
                MenuEntry {
                    label: "Command Palette",
                    shortcut: "Ctrl+Shift+P",
                    icon_name: IconName::Command,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenCommandPalette),
                },
            ],
            MenuKind::BancoDeDados => vec![
                MenuEntry {
                    label: "Nova Conexão PostgreSQL...",
                    shortcut: "",
                    icon_name: IconName::Database,
                    kind: MenuEntryAction::Command(PaletteCommand::NewConnection),
                },
                MenuEntry {
                    label: "Executar Instrução SQL",
                    shortcut: "Ctrl+Enter",
                    icon_name: IconName::Play,
                    kind: MenuEntryAction::Command(PaletteCommand::RunCurrentStatement),
                },
                MenuEntry {
                    label: "Executar Script Completo",
                    shortcut: "Ctrl+Shift+Enter",
                    icon_name: IconName::Play,
                    kind: MenuEntryAction::Command(PaletteCommand::RunFullScript),
                },
                MenuEntry {
                    label: "Formatar SQL",
                    shortcut: "Ctrl+Shift+F",
                    icon_name: IconName::Magic,
                    kind: MenuEntryAction::Command(PaletteCommand::FormatSql),
                },
                MenuEntry {
                    label: "Nova Tabela (Editor DDL)",
                    shortcut: "",
                    icon_name: IconName::Table,
                    kind: MenuEntryAction::Command(PaletteCommand::NewTableStructure),
                },
            ],
            MenuKind::Ferramentas => vec![
                MenuEntry {
                    label: "Ver Resultados",
                    shortcut: "",
                    icon_name: IconName::Table,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowResults),
                },
                MenuEntry {
                    label: "Ver Histórico (Query Manager)",
                    shortcut: "",
                    icon_name: IconName::History,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowHistory),
                },
                MenuEntry {
                    label: "Ver Logs",
                    shortcut: "",
                    icon_name: IconName::TerminalBox,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowLogs),
                },
                MenuEntry {
                    label: "Ver Mensagens",
                    shortcut: "",
                    icon_name: IconName::Message,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowMessages),
                },
                MenuEntry {
                    label: "Limpar Logs",
                    shortcut: "",
                    icon_name: IconName::DeleteBin,
                    kind: MenuEntryAction::Command(PaletteCommand::ClearLogs),
                },
                MenuEntry {
                    label: "Execution Plan (EXPLAIN)",
                    shortcut: "",
                    icon_name: IconName::Flashlight,
                    kind: MenuEntryAction::Command(PaletteCommand::ExplainCurrentSql),
                },
                MenuEntry {
                    label: "Monitoramento (Sessões / Locks)",
                    shortcut: "",
                    icon_name: IconName::TerminalBox,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenMonitoring),
                },
                MenuEntry {
                    label: "ER Diagram do Schema",
                    shortcut: "",
                    icon_name: IconName::LayoutLeft,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenErDiagram),
                },
                MenuEntry {
                    label: "Data Transfer (Import / Export)",
                    shortcut: "",
                    icon_name: IconName::Refresh,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenDataTransfer),
                },
                MenuEntry {
                    label: "Usuários, Roles e Grants",
                    shortcut: "",
                    icon_name: IconName::User,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenUserManager),
                },
            ],
            MenuKind::Ajuda => vec![
                MenuEntry {
                    label: "Verificar Atualizações...",
                    shortcut: "",
                    icon_name: IconName::Refresh,
                    kind: MenuEntryAction::Command(PaletteCommand::CheckUpdates),
                },
                MenuEntry {
                    label: "Preferências",
                    shortcut: "Ctrl+,",
                    icon_name: IconName::Settings,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenPreferences),
                },
            ],
        }
    }

    pub(crate) fn render_menu_bar(
        &self,
        window: &Window,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_maximized = window.is_maximized();
        div()
            .h(px(34.0))
            .w_full()
            .bg(palette.surface)
            .border_b_1()
            .border_color(palette.border)
            .pl_3()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pr_2()
                            .child(brand_icon(18.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("KORO"),
                            ),
                    )
                    .children(MenuKind::ALL.iter().copied().map(|menu| {
                        let is_open = self.open_menu == Some(menu);
                        div()
                            .id(SharedString::from(format!("menu-{}", menu.label())))
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(if is_open {
                                palette.text_on_primary
                            } else {
                                palette.text_primary
                            })
                            .when(is_open, |s| s.bg(palette.primary))
                            .when(!is_open, |s| s.hover(|h| h.bg(palette.surface_elevated)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.filter_focused = false;
                                this.open_menu = if this.open_menu == Some(menu) {
                                    None
                                } else {
                                    Some(menu)
                                };
                                this.command_palette_open = false;
                                cx.notify();
                            }))
                            .child(menu.label())
                    })),
            )
            // Área central arrastável (Client-Side Decorations)
            .child(
                div()
                    .id("titlebar-drag")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |ev, window, _| {
                        if ev.click_count >= 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    }),
            )
            // Controles próprios da janela: Minimizar, Maximizar/Restaurar e Fechar
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("win-btn-min")
                            .w(px(36.0))
                            .h_full()
                            .window_control_area(WindowControlArea::Min)
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.surface_elevated))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(|_, window, _| {
                                window.minimize_window();
                            })
                            .child(div().w(px(10.0)).h(px(1.5)).bg(palette.text_secondary)),
                    )
                    .child(
                        div()
                            .id("win-btn-max")
                            .w(px(36.0))
                            .h_full()
                            .window_control_area(WindowControlArea::Max)
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.surface_elevated))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(|_, window, _| {
                                window.zoom_window();
                            })
                            .child(if is_maximized {
                                div()
                                    .relative()
                                    .w(px(11.0))
                                    .h(px(11.0))
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .right_0()
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .border_1()
                                            .border_color(palette.text_secondary),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .left_0()
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .bg(palette.surface)
                                            .border_1()
                                            .border_color(palette.text_secondary),
                                    )
                            } else {
                                div()
                                    .w(px(10.0))
                                    .h(px(10.0))
                                    .border_1()
                                    .border_color(palette.text_secondary)
                            }),
                    )
                    .child(
                        div()
                            .id("win-btn-close")
                            .w(px(40.0))
                            .h_full()
                            .window_control_area(WindowControlArea::Close)
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.error))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.persist_session();
                                cx.quit();
                            }))
                            .child(icon(IconName::Close, 14.0, palette.text_secondary)),
                    ),
            )
    }

    pub(crate) fn render_toolbar(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_dark = self.state.settings.theme == ThemeMode::Dark;
        let sidebar_on = self.state.settings.layout.sidebar_visible;
        let bottom_on = self.state.settings.layout.bottom_panel_visible;

        div()
            .h(px(40.0))
            .w_full()
            .bg(palette.surface_elevated)
            .border_b_1()
            .border_color(palette.border)
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("tb-new-conn")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .bg(palette.primary)
                            .hover(|h| h.bg(palette.primary_hover))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::NewConnection, cx);
                            }))
                            .child(icon(IconName::Plug, 14.0, palette.text_on_primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .child("Nova Conexão"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-new-sql")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.primary))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::NewSqlTab, cx);
                            }))
                            .child(icon(IconName::Add, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Novo SQL"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-run-sql")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.success))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::RunCurrentStatement, cx);
                            }))
                            .child(icon(IconName::Play, 13.0, palette.success))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Executar"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-toggle-sidebar")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if sidebar_on {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if sidebar_on {
                                palette.primary_tint(0.14).into()
                            } else {
                                palette.surface
                            })
                            .hover(|h| h.bg(palette.subtle_hover()))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleSidebar, cx);
                            }))
                            .child(icon(
                                IconName::LayoutLeft,
                                14.0,
                                if sidebar_on {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Navigator"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-toggle-bottom")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if bottom_on {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if bottom_on {
                                palette.primary_tint(0.14).into()
                            } else {
                                palette.surface
                            })
                            .hover(|h| h.bg(palette.subtle_hover()))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleBottomPanel, cx);
                            }))
                            .child(icon(
                                IconName::LayoutBottom,
                                14.0,
                                if bottom_on {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Painel"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("tb-command-palette")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.primary))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_menu = None;
                                this.filter_focused = false;
                                this.command_palette_open = !this.command_palette_open;
                                cx.notify();
                            }))
                            .child(icon(IconName::Search, 13.0, palette.text_secondary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Comandos"),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .rounded(px(3.0))
                                    .bg(palette.surface_elevated)
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Ctrl+Shift+P"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-theme")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.primary))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleTheme, cx);
                            }))
                            .child(icon(
                                if is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                },
                                14.0,
                                palette.primary,
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(if is_dark { "Claro" } else { "Escuro" }),
                            ),
                    ),
            )
    }

    pub(crate) fn render_sidebar_handle(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("resize-sidebar")
            .w(px(4.0))
            .h_full()
            .flex_shrink_0()
            .bg(palette.border)
            .hover(|h| h.bg(palette.primary))
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.resize = Some(ResizeState {
                        target: ResizeTarget::Sidebar,
                        start_pos: event.position.x.into(),
                        start_size: this.state.settings.layout.sidebar_width,
                    });
                    cx.notify();
                }),
            )
    }

    pub(crate) fn render_tabs_bar(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .h(px(34.0))
            .w_full()
            .bg(palette.surface)
            .border_b_1()
            .border_color(palette.border)
            .flex()
            .items_center()
            .justify_between()
            .child(div().flex().items_center().h_full().children(
                self.state.tabs.iter().enumerate().map(|(idx, tab)| {
                    let is_active = idx == self.state.active_tab;
                    let title = match tab {
                        WorkspaceTab::SqlEditor {
                            title, dirty: true, ..
                        } => {
                            format!("{title} *")
                        }
                        WorkspaceTab::TableData { title, pending, .. } if !pending.is_empty() => {
                            format!("{title} *")
                        }
                        other => other.title().to_string(),
                    };
                    let tab_icon = match tab {
                        WorkspaceTab::Welcome => IconName::Database,
                        WorkspaceTab::SqlEditor { .. } => IconName::FileCode,
                        WorkspaceTab::TableData { .. } => IconName::Table,
                        WorkspaceTab::TableStructure { .. } => IconName::Edit,
                        WorkspaceTab::ExecutionPlan { .. } => IconName::Flashlight,
                        WorkspaceTab::Monitoring { .. } => IconName::TerminalBox,
                        WorkspaceTab::ErDiagram { .. } => IconName::LayoutLeft,
                        WorkspaceTab::DataTransfer { .. } => IconName::Refresh,
                        WorkspaceTab::UserManager { .. } => IconName::User,
                        WorkspaceTab::Preferences => IconName::Settings,
                    };
                    div()
                        .id(SharedString::from(format!("ws-tab-{idx}")))
                        .h_full()
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .border_r_1()
                        .border_color(palette.border)
                        .when(is_active, |s| {
                            s.bg(palette.background)
                                .border_t_2()
                                .border_color(palette.primary)
                        })
                        .when(!is_active, |s| s.hover(|h| h.bg(palette.surface_elevated)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.select_tab(idx);
                            this.editor_focused = matches!(
                                this.state.active_tab_ref(),
                                Some(WorkspaceTab::SqlEditor { .. })
                            );
                            this.autocomplete_items.clear();
                            cx.notify();
                        }))
                        .child(icon(
                            tab_icon,
                            13.0,
                            if is_active {
                                palette.primary
                            } else {
                                palette.text_secondary
                            },
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if is_active {
                                    palette.text_primary
                                } else {
                                    palette.text_secondary
                                })
                                .child(title),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("ws-tab-close-{idx}")))
                                .p(px(2.0))
                                .rounded(px(3.0))
                                .hover(|h| h.bg(palette.surface_elevated))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.state.close_tab(idx);
                                    this.autocomplete_items.clear();
                                    cx.notify();
                                }))
                                .child(icon(IconName::Close, 12.0, palette.text_secondary)),
                        )
                }),
            ))
            .child(
                div()
                    .id("ws-tab-add")
                    .mr_2()
                    .p_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|h| h.bg(palette.surface_elevated))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.execute_command(PaletteCommand::NewSqlTab, cx);
                    }))
                    .child(icon(IconName::Add, 14.0, palette.text_secondary)),
            )
    }

    pub(crate) fn render_welcome_content(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shortcuts = [
            ("Ctrl+Shift+P", "Abrir Command Palette"),
            ("Ctrl+T", "Nova aba SQL"),
            ("Ctrl+W", "Fechar aba ativa"),
            ("Ctrl+Enter", "Executar instrução SQL atual"),
            ("Ctrl+Shift+Enter", "Executar script SQL completo"),
            ("Ctrl+Shift+F", "Formatar SQL"),
            ("Ctrl+/", "Comentar/descomentar linha SQL"),
            ("Ctrl+Space", "Autocomplete SQL"),
            ("Ctrl+S", "Salvar script SQL"),
            ("Ctrl+B", "Alternar Database Navigator"),
            ("Ctrl+J", "Alternar Painel Inferior"),
            ("Ctrl+Shift+T", "Alternar Tema Claro/Escuro"),
        ];

        div()
            .id("welcome-scroll")
            .flex_1()
            .w_full()
            .bg(palette.background)
            .p_6()
            .flex()
            .flex_col()
            .gap_5()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(brand_logo(56.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child("KORO - Database Studio"),
                            )
                            .child(div().text_xs().text_color(palette.text_secondary).child(
                                format!(
                                    "· {} conexão(ões) · {} ativa(s) · {} consulta(s) no histórico",
                                    self.state.connections.len(),
                                    self.state.connected_ids.len(),
                                    self.state.query_history.len(),
                                ),
                            )),
                    ),
            )
            .child(
                div().flex().gap_3().child(
                    div()
                        .flex_1()
                        .p_4()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.primary)
                                .child("AÇÕES RÁPIDAS"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    div()
                                        .id("welcome-new-conn")
                                        .px_3()
                                        .py_1()
                                        .rounded(px(5.0))
                                        .bg(palette.primary)
                                        .hover(|h| h.bg(palette.primary_hover))
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_new_connection_dialog(cx);
                                        }))
                                        .child("Nova Conexão PostgreSQL"),
                                )
                                .child(
                                    div()
                                        .id("welcome-new-sql")
                                        .px_3()
                                        .py_1()
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(palette.border)
                                        .bg(palette.surface_elevated)
                                        .hover(|h| h.border_color(palette.primary))
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.execute_command(PaletteCommand::NewSqlTab, cx);
                                        }))
                                        .child("Abrir Editor SQL"),
                                ),
                        ),
                ),
            )
            .child(
                div()
                    .p_4()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.primary)
                            .child("ATALHOS DE TECLADO"),
                    )
                    .children(shortcuts.iter().map(|(key, desc)| {
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(px(2.0))
                            .border_b_1()
                            .border_color(palette.surface_elevated)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(*desc),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(palette.surface_elevated)
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(*key),
                            )
                    })),
            )
    }

    pub(crate) fn render_bottom_handle(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("resize-bottom")
            .h(px(4.0))
            .w_full()
            .flex_shrink_0()
            .bg(palette.border)
            .hover(|h| h.bg(palette.primary))
            .cursor_row_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.resize = Some(ResizeState {
                        target: ResizeTarget::BottomPanel,
                        start_pos: event.position.y.into(),
                        start_size: this.state.settings.layout.bottom_panel_height,
                    });
                    cx.notify();
                }),
            )
    }

    pub(crate) fn render_status_bar(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_title = self
            .state
            .active_tab_ref()
            .map(|t| t.title().to_string())
            .unwrap_or_default();

        div()
            .h(px(24.0))
            .w_full()
            .bg(palette.surface_elevated)
            .border_t_1()
            .border_color(palette.border)
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .text_xs()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_color(palette.text_primary).child(active_title))
                    .child(div().text_color(palette.text_secondary).child(format!(
                        "{} conexão(ões) ativa(s)",
                        self.state.connected_ids.len()
                    )))
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .child(self.persistence_status.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when_some(self.available_update.clone(), |s, release| {
                        s.child(
                            div()
                                .id("status-update-available")
                                .px_2()
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(palette.primary_tint(0.18))
                                .cursor_pointer()
                                .text_color(palette.primary)
                                .hover(|h| h.bg(palette.primary_tint(0.28)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.execute_command(PaletteCommand::CheckUpdates, cx);
                                }))
                                .child(format!("Atualização {}", release.tag_name)),
                        )
                    })
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .child("Ctrl+Shift+P: Comandos"),
                    )
                    .child(
                        div()
                            .id("status-theme")
                            .cursor_pointer()
                            .text_color(palette.primary)
                            .hover(|h| h.text_color(palette.primary_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleTheme, cx);
                            }))
                            .child(format!("Tema: {}", self.state.settings.theme.label())),
                    ),
            )
    }

    pub(crate) fn render_open_menu_overlay(
        &self,
        menu: MenuKind,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entries = Self::menu_entries(menu);

        div()
            .absolute()
            .top(px(28.0))
            .left_0()
            .right_0()
            .bottom_0()
            .id("menu-backdrop")
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(menu.offset_x()))
                    .w(px(285.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface_elevated)
                    .p_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(entries.into_iter().enumerate().map(|(idx, entry)| {
                        let action = entry.kind;
                        div()
                            .id(SharedString::from(format!("menu-item-{idx}")))
                            .px_2()
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.primary_tint(0.16)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                match action {
                                    MenuEntryAction::Command(cmd) => this.execute_command(cmd, cx),
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(entry.icon_name, 14.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child(entry.label),
                                    ),
                            )
                            .when(!entry.shortcut.is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(entry.shortcut),
                                )
                            })
                    })),
            )
    }

    pub(crate) fn render_command_palette(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let commands = [
            (
                "Nova Conexão",
                "",
                IconName::Plug,
                PaletteCommand::NewConnection,
            ),
            (
                "Nova aba SQL",
                "Ctrl+T",
                IconName::FileCode,
                PaletteCommand::NewSqlTab,
            ),
            (
                "Executar Instrução SQL",
                "Ctrl+Enter",
                IconName::Play,
                PaletteCommand::RunCurrentStatement,
            ),
            (
                "Executar Script Completo",
                "Ctrl+Shift+Enter",
                IconName::Play,
                PaletteCommand::RunFullScript,
            ),
            (
                "Formatar SQL",
                "Ctrl+Shift+F",
                IconName::Magic,
                PaletteCommand::FormatSql,
            ),
            (
                "Salvar Script SQL",
                "Ctrl+S",
                IconName::Save,
                PaletteCommand::SaveSqlScript,
            ),
            (
                "Fechar aba ativa",
                "Ctrl+W",
                IconName::Close,
                PaletteCommand::CloseActiveTab,
            ),
            (
                "Alternar Database Navigator",
                "Ctrl+B",
                IconName::LayoutLeft,
                PaletteCommand::ToggleSidebar,
            ),
            (
                "Alternar Painel Inferior",
                "Ctrl+J",
                IconName::LayoutBottom,
                PaletteCommand::ToggleBottomPanel,
            ),
            (
                "Alternar Tema Claro/Escuro",
                "Ctrl+Shift+T",
                IconName::Sun,
                PaletteCommand::ToggleTheme,
            ),
            (
                "Execution Plan (EXPLAIN)",
                "",
                IconName::Flashlight,
                PaletteCommand::ExplainCurrentSql,
            ),
            (
                "Monitoramento (Sessões / Locks / Stats)",
                "",
                IconName::TerminalBox,
                PaletteCommand::OpenMonitoring,
            ),
            (
                "ER Diagram do Schema",
                "",
                IconName::LayoutLeft,
                PaletteCommand::OpenErDiagram,
            ),
            (
                "Data Transfer (Importar / Exportar)",
                "",
                IconName::Refresh,
                PaletteCommand::OpenDataTransfer,
            ),
            (
                "Usuários, Roles e Grants",
                "",
                IconName::User,
                PaletteCommand::OpenUserManager,
            ),
            (
                "Mostrar aba Resultados",
                "",
                IconName::Table,
                PaletteCommand::ShowResults,
            ),
            (
                "Mostrar Histórico (Query Manager)",
                "",
                IconName::History,
                PaletteCommand::ShowHistory,
            ),
            (
                "Preferências e Atalhos",
                "Ctrl+,",
                IconName::Settings,
                PaletteCommand::OpenPreferences,
            ),
            (
                "Verificar Atualizações (GitHub)",
                "",
                IconName::Refresh,
                PaletteCommand::CheckUpdates,
            ),
            (
                "Mostrar aba Logs",
                "",
                IconName::TerminalBox,
                PaletteCommand::ShowLogs,
            ),
            (
                "Encerrar KORO - Database Studio",
                "Ctrl+Q",
                IconName::Stop,
                PaletteCommand::Quit,
            ),
        ];

        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(palette.backdrop())
            .flex()
            .justify_center()
            .pt(px(84.0))
            .id("palette-backdrop")
            .on_click(cx.listener(|this, _, _, cx| {
                this.command_palette_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(520.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.primary)
                    .bg(palette.surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .h(px(40.0))
                            .px_3()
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
                                    .child(icon(IconName::Command, 15.0, palette.primary))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(palette.text_primary)
                                            .child("Command Palette"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Esc para fechar"),
                            ),
                    )
                    .child(
                        div().p_2().flex().flex_col().gap_1().children(
                            commands.iter().enumerate().map(
                                |(idx, (label, shortcut, ico, cmd))| {
                                    let cmd = *cmd;
                                    div()
                                        .id(SharedString::from(format!("pal-cmd-{idx}")))
                                        .px_3()
                                        .py_2()
                                        .rounded(px(5.0))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(palette.primary_tint(0.18)))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.execute_command(cmd, cx);
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(icon(*ico, 14.0, palette.primary))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(palette.text_primary)
                                                        .child(*label),
                                                ),
                                        )
                                        .when(!shortcut.is_empty(), |s| {
                                            s.child(
                                                div()
                                                    .px_2()
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(palette.surface_elevated)
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child(*shortcut),
                                            )
                                        })
                                },
                            ),
                        ),
                    ),
            )
    }
}
