
use gpui::{
    AnyElement, Context, SharedString, div, prelude::*, px,
};
use rust_dbeaver_core::{
    BottomPanelTab, KEYBINDING_DEFS, LogLevel, SslMode, ThemeMode,
};
use rust_dbeaver_storage::SessionStore;

use crate::actions::register_keybindings;
use crate::app_view::RootView;
use crate::assets::{IconName, icon};
use crate::preferences_ui::{PreferencesCategory, PreferencesField};
use crate::theme::ThemePalette;

impl RootView {
    /// Trata entrada de teclado quando um campo textual/atalho de Preferências está focado.
    pub(crate) fn handle_preferences_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.prefs_ui.editing_field = None;
            self.prefs_ui.edit_buffer.clear();
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.input_select_all = false;
            self.apply_preferences_edit(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = Self::apply_single_line_input_key(
            &mut self.prefs_ui.edit_buffer,
            &mut sel_all,
            key,
            mods,
            key_char,
            false,
            cx,
        );
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn apply_preferences_edit(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.prefs_ui.editing_field.take() else {
            return;
        };
        let value = std::mem::take(&mut self.prefs_ui.edit_buffer);
        let trimmed = value.trim().to_string();

        match field {
            PreferencesField::NullDisplay => {
                if !trimmed.is_empty() {
                    self.state.settings.data_formats.null_display = trimmed;
                }
            }
            PreferencesField::CsvDelimiter => {
                if !value.is_empty() {
                    self.state.settings.data_formats.csv_delimiter = value
                        .chars()
                        .next()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| ",".into());
                }
            }
            PreferencesField::Shortcut(action_id) => {
                if !trimmed.is_empty() {
                    self.state
                        .settings
                        .keybindings
                        .bindings
                        .insert(action_id, trimmed);
                }
            }
        }
        self.persist_settings();
        cx.notify();
    }

    pub(crate) fn apply_keybindings_now(&mut self, cx: &mut Context<Self>) {
        let bindings = self.state.settings.keybindings.clone();
        let kb_warnings = register_keybindings(cx, &bindings);
        if kb_warnings.is_empty() {
            self.state
                .push_message(false, "Atalhos de teclado aplicados em tempo real.");
            self.state.push_log(
                LogLevel::Info,
                "keybindings",
                "Atalhos atualizados com sucesso.",
            );
        } else {
            for w in kb_warnings {
                self.state
                    .push_log(LogLevel::Warning, "keybindings", w.clone());
                self.state.push_message(true, w);
            }
            self.state.select_bottom_tab(BottomPanelTab::Messages);
        }
        self.persist_settings();
        cx.notify();
    }

    pub(crate) fn render_pref_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        desc: &'static str,
        value: bool,
        palette: &ThemePalette,
        on_toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(6.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_primary)
                            .child(label),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(desc),
                    ),
            )
            .child(
                div()
                    .id(id)
                    .px_3()
                    .py_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if value {
                        palette.success
                    } else {
                        palette.border
                    })
                    .bg(if value {
                        gpui::Hsla::from(palette.surface_elevated)
                    } else {
                        gpui::Hsla::from(palette.background)
                    })
                    .text_xs()
                    .text_color(if value {
                        palette.success
                    } else {
                        palette.text_secondary
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_toggle(this, cx);
                        this.persist_settings();
                        cx.notify();
                    }))
                    .child(if value { "SIM" } else { "NÃO" }),
            )
            .into_any_element()
    }

    pub(crate) fn render_pref_stepper(
        &self,
        id_prefix: &'static str,
        label: &'static str,
        value_text: String,
        palette: &ThemePalette,
        on_dec: impl Fn(&mut Self) + 'static,
        on_inc: impl Fn(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(6.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_primary)
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(SharedString::from(format!("{id_prefix}-dec")))
                            .px_2()
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                on_dec(this);
                                this.state.settings = this.state.settings.clone().sanitized();
                                this.persist_settings();
                                cx.notify();
                            }))
                            .child("-"),
                    )
                    .child(
                        div()
                            .w(px(64.0))
                            .text_xs()
                            .text_color(palette.primary)
                            .child(value_text),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{id_prefix}-inc")))
                            .px_2()
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                on_inc(this);
                                this.state.settings = this.state.settings.clone().sanitized();
                                this.persist_settings();
                                cx.notify();
                            }))
                            .child("+"),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_preferences_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_cat = self.prefs_ui.active_category;
        let settings = self.state.settings.clone();
        let editing_field = self.prefs_ui.editing_field.clone();
        let edit_buffer = self.prefs_ui.edit_buffer.clone();

        let body: AnyElement = match active_cat {
            PreferencesCategory::General => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.render_pref_toggle(
                    "pref-restore-session",
                    "Restaurar sessão ao iniciar",
                    "Reabre automaticamente as abas SQL da última execução.",
                    settings.general.restore_session_on_startup,
                    palette,
                    |this, _| {
                        this.state.settings.general.restore_session_on_startup =
                            !this.state.settings.general.restore_session_on_startup;
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-autosave-session",
                    "Salvar sessão automaticamente",
                    "Grava session.json ao abrir, fechar, salvar scripts ou sair.",
                    settings.general.auto_save_session,
                    palette,
                    |this, _| {
                        this.state.settings.general.auto_save_session =
                            !this.state.settings.general.auto_save_session;
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-confirm-ddl",
                    "Confirmar operações DDL destrutivas",
                    "Exige modal de confirmação antes de DROP ou alterações críticas.",
                    settings.general.confirm_destructive_ddl,
                    palette,
                    |this, _| {
                        this.state.settings.general.confirm_destructive_ddl =
                            !this.state.settings.general.confirm_destructive_ddl;
                    },
                    cx,
                ))
                .child(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("pref-clear-session")
                                .px_3()
                                .py_1()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(palette.error)
                                .cursor_pointer()
                                .text_xs()
                                .text_color(palette.error)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    match this.session_store.clear() {
                                        Ok(()) => {
                                            this.state.push_message(
                                                false,
                                                "Sessão salva (session.json) removida.",
                                            );
                                        }
                                        Err(err) => {
                                            this.state.push_message(true, err.to_string());
                                        }
                                    }
                                    cx.notify();
                                }))
                                .child("Limpar Sessão Salva"),
                        ),
                )
                .into_any_element(),
            PreferencesCategory::Appearance => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .child("Tema Visual (identidade Rust Orange #F97316)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .children([ThemeMode::Dark, ThemeMode::Light].into_iter().map(
                                    |mode| {
                                        let active = settings.theme == mode;
                                        div()
                                            .id(SharedString::from(format!(
                                                "pref-theme-{}",
                                                mode.label()
                                            )))
                                            .px_3()
                                            .py_1()
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if active {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .bg(if active {
                                                palette.primary_tint(0.22)
                                            } else {
                                                gpui::Hsla::from(palette.background)
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if active {
                                                palette.primary
                                            } else {
                                                palette.text_secondary
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.settings.theme = mode;
                                                this.persist_settings();
                                                cx.notify();
                                            }))
                                            .child(mode.label())
                                    },
                                )),
                        ),
                )
                .child(self.render_pref_toggle(
                    "pref-sidebar-vis",
                    "Database Navigator visível",
                    "Exibe ou oculta o painel lateral esquerdo.",
                    settings.layout.sidebar_visible,
                    palette,
                    |this, _| this.state.toggle_sidebar(),
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-bottom-vis",
                    "Painel Inferior visível",
                    "Exibe ou oculta Resultados, Logs, Mensagens e Histórico.",
                    settings.layout.bottom_panel_visible,
                    palette,
                    |this, _| this.state.toggle_bottom_panel(),
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::SqlEditor => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.render_pref_stepper(
                    "pref-font",
                    "Tamanho da fonte (10–28)",
                    format!("{} px", settings.editor.font_size),
                    palette,
                    |this| {
                        this.state.settings.editor.font_size =
                            this.state.settings.editor.font_size.saturating_sub(1);
                    },
                    |this| {
                        this.state.settings.editor.font_size =
                            this.state.settings.editor.font_size.saturating_add(1);
                    },
                    cx,
                ))
                .child(self.render_pref_stepper(
                    "pref-tab",
                    "Tamanho da tabulação (1–8 espaços)",
                    format!("{} esp.", settings.editor.tab_size),
                    palette,
                    |this| {
                        this.state.settings.editor.tab_size =
                            this.state.settings.editor.tab_size.saturating_sub(1).max(1);
                    },
                    |this| {
                        this.state.settings.editor.tab_size =
                            this.state.settings.editor.tab_size.saturating_add(1).min(8);
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-line-nums",
                    "Exibir numeração de linhas",
                    "Mostra a coluna lateral com o número de cada linha no SQL Editor.",
                    settings.editor.show_line_numbers,
                    palette,
                    |this, _| {
                        this.state.settings.editor.show_line_numbers =
                            !this.state.settings.editor.show_line_numbers;
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-word-wrap",
                    "Quebra de linha automática",
                    "Preferência persistida para wrapping no editor SQL.",
                    settings.editor.word_wrap,
                    palette,
                    |this, _| {
                        this.state.settings.editor.word_wrap =
                            !this.state.settings.editor.word_wrap;
                    },
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::Database => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.render_pref_stepper(
                    "pref-page-size",
                    "Tamanho de página padrão do Data Grid (25–1000)",
                    format!("{}", settings.database.default_page_size),
                    palette,
                    |this| {
                        this.state.settings.database.default_page_size = this
                            .state
                            .settings
                            .database
                            .default_page_size
                            .saturating_sub(25);
                    },
                    |this| {
                        this.state.settings.database.default_page_size = this
                            .state
                            .settings
                            .database
                            .default_page_size
                            .saturating_add(25);
                    },
                    cx,
                ))
                .child(self.render_pref_stepper(
                    "pref-max-rows",
                    "Limite máximo de linhas no SQL Editor (50–10000)",
                    format!("{}", settings.database.max_result_rows),
                    palette,
                    |this| {
                        this.state.settings.database.max_result_rows = this
                            .state
                            .settings
                            .database
                            .max_result_rows
                            .saturating_sub(100);
                    },
                    |this| {
                        this.state.settings.database.max_result_rows = this
                            .state
                            .settings
                            .database
                            .max_result_rows
                            .saturating_add(100);
                    },
                    cx,
                ))
                .child(self.render_pref_stepper(
                    "pref-timeout",
                    "Timeout padrão de consulta (5–600 s)",
                    format!("{} s", settings.database.default_query_timeout_secs),
                    palette,
                    |this| {
                        this.state.settings.database.default_query_timeout_secs = this
                            .state
                            .settings
                            .database
                            .default_query_timeout_secs
                            .saturating_sub(5);
                    },
                    |this| {
                        this.state.settings.database.default_query_timeout_secs = this
                            .state
                            .settings
                            .database
                            .default_query_timeout_secs
                            .saturating_add(5);
                    },
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::DataFormats => {
                let null_editing = editing_field == Some(PreferencesField::NullDisplay);
                let delim_editing = editing_field == Some(PreferencesField::CsvDelimiter);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Representação textual de NULL (Enter salva)"),
                            )
                            .child(
                                div()
                                    .id("pref-null-display")
                                    .w(px(120.0))
                                    .h(px(26.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if null_editing {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(palette.background)
                                    .cursor_text()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.prefs_ui.editing_field =
                                            Some(PreferencesField::NullDisplay);
                                        this.prefs_ui.edit_buffer = this
                                            .state
                                            .settings
                                            .data_formats
                                            .null_display
                                            .clone();
                                        cx.notify();
                                    }))
                                    .child(if null_editing {
                                        edit_buffer.clone()
                                    } else {
                                        settings.data_formats.null_display.clone()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Delimitador CSV padrão (Enter salva)"),
                            )
                            .child(
                                div()
                                    .id("pref-csv-delim")
                                    .w(px(80.0))
                                    .h(px(26.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if delim_editing {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(palette.background)
                                    .cursor_text()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.prefs_ui.editing_field =
                                            Some(PreferencesField::CsvDelimiter);
                                        this.prefs_ui.edit_buffer = this
                                            .state
                                            .settings
                                            .data_formats
                                            .csv_delimiter
                                            .clone();
                                        cx.notify();
                                    }))
                                    .child(if delim_editing {
                                        edit_buffer.clone()
                                    } else {
                                        settings.data_formats.csv_delimiter.clone()
                                    }),
                            ),
                    )
                    .child(self.render_pref_toggle(
                        "pref-export-header",
                        "Incluir cabeçalho por padrão em exportações",
                        "Define o estado inicial do Data Transfer.",
                        settings.data_formats.export_include_header,
                        palette,
                        |this, _| {
                            this.state.settings.data_formats.export_include_header =
                                !this.state.settings.data_formats.export_include_header;
                        },
                        cx,
                    ))
                    .child(self.render_pref_stepper(
                        "pref-batch-size",
                        "Batch size padrão para importação (1–5000)",
                        format!("{}", settings.data_formats.import_batch_size),
                        palette,
                        |this| {
                            this.state.settings.data_formats.import_batch_size = this
                                .state
                                .settings
                                .data_formats
                                .import_batch_size
                                .saturating_sub(25)
                                .max(1);
                        },
                        |this| {
                            this.state.settings.data_formats.import_batch_size = this
                                .state
                                .settings
                                .data_formats
                                .import_batch_size
                                .saturating_add(25);
                        },
                        cx,
                    ))
                    .into_any_element()
            }
            PreferencesCategory::Security => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .child("Modo SSL/TLS padrão"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .children(
                                    [
                                        SslMode::Disable,
                                        SslMode::Prefer,
                                        SslMode::Require,
                                        SslMode::VerifyCa,
                                        SslMode::VerifyFull,
                                    ]
                                    .into_iter()
                                    .map(|mode| {
                                        let active = settings.security.default_ssl_mode == mode;
                                        div()
                                            .id(SharedString::from(format!(
                                                "pref-ssl-{mode:?}"
                                            )))
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if active {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if active {
                                                palette.primary
                                            } else {
                                                palette.text_secondary
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.settings.security.default_ssl_mode =
                                                    mode;
                                                this.persist_settings();
                                                cx.notify();
                                            }))
                                            .child(format!("{mode:?}"))
                                    }),
                                ),
                        ),
                )
                .child(self.render_pref_toggle(
                    "pref-mask-logs",
                    "Mascarar senhas em logs e diagnósticos",
                    "Evita exposição acidental de credenciais no painel de Logs.",
                    settings.security.mask_passwords_in_logs,
                    palette,
                    |this, _| {
                        this.state.settings.security.mask_passwords_in_logs =
                            !this.state.settings.security.mask_passwords_in_logs;
                    },
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::Keybindings => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child("Clique em um atalho, digite (ex.: ctrl-shift-k) e pressione Enter. Depois clique em Aplicar."),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("pref-kb-reset")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.border)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state.settings.keybindings.reset_defaults();
                                            this.apply_keybindings_now(cx);
                                        }))
                                        .child("Restaurar Padrões"),
                                )
                                .child(
                                    div()
                                        .id("pref-kb-apply")
                                        .px_3()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .bg(palette.primary)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_keybindings_now(cx);
                                        }))
                                        .child("Aplicar Atalhos"),
                                ),
                        ),
                )
                .children(KEYBINDING_DEFS.iter().map(|(id, label, _)| {
                    let action_id = (*id).to_string();
                    let action_id_click = action_id.clone();
                    let is_editing = matches!(
                        &editing_field,
                        Some(PreferencesField::Shortcut(cur)) if cur == &action_id
                    );
                    let display_val = if is_editing {
                        edit_buffer.clone()
                    } else {
                        settings.keybindings.get_or_default(id)
                    };
                    div()
                        .px_3()
                        .py_1()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .child(*label),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("pref-kb-{id}")))
                                .w(px(160.0))
                                .h(px(24.0))
                                .px_2()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if is_editing {
                                    palette.primary
                                } else {
                                    palette.border
                                })
                                .bg(palette.background)
                                .cursor_text()
                                .flex()
                                .items_center()
                                .text_xs()
                                .text_color(if is_editing {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prefs_ui.editing_field =
                                        Some(PreferencesField::Shortcut(action_id_click.clone()));
                                    this.prefs_ui.edit_buffer = this
                                        .state
                                        .settings
                                        .keybindings
                                        .get_or_default(&action_id_click);
                                    cx.notify();
                                }))
                                .child(display_val),
                        )
                }))
                .into_any_element(),
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .overflow_hidden()
            .bg(palette.background)
            // Sidebar de categorias
            .child(
                div()
                    .w(px(210.0))
                    .flex_shrink_0()
                    .bg(palette.surface)
                    .border_r_1()
                    .border_color(palette.border)
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Settings, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("Preferências"),
                            ),
                    )
                    .children(PreferencesCategory::ALL.iter().copied().map(|cat| {
                        let active = active_cat == cat;
                        div()
                            .id(SharedString::from(format!("pref-cat-{}", cat.label())))
                            .px_2()
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .bg(if active {
                                palette.primary_tint(0.22)
                            } else {
                                gpui::Hsla::from(palette.surface)
                            })
                            .text_xs()
                            .text_color(if active {
                                palette.primary
                            } else {
                                palette.text_secondary
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prefs_ui.active_category = cat;
                                this.prefs_ui.editing_field = None;
                                cx.notify();
                            }))
                            .child(cat.label())
                    })),
            )
            // Painel de opções da categoria ativa
            .child(
                div()
                    .id("pref-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(palette.text_primary)
                            .child(active_cat.label()),
                    )
                    .child(body),
            )
            .into_any_element()
    }
}
