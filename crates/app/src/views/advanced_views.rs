use std::path::PathBuf;

use gpui::{AnyElement, ClipboardItem, Context, MouseButton, SharedString, div, prelude::*, px};
use rust_dbeaver_core::{
    BottomPanelTab, ExecutionPlanNode, LogLevel, QueryResultSet, TransferExportOptions,
    TransferFormat, TransferMode, TransferReport, WorkspaceTab, auto_layout_erd,
    build_import_insert_statements, export_erd_mermaid, export_result_set,
    generate_create_role_sql, generate_drop_role_sql, generate_grant_sql, generate_revoke_sql,
    parse_csv_rows, parse_json_rows,
};
use rust_dbeaver_sql::{line_col_to_byte_offset, statement_at_offset};
use rust_dbeaver_storage::{read_transfer_file, write_transfer_file};
use uuid::Uuid;

use crate::advanced_tools::{ErdDragState, MonitoringSubTab, TransferField, UserField};
use crate::app_view::RootView;
use crate::assets::{IconName, icon};
use crate::structure_editor::DestructiveConfirmState;
use crate::theme::ThemePalette;

impl RootView {
    /// Abre a aba de Execution Plan para a instrução SQL atual do editor ativo.
    pub(crate) fn run_explain_for_active_sql(&mut self, analyze: bool, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_sql_connection_id() else {
            self.state.push_message(
                true,
                "Conecte-se a um servidor PostgreSQL para executar EXPLAIN.",
            );
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        };

        let sql = match self.state.active_tab_ref() {
            Some(WorkspaceTab::SqlEditor {
                content,
                cursor_line,
                cursor_col,
                ..
            }) => {
                let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
                statement_at_offset(content, offset)
                    .map(|s| s.text)
                    .unwrap_or_else(|| content.trim().to_string())
            }
            _ => String::new(),
        };

        if sql.trim().is_empty() {
            self.state.push_message(
                true,
                "Abra um SQL Editor com uma consulta válida para executar EXPLAIN.",
            );
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        }

        let tab_idx = self
            .state
            .open_execution_plan_tab(conn_id, sql.clone(), analyze);
        let rx = self.bridge.explain_query(conn_id, sql, analyze);
        self.state.push_log(
            LogLevel::Info,
            "explain",
            if analyze {
                "Executando EXPLAIN ANALYZE..."
            } else {
                "Executando EXPLAIN..."
            },
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::ExecutionPlan {
                    loading,
                    plan,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(parsed)) => {
                            *plan = Some(parsed);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Canal assíncrono do EXPLAIN encerrado.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Abre ou atualiza a aba de Monitoramento para a conexão indicada.
    pub(crate) fn open_monitoring(
        &mut self,
        conn_id: Uuid,
        conn_name: &str,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.state.open_monitoring_tab(conn_id, conn_name);
        self.refresh_monitoring_tab(tab_idx, conn_id, cx);
    }

    pub(crate) fn refresh_monitoring_tab(
        &mut self,
        tab_idx: usize,
        conn_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        if let Some(WorkspaceTab::Monitoring { loading, error, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            *loading = true;
            *error = None;
        }
        let rx = self.bridge.fetch_monitoring_snapshot(conn_id);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::Monitoring {
                    loading,
                    snapshot,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(snap)) => {
                            *snapshot = Some(snap);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Falha interna ao coletar monitoramento.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn control_backend_session(
        &mut self,
        tab_idx: usize,
        conn_id: Uuid,
        pid: i32,
        terminate: bool,
        cx: &mut Context<Self>,
    ) {
        let rx = self.bridge.control_session_backend(conn_id, pid, terminate);
        let action = if terminate { "encerrar" } else { "cancelar" };
        self.state.push_log(
            LogLevel::Info,
            "monitor",
            format!("Solicitando {action} backend PID {pid}..."),
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(true)) => {
                        this.state.push_message(
                            false,
                            format!("Sinal enviado com sucesso para PID {pid} ({action})."),
                        );
                        this.refresh_monitoring_tab(tab_idx, conn_id, cx);
                    }
                    Ok(Ok(false)) => {
                        this.state.push_message(
                            true,
                            format!("Servidor retornou false ao tentar {action} PID {pid}."),
                        );
                    }
                    Ok(Err(err)) => {
                        this.state.push_message(true, err.to_string());
                    }
                    Err(_) => {
                        this.state.push_message(true, "Canal assíncrono encerrado.");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Abre ou atualiza a aba de ER Diagram para um schema.
    pub(crate) fn open_erd(
        &mut self,
        conn_id: Uuid,
        database: String,
        schema: String,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self
            .state
            .open_erd_tab(conn_id, database.clone(), schema.clone());
        self.refresh_erd_tab(tab_idx, conn_id, database, schema, cx);
    }

    pub(crate) fn refresh_erd_tab(
        &mut self,
        tab_idx: usize,
        conn_id: Uuid,
        database: String,
        schema: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(WorkspaceTab::ErDiagram { loading, error, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            *loading = true;
            *error = None;
        }
        let rx = self.bridge.fetch_schema_erd(conn_id, database, schema);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::ErDiagram {
                    loading,
                    diagram,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(erd)) => {
                            *diagram = Some(erd);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Falha interna ao carregar ER Diagram.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Abre a aba de Data Transfer pré-preenchida com caminho padrão e opções.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_data_transfer(
        &mut self,
        conn_id: Option<Uuid>,
        database: String,
        schema: String,
        table: String,
        source_result: Option<QueryResultSet>,
        mode: TransferMode,
        cx: &mut Context<Self>,
    ) {
        let base_name = if table.trim().is_empty() {
            "exportacao"
        } else {
            table.trim()
        };
        let ext = self.transfer_form.format.extension();
        self.transfer_form.mode = mode;
        self.transfer_form.delimiter = self.state.settings.data_formats.csv_delimiter.clone();
        self.transfer_form.include_header = self.state.settings.data_formats.export_include_header;
        self.transfer_form.null_repr = self.state.settings.data_formats.null_display.clone();
        self.transfer_form.batch_size = self
            .state
            .settings
            .data_formats
            .import_batch_size
            .to_string();
        self.transfer_form.file_path = self
            .exports_dir
            .join(format!("{base_name}.{ext}"))
            .display()
            .to_string();
        self.transfer_form.active_field = None;
        self.state
            .open_data_transfer_tab(conn_id, database, schema, table, source_result);
        cx.notify();
    }

    pub(crate) fn execute_data_transfer(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::DataTransfer {
            connection_id,
            database,
            schema,
            table,
            source_result,
            ..
        }) = self.state.tabs.get(tab_idx).cloned()
        else {
            return;
        };

        let file_path = self.transfer_form.file_path.trim().to_string();
        if file_path.is_empty() {
            if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                self.state.tabs.get_mut(tab_idx)
            {
                *last_error = Some("Informe o caminho completo do arquivo.".into());
            }
            cx.notify();
            return;
        }

        let format = self.transfer_form.format;
        let delimiter = self.transfer_form.delimiter_char();
        let include_header = self.transfer_form.include_header;
        let null_repr = self.transfer_form.null_repr.clone();
        let batch_size = self.transfer_form.parsed_batch_size();
        let mode = self.transfer_form.mode;
        let started = std::time::Instant::now();

        match mode {
            TransferMode::Export => {
                let Some(result) = source_result else {
                    if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                        self.state.tabs.get_mut(tab_idx)
                    {
                        *last_error = Some(
                            "Nenhum conjunto de dados carregado. Abra a aba a partir do Data Grid ou de um resultado SQL."
                                .into(),
                        );
                    }
                    cx.notify();
                    return;
                };
                let fq_table = if table.trim().is_empty() {
                    String::new()
                } else if schema.trim().is_empty() {
                    table.clone()
                } else {
                    format!("{schema}.{table}")
                };
                let content = export_result_set(
                    &result,
                    &TransferExportOptions {
                        format,
                        delimiter,
                        include_header,
                        null_repr,
                        table_name: fq_table,
                    },
                );
                let target_path = PathBuf::from(&file_path);
                match write_transfer_file(&target_path, &content) {
                    Ok(saved) => {
                        let report = TransferReport {
                            mode,
                            format,
                            rows_processed: result.rows.len(),
                            statements_executed: 0,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            file_path: saved.display().to_string(),
                        };
                        if let Some(WorkspaceTab::DataTransfer {
                            last_report,
                            last_error,
                            ..
                        }) = self.state.tabs.get_mut(tab_idx)
                        {
                            *last_report = Some(report);
                            *last_error = None;
                        }
                        self.state.push_log(
                            LogLevel::Info,
                            "transfer",
                            format!(
                                "Exportadas {} linha(s) em {} para {}.",
                                result.rows.len(),
                                format.label(),
                                saved.display()
                            ),
                        );
                    }
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            }
            TransferMode::Import => {
                let Some(conn_id) = connection_id else {
                    if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                        self.state.tabs.get_mut(tab_idx)
                    {
                        *last_error = Some(
                            "Conecte-se a um banco PostgreSQL para executar importação.".into(),
                        );
                    }
                    cx.notify();
                    return;
                };
                let raw = match read_transfer_file(std::path::Path::new(&file_path)) {
                    Ok(txt) => txt,
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                };
                let parsed = match format {
                    TransferFormat::Csv => parse_csv_rows(&raw, delimiter, include_header),
                    TransferFormat::Txt => parse_csv_rows(&raw, '\t', include_header),
                    TransferFormat::Json => parse_json_rows(&raw),
                    TransferFormat::Sql | TransferFormat::Xml => Err(rust_dbeaver_core::CoreError::Validation(
                        "Importação direta suportada para CSV, TXT e JSON. Para SQL use o SQL Editor."
                            .into(),
                    )),
                };
                let (cols, rows) = match parsed {
                    Ok(pair) => pair,
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                };
                let row_count = rows.len();
                let stmts = match build_import_insert_statements(
                    &schema, &table, &cols, &rows, &null_repr, batch_size,
                ) {
                    Ok(s) => s,
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                };
                let stmt_count = stmts.len();
                if let Some(WorkspaceTab::DataTransfer {
                    running,
                    last_error,
                    ..
                }) = self.state.tabs.get_mut(tab_idx)
                {
                    *running = true;
                    *last_error = None;
                }
                let rx = self.bridge.apply_table_changes(conn_id, database, stmts);
                cx.notify();

                cx.spawn(async move |this, cx| {
                    let outcome = rx.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(WorkspaceTab::DataTransfer {
                            running,
                            last_report,
                            last_error,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                            match outcome {
                                Ok(Ok(_)) => {
                                    *last_report = Some(TransferReport {
                                        mode,
                                        format,
                                        rows_processed: row_count,
                                        statements_executed: stmt_count,
                                        elapsed_ms: started.elapsed().as_millis() as u64,
                                        file_path: file_path.clone(),
                                    });
                                    *last_error = None;
                                }
                                Ok(Err(err)) => {
                                    *last_error = Some(err.to_string());
                                }
                                Err(_) => {
                                    *last_error =
                                        Some("Canal assíncrono de importação encerrado.".into());
                                }
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Abre ou atualiza a aba de gerenciamento de Usuários, Roles e Grants.
    pub(crate) fn open_user_manager(
        &mut self,
        conn_id: Uuid,
        conn_name: &str,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.state.open_user_manager_tab(conn_id, conn_name);
        self.refresh_user_manager_tab(tab_idx, conn_id, cx);
    }

    pub(crate) fn refresh_user_manager_tab(
        &mut self,
        tab_idx: usize,
        conn_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        if let Some(WorkspaceTab::UserManager { loading, error, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            *loading = true;
            *error = None;
        }
        let rx = self.bridge.fetch_roles_snapshot(conn_id);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::UserManager {
                    loading,
                    snapshot,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(snap)) => {
                            *snapshot = Some(snap);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Falha interna ao carregar roles e permissões.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn run_role_sql(
        &mut self,
        tab_idx: usize,
        conn_id: Uuid,
        sql: String,
        cx: &mut Context<Self>,
    ) {
        let rx = self.bridge.execute_query(conn_id, sql.clone(), 10);
        self.state.push_log(LogLevel::Info, "roles", sql);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(_)) => {
                        this.state
                            .push_message(false, "Operação de role/permissão aplicada.");
                        this.refresh_user_manager_tab(tab_idx, conn_id, cx);
                    }
                    Ok(Err(err)) => {
                        this.state.push_message(true, err.to_string());
                    }
                    Err(_) => {
                        this.state.push_message(true, "Canal assíncrono encerrado.");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn handle_transfer_form_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.transfer_form.active_field = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.input_select_all = false;
            self.execute_data_transfer(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(target) = self.transfer_form.active_text_mut() {
            Self::apply_single_line_input_key(target, &mut sel_all, key, mods, key_char, false, cx)
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn handle_user_form_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.user_form.active_field = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(target) = self.user_form.active_text_mut() {
            Self::apply_single_line_input_key(target, &mut sel_all, key, mods, key_char, false, cx)
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn render_plan_node_rows(
        node: &ExecutionPlanNode,
        depth: usize,
        max_cost: f64,
        palette: &ThemePalette,
        out: &mut Vec<AnyElement>,
    ) {
        let ratio = if max_cost > 0.0 {
            (node.total_cost / max_cost).clamp(0.03, 1.0)
        } else {
            0.05
        };
        let bar_w = (ratio * 140.0) as f32;
        let indent = px((depth as f32) * 18.0);
        let rel_label = match (&node.relation, &node.alias) {
            (Some(r), Some(a)) if r != a => format!(" on {r} ({a})"),
            (Some(r), _) => format!(" on {r}"),
            _ => String::new(),
        };
        let actual_label = match (node.actual_time_ms, node.actual_rows) {
            (Some(t), Some(r)) => format!(" · actual: {t:.2} ms / {r:.0} rows"),
            _ => String::new(),
        };

        out.push(
            div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(palette.border)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .pl(indent)
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .child(format!("{}{}", node.node_type, rel_label)),
                                )
                                .child(div().text_xs().text_color(palette.text_secondary).child(
                                    format!(
                                        "cost: {:.2}..{:.2} · rows: {:.0}{}",
                                        node.startup_cost,
                                        node.total_cost,
                                        node.plan_rows,
                                        actual_label
                                    ),
                                )),
                        )
                        .when_some(node.index_cond.clone(), |s, cond| {
                            s.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.success)
                                    .child(format!("Index Cond: {cond}")),
                            )
                        })
                        .when_some(node.filter.clone(), |s, flt| {
                            s.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.warning)
                                    .child(format!("Filter: {flt}")),
                            )
                        }),
                )
                .child(
                    div()
                        .w(px(140.0))
                        .h(px(8.0))
                        .rounded(px(4.0))
                        .bg(palette.surface_elevated)
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(
                            div()
                                .h_full()
                                .w(px(bar_w))
                                .rounded(px(4.0))
                                .bg(palette.primary),
                        ),
                )
                .into_any_element(),
        );

        for child in &node.children {
            Self::render_plan_node_rows(child, depth + 1, max_cost, palette, out);
        }
    }

    pub(crate) fn render_execution_plan_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::ExecutionPlan {
            sql,
            analyze,
            loading,
            show_raw_json,
            plan,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let sql = sql.clone();
        let analyze = *analyze;
        let loading = *loading;
        let show_raw_json = *show_raw_json;
        let plan = plan.clone();
        let error = error.clone();

        let body: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Gerando plano de execução no servidor...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(plan) = plan {
            if show_raw_json {
                div()
                    .p_3()
                    .text_xs()
                    .text_color(palette.text_primary)
                    .child(plan.raw_json)
                    .into_any_element()
            } else if let Some(root) = &plan.root {
                let mut rows = Vec::new();
                Self::render_plan_node_rows(root, 0, root.total_cost, palette, &mut rows);
                div().flex().flex_col().children(rows).into_any_element()
            } else {
                div()
                    .p_4()
                    .text_xs()
                    .text_color(palette.text_secondary)
                    .child("Plano retornado sem nó raiz.")
                    .into_any_element()
            }
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem plano carregado.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Flashlight, 14.0, palette.primary))
                            .child(div().text_xs().text_color(palette.text_primary).child(
                                if analyze {
                                    "EXPLAIN ANALYZE"
                                } else {
                                    "EXPLAIN"
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .truncate()
                                    .child(sql),
                            ),
                    )
                    .child(
                        div()
                            .id("explain-toggle-json")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(WorkspaceTab::ExecutionPlan { show_raw_json, .. }) =
                                    this.state.tabs.get_mut(tab_idx)
                                {
                                    *show_raw_json = !*show_raw_json;
                                    cx.notify();
                                }
                            }))
                            .child(if show_raw_json {
                                "Ver Árvore"
                            } else {
                                "Ver JSON"
                            }),
                    ),
            )
            .child(
                div()
                    .id("explain-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    pub(crate) fn render_monitoring_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::Monitoring {
            connection_id,
            loading,
            snapshot,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };
        let conn_id = *connection_id;
        let loading = *loading;
        let snapshot = snapshot.clone();
        let error = error.clone();
        let sub = self.monitoring_subtab;

        let content: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Coletando métricas do servidor...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(snap) = snapshot {
            match sub {
                MonitoringSubTab::Sessions => div()
                    .flex()
                    .flex_col()
                    .children(snap.sessions.iter().map(|s| {
                        let pid = s.pid;
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(palette.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.primary)
                                                    .child(format!("PID {pid}")),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_primary)
                                                    .child(format!("{}@{}", s.user, s.database)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if s.state == "active" {
                                                        palette.success
                                                    } else {
                                                        palette.text_secondary
                                                    })
                                                    .child(format!(
                                                        "{} · {} ms",
                                                        s.state, s.duration_ms
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .truncate()
                                            .child(s.query.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("mon-cancel-{pid}")))
                                            .px_2()
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.warning)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.warning)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.control_backend_session(
                                                    tab_idx, conn_id, pid, false, cx,
                                                );
                                            }))
                                            .child("Cancelar"),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("mon-term-{pid}")))
                                            .px_2()
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.error)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.error)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.control_backend_session(
                                                    tab_idx, conn_id, pid, true, cx,
                                                );
                                            }))
                                            .child("Encerrar"),
                                    ),
                            )
                    }))
                    .into_any_element(),
                MonitoringSubTab::Locks => div()
                    .flex()
                    .flex_col()
                    .children(snap.locks.iter().map(|l| {
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(palette.border)
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child(format!("PID {}", l.pid)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(format!("{} · {}", l.lock_type, l.mode)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if l.granted {
                                        palette.success
                                    } else {
                                        palette.error
                                    })
                                    .child(if l.granted { "GRANTED" } else { "WAITING" }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .truncate()
                                    .child(l.relation.clone()),
                            )
                    }))
                    .into_any_element(),
                MonitoringSubTab::Stats => div()
                    .flex()
                    .flex_col()
                    .children(snap.db_stats.iter().map(|st| {
                        let mb = (st.size_bytes as f64) / (1024.0 * 1024.0);
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(palette.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.primary)
                                            .child(st.database.clone()),
                                    )
                                    .child(
                                        div().text_xs().text_color(palette.text_secondary).child(
                                            format!(
                                                "conexões: {} · commits: {} · rollbacks: {}",
                                                st.num_backends, st.xact_commit, st.xact_rollback
                                            ),
                                        ),
                                    ),
                            )
                            .child(div().text_xs().text_color(palette.success).child(format!(
                                "cache hit: {:.1}% · {:.1} MB",
                                st.cache_hit_ratio, mb
                            )))
                    }))
                    .into_any_element(),
            }
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem snapshot carregado.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div().flex().items_center().gap_2().children(
                            [
                                (MonitoringSubTab::Sessions, "Sessões"),
                                (MonitoringSubTab::Locks, "Locks"),
                                (MonitoringSubTab::Stats, "Estatísticas"),
                            ]
                            .into_iter()
                            .map(|(tab, label)| {
                                let active = sub == tab;
                                div()
                                    .id(SharedString::from(format!("mon-tab-{label}")))
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .bg(if active {
                                        palette.primary_tint(0.22)
                                    } else {
                                        gpui::Hsla::from(palette.surface_elevated)
                                    })
                                    .text_xs()
                                    .text_color(if active {
                                        palette.primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.monitoring_subtab = tab;
                                        cx.notify();
                                    }))
                                    .child(label)
                            }),
                        ),
                    )
                    .child(
                        div()
                            .id("mon-refresh")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.refresh_monitoring_tab(tab_idx, conn_id, cx);
                            }))
                            .child(icon(IconName::Refresh, 12.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Atualizar"),
                            ),
                    ),
            )
            .child(
                div()
                    .id("mon-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
            .into_any_element()
    }

    pub(crate) fn render_erd_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::ErDiagram {
            connection_id,
            database,
            schema,
            loading,
            diagram,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };
        let conn_id = *connection_id;
        let db = database.clone();
        let sc = schema.clone();
        let loading = *loading;
        let diagram = diagram.clone();
        let error = error.clone();
        let zoom_pct = diagram
            .as_ref()
            .map(|d| (d.zoom * 100.0) as i32)
            .unwrap_or(100);

        let canvas: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Gerando diagrama ER do schema...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(erd) = diagram {
            let zoom = erd.zoom.max(0.25);
            let pan_x = erd.pan_x;
            let pan_y = erd.pan_y;
            let relations = erd.relations.clone();
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .overflow_hidden()
                .child(
                    div()
                        .id("erd-canvas")
                        .flex_1()
                        .min_h_0()
                        .bg(palette.background)
                        .relative()
                        .overflow_hidden()
                        .cursor_grab()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, _| {
                                this.erd_drag = Some(ErdDragState::Pan {
                                    start_mouse_x: f32::from(ev.position.x),
                                    start_mouse_y: f32::from(ev.position.y),
                                    orig_pan_x: pan_x,
                                    orig_pan_y: pan_y,
                                });
                            }),
                        )
                        .children(erd.tables.iter().enumerate().map(|(t_idx, table)| {
                            let left = pan_x + table.x * zoom;
                            let top = pan_y + table.y * zoom;
                            let width = 230.0 * zoom;
                            let orig_x = table.x;
                            let orig_y = table.y;
                            div()
                                .id(SharedString::from(format!("erd-tbl-{t_idx}")))
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .w(px(width))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.surface)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("erd-hdr-{t_idx}")))
                                        .px_2()
                                        .py_1()
                                        .bg(palette.surface_elevated)
                                        .border_b_1()
                                        .border_color(palette.primary)
                                        .cursor_grab()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    this.erd_drag = Some(ErdDragState::Table {
                                                        index: t_idx,
                                                        start_mouse_x: f32::from(ev.position.x),
                                                        start_mouse_y: f32::from(ev.position.y),
                                                        orig_x,
                                                        orig_y,
                                                    });
                                                },
                                            ),
                                        )
                                        .child(icon(IconName::Table, 12.0, palette.primary))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(table.name.clone()),
                                        ),
                                )
                                .children(table.columns.iter().map(|col| {
                                    div()
                                        .px_2()
                                        .py(px(2.0))
                                        .border_b_1()
                                        .border_color(palette.border)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_1()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .min_w_0()
                                                .when(col.is_pk, |s| {
                                                    s.child(icon(
                                                        IconName::Key,
                                                        10.0,
                                                        palette.primary,
                                                    ))
                                                })
                                                .when(col.is_fk, |s| {
                                                    s.child(icon(
                                                        IconName::Key,
                                                        10.0,
                                                        palette.warning,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(palette.text_primary)
                                                        .truncate()
                                                        .child(col.name.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child(col.data_type.clone()),
                                        )
                                }))
                        })),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .flex_shrink_0()
                        .bg(palette.surface)
                        .border_l_1()
                        .border_color(palette.border)
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .id("erd-rels-scroll")
                        .overflow_y_scroll()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.primary)
                                .child(format!("Relacionamentos ({})", relations.len())),
                        )
                        .children(relations.into_iter().map(|rel| {
                            div()
                                .p_2()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.background)
                                .flex()
                                .flex_col()
                                .child(div().text_xs().text_color(palette.text_primary).child(
                                    format!(
                                        "{}.{} -> {}.{}",
                                        rel.source_table,
                                        rel.source_column,
                                        rel.target_table,
                                        rel.target_column
                                    ),
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(rel.name),
                                )
                        })),
                )
                .into_any_element()
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem diagrama.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::LayoutLeft, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(format!("ER Diagram: {db}.{sc}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("erd-zoom-out")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            erd.zoom = (erd.zoom - 0.15).max(0.4);
                                            cx.notify();
                                        }
                                    }))
                                    .child("-"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!("{zoom_pct}%")),
                            )
                            .child(
                                div()
                                    .id("erd-zoom-in")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            erd.zoom = (erd.zoom + 0.15).min(2.0);
                                            cx.notify();
                                        }
                                    }))
                                    .child("+"),
                            )
                            .child(
                                div()
                                    .id("erd-autolayout")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            auto_layout_erd(erd);
                                            erd.pan_x = 0.0;
                                            erd.pan_y = 0.0;
                                            cx.notify();
                                        }
                                    }))
                                    .child("Auto-Organizar"),
                            )
                            .child(
                                div()
                                    .id("erd-copy-mermaid")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.primary)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get(tab_idx)
                                        {
                                            let mermaid = export_erd_mermaid(erd);
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                mermaid,
                                            ));
                                            this.state.push_message(
                                                false,
                                                "Diagrama Mermaid copiado para a área de transferência.",
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child("Copiar Mermaid"),
                            )
                            .child(
                                div()
                                    .id("erd-refresh")
                                    .p_1()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.refresh_erd_tab(
                                            tab_idx,
                                            conn_id,
                                            db.clone(),
                                            sc.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Refresh, 12.0, palette.primary)),
                            ),
                    ),
            )
            .child(canvas)
            .into_any_element()
    }

    pub(crate) fn render_data_transfer_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(WorkspaceTab::DataTransfer {
            schema,
            table,
            source_result,
            running,
            last_report,
            last_error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let target_label = if table.is_empty() {
            "Resultado SQL em memória".to_string()
        } else {
            format!("{schema}.{table}")
        };
        let row_info = source_result
            .as_ref()
            .map(|r| format!("{} linha(s) pronta(s)", r.rows.len()))
            .unwrap_or_else(|| "Nenhum resultado em memória".into());
        let running = *running;
        let last_report = last_report.clone();
        let last_error = last_error.clone();
        let form = self.transfer_form.clone();

        let render_input = |id: &'static str,
                            label: &'static str,
                            value: String,
                            field: TransferField,
                            cx: &mut Context<Self>| {
            let focused = form.active_field == Some(field);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .child(label),
                )
                .child(
                    div()
                        .id(id)
                        .h(px(28.0))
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
                        .text_xs()
                        .text_color(palette.text_primary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.transfer_form.active_field = Some(field);
                            this.editor_focused = false;
                            this.filter_focused = false;
                            cx.notify();
                        }))
                        .child(value),
                )
        };

        div()
            .id("transfer-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Refresh, 16.0, palette.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child(format!("Data Transfer — {target_label}")),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(row_info),
                    ),
            )
            .child(
                div().flex().items_center().gap_2().children(
                    [
                        (TransferMode::Export, "Exportar"),
                        (TransferMode::Import, "Importar"),
                    ]
                    .into_iter()
                    .map(|(m, lbl)| {
                        let active = form.mode == m;
                        div()
                            .id(SharedString::from(format!("tr-mode-{lbl}")))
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
                                gpui::Hsla::from(palette.surface)
                            })
                            .cursor_pointer()
                            .text_xs()
                            .text_color(if active {
                                palette.primary
                            } else {
                                palette.text_secondary
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.transfer_form.mode = m;
                                cx.notify();
                            }))
                            .child(lbl)
                    }),
                ),
            )
            .child(div().flex().items_center().gap_2().children(
                TransferFormat::ALL.iter().copied().map(|fmt| {
                    let active = form.format == fmt;
                    div()
                        .id(SharedString::from(format!("tr-fmt-{}", fmt.label())))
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
                            this.transfer_form.format = fmt;
                            let p = PathBuf::from(&this.transfer_form.file_path);
                            this.transfer_form.file_path =
                                p.with_extension(fmt.extension()).display().to_string();
                            cx.notify();
                        }))
                        .child(fmt.label())
                }),
            ))
            .child(
                div()
                    .p_3()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(render_input(
                        "tr-file-path",
                        "Caminho do arquivo",
                        form.file_path.clone(),
                        TransferField::FilePath,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(div().w(px(100.0)).child(render_input(
                                "tr-delim",
                                "Delimitador",
                                form.delimiter.clone(),
                                TransferField::Delimiter,
                                cx,
                            )))
                            .child(div().w(px(140.0)).child(render_input(
                                "tr-null",
                                "Representação NULL",
                                form.null_repr.clone(),
                                TransferField::NullRepr,
                                cx,
                            )))
                            .child(div().w(px(120.0)).child(render_input(
                                "tr-batch",
                                "Batch size",
                                form.batch_size.clone(),
                                TransferField::BatchSize,
                                cx,
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .id("tr-header-toggle")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(if form.include_header {
                                        palette.success
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transfer_form.include_header =
                                            !this.transfer_form.include_header;
                                        cx.notify();
                                    }))
                                    .child(if form.include_header {
                                        "Cabeçalho: SIM"
                                    } else {
                                        "Cabeçalho: NÃO"
                                    }),
                            )
                            .child(
                                div()
                                    .id("tr-execute")
                                    .px_4()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_data_transfer(cx);
                                    }))
                                    .child(if running { "Executando..." } else { "Executar" }),
                            ),
                    ),
            )
            .when_some(last_error, |s, err| {
                s.child(
                    div()
                        .p_3()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(palette.error)
                        .bg(palette.surface)
                        .text_xs()
                        .text_color(palette.error)
                        .child(err),
                )
            })
            .when_some(last_report, |s, rep| {
                s.child(
                    div()
                        .p_3()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(palette.success)
                        .bg(palette.surface)
                        .text_xs()
                        .text_color(palette.success)
                        .child(format!(
                            "Concluído ({}) · {} linha(s) · {} lote(s) SQL · {} ms · {}",
                            rep.format.label(),
                            rep.rows_processed,
                            rep.statements_executed,
                            rep.elapsed_ms,
                            rep.file_path
                        )),
                )
            })
            .into_any_element()
    }

    pub(crate) fn render_user_manager_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::UserManager {
            connection_id,
            loading,
            snapshot,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };
        let conn_id = *connection_id;
        let loading = *loading;
        let snapshot = snapshot.clone();
        let error = error.clone();
        let form = self.user_form.clone();

        let default_db = self
            .state
            .connections
            .iter()
            .find(|c| c.id == conn_id)
            .map(|c| c.database.clone())
            .unwrap_or_else(|| "postgres".into());

        let render_input = |id: &'static str,
                            placeholder: &'static str,
                            value: String,
                            field: UserField,
                            cx: &mut Context<Self>| {
            let focused = form.active_field == Some(field);
            div()
                .id(id)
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
                .text_xs()
                .text_color(if value.is_empty() {
                    palette.text_secondary
                } else {
                    palette.text_primary
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.user_form.active_field = Some(field);
                    this.editor_focused = false;
                    this.filter_focused = false;
                    cx.notify();
                }))
                .child(if value.is_empty() {
                    placeholder.to_string()
                } else if field == UserField::RolePassword {
                    "*".repeat(value.chars().count())
                } else {
                    value
                })
        };

        let body: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Carregando roles e permissões...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(snap) = snapshot {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_3()
                // Formulário Criar Role
                .child(
                    div()
                        .p_3()
                        .rounded(px(6.0))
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
                                .child("Criar Role / Usuário"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(160.0)).child(render_input(
                                    "um-role-name",
                                    "nome_role",
                                    form.role_name.clone(),
                                    UserField::RoleName,
                                    cx,
                                )))
                                .child(div().w(px(160.0)).child(render_input(
                                    "um-role-pass",
                                    "senha (opcional)",
                                    form.role_password.clone(),
                                    UserField::RolePassword,
                                    cx,
                                )))
                                .child(
                                    div()
                                        .id("um-create-role")
                                        .px_3()
                                        .py_1()
                                        .rounded(px(4.0))
                                        .bg(palette.primary)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let pw = if this.user_form.role_password.is_empty() {
                                                None
                                            } else {
                                                Some(this.user_form.role_password.as_str())
                                            };
                                            match generate_create_role_sql(
                                                &this.user_form.role_name,
                                                pw,
                                                this.user_form.can_login,
                                                this.user_form.is_superuser,
                                                this.user_form.can_create_db,
                                            ) {
                                                Ok(sql) => {
                                                    this.user_form.role_name.clear();
                                                    this.user_form.role_password.clear();
                                                    this.run_role_sql(tab_idx, conn_id, sql, cx);
                                                }
                                                Err(err) => {
                                                    this.state.push_message(true, err.to_string());
                                                    cx.notify();
                                                }
                                            }
                                        }))
                                        .child("Criar Role"),
                                ),
                        ),
                )
                // Lista de Roles
                .child(
                    div()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .border_b_1()
                                .border_color(palette.border)
                                .text_xs()
                                .text_color(palette.primary)
                                .child(format!("Roles ({})", snap.roles.len())),
                        )
                        .children(snap.roles.iter().map(|r| {
                            let r_name = r.name.clone();
                            let db_for_drop = default_db.clone();
                            let mut flags = Vec::new();
                            if r.is_superuser {
                                flags.push("SUPERUSER");
                            }
                            if r.can_login {
                                flags.push("LOGIN");
                            }
                            if r.can_create_db {
                                flags.push("CREATEDB");
                            }
                            if r.can_create_role {
                                flags.push("CREATEROLE");
                            }
                            div()
                                .px_3()
                                .py_1()
                                .border_b_1()
                                .border_color(palette.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(icon(IconName::User, 12.0, palette.primary))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_primary)
                                                .child(r.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child(flags.join(" · ")),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("um-drop-{r_name}")))
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.error)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Ok(sql) = generate_drop_role_sql(&r_name) {
                                                this.destructive_confirm =
                                                    Some(DestructiveConfirmState {
                                                        connection_id: conn_id,
                                                        database: db_for_drop.clone(),
                                                        tab_idx,
                                                        title: format!("Excluir role '{r_name}'"),
                                                        statements: vec![
                                                            sql.trim_end_matches(';').to_string(),
                                                        ],
                                                        closes_tab_on_success: false,
                                                    });
                                                cx.notify();
                                            }
                                        }))
                                        .child("Excluir"),
                                )
                        })),
                )
                // Formulário GRANT / REVOKE
                .child(
                    div()
                        .p_3()
                        .rounded(px(6.0))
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
                                .child("Conceder / Revogar Privilégio"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(110.0)).child(render_input(
                                    "um-g-priv",
                                    "SELECT",
                                    form.grant_privilege.clone(),
                                    UserField::GrantPrivilege,
                                    cx,
                                )))
                                .child(div().w(px(110.0)).child(render_input(
                                    "um-g-schema",
                                    "schema",
                                    form.grant_schema.clone(),
                                    UserField::GrantSchema,
                                    cx,
                                )))
                                .child(div().w(px(130.0)).child(render_input(
                                    "um-g-table",
                                    "tabela",
                                    form.grant_table.clone(),
                                    UserField::GrantTable,
                                    cx,
                                )))
                                .child(div().w(px(130.0)).child(render_input(
                                    "um-g-role",
                                    "role",
                                    form.grant_role.clone(),
                                    UserField::GrantRole,
                                    cx,
                                )))
                                .child(
                                    div()
                                        .id("um-grant-btn")
                                        .px_2()
                                        .py_1()
                                        .rounded(px(4.0))
                                        .bg(palette.success)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            match generate_grant_sql(
                                                &this.user_form.grant_privilege,
                                                &this.user_form.grant_schema,
                                                &this.user_form.grant_table,
                                                &this.user_form.grant_role,
                                            ) {
                                                Ok(sql) => {
                                                    this.run_role_sql(tab_idx, conn_id, sql, cx);
                                                }
                                                Err(err) => {
                                                    this.state.push_message(true, err.to_string());
                                                    cx.notify();
                                                }
                                            }
                                        }))
                                        .child("GRANT"),
                                )
                                .child(
                                    div()
                                        .id("um-revoke-btn")
                                        .px_2()
                                        .py_1()
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.error)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            match generate_revoke_sql(
                                                &this.user_form.grant_privilege,
                                                &this.user_form.grant_schema,
                                                &this.user_form.grant_table,
                                                &this.user_form.grant_role,
                                            ) {
                                                Ok(sql) => {
                                                    this.run_role_sql(tab_idx, conn_id, sql, cx);
                                                }
                                                Err(err) => {
                                                    this.state.push_message(true, err.to_string());
                                                    cx.notify();
                                                }
                                            }
                                        }))
                                        .child("REVOKE"),
                                ),
                        ),
                )
                // Lista de Grants
                .child(
                    div()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .border_b_1()
                                .border_color(palette.border)
                                .text_xs()
                                .text_color(palette.primary)
                                .child(format!("Permissões de Tabela ({})", snap.grants.len())),
                        )
                        .children(snap.grants.iter().take(120).map(|g| {
                            div()
                                .px_3()
                                .py_1()
                                .border_b_1()
                                .border_color(palette.border)
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .child(g.grantee.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.success)
                                        .child(g.privilege.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(format!("{}.{}", g.schema, g.object_name)),
                                )
                        })),
                )
                .into_any_element()
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem dados de roles carregados.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::ShieldCheck, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Usuários, Roles e Permissões"),
                            ),
                    )
                    .child(
                        div()
                            .id("um-refresh")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.refresh_user_manager_tab(tab_idx, conn_id, cx);
                            }))
                            .child(icon(IconName::Refresh, 12.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Atualizar"),
                            ),
                    ),
            )
            .child(
                div()
                    .id("um-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Fase 7 — Preferências por Categoria e Atalhos Configuráveis
// ---------------------------------------------------------------------------
