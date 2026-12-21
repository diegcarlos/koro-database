use gpui::{
    Context, FocusHandle, MouseButton, MouseMoveEvent, MouseUpEvent, SharedString, Window, div,
    prelude::*, px,
};
use rust_dbeaver_core::{AppState, BottomPanelTab, LogLevel, ThemeMode, WorkspaceTab};
use rust_dbeaver_storage::{JsonSettingsStore, SettingsStore};

use crate::actions::{
    ClearLogs, CloseActiveTab, CloseOverlay, NewSqlTab, Quit, ToggleBottomPanel,
    ToggleCommandPalette, ToggleSidebar, ToggleTheme,
};
use crate::assets::{IconName, icon};
use crate::theme::ThemePalette;

/// Menus disponíveis na barra superior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuKind {
    Arquivo,
    Exibir,
    BancoDeDados,
    Ferramentas,
    Ajuda,
}

impl MenuKind {
    const ALL: &'static [MenuKind] = &[
        Self::Arquivo,
        Self::Exibir,
        Self::BancoDeDados,
        Self::Ferramentas,
        Self::Ajuda,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Arquivo => "Arquivo",
            Self::Exibir => "Exibir",
            Self::BancoDeDados => "Banco de Dados",
            Self::Ferramentas => "Ferramentas",
            Self::Ajuda => "Ajuda",
        }
    }

    fn offset_x(self) -> f32 {
        match self {
            Self::Arquivo => 8.0,
            Self::Exibir => 72.0,
            Self::BancoDeDados => 132.0,
            Self::Ferramentas => 248.0,
            Self::Ajuda => 340.0,
        }
    }
}

/// Alvo atualmente sendo redimensionado via arraste de mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeTarget {
    Sidebar,
    BottomPanel,
}

/// Estado transitório de redimensionamento de um painel.
#[derive(Debug, Clone, Copy)]
struct ResizeState {
    target: ResizeTarget,
    start_pos: f32,
    start_size: f32,
}

/// Ações listadas na Command Palette (`Ctrl+Shift+P`).
#[derive(Debug, Clone, Copy)]
enum PaletteCommand {
    OpenCommandPalette,
    NewSqlTab,
    CloseActiveTab,
    ToggleSidebar,
    ToggleBottomPanel,
    ToggleTheme,
    ShowResults,
    ShowLogs,
    ShowMessages,
    ClearLogs,
    Quit,
}

/// Entrada visível no dropdown de menu superior.
struct MenuEntry {
    label: &'static str,
    shortcut: &'static str,
    icon_name: IconName,
    kind: MenuEntryAction,
}

enum MenuEntryAction {
    Command(PaletteCommand),
    FutureFeature { phase: &'static str, name: &'static str },
}

/// View raiz do aplicativo desktop em GPUI.
///
/// Responsável exclusivamente pela apresentação, interação e sincronização do
/// estado visual com o `AppState` (domínio puro) e `JsonSettingsStore`.
pub struct RootView {
    state: AppState,
    settings_store: JsonSettingsStore,
    focus_handle: FocusHandle,
    open_menu: Option<MenuKind>,
    command_palette_open: bool,
    resize: Option<ResizeState>,
    persistence_status: SharedString,
}

impl RootView {
    /// Cria a view raiz, foca o container principal para atalhos e registra o status inicial.
    pub fn new(
        state: AppState,
        settings_store: JsonSettingsStore,
        load_warning: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let mut view = Self {
            state,
            settings_store,
            focus_handle,
            open_menu: None,
            command_palette_open: false,
            resize: None,
            persistence_status: SharedString::from("Configurações sincronizadas"),
        };

        if let Some(warning) = load_warning {
            view.state.push_log(LogLevel::Warning, "storage", warning);
            view.persistence_status = SharedString::from("Fallback padrão (erro ao ler JSON)");
        }

        view
    }

    /// Persiste as configurações atuais em disco e atualiza o feedback na Status Bar.
    fn persist_settings(&mut self) {
        match self.settings_store.save(&self.state.settings) {
            Ok(()) => {
                self.persistence_status = SharedString::from("Configurações salvas");
            }
            Err(err) => {
                self.state
                    .push_log(LogLevel::Error, "storage", err.to_string());
                self.persistence_status = SharedString::from("Erro ao salvar configurações");
            }
        }
    }

    /// Executa um comando da Fase 1 a partir de menus, toolbar, atalhos ou Command Palette.
    fn execute_command(&mut self, command: PaletteCommand, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.command_palette_open = false;

        match command {
            PaletteCommand::OpenCommandPalette => {
                self.command_palette_open = true;
            }
            PaletteCommand::NewSqlTab => {
                self.state.open_sql_tab();
            }
            PaletteCommand::CloseActiveTab => {
                let active = self.state.active_tab;
                self.state.close_tab(active);
            }
            PaletteCommand::ToggleSidebar => {
                self.state.toggle_sidebar();
                self.persist_settings();
            }
            PaletteCommand::ToggleBottomPanel => {
                self.state.toggle_bottom_panel();
                self.persist_settings();
            }
            PaletteCommand::ToggleTheme => {
                self.state.toggle_theme();
                self.persist_settings();
            }
            PaletteCommand::ShowResults => {
                self.state.select_bottom_tab(BottomPanelTab::Results);
                self.persist_settings();
            }
            PaletteCommand::ShowLogs => {
                self.state.select_bottom_tab(BottomPanelTab::Logs);
                self.persist_settings();
            }
            PaletteCommand::ShowMessages => {
                self.state.select_bottom_tab(BottomPanelTab::Messages);
                self.persist_settings();
            }
            PaletteCommand::ClearLogs => {
                self.state.clear_logs();
            }
            PaletteCommand::Quit => {
                cx.quit();
            }
        }
        cx.notify();
    }

    /// Registra honestamente um recurso planejado para fase futura e exibe no painel de Logs.
    fn notify_future_feature(
        &mut self,
        phase: &'static str,
        name: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.state.push_log(
            LogLevel::Warning,
            "roadmap",
            format!("Recurso '{name}' planejado para a {phase} (ainda não implementado)."),
        );
        self.state.select_bottom_tab(BottomPanelTab::Logs);
        cx.notify();
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(resize) = self.resize else {
            return;
        };

        match resize.target {
            ResizeTarget::Sidebar => {
                let current_x: f32 = event.position.x.into();
                let delta = current_x - resize.start_pos;
                self.state.set_sidebar_width(resize.start_size + delta);
            }
            ResizeTarget::BottomPanel => {
                let current_y: f32 = event.position.y.into();
                let delta = resize.start_pos - current_y;
                self.state
                    .set_bottom_panel_height(resize.start_size + delta);
            }
        }
        cx.notify();
    }

    fn finish_resize(&mut self, cx: &mut Context<Self>) {
        if self.resize.take().is_some() {
            self.persist_settings();
            cx.notify();
        }
    }

    fn menu_entries(menu: MenuKind) -> Vec<MenuEntry> {
        match menu {
            MenuKind::Arquivo => vec![
                MenuEntry {
                    label: "Nova aba SQL",
                    shortcut: "Ctrl+T",
                    icon_name: IconName::FileCode,
                    kind: MenuEntryAction::Command(PaletteCommand::NewSqlTab),
                },
                MenuEntry {
                    label: "Fechar aba ativa",
                    shortcut: "Ctrl+W",
                    icon_name: IconName::Close,
                    kind: MenuEntryAction::Command(PaletteCommand::CloseActiveTab),
                },
                MenuEntry {
                    label: "Abrir arquivo SQL [Fase 3]",
                    shortcut: "",
                    icon_name: IconName::Folder,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 3",
                        name: "Abrir arquivo SQL",
                    },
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
                    label: "Nova Conexão [Fase 2]",
                    shortcut: "",
                    icon_name: IconName::Database,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 2",
                        name: "Nova Conexão",
                    },
                },
                MenuEntry {
                    label: "Executar SQL [Fase 3]",
                    shortcut: "",
                    icon_name: IconName::Play,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 3",
                        name: "Executar SQL",
                    },
                },
                MenuEntry {
                    label: "Editor de Estrutura DDL [Fase 5]",
                    shortcut: "",
                    icon_name: IconName::Table,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 5",
                        name: "Editor de Estrutura DDL",
                    },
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
                    label: "Data Transfer [Fase 6]",
                    shortcut: "",
                    icon_name: IconName::Refresh,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 6",
                        name: "Data Transfer",
                    },
                },
            ],
            MenuKind::Ajuda => vec![MenuEntry {
                label: "Preferências [Fase 7]",
                shortcut: "",
                icon_name: IconName::Settings,
                kind: MenuEntryAction::FutureFeature {
                    phase: "Fase 7",
                    name: "Tela completa de Preferências",
                },
            }],
        }
    }

    fn render_menu_bar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(28.0))
            .w_full()
            .bg(palette.surface)
            .border_b_1()
            .border_color(palette.border)
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pr_2()
                    .child(icon(IconName::Database, 13.0, palette.primary))
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child("RustDBeaver · Fase 1"),
                    ),
            )
    }

    fn render_toolbar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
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
                            .id("tb-new-sql")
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
                                this.execute_command(PaletteCommand::NewSqlTab, cx);
                            }))
                            .child(icon(IconName::Add, 14.0, palette.text_on_primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .child("Novo SQL"),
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
                    )
                    .child(
                        div()
                            .id("tb-new-conn")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.bg(palette.subtle_hover()))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notify_future_feature("Fase 2", "Nova Conexão", cx);
                            }))
                            .child(icon(IconName::Database, 14.0, palette.text_secondary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Conexão [Fase 2]"),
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

    fn render_sidebar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.state.settings.layout.sidebar_width;

        div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(32.0))
                    .px_3()
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child("DATABASE NAVIGATOR"),
                    )
                    .child(
                        div()
                            .id("sb-refresh")
                            .p(px(2.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.surface_elevated))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notify_future_feature(
                                    "Fase 2",
                                    "Atualizar metadados do banco",
                                    cx,
                                );
                            }))
                            .child(icon(IconName::Refresh, 13.0, palette.text_secondary)),
                    ),
            )
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .p_3()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.background)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(IconName::Database, 14.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Nenhuma conexão configurada"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(
                                        "O gerenciador de conexões e a árvore lazy-loading serão conectados na Fase 2.",
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("DRIVERS REGISTRADOS"),
                            )
                            .children(self.state.drivers.iter().map(|driver| {
                                let caps = driver.capabilities.enabled_labels().join(", ");
                                let port_text = match driver.default_port {
                                    Some(p) => format!("Porta padrão {p}"),
                                    None => "Arquivo/Local".to_string(),
                                };
                                div()
                                    .p_2()
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(icon(
                                                        IconName::Database,
                                                        13.0,
                                                        palette.primary,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.text_primary)
                                                            .child(driver.display_name.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child(port_text),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .child(format!("Capabilities: {caps}")),
                                    )
                            })),
                    ),
            )
    }

    fn render_sidebar_handle(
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

    fn render_tabs_bar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(34.0))
            .w_full()
            .bg(palette.surface)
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
                    .children(self.state.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = idx == self.state.active_tab;
                        let title = tab.title().to_string();
                        let tab_icon = match tab {
                            WorkspaceTab::Welcome => IconName::Database,
                            WorkspaceTab::SqlEditor { .. } => IconName::FileCode,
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
                                        cx.notify();
                                    }))
                                    .child(icon(IconName::Close, 12.0, palette.text_secondary)),
                            )
                    })),
            )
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

    fn render_active_tab_content(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        match self.state.active_tab_ref() {
            Some(WorkspaceTab::SqlEditor { title, .. }) => div()
                .flex_1()
                .w_full()
                .bg(palette.background)
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pb_2()
                        .border_b_1()
                        .border_color(palette.border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon(IconName::FileCode, 15.0, palette.primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(palette.text_primary)
                                        .child(title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .id("sql-run-placeholder")
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.surface_elevated)
                                .cursor_pointer()
                                .hover(|h| h.border_color(palette.primary))
                                .flex()
                                .items_center()
                                .gap_1()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.notify_future_feature(
                                        "Fase 3",
                                        "Execução de consultas SQL",
                                        cx,
                                    );
                                }))
                                .child(icon(IconName::Play, 13.0, palette.primary))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child("Executar [Fase 3]"),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .p_4()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(palette.text_primary)
                                .child("Aba SQL pronta para receber o editor nativo"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child(
                                    "Edição de texto real, numeração de linhas, syntax highlighting, autocomplete e execução assíncrona serão implementados na Fase 3 após a integração do driver PostgreSQL (Fase 2).",
                                ),
                        ),
                )
                .into_any_element(),
            _ => self.render_welcome_content(palette, cx).into_any_element(),
        }
    }

    fn render_welcome_content(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shortcuts = [
            ("Ctrl+Shift+P", "Abrir Command Palette"),
            ("Ctrl+T", "Nova aba SQL"),
            ("Ctrl+W", "Fechar aba ativa"),
            ("Ctrl+B", "Alternar Database Navigator"),
            ("Ctrl+J", "Alternar Painel Inferior"),
            ("Ctrl+Shift+T", "Alternar Tema Claro/Escuro"),
            ("Esc", "Fechar menu ou Command Palette"),
            ("Ctrl+Q", "Encerrar aplicação"),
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
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .p_2()
                            .rounded(px(8.0))
                            .bg(if self.state.settings.theme == ThemeMode::Light {
                                palette.primary_soft.into()
                            } else {
                                palette.primary_tint(0.14)
                            })
                            .border_1()
                            .border_color(palette.primary)
                            .child(icon(IconName::Database, 22.0, palette.primary)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_lg()
                                    .text_color(palette.text_primary)
                                    .child("RustDBeaver — Fundação (Fase 1)"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(
                                        "Workspace modular Rust + GPUI com tema laranja (#F97316), ícones Remix Icon e persistência local.",
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(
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
                                    .child("ARQUITETURA ATIVA"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("core (sem GPUI) · storage (JSON atômico) · sql · drivers/postgres · app (GPUI)"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!(
                                        "Drivers registrados: {} · Tema: {} · Configs: {}",
                                        self.state.drivers.len(),
                                        self.state.settings.theme.label(),
                                        self.persistence_status
                                    )),
                            ),
                    )
                    .child(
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
                                            .id("welcome-new-sql")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.execute_command(PaletteCommand::NewSqlTab, cx);
                                            }))
                                            .child("Abrir aba SQL"),
                                    )
                                    .child(
                                        div()
                                            .id("welcome-toggle-theme")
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
                                                this.execute_command(
                                                    PaletteCommand::ToggleTheme,
                                                    cx,
                                                );
                                            }))
                                            .child("Alternar tema"),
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

    fn render_bottom_handle(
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

    fn render_bottom_panel(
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
        ];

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
                    .p_3()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(match active_tab {
                        BottomPanelTab::Results => div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(
                                "Nenhum resultado ainda. O Data Grid virtualizado e a execução SQL chegam nas Fases 3 e 4.",
                            ),
                        BottomPanelTab::Messages => div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(
                                "Sem mensagens do servidor. Mensagens e notices dos SGBDs serão exibidos aqui na Fase 2/3.",
                            ),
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
                                    .child(
                                        div()
                                            .text_color(level_color)
                                            .child(entry.level.label()),
                                    )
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
                            })),
                    }),
            )
    }

    fn render_status_bar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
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
                    .child(
                        div()
                            .text_color(palette.text_primary)
                            .child(active_title),
                    )
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .child(format!("{} driver(s)", self.state.drivers.len())),
                    )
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

    fn render_open_menu_overlay(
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
                    .w(px(270.0))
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
                        let is_future = matches!(action, MenuEntryAction::FutureFeature { .. });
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
                                    MenuEntryAction::FutureFeature { phase, name } => {
                                        this.notify_future_feature(phase, name, cx)
                                    }
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(
                                        entry.icon_name,
                                        14.0,
                                        if is_future {
                                            palette.text_secondary
                                        } else {
                                            palette.primary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(if is_future {
                                                palette.text_secondary
                                            } else {
                                                palette.text_primary
                                            })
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

    fn render_command_palette(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let commands = [
            ("Nova aba SQL", "Ctrl+T", IconName::FileCode, PaletteCommand::NewSqlTab),
            ("Fechar aba ativa", "Ctrl+W", IconName::Close, PaletteCommand::CloseActiveTab),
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
            ("Mostrar aba Resultados", "", IconName::Table, PaletteCommand::ShowResults),
            ("Mostrar aba Logs", "", IconName::TerminalBox, PaletteCommand::ShowLogs),
            ("Mostrar aba Mensagens", "", IconName::Message, PaletteCommand::ShowMessages),
            ("Limpar Logs da sessão", "", IconName::DeleteBin, PaletteCommand::ClearLogs),
            ("Encerrar RustDBeaver", "Ctrl+Q", IconName::Stop, PaletteCommand::Quit),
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
                        div()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(commands.iter().enumerate().map(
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
                            )),
                    ),
            )
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ThemePalette::from_mode(self.state.settings.theme);
        let sidebar_visible = self.state.settings.layout.sidebar_visible;
        let bottom_visible = self.state.settings.layout.bottom_panel_visible;

        div()
            .id("root")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .bg(palette.background)
            .text_color(palette.text_primary)
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &ToggleCommandPalette, _, cx| {
                this.open_menu = None;
                this.command_palette_open = !this.command_palette_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, _, cx| {
                this.open_menu = None;
                this.command_palette_open = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.execute_command(PaletteCommand::ToggleSidebar, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBottomPanel, _, cx| {
                this.execute_command(PaletteCommand::ToggleBottomPanel, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| {
                this.execute_command(PaletteCommand::ToggleTheme, cx);
            }))
            .on_action(cx.listener(|this, _: &NewSqlTab, _, cx| {
                this.execute_command(PaletteCommand::NewSqlTab, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseActiveTab, _, cx| {
                this.execute_command(PaletteCommand::CloseActiveTab, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearLogs, _, cx| {
                this.execute_command(PaletteCommand::ClearLogs, cx);
            }))
            .on_action(cx.listener(|this, _: &Quit, _, cx| {
                this.execute_command(PaletteCommand::Quit, cx);
            }))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_resize(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_resize(cx);
                }),
            )
            .child(self.render_menu_bar(&palette, cx))
            .child(self.render_toolbar(&palette, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .when(sidebar_visible, |s| {
                        s.child(self.render_sidebar(&palette, cx))
                            .child(self.render_sidebar_handle(&palette, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.render_tabs_bar(&palette, cx))
                            .child(self.render_active_tab_content(&palette, cx))
                            .when(bottom_visible, |s| {
                                s.child(self.render_bottom_handle(&palette, cx))
                                    .child(self.render_bottom_panel(&palette, cx))
                            }),
                    ),
            )
            .child(self.render_status_bar(&palette, cx))
            .when_some(self.open_menu, |s, menu| {
                s.child(self.render_open_menu_overlay(menu, &palette, cx))
            })
            .when(self.command_palette_open, |s| {
                s.child(self.render_command_palette(&palette, cx))
            })
    }
}
