
use gpui::{
    AnyElement, Context, MouseButton, SharedString, div, prelude::*, px,
};
use rust_dbeaver_core::{
    BottomPanelTab, ConnectionProfile, DriverKind, LogLevel, MetadataNode, MetadataNodeKind,
    MetadataPath, SslMode,
};
use uuid::Uuid;

use crate::app_view::RootView;
use crate::assets::{IconName, driver_logo, icon};
use crate::components::action_tooltip;
use crate::connection_dialog::{ConnectionDialogState, ConnectionField};
use crate::theme::ThemePalette;

impl RootView {
    pub(crate) fn open_new_connection_dialog(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.command_palette_open = false;
        self.filter_focused = false;
        self.editor_focused = false;
        self.autocomplete_items.clear();
        self.connection_dialog = Some(ConnectionDialogState::new_postgres());
        cx.notify();
    }

    pub(crate) fn open_edit_connection_dialog(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(profile) = self.state.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let password = match self.secret_store.get_password(id) {
            Ok(pwd) => pwd,
            Err(err) => {
                self.state
                    .push_log(LogLevel::Warning, "security", err.to_string());
                None
            }
        };
        self.open_menu = None;
        self.command_palette_open = false;
        self.filter_focused = false;
        self.editor_focused = false;
        self.connection_dialog = Some(ConnectionDialogState::from_profile(&profile, password));
        cx.notify();
    }

    pub(crate) fn submit_connection_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.connection_dialog.clone() else {
            return;
        };
        match dialog.build_profile() {
            Ok(profile) => {
                let id = profile.id;
                if let Some(pwd) = dialog.password_opt() {
                    if let Err(err) = self.secret_store.set_password(id, &pwd) {
                        if let Some(d) = self.connection_dialog.as_mut() {
                            d.error_message = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                } else {
                    let _ = self.secret_store.delete_password(id);
                }

                self.state.upsert_connection(profile);
                self.persist_connections();
                self.connection_dialog = None;
                cx.notify();
            }
            Err(msg) => {
                if let Some(d) = self.connection_dialog.as_mut() {
                    d.error_message = Some(msg);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn test_connection_from_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.connection_dialog.as_mut() else {
            return;
        };
        let profile = match dialog.build_profile() {
            Ok(p) => p,
            Err(msg) => {
                dialog.error_message = Some(msg);
                cx.notify();
                return;
            }
        };
        let password = dialog.password_opt();
        dialog.error_message = None;
        dialog.test_feedback = None;
        dialog.testing = true;

        let rx = self.bridge.test_connection(profile, password);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(dialog) = this.connection_dialog.as_mut() {
                    dialog.testing = false;
                    match outcome {
                        Ok(Ok(res)) => {
                            let short_ver = res
                                .server_version
                                .split(',')
                                .next()
                                .unwrap_or(&res.server_version)
                                .to_string();
                            dialog.test_feedback = Some((
                                true,
                                format!("Conectado em {} ms · {}", res.elapsed_ms, short_ver),
                            ));
                            this.state.push_log(
                                LogLevel::Info,
                                "postgres",
                                format!("Teste bem-sucedido ({} ms): {short_ver}", res.elapsed_ms),
                            );
                        }
                        Ok(Err(err)) => {
                            dialog.test_feedback = Some((false, err.to_string()));
                            this.state.push_log(
                                LogLevel::Error,
                                "postgres",
                                format!("Teste falhou: {err}"),
                            );
                        }
                        Err(_) => {
                            dialog.test_feedback =
                                Some((false, "Falha interna no canal assíncrono.".into()));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn connect_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.state.connecting_ids.contains(&id) {
            return;
        }
        let Some(profile) = self.state.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };

        self.state.mark_connecting(id);
        self.state.push_log(
            LogLevel::Info,
            "connections",
            format!(
                "Conectando a '{}' ({})...",
                profile.name,
                profile.endpoint_label()
            ),
        );
        let rx = self.bridge.connect(profile);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok((version, roots))) => {
                        let short_ver = version.split(',').next().unwrap_or(&version).to_string();
                        this.state.mark_connected(id, short_ver.clone());
                        this.state.set_connection_roots(id, roots);
                        this.state
                            .record_connection_history(id, true, short_ver.clone());
                        this.state.push_log(
                            LogLevel::Info,
                            "connections",
                            format!("Conectado com sucesso: {short_ver}"),
                        );
                        this.persist_connections();
                        this.prefetch_catalog_for_connection(id, cx);
                    }
                    Ok(Err(err)) => {
                        this.state.mark_disconnected(id);
                        this.state
                            .record_connection_history(id, false, err.to_string());
                        this.state.push_log(
                            LogLevel::Error,
                            "connections",
                            format!("Falha ao conectar: {err}"),
                        );
                        this.state.select_bottom_tab(BottomPanelTab::Logs);
                        this.persist_connections();
                    }
                    Err(_) => {
                        this.state.mark_disconnected(id);
                        this.state.push_log(
                            LogLevel::Error,
                            "connections",
                            "Canal assíncrono encerrado inesperadamente.",
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn disconnect_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let rx = self.bridge.disconnect(id);
        self.state.mark_disconnected(id);
        self.catalog_cache.remove(&id);
        self.state
            .push_log(LogLevel::Info, "connections", "Conexão encerrada.");
        cx.notify();

        cx.spawn(async move |_this, _cx| {
            let _ = rx.await;
        })
        .detach();
    }

    pub(crate) fn delete_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.state.connected_ids.contains(&id) {
            self.disconnect_profile(id, cx);
        }
        let _ = self.secret_store.delete_password(id);
        self.state.delete_connection(id);
        self.persist_connections();
        cx.notify();
    }

    pub(crate) fn duplicate_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(copy) = self.state.duplicate_connection(id) {
            if let Ok(Some(pwd)) = self.secret_store.get_password(id) {
                let _ = self.secret_store.set_password(copy.id, &pwd);
            }
            self.persist_connections();
            cx.notify();
        }
    }

    pub(crate) fn refresh_connection_metadata(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if !self.state.connected_ids.contains(&id) {
            self.connect_profile(id, cx);
            return;
        }
        let rx = self.bridge.load_children(id, MetadataPath::Connection);
        self.state
            .push_log(LogLevel::Info, "navigator", "Atualizando metadados...");
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(roots)) => {
                        this.state.set_connection_roots(id, roots);
                        this.state
                            .push_log(LogLevel::Info, "navigator", "Metadados atualizados.");
                    }
                    Ok(Err(err)) => {
                        this.state.push_log(
                            LogLevel::Error,
                            "navigator",
                            format!("Erro ao atualizar metadados: {err}"),
                        );
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn toggle_or_load_node(
        &mut self,
        connection_id: Uuid,
        node_id: String,
        path: MetadataPath,
        loaded: bool,
        loading: bool,
        cx: &mut Context<Self>,
    ) {
        if loading || matches!(path, MetadataPath::Leaf) {
            return;
        }
        if loaded {
            self.state.toggle_node_expanded(connection_id, &node_id);
            cx.notify();
            return;
        }

        self.state.set_node_loading(connection_id, &node_id, true);
        let rx = self.bridge.load_children(connection_id, path);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(children)) => {
                        this.state
                            .set_node_children(connection_id, &node_id, children);
                    }
                    Ok(Err(err)) => {
                        this.state.set_node_loading(connection_id, &node_id, false);
                        this.state.push_log(
                            LogLevel::Error,
                            "navigator",
                            format!("Erro ao expandir nó: {err}"),
                        );
                        this.state.select_bottom_tab(BottomPanelTab::Logs);
                    }
                    Err(_) => {
                        this.state.set_node_loading(connection_id, &node_id, false);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }


    pub(crate) fn handle_dialog_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.connection_dialog = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "tab" {
            self.input_select_all = false;
            if let Some(dialog) = self.connection_dialog.as_mut() {
                dialog.active_field = if mods.shift {
                    dialog.active_field.prev()
                } else {
                    dialog.active_field.next()
                };
            }
            cx.notify();
            return;
        }
        if key == "enter" {
            self.input_select_all = false;
            self.submit_connection_dialog(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(dialog) = self.connection_dialog.as_mut() {
            let digits_only = matches!(
                dialog.active_field,
                ConnectionField::Port | ConnectionField::Timeout
            );
            let ok = Self::apply_single_line_input_key(
                dialog.active_value_mut(),
                &mut sel_all,
                key,
                mods,
                key_char,
                digits_only,
                cx,
            );
            if ok {
                dialog.error_message = None;
            }
            ok
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn handle_filter_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.filter_focused = false;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        let mut current = self.state.navigator_filter.clone();
        let mut sel_all = self.input_select_all;
        let changed = Self::apply_single_line_input_key(
            &mut current,
            &mut sel_all,
            key,
            mods,
            key_char,
            false,
            cx,
        );
        self.input_select_all = sel_all;
        if changed {
            self.state.set_navigator_filter(current);
            cx.notify();
        }
    }


    pub(crate) fn node_icon(kind: MetadataNodeKind) -> IconName {
        match kind {
            MetadataNodeKind::Connection | MetadataNodeKind::Database => IconName::Database,
            MetadataNodeKind::Schema | MetadataNodeKind::Folder => IconName::Folder,
            MetadataNodeKind::Table => IconName::Table,
            MetadataNodeKind::View | MetadataNodeKind::MaterializedView => IconName::Eye,
            MetadataNodeKind::Column | MetadataNodeKind::Sequence => IconName::ListOrdered,
            MetadataNodeKind::Index | MetadataNodeKind::Trigger => IconName::Flashlight,
            MetadataNodeKind::PrimaryKey | MetadataNodeKind::ForeignKey => IconName::Key,
            MetadataNodeKind::Constraint => IconName::Lock,
            MetadataNodeKind::Function | MetadataNodeKind::Procedure => IconName::Functions,
            MetadataNodeKind::Event => IconName::Flashlight,
            MetadataNodeKind::Role | MetadataNodeKind::User => IconName::User,
            MetadataNodeKind::Extension => IconName::Plug,
        }
    }


    pub(crate) fn render_metadata_node(
        &self,
        node: &MetadataNode,
        depth: usize,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let indent = px(10.0 + (depth as f32) * 14.0);
        let conn_id = node.connection_id;
        let node_id = node.id.clone();
        let node_path = node.path.clone();
        let loaded = node.loaded;
        let loading = node.loading;
        let expanded = node.expanded;
        let has_children = node.has_children;
        let name = node.name.clone();
        let detail = node.detail.clone();
        let kind_icon = Self::node_icon(node.kind);
        let can_open_data = matches!(
            node.kind,
            MetadataNodeKind::Table | MetadataNodeKind::View | MetadataNodeKind::MaterializedView
        ) && node.database.is_some()
            && node.schema.is_some();
        let open_db = node.database.clone().unwrap_or_default();
        let open_schema = node.schema.clone().unwrap_or_default();
        let open_table = node.name.clone();
        let open_data_id = format!("open-data-{node_id}");
        let open_ddl_id = format!("open-ddl-{node_id}");
        let new_tbl_id = format!("new-tbl-{node_id}");
        let is_schema = node.kind == MetadataNodeKind::Schema && node.database.is_some();
        let is_table = node.kind == MetadataNodeKind::Table
            && node.database.is_some()
            && node.schema.is_some();
        let sch_db = node.database.clone().unwrap_or_default();
        let sch_name = node.name.clone();
        let erd_db = sch_db.clone();
        let erd_schema = sch_name.clone();
        let open_erd_id = format!("open-erd-{node_id}");
        let ddl_db = open_db.clone();
        let ddl_schema = open_schema.clone();
        let ddl_table = open_table.clone();

        let chevron = if has_children {
            Some(if expanded {
                IconName::ArrowDown
            } else {
                IconName::ArrowRight
            })
        } else {
            None
        };

        let mut container = div().flex().flex_col().child(
            div()
                .id(SharedString::from(format!("node-{node_id}")))
                .pl(indent)
                .pr_2()
                .py(px(3.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .hover(|h| h.bg(palette.surface_elevated))
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter_focused = false;
                    this.toggle_or_load_node(
                        conn_id,
                        node_id.clone(),
                        node_path.clone(),
                        loaded,
                        loading,
                        cx,
                    );
                }))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .when_some(chevron, |s, ch| {
                            s.child(icon(ch, 12.0, palette.text_secondary))
                        })
                        .when(chevron.is_none(), |s| s.child(div().w(px(12.0))))
                        .child(icon(
                            kind_icon,
                            13.0,
                            match node.kind {
                                MetadataNodeKind::Database
                                | MetadataNodeKind::Table
                                | MetadataNodeKind::PrimaryKey => palette.primary,
                                MetadataNodeKind::ForeignKey => palette.warning,
                                _ => palette.text_secondary,
                            },
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .truncate()
                                .child(name),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .when(loading, |s| {
                            s.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("Carregando..."),
                            )
                        })
                        .when(!loading && detail.is_some(), |s| {
                            s.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(detail.unwrap_or_default()),
                            )
                        })
                        .when(is_table, |s| {
                            s.child(
                                div()
                                    .id(SharedString::from(open_ddl_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_table_structure(
                                            conn_id,
                                            ddl_db.clone(),
                                            ddl_schema.clone(),
                                            ddl_table.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Edit, 11.0, palette.text_secondary)),
                            )
                        })
                        .when(can_open_data, |s| {
                            s.child(
                                div()
                                    .id(SharedString::from(open_data_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_table_data(
                                            conn_id,
                                            open_db.clone(),
                                            open_schema.clone(),
                                            open_table.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Table, 11.0, palette.primary)),
                            )
                        })
                        .when(is_schema, |s| {
                            s.child(
                                div()
                                    .id(SharedString::from(open_erd_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_erd(
                                            conn_id,
                                            erd_db.clone(),
                                            erd_schema.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::LayoutLeft, 11.0, palette.warning)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(new_tbl_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_new_table_editor(
                                            conn_id,
                                            sch_db.clone(),
                                            sch_name.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Add, 11.0, palette.primary)),
                            )
                        }),
                ),
        );

        if expanded {
            if node.children.is_empty() && loaded {
                container = container.child(
                    div()
                        .pl(indent + px(26.0))
                        .py(px(2.0))
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .child("(vazio)"),
                );
            } else {
                for child in &node.children {
                    container =
                        container.child(self.render_metadata_node(child, depth + 1, palette, cx));
                }
            }
        }

        container.into_any_element()
    }


    pub(crate) fn render_sidebar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.state.settings.layout.sidebar_width;
        let filtered: Vec<ConnectionProfile> = self
            .state
            .filtered_connections()
            .into_iter()
            .cloned()
            .collect();
        let fav_only = self.state.navigator_favorites_only;
        let filter_text = self.state.navigator_filter.clone();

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
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("sb-add-conn")
                                    .p(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .tooltip(action_tooltip(
                                        "Nova Conexão",
                                        "Abre o assistente para criar e configurar uma nova conexão de banco de dados.",
                                        palette,
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_new_connection_dialog(cx);
                                    }))
                                    .child(icon(IconName::Add, 13.0, palette.primary)),
                            )
                            .child(
                                div()
                                    .id("sb-refresh")
                                    .p(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .tooltip(action_tooltip(
                                        "Atualizar Metadados",
                                        "Recarrega schemas, tabelas e objetos da conexão selecionada.",
                                        palette,
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(id) = this.state.selected_connection_id {
                                            this.refresh_connection_metadata(id, cx);
                                        } else {
                                            this.state.push_log(
                                                LogLevel::Info,
                                                "navigator",
                                                "Conecte-se a um banco para atualizar metadados.",
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child(icon(IconName::Refresh, 13.0, palette.text_secondary)),
                            ),
                    ),
            )
            .child(
                div()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("sb-filter-input")
                            .flex_1()
                            .h(px(26.0))
                            .px_2()
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if self.filter_focused {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(palette.background)
                            .cursor_text()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.filter_focused = true;
                                this.editor_focused = false;
                                cx.notify();
                            }))
                            .child(icon(IconName::Search, 12.0, palette.text_secondary))
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(if filter_text.is_empty() {
                                        palette.text_secondary
                                    } else {
                                        palette.text_primary
                                    })
                                    .child(if filter_text.is_empty() {
                                        "Filtrar conexões...".to_string()
                                    } else {
                                        filter_text
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("sb-filter-fav")
                            .h(px(26.0))
                            .w(px(26.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if fav_only {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if fav_only {
                                palette.primary_tint(0.14).into()
                            } else {
                                palette.background
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(action_tooltip(
                                if fav_only {
                                    "Mostrar Todas as Conexões"
                                } else {
                                    "Filtrar Favoritas"
                                },
                                if fav_only {
                                    "Exibe todas as conexões salvas na lista."
                                } else {
                                    "Exibe apenas as conexões marcadas como favoritas."
                                },
                                palette,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.toggle_favorites_only();
                                cx.notify();
                            }))
                            .child(icon(
                                if fav_only {
                                    IconName::StarFill
                                } else {
                                    IconName::Star
                                },
                                13.0,
                                if fav_only {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                },
                            )),
                    ),
            )
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .overflow_y_scroll()
                    .when(filtered.is_empty(), |s| {
                        s.child(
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
                                        .child(icon(IconName::Filter, 13.0, palette.primary))
                                        .child(
                                            div().text_xs().text_color(palette.text_primary).child(
                                                if self.state.connections.is_empty() {
                                                    "Nenhuma conexão salva"
                                                } else {
                                                    "Nenhum resultado para o filtro"
                                                },
                                            ),
                                        ),
                                )
                                .when(self.state.connections.is_empty(), |b| {
                                    b.child(
                                        div()
                                            .id("sb-empty-new-conn")
                                            .px_2()
                                            .py_1()
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap_1()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_new_connection_dialog(cx);
                                            }))
                                            .child(icon(
                                                IconName::Add,
                                                12.0,
                                                palette.text_on_primary,
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_on_primary)
                                                    .child("Criar Nova Conexão"),
                                            ),
                                    )
                                }),
                        )
                    })
                    .children(filtered.into_iter().map(|conn| {
                        let id = conn.id;
                        let is_connected = self.state.connected_ids.contains(&id);
                        let is_connecting = self.state.connecting_ids.contains(&id);
                        let is_fav = conn.favorite;
                        let is_drag_source = self.conn_drag_source == Some(id);
                        let is_drag_target = self.conn_drag_source.is_some_and(|s| s != id)
                            && self.conn_drag_over == Some(id);
                        let roots = self
                            .state
                            .navigator_trees
                            .get(&id)
                            .cloned()
                            .unwrap_or_default();

                        div()
                            .id(SharedString::from(format!("conn-card-{id}")))
                            .w_full()
                            .overflow_hidden()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(if is_drag_target || is_connected {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if is_drag_target {
                                palette.primary_tint(0.12)
                            } else if is_drag_source {
                                palette.primary_tint(0.06)
                            } else {
                                gpui::Hsla::from(palette.background)
                            })
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.conn_drag_source = Some(id);
                                    this.conn_drag_over = Some(id);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.conn_drag_source.is_some()
                                    && this.conn_drag_over != Some(id)
                                {
                                    this.conn_drag_over = Some(id);
                                    cx.notify();
                                }
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(src) = this.conn_drag_source.take() {
                                        this.conn_drag_over = None;
                                        if src != id && this.state.reorder_connection(src, id) {
                                            this.persist_connections();
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .min_w_0()
                                    .cursor_grab()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "conn-driver-{id}"
                                                    )))
                                                    .relative()
                                                    .size(px(22.0))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .tooltip(action_tooltip(
                                                        format!(
                                                            "{} • {}",
                                                            conn.driver.display_name(),
                                                            if is_connecting {
                                                                "Conectando..."
                                                            } else if is_connected {
                                                                "Online"
                                                            } else {
                                                                "Offline"
                                                            }
                                                        ),
                                                        format!(
                                                            "Endpoint: {} — arraste o card para reordenar.",
                                                            conn.endpoint_label()
                                                        ),
                                                        palette,
                                                    ))
                                                    .child(driver_logo(conn.driver, 18.0))
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .right_0()
                                                            .bottom_0()
                                                            .size(px(7.0))
                                                            .rounded(px(4.0))
                                                            .border_1()
                                                            .border_color(palette.background)
                                                            .bg(if is_connected {
                                                                palette.success
                                                            } else if is_connecting {
                                                                palette.warning
                                                            } else {
                                                                palette.border
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_primary)
                                                    .truncate()
                                                    .child(conn.name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .flex_shrink_0()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("fav-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .tooltip(action_tooltip(
                                                        if is_fav {
                                                            "Remover dos Favoritos"
                                                        } else {
                                                            "Favoritar Conexão"
                                                        },
                                                        if is_fav {
                                                            "Remove esta conexão da lista de favoritas."
                                                        } else {
                                                            "Marca esta conexão como favorita para acesso rápido."
                                                        },
                                                        palette,
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.state.toggle_favorite_connection(id);
                                                        this.persist_connections();
                                                        cx.notify();
                                                    }))
                                                    .child(icon(
                                                        if is_fav {
                                                            IconName::StarFill
                                                        } else {
                                                            IconName::Star
                                                        },
                                                        12.0,
                                                        if is_fav {
                                                            palette.primary
                                                        } else {
                                                            palette.text_secondary
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "conn-toggle-{id}"
                                                    )))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .tooltip(action_tooltip(
                                                        if is_connected {
                                                            "Desconectar"
                                                        } else {
                                                            "Conectar"
                                                        },
                                                        if is_connected {
                                                            "Encerra a sessão ativa com este banco de dados."
                                                        } else {
                                                            "Estabelece conexão e carrega os metadados do banco."
                                                        },
                                                        palette,
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if is_connected {
                                                            this.disconnect_profile(id, cx);
                                                        } else {
                                                            this.connect_profile(id, cx);
                                                        }
                                                    }))
                                                    .child(icon(
                                                        if is_connected {
                                                            IconName::Plug2
                                                        } else {
                                                            IconName::Plug
                                                        },
                                                        12.0,
                                                        if is_connected {
                                                            palette.error
                                                        } else {
                                                            palette.success
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("edit-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .tooltip(action_tooltip(
                                                        "Editar Conexão",
                                                        "Altera host, porta, credenciais, SSL ou propriedades desta conexão.",
                                                        palette,
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.open_edit_connection_dialog(id, cx);
                                                    }))
                                                    .child(icon(
                                                        IconName::Edit,
                                                        12.0,
                                                        palette.text_secondary,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("dup-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .tooltip(action_tooltip(
                                                        "Duplicar Conexão",
                                                        "Cria uma cópia desta conexão com as mesmas configurações.",
                                                        palette,
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.duplicate_profile(id, cx);
                                                    }))
                                                    .child(icon(
                                                        IconName::FileCopy,
                                                        12.0,
                                                        palette.text_secondary,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("del-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .tooltip(action_tooltip(
                                                        "Excluir Conexão",
                                                        "Remove permanentemente esta conexão da lista salva.",
                                                        palette,
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.delete_profile(id, cx);
                                                    }))
                                                    .child(icon(
                                                        IconName::DeleteBin,
                                                        12.0,
                                                        palette.error,
                                                    )),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(conn.endpoint_label()),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(if is_connecting {
                                            "Conectando..."
                                        } else if is_connected {
                                            "Online"
                                        } else {
                                            "Offline"
                                        }),
                                    ),
                            )
                            .when(is_connected && !roots.is_empty(), |s| {
                                s.child(
                                    div()
                                        .pt_1()
                                        .border_t_1()
                                        .border_color(palette.border)
                                        .flex()
                                        .flex_col()
                                        .children(
                                            roots.iter().map(|n| {
                                                self.render_metadata_node(n, 0, palette, cx)
                                            }),
                                        ),
                                )
                            })
                    })),
            )
    }


    pub(crate) fn render_connection_dialog(
        &self,
        dialog: &ConnectionDialogState,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_editing = dialog.editing_id.is_some();
        let selected_driver = dialog.driver;
        let active_field = dialog.active_field;
        let ssl_mode = dialog.ssl_mode;
        let favorite = dialog.favorite;
        let testing = dialog.testing;
        let feedback = dialog.test_feedback.clone();
        let error_msg = dialog.error_message.clone();

        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(palette.backdrop())
            .flex()
            .items_center()
            .justify_center()
            .id("conn-dialog-backdrop")
            .on_click(cx.listener(|this, _, _, cx| {
                this.connection_dialog = None;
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
                                    .child(driver_logo(selected_driver, 20.0))
                                    .child(div().text_sm().text_color(palette.text_primary).child(
                                        if is_editing {
                                            format!(
                                                "Editar Conexão — {}",
                                                selected_driver.display_name()
                                            )
                                        } else {
                                            format!(
                                                "Nova Conexão — {}",
                                                selected_driver.display_name()
                                            )
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("conn-dialog-close")
                                    .p_1()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.background))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.connection_dialog = None;
                                        cx.notify();
                                    }))
                                    .child(icon(IconName::Close, 14.0, palette.text_secondary)),
                            ),
                    )
                    .child(
                        div()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when(!is_editing, |s| {
                                s.child(div().pb_2().flex().flex_wrap().gap_1().children(
                                    DriverKind::PRIMARY_UI_DRIVERS.iter().copied().map(|kind| {
                                        let active = kind == selected_driver;
                                        div()
                                            .id(SharedString::from(format!(
                                                "drv-pick-{}",
                                                kind.driver_id()
                                            )))
                                            .px_2()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .border_1()
                                            .border_color(if active {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .bg(if active {
                                                palette.primary_tint(0.18)
                                            } else {
                                                gpui::Hsla::from(palette.background)
                                            })
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(d) = this.connection_dialog.as_mut() {
                                                    d.set_driver(kind);
                                                }
                                                cx.notify();
                                            }))
                                            .child(driver_logo(kind, 16.0))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if active {
                                                        palette.primary
                                                    } else {
                                                        palette.text_secondary
                                                    })
                                                    .child(match kind {
                                                        DriverKind::SqlServer => "SQL Server",
                                                        DriverKind::Oracle => "Oracle",
                                                        other => other.display_name(),
                                                    }),
                                            )
                                    }),
                                ))
                            })
                            .children(
                                ConnectionField::visible_for(selected_driver)
                                    .iter()
                                    .copied()
                                    .map(|field| {
                                        let focused = field == active_field;
                                        let value = dialog.display_value(field);
                                        let lbl = field.label_for(selected_driver);
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .w(px(124.0))
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child(lbl),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("cf-{lbl}")))
                                                    .flex_1()
                                                    .h(px(30.0))
                                                    .px_2()
                                                    .rounded(px(5.0))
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
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if let Some(d) =
                                                            this.connection_dialog.as_mut()
                                                        {
                                                            d.active_field = field;
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .text_xs()
                                                    .text_color(palette.text_primary)
                                                    .child(if focused {
                                                        format!("{value}|")
                                                    } else {
                                                        value
                                                    }),
                                            )
                                    }),
                            )
                            .when(!selected_driver.is_file_based(), |s| {
                                s.child(
                                    div()
                                        .pt_1()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            div()
                                                .w(px(124.0))
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child(icon(
                                                    IconName::ShieldCheck,
                                                    12.0,
                                                    palette.primary,
                                                ))
                                                .child("SSL/TLS"),
                                        )
                                        .child(div().flex().flex_wrap().gap_1().children(
                                            SslMode::ALL.iter().copied().map(|mode| {
                                                let selected = mode == ssl_mode;
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ssl-{}",
                                                        mode.label()
                                                    )))
                                                    .px_2()
                                                    .py(px(3.0))
                                                    .rounded(px(4.0))
                                                    .border_1()
                                                    .border_color(if selected {
                                                        palette.primary
                                                    } else {
                                                        palette.border
                                                    })
                                                    .bg(if selected {
                                                        palette.primary_tint(0.18).into()
                                                    } else {
                                                        palette.background
                                                    })
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .text_color(if selected {
                                                        palette.primary
                                                    } else {
                                                        palette.text_secondary
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if let Some(d) =
                                                            this.connection_dialog.as_mut()
                                                        {
                                                            d.ssl_mode = mode;
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(mode.label())
                                            }),
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .pt_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .id("conn-dialog-fav")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(d) = this.connection_dialog.as_mut() {
                                            d.favorite = !d.favorite;
                                        }
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        if favorite {
                                            IconName::StarFill
                                        } else {
                                            IconName::Star
                                        },
                                        14.0,
                                        if favorite {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Marcar conexão como favorita"),
                                    ),
                            )
                            .when_some(error_msg, |s, msg| {
                                s.child(
                                    div()
                                        .p_2()
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .bg(palette.background)
                                        .text_xs()
                                        .text_color(palette.error)
                                        .child(msg),
                                )
                            })
                            .when_some(feedback, |s, (ok, msg)| {
                                s.child(
                                    div()
                                        .p_2()
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(if ok {
                                            palette.success
                                        } else {
                                            palette.error
                                        })
                                        .bg(palette.background)
                                        .text_xs()
                                        .text_color(if ok {
                                            palette.success
                                        } else {
                                            palette.error
                                        })
                                        .child(msg),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(palette.border)
                            .bg(palette.surface_elevated)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("conn-dialog-test")
                                    .px_3()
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
                                        cx.stop_propagation();
                                        this.test_connection_from_dialog(cx);
                                    }))
                                    .child(icon(IconName::Plug, 13.0, palette.primary))
                                    .child(div().text_xs().text_color(palette.text_primary).child(
                                        if testing {
                                            "Testando..."
                                        } else {
                                            "Testar Conexão"
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("conn-dialog-cancel")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .border_1()
                                            .border_color(palette.border)
                                            .bg(palette.surface)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.connection_dialog = None;
                                                cx.notify();
                                            }))
                                            .child("Cancelar"),
                                    )
                                    .child(
                                        div()
                                            .id("conn-dialog-save")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.submit_connection_dialog(cx);
                                            }))
                                            .child("Salvar"),
                                    ),
                            ),
                    ),
            )
    }
}
