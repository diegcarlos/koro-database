use std::path::PathBuf;

use gpui::{
    AnyElement, ClipboardItem, Context, MouseButton, MouseMoveEvent, SharedString, div, prelude::*,
    px,
};
use rust_dbeaver_core::{BottomPanelTab, DriverKind, LogLevel, WorkspaceTab};
use rust_dbeaver_sql::{
    CompletionItem, CompletionKind, SqlDialect, TokenKind, format_sql, line_col_to_byte_offset,
    should_auto_trigger, split_statements, statement_at_offset, suggest_completions_for_dialect,
    toggle_line_comment, tokenize_line,
};
use rust_dbeaver_storage::save_sql_script;
use uuid::Uuid;

use crate::app_view::RootView;
use crate::assets::{IconName, icon};
use crate::sql_editor::{
    apply_completion, backspace_at, backspace_word_at, catalog_hints_from_erd, clamp_cursor,
    collect_catalog_hints, dedent_line_at, delete_at, delete_selection, delete_word_at,
    duplicate_line_at, end_position, insert_newline_with_indent, insert_text_at,
    line_selection_columns, merge_catalog_hints, move_word_left, move_word_right,
    ordered_selection, selected_text, word_bounds_at,
};
use crate::theme::ThemePalette;

impl RootView {
    pub(crate) fn active_sql_connection_id(&self) -> Option<Uuid> {
        if let Some(WorkspaceTab::SqlEditor { connection_id, .. }) = self.state.active_tab_ref()
            && let Some(id) = connection_id
            && self.state.connected_ids.contains(id)
        {
            return Some(*id);
        }
        self.state
            .selected_connection_id
            .filter(|id| self.state.connected_ids.contains(id))
            .or_else(|| self.state.connected_ids.iter().copied().next())
    }

    pub(crate) fn active_sql_dialect(&self) -> SqlDialect {
        let Some(conn_id) = self.active_sql_connection_id() else {
            return SqlDialect::Generic;
        };
        let Some(profile) = self.state.connections.iter().find(|c| c.id == conn_id) else {
            return SqlDialect::Generic;
        };
        match profile.driver {
            DriverKind::PostgreSql | DriverKind::CockroachDb => SqlDialect::PostgreSql,
            DriverKind::MySql | DriverKind::MariaDb => SqlDialect::MySql,
            DriverKind::Sqlite => SqlDialect::Sqlite,
            DriverKind::Firebird => SqlDialect::Firebird,
            DriverKind::SqlServer => SqlDialect::SqlServer,
            DriverKind::Oracle => SqlDialect::Oracle,
            _ => SqlDialect::Generic,
        }
    }

    pub(crate) fn run_sql(&mut self, full_script: bool, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let Some(conn_id) = self.active_sql_connection_id() else {
            self.state.push_message(
                true,
                "Nenhuma conexão ativa. Conecte-se a um servidor PostgreSQL antes de executar SQL.",
            );
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        };

        let sql_to_run = match self.state.tabs.get_mut(tab_idx) {
            Some(WorkspaceTab::SqlEditor {
                content,
                cursor_line,
                cursor_col,
                running,
                connection_id,
                last_error,
                ..
            }) => {
                *connection_id = Some(conn_id);
                *last_error = None;
                let stmt = if full_script {
                    let parts = split_statements(content);
                    if parts.is_empty() {
                        content.trim().to_string()
                    } else {
                        parts
                            .into_iter()
                            .map(|s| s.text)
                            .collect::<Vec<_>>()
                            .join(";\n")
                    }
                } else if let Some(anchor) = self.editor_selection_anchor
                    && anchor != (*cursor_line, *cursor_col)
                {
                    let sel = selected_text(content, anchor, (*cursor_line, *cursor_col));
                    if sel.trim().is_empty() {
                        let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
                        statement_at_offset(content, offset)
                            .map(|s| s.text)
                            .unwrap_or_default()
                    } else {
                        sel.trim().to_string()
                    }
                } else {
                    let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
                    statement_at_offset(content, offset)
                        .map(|s| s.text)
                        .unwrap_or_default()
                };
                if stmt.trim().is_empty() {
                    self.state
                        .push_message(true, "Nenhuma instrução SQL para executar.");
                    self.state.select_bottom_tab(BottomPanelTab::Messages);
                    cx.notify();
                    return;
                }
                *running = true;
                stmt
            }
            _ => {
                self.state.open_sql_tab();
                self.state.push_message(
                    false,
                    "Nova aba SQL aberta. Digite uma consulta e pressione Ctrl+Enter.",
                );
                self.state.select_bottom_tab(BottomPanelTab::Messages);
                cx.notify();
                return;
            }
        };

        let max_rows = self.state.settings.database.max_result_rows;
        self.autocomplete_items.clear();
        let rx = self
            .bridge
            .execute_query(conn_id, sql_to_run.clone(), max_rows);
        self.state.push_log(
            LogLevel::Info,
            "sql",
            format!("Executando SQL: {}", sql_to_run.replace('\n', " ")),
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(res)) => {
                        let row_count = res.rows.len();
                        let elapsed = res.elapsed_ms;
                        let summary = if res.columns.is_empty() {
                            format!(
                                "Comando concluído em {elapsed} ms ({} linha(s) afetada(s)).",
                                res.rows_affected.unwrap_or(0)
                            )
                        } else if res.truncated {
                            format!(
                                "{row_count} linha(s) exibidas (limite de {max_rows} atingido) em {elapsed} ms."
                            )
                        } else {
                            format!("{row_count} linha(s) retornada(s) em {elapsed} ms.")
                        };

                        if let Some(WorkspaceTab::SqlEditor {
                            running,
                            last_result,
                            last_error,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                            *last_result = Some(res);
                            *last_error = None;
                        }
                        this.state.push_message(false, summary.clone());
                        this.state.push_log(LogLevel::Info, "sql", summary);
                        this.state.record_query_history(
                            Some(conn_id),
                            sql_to_run,
                            elapsed,
                            row_count,
                            true,
                            None,
                        );
                        this.persist_history();
                        this.state.select_bottom_tab(BottomPanelTab::Results);
                    }
                    Ok(Err(err)) => {
                        let err_text = err.to_string();
                        if let Some(WorkspaceTab::SqlEditor {
                            running,
                            last_error,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                            *last_error = Some(err_text.clone());
                        }
                        this.state.push_message(true, err_text.clone());
                        this.state
                            .push_log(LogLevel::Error, "sql", format!("Erro SQL: {err_text}"));
                        this.state.record_query_history(
                            Some(conn_id),
                            sql_to_run,
                            0,
                            0,
                            false,
                            Some(err_text),
                        );
                        this.persist_history();
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {
                        if let Some(WorkspaceTab::SqlEditor { running, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                        }
                        this.state
                            .push_message(true, "Falha interna ao aguardar resultado da query.");
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn cancel_active_query(&mut self, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_sql_connection_id() else {
            return;
        };
        let rx = self.bridge.cancel_query(conn_id);
        self.state.push_log(
            LogLevel::Warning,
            "sql",
            "Solicitando cancelamento da consulta...",
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(())) => this.state.push_message(false, "Cancelamento solicitado."),
                    Ok(Err(err)) => this
                        .state
                        .push_message(true, format!("Falha ao cancelar: {err}")),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn format_active_sql(&mut self, cx: &mut Context<Self>) {
        if let Some(WorkspaceTab::SqlEditor {
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            *content = format_sql(content);
            *dirty = true;
            clamp_cursor(content, cursor_line, cursor_col);
            self.state
                .push_log(LogLevel::Info, "sql", "Script SQL formatado.");
            cx.notify();
        }
    }

    pub(crate) fn toggle_comment_active_line(&mut self, cx: &mut Context<Self>) {
        if let Some(WorkspaceTab::SqlEditor {
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            *content = toggle_line_comment(content, *cursor_line);
            *dirty = true;
            clamp_cursor(content, cursor_line, cursor_col);
            cx.notify();
        }
    }

    pub(crate) fn trigger_autocomplete(&mut self, cx: &mut Context<Self>) {
        self.refresh_autocomplete(false, cx);
    }

    pub(crate) fn prefetch_catalog_for_connection(
        &mut self,
        conn_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self
            .state
            .connections
            .iter()
            .find(|c| c.id == conn_id)
            .cloned()
        else {
            return;
        };
        let schema = match profile.driver {
            DriverKind::PostgreSql | DriverKind::CockroachDb => "public".to_string(),
            DriverKind::MySql | DriverKind::MariaDb => profile.database.clone(),
            DriverKind::Sqlite => "main".to_string(),
            DriverKind::Firebird => "PUBLIC".to_string(),
            DriverKind::SqlServer => "dbo".to_string(),
            DriverKind::Oracle => profile.username.to_ascii_uppercase(),
            _ => "public".to_string(),
        };
        let database = profile.database.clone();
        self.catalog_cache.entry(conn_id).or_default();
        let rx = self.bridge.fetch_schema_erd(conn_id, database, schema);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(erd)) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    let hints = catalog_hints_from_erd(&erd);
                    this.catalog_cache.insert(conn_id, hints);
                    if !this.autocomplete_items.is_empty() {
                        this.refresh_autocomplete(true, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn refresh_autocomplete(&mut self, auto_triggered: bool, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::SqlEditor {
            content,
            cursor_line,
            cursor_col,
            ..
        }) = self.state.active_tab_ref()
        else {
            self.autocomplete_items.clear();
            return;
        };
        let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
        if auto_triggered && !should_auto_trigger(content, offset) {
            if !self.autocomplete_items.is_empty() {
                self.autocomplete_items.clear();
                cx.notify();
            }
            return;
        }
        let active_conn = self.active_sql_connection_id();
        let needs_prefetch = active_conn.is_some_and(|id| !self.catalog_cache.contains_key(&id));
        let roots = active_conn
            .and_then(|id| self.state.navigator_trees.get(&id))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let tree_catalog = collect_catalog_hints(roots);
        let catalog = match active_conn.and_then(|id| self.catalog_cache.get(&id)) {
            Some(cached) => merge_catalog_hints(cached, &tree_catalog),
            None => tree_catalog,
        };
        let dialect = self.active_sql_dialect();
        self.autocomplete_items =
            suggest_completions_for_dialect(content, offset, &catalog, dialect);
        if self.autocomplete_items.is_empty()
            || self.autocomplete_selected >= self.autocomplete_items.len()
        {
            self.autocomplete_selected = 0;
        }
        if needs_prefetch && let Some(id) = active_conn {
            self.prefetch_catalog_for_connection(id, cx);
        }
        cx.notify();
    }

    pub(crate) fn accept_autocomplete(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.autocomplete_items.get(index).cloned() else {
            return;
        };
        if let Some(WorkspaceTab::SqlEditor {
            id,
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            self.editor_history
                .record(*id, content, *cursor_line, *cursor_col);
            apply_completion(content, cursor_line, cursor_col, &item.insert_text);
            *dirty = true;
        }
        self.autocomplete_items.clear();
        self.autocomplete_selected = 0;
        cx.notify();
    }

    pub(crate) fn save_active_sql_script(&mut self, cx: &mut Context<Self>) {
        let scripts_dir = self.scripts_dir.clone();
        let save_info = match self.state.tabs.get(self.state.active_tab) {
            Some(WorkspaceTab::SqlEditor {
                title,
                content,
                file_path,
                ..
            }) => {
                let target = file_path
                    .as_ref()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| scripts_dir.join(title));
                Some((target, content.clone()))
            }
            _ => None,
        };

        let Some((target, content)) = save_info else {
            return;
        };
        match save_sql_script(&target, &content) {
            Ok(()) => {
                let saved_path = target.display().to_string();
                if let Some(WorkspaceTab::SqlEditor {
                    dirty, file_path, ..
                }) = self.state.tabs.get_mut(self.state.active_tab)
                {
                    *dirty = false;
                    *file_path = Some(saved_path.clone());
                }
                self.state.push_log(
                    LogLevel::Info,
                    "scripts",
                    format!("Script salvo em {saved_path}"),
                );
                self.persistence_status = SharedString::from("Script SQL salvo");
                self.persist_session();
            }
            Err(err) => {
                self.state
                    .push_log(LogLevel::Error, "scripts", err.to_string());
                self.state.select_bottom_tab(BottomPanelTab::Logs);
            }
        }
        cx.notify();
    }

    pub(crate) fn editor_text_origin_x(&self) -> f32 {
        let sidebar = if self.state.settings.layout.sidebar_visible {
            self.state.settings.layout.sidebar_width + 4.0
        } else {
            0.0
        };
        let gutter = if self.state.settings.editor.show_line_numbers {
            32.0 + 12.0
        } else {
            0.0
        };
        // Padding horizontal do container (p_3 = 12) + padding da linha (px_1 = 4) + borda (1)
        sidebar + 12.0 + 4.0 + 1.0 + gutter
    }

    pub(crate) fn editor_col_from_mouse_x(&self, mouse_x: f32, line_text: &str) -> usize {
        let font_size = self.state.settings.editor.font_size.max(10) as f32;
        let char_w = (font_size * 0.602).max(5.0);
        let rel_x = (mouse_x - self.editor_text_origin_x()).max(0.0);
        let max_col = line_text.chars().count();
        ((rel_x / char_w).round() as usize).min(max_col)
    }

    pub(crate) fn render_sql_tokens(
        text: &str,
        dialect: SqlDialect,
        palette: &ThemePalette,
        selected_bg: Option<gpui::Hsla>,
    ) -> AnyElement {
        if text.is_empty() {
            return div().into_any_element();
        }
        div()
            .flex()
            .items_center()
            .when_some(selected_bg, |d, bg| d.bg(bg).rounded(px(2.0)))
            .children(tokenize_line(text, dialect).into_iter().map(|tok| {
                let display = tok.text.replace(' ', "\u{00a0}");
                div()
                    .text_color(Self::token_color(tok.kind, palette))
                    .child(display)
            }))
            .into_any_element()
    }

    pub(crate) fn handle_editor_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        // Navegação no popup de autocomplete (não intercepta Shift/Ctrl+Setas de seleção)
        if !self.autocomplete_items.is_empty() && !mods.shift && !mods.control && !mods.platform {
            match key {
                "escape" => {
                    self.autocomplete_items.clear();
                    cx.notify();
                    return;
                }
                "down" => {
                    self.autocomplete_selected =
                        (self.autocomplete_selected + 1) % self.autocomplete_items.len();
                    cx.notify();
                    return;
                }
                "up" => {
                    self.autocomplete_selected = if self.autocomplete_selected == 0 {
                        self.autocomplete_items.len() - 1
                    } else {
                        self.autocomplete_selected - 1
                    };
                    cx.notify();
                    return;
                }
                "tab" | "enter" => {
                    self.accept_autocomplete(self.autocomplete_selected, cx);
                    return;
                }
                _ => {}
            }
        }

        let ctrl_or_cmd = mods.control || mods.platform;
        if ctrl_or_cmd && !mods.alt {
            match key {
                "z" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        let snap = if mods.shift {
                            self.editor_history
                                .redo(*id, content, *cursor_line, *cursor_col)
                        } else {
                            self.editor_history
                                .undo(*id, content, *cursor_line, *cursor_col)
                        };
                        if let Some(s) = snap {
                            *content = s.content;
                            *cursor_line = s.cursor_line;
                            *cursor_col = s.cursor_col;
                            *dirty = true;
                            self.editor_selection_anchor = None;
                            self.autocomplete_items.clear();
                            cx.notify();
                        }
                    }
                    return;
                }
                "y" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                        && let Some(s) =
                            self.editor_history
                                .redo(*id, content, *cursor_line, *cursor_col)
                    {
                        *content = s.content;
                        *cursor_line = s.cursor_line;
                        *cursor_col = s.cursor_col;
                        *dirty = true;
                        self.editor_selection_anchor = None;
                        self.autocomplete_items.clear();
                        cx.notify();
                    }
                    return;
                }
                "d" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        duplicate_line_at(content, cursor_line, cursor_col);
                        *dirty = true;
                        self.editor_selection_anchor = None;
                        self.autocomplete_items.clear();
                        cx.notify();
                    }
                    return;
                }
                "a" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        content,
                        cursor_line,
                        cursor_col,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_selection_anchor = Some((0, 0));
                        let (end_l, end_c) = end_position(content);
                        *cursor_line = end_l;
                        *cursor_col = end_c;
                        cx.notify();
                    }
                    return;
                }
                "c" => {
                    let to_copy = match self.state.tabs.get(self.state.active_tab) {
                        Some(WorkspaceTab::SqlEditor {
                            content,
                            cursor_line,
                            cursor_col,
                            ..
                        }) => {
                            if let Some(anchor) = self.editor_selection_anchor
                                && anchor != (*cursor_line, *cursor_col)
                            {
                                selected_text(content, anchor, (*cursor_line, *cursor_col))
                            } else {
                                content
                                    .split('\n')
                                    .nth(*cursor_line)
                                    .unwrap_or("")
                                    .to_string()
                            }
                        }
                        _ => return,
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(to_copy));
                    return;
                }
                "x" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                        && let Some(anchor) = self.editor_selection_anchor.take()
                        && anchor != (*cursor_line, *cursor_col)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        let txt = selected_text(content, anchor, (*cursor_line, *cursor_col));
                        cx.write_to_clipboard(ClipboardItem::new_string(txt));
                        delete_selection(content, anchor, cursor_line, cursor_col);
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "v" => {
                    let Some(paste_raw) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                        return;
                    };
                    let paste = paste_raw.replace("\r\n", "\n").replace('\r', "\n");
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        if let Some(anchor) = self.editor_selection_anchor.take()
                            && anchor != (*cursor_line, *cursor_col)
                        {
                            delete_selection(content, anchor, cursor_line, cursor_col);
                        }
                        insert_text_at(content, cursor_line, cursor_col, &paste);
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "backspace" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        if let Some(anchor) = self.editor_selection_anchor.take()
                            && anchor != (*cursor_line, *cursor_col)
                        {
                            delete_selection(content, anchor, cursor_line, cursor_col);
                        } else {
                            backspace_word_at(content, cursor_line, cursor_col);
                        }
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "delete" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        if let Some(anchor) = self.editor_selection_anchor.take()
                            && anchor != (*cursor_line, *cursor_col)
                        {
                            delete_selection(content, anchor, cursor_line, cursor_col);
                        } else {
                            delete_word_at(content, *cursor_line, *cursor_col);
                        }
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "left" | "right" | "up" | "down" | "home" | "end" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        content,
                        cursor_line,
                        cursor_col,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        if mods.shift {
                            if self.editor_selection_anchor.is_none() {
                                self.editor_selection_anchor = Some((*cursor_line, *cursor_col));
                            }
                        } else {
                            self.editor_selection_anchor = None;
                        }
                        match key {
                            "left" => move_word_left(content, cursor_line, cursor_col),
                            "right" => move_word_right(content, cursor_line, cursor_col),
                            "up" => {
                                if *cursor_line > 0 {
                                    *cursor_line -= 1;
                                    clamp_cursor(content, cursor_line, cursor_col);
                                }
                            }
                            "down" => {
                                let total_lines = content.split('\n').count();
                                if *cursor_line + 1 < total_lines {
                                    *cursor_line += 1;
                                    clamp_cursor(content, cursor_line, cursor_col);
                                }
                            }
                            "home" => {
                                *cursor_line = 0;
                                *cursor_col = 0;
                            }
                            "end" => {
                                let (end_l, end_c) = end_position(content);
                                *cursor_line = end_l;
                                *cursor_col = end_c;
                            }
                            _ => {}
                        }
                        self.autocomplete_items.clear();
                        self.autocomplete_selected = 0;
                        cx.notify();
                    }
                    return;
                }
                _ => return,
            }
        }

        if mods.alt {
            return;
        }

        let mut anchor = self.editor_selection_anchor;
        let ac_was_open = !self.autocomplete_items.is_empty();
        let mut ac_action: Option<bool> = None; // Some(true) = refresh auto, Some(false) = clear
        let Some(WorkspaceTab::SqlEditor {
            id: tab_id,
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        else {
            return;
        };
        let tab_id = *tab_id;

        let clear_sel_if_present = |anc: &mut Option<(usize, usize)>,
                                    txt: &mut String,
                                    cl: &mut usize,
                                    cc: &mut usize|
         -> bool {
            if let Some(a) = anc.take()
                && a != (*cl, *cc)
            {
                delete_selection(txt, a, cl, cc);
                return true;
            }
            false
        };

        match key {
            "enter" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col);
                insert_newline_with_indent(content, cursor_line, cursor_col);
                *dirty = true;
                ac_action = Some(false);
            }
            "backspace" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                if !clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col) {
                    backspace_at(content, cursor_line, cursor_col);
                }
                *dirty = true;
                if ac_was_open {
                    ac_action = Some(true);
                }
            }
            "delete" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                if !clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col) {
                    delete_at(content, *cursor_line, *cursor_col);
                }
                *dirty = true;
                if ac_was_open {
                    ac_action = Some(true);
                }
            }
            "tab" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                if mods.shift {
                    dedent_line_at(content, *cursor_line, cursor_col);
                } else {
                    clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col);
                    insert_text_at(content, cursor_line, cursor_col, "    ");
                }
                *dirty = true;
                ac_action = Some(false);
            }
            "left" | "right" | "up" | "down" | "home" | "end" => {
                ac_action = Some(false);
                if mods.shift {
                    if anchor.is_none() {
                        anchor = Some((*cursor_line, *cursor_col));
                    }
                } else {
                    anchor = None;
                }
                match key {
                    "left" => {
                        if *cursor_col > 0 {
                            *cursor_col -= 1;
                        } else if *cursor_line > 0 {
                            *cursor_line -= 1;
                            *cursor_col = content
                                .split('\n')
                                .nth(*cursor_line)
                                .map(|l| l.chars().count())
                                .unwrap_or(0);
                        }
                    }
                    "right" => {
                        let line_len = content
                            .split('\n')
                            .nth(*cursor_line)
                            .map(|l| l.chars().count())
                            .unwrap_or(0);
                        let total_lines = content.split('\n').count();
                        if *cursor_col < line_len {
                            *cursor_col += 1;
                        } else if *cursor_line + 1 < total_lines {
                            *cursor_line += 1;
                            *cursor_col = 0;
                        }
                    }
                    "up" => {
                        if *cursor_line > 0 {
                            *cursor_line -= 1;
                            clamp_cursor(content, cursor_line, cursor_col);
                        }
                    }
                    "down" => {
                        let total_lines = content.split('\n').count();
                        if *cursor_line + 1 < total_lines {
                            *cursor_line += 1;
                            clamp_cursor(content, cursor_line, cursor_col);
                        }
                    }
                    "home" => *cursor_col = 0,
                    "end" => {
                        *cursor_col = content
                            .split('\n')
                            .nth(*cursor_line)
                            .map(|l| l.chars().count())
                            .unwrap_or(0);
                    }
                    _ => {}
                }
            }
            _ => {
                if let Some(ch) = key_char
                    && !ch.is_empty()
                    && !ch.chars().any(|c| c.is_control())
                {
                    self.editor_history
                        .record(tab_id, content, *cursor_line, *cursor_col);
                    clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col);
                    insert_text_at(content, cursor_line, cursor_col, ch);
                    *dirty = true;
                    let triggers_ac = ch.chars().all(|c| {
                        c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$' || c == '"'
                    });
                    ac_action = Some(triggers_ac);
                } else {
                    return;
                }
            }
        }
        self.editor_selection_anchor = anchor;
        match ac_action {
            Some(true) => {
                self.refresh_autocomplete(true, cx);
                return;
            }
            Some(false) => {
                self.autocomplete_items.clear();
                self.autocomplete_selected = 0;
            }
            None => {}
        }
        cx.notify();
    }

    pub(crate) fn token_color(kind: TokenKind, palette: &ThemePalette) -> gpui::Rgba {
        match kind {
            TokenKind::Keyword => palette.primary,
            TokenKind::DataType => palette.warning,
            TokenKind::Function => palette.warning,
            TokenKind::String => palette.success,
            TokenKind::Number => palette.warning,
            TokenKind::Comment => palette.text_secondary,
            _ => palette.text_primary,
        }
    }

    pub(crate) fn render_sql_editor(
        &self,
        content: String,
        cursor_line: usize,
        cursor_col: usize,
        running: bool,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_conn_label = self
            .active_sql_connection_id()
            .and_then(|id| self.state.connections.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Sem conexão ativa".to_string());

        let lines: Vec<String> = content.split('\n').map(ToOwned::to_owned).collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .bg(palette.background)
            .flex()
            .flex_col()
            // Barra de ferramentas do SQL Editor
            .child(
                div()
                    .h(px(34.0))
                    .px_3()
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
                            .child(
                                div()
                                    .id("sql-run-stmt")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .hover(|h| h.bg(palette.primary_hover))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_sql(false, cx);
                                    }))
                                    .child(icon(IconName::Play, 12.0, palette.text_on_primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .child(if running {
                                                "Executando..."
                                            } else {
                                                "Executar"
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-run-script")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_sql(true, cx);
                                    }))
                                    .child(icon(IconName::Play, 12.0, palette.success))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Script"),
                                    ),
                            )
                            .when(running, |s| {
                                s.child(
                                    div()
                                        .id("sql-cancel")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .bg(palette.surface_elevated)
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cancel_active_query(cx);
                                        }))
                                        .child(icon(IconName::Stop, 12.0, palette.error))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.error)
                                                .child("Cancelar"),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("sql-format")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.format_active_sql(cx);
                                    }))
                                    .child(icon(IconName::Magic, 12.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Formatar"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-explain")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_explain_for_active_sql(false, cx);
                                    }))
                                    .child(icon(IconName::Flashlight, 12.0, palette.warning))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("EXPLAIN"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-explain-analyze")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_explain_for_active_sql(true, cx);
                                    }))
                                    .child(icon(IconName::Flashlight, 12.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("ANALYZE"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-autocomplete")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editor_focused = true;
                                        this.trigger_autocomplete(cx);
                                    }))
                                    .child("Sugestões (Ctrl+Space)"),
                            )
                            .child(
                                div()
                                    .id("sql-save")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_active_sql_script(cx);
                                    }))
                                    .child(icon(IconName::Save, 12.0, palette.text_secondary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Salvar"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .text_color(palette.text_secondary)
                                    .child(format!("Ln {}, Col {}", cursor_line + 1, cursor_col + 1)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(palette.surface_elevated)
                                    .child(icon(
                                        IconName::Database,
                                        12.0,
                                        if self.active_sql_connection_id().is_some() {
                                            palette.success
                                        } else {
                                            palette.text_secondary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_color(palette.text_primary)
                                            .child(active_conn_label),
                                    ),
                            ),
                    ),
            )
            // Área editável com numeração de linhas e syntax highlighting
            .child(
                div()
                    .id("sql-editor-area")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p_3()
                    .overflow_y_scroll()
                    .cursor_text()
                    .border_1()
                    .border_color(if self.editor_focused {
                        palette.primary_tint(0.5).into()
                    } else {
                        palette.background
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.editor_focused = true;
                        this.filter_focused = false;
                        this.open_menu = None;
                        cx.notify();
                    }))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(content.is_empty() && !self.editor_focused, |s| {
                        s.child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child(
                                    "Clique aqui para digitar SQL · Ctrl+Enter executa · Ctrl+Shift+F formata · Ctrl+Space sugestões",
                                ),
                        )
                    })
                    .children(lines.into_iter().enumerate().map(|(line_idx, line_text)| {
                        let is_current_line = line_idx == cursor_line;
                        let dialect = self.active_sql_dialect();
                        let font_size = self.state.settings.editor.font_size.max(10) as f32;
                        let line_chars: Vec<char> = line_text.chars().collect();
                        let line_len = line_chars.len();
                        let sel_range = self
                            .editor_selection_anchor
                            .filter(|a| *a != (cursor_line, cursor_col))
                            .map(|a| ordered_selection(a, (cursor_line, cursor_col)));
                        let line_sel = sel_range
                            .and_then(|sel| line_selection_columns(line_idx, line_len, sel));
                        let line_has_sel = sel_range
                            .is_some_and(|(start, end)| line_idx >= start.0 && line_idx <= end.0);
                        let line_for_down = line_text.clone();
                        let line_for_move = line_text.clone();

                        // Constrói trechos com destaque exato apenas nos caracteres selecionados
                        // e o cursor laranja na coluna exata.
                        let mut cut_points = vec![0usize, line_len];
                        if let Some((s, e)) = line_sel {
                            cut_points.push(s.min(line_len));
                            cut_points.push(e.min(line_len));
                        }
                        if is_current_line && self.editor_focused {
                            cut_points.push(cursor_col.min(line_len));
                        }
                        cut_points.sort_unstable();
                        cut_points.dedup();

                        let mut segment_elements: Vec<AnyElement> = Vec::new();
                        if line_chars.is_empty() && is_current_line && self.editor_focused {
                            segment_elements.push(
                                div()
                                    .w(px(2.0))
                                    .h(px(font_size + 3.0))
                                    .bg(palette.primary)
                                    .into_any_element(),
                            );
                        } else {
                            let mut cursor_inserted = false;
                            for pair in cut_points.windows(2) {
                                let (a, b) = (pair[0], pair[1]);
                                if is_current_line
                                    && self.editor_focused
                                    && !cursor_inserted
                                    && a == cursor_col.min(line_len)
                                {
                                    segment_elements.push(
                                        div()
                                            .w(px(2.0))
                                            .h(px(font_size + 3.0))
                                            .bg(palette.primary)
                                            .into_any_element(),
                                    );
                                    cursor_inserted = true;
                                }
                                if a < b {
                                    let seg: String = line_chars[a..b].iter().collect();
                                    let in_sel = line_sel.is_some_and(|(s, e)| a >= s && b <= e);
                                    let bg = if in_sel {
                                        Some(palette.primary_tint(0.36))
                                    } else {
                                        None
                                    };
                                    segment_elements.push(Self::render_sql_tokens(
                                        &seg, dialect, palette, bg,
                                    ));
                                }
                            }
                            if is_current_line && self.editor_focused && !cursor_inserted {
                                segment_elements.push(
                                    div()
                                        .w(px(2.0))
                                        .h(px(font_size + 3.0))
                                        .bg(palette.primary)
                                        .into_any_element(),
                                );
                            }
                        }

                        div()
                            .id(SharedString::from(format!("sql-ln-{line_idx}")))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_1()
                            .rounded(px(3.0))
                            .when(!line_has_sel && is_current_line && self.editor_focused, |s| {
                                s.bg(palette.surface)
                            })
                            .cursor_text()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.editor_focused = true;
                                    this.filter_focused = false;
                                    this.input_select_all = false;
                                    this.autocomplete_items.clear();
                                    let clicked_col = this.editor_col_from_mouse_x(
                                        f32::from(ev.position.x),
                                        &line_for_down,
                                    );
                                    if let Some(WorkspaceTab::SqlEditor {
                                        cursor_line,
                                        cursor_col,
                                        ..
                                    }) = this.state.tabs.get_mut(this.state.active_tab)
                                    {
                                        if ev.click_count >= 3 {
                                            this.editor_selection_anchor = Some((line_idx, 0));
                                            *cursor_line = line_idx;
                                            *cursor_col = line_for_down.chars().count();
                                            this.editor_dragging = false;
                                        } else if ev.click_count == 2 {
                                            let (ws, we) =
                                                word_bounds_at(&line_for_down, clicked_col);
                                            this.editor_selection_anchor = Some((line_idx, ws));
                                            *cursor_line = line_idx;
                                            *cursor_col = we;
                                            this.editor_dragging = false;
                                        } else if ev.modifiers.shift {
                                            if this.editor_selection_anchor.is_none() {
                                                this.editor_selection_anchor =
                                                    Some((*cursor_line, *cursor_col));
                                            }
                                            *cursor_line = line_idx;
                                            *cursor_col = clicked_col;
                                            this.editor_dragging = true;
                                        } else {
                                            this.editor_selection_anchor =
                                                Some((line_idx, clicked_col));
                                            *cursor_line = line_idx;
                                            *cursor_col = clicked_col;
                                            this.editor_dragging = true;
                                        }
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |this, ev: &MouseMoveEvent, _, cx| {
                                    if !this.editor_dragging {
                                        return;
                                    }
                                    let drag_col = this.editor_col_from_mouse_x(
                                        f32::from(ev.position.x),
                                        &line_for_move,
                                    );
                                    if let Some(WorkspaceTab::SqlEditor {
                                        cursor_line,
                                        cursor_col,
                                        ..
                                    }) = this.state.tabs.get_mut(this.state.active_tab)
                                        && (*cursor_line != line_idx || *cursor_col != drag_col)
                                    {
                                        *cursor_line = line_idx;
                                        *cursor_col = drag_col;
                                        cx.notify();
                                    }
                                },
                            ))
                            .when(self.state.settings.editor.show_line_numbers, |s| {
                                s.child(
                                    div()
                                        .w(px(32.0))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(if is_current_line {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        })
                                        .child(format!("{:>3}", line_idx + 1)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .font_family("monospace")
                                    .text_size(px(font_size))
                                    .min_h(px(font_size + 5.0))
                                    .children(segment_elements),
                            )
                    })),
            )
            // Popup de autocomplete contextual por dialeto (janela deslizante sem overflow)
            .when(!self.autocomplete_items.is_empty(), |s| {
                let dialect_label = self.active_sql_dialect().label();
                let popup_top = (76.0 + (cursor_line as f32) * 20.0).min(260.0);
                let popup_left = (52.0 + (cursor_col as f32) * 7.2).min(460.0);
                let total_items = self.autocomplete_items.len();
                let max_visible = 8usize;
                let window_start = self
                    .autocomplete_selected
                    .saturating_sub(max_visible - 1)
                    .min(total_items.saturating_sub(max_visible));
                let visible_items: Vec<(usize, &CompletionItem)> = self
                    .autocomplete_items
                    .iter()
                    .enumerate()
                    .skip(window_start)
                    .take(max_visible)
                    .collect();

                s.child(
                    div()
                        .absolute()
                        .top(px(popup_top))
                        .left(px(popup_left))
                        .w(px(380.0))
                        .overflow_hidden()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.primary)
                        .bg(palette.surface_elevated)
                        .p_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .px_2()
                                .py(px(3.0))
                                .border_b_1()
                                .border_color(palette.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .child(format!("Sugestões · {dialect_label}")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(format!("{total_items} itens")),
                                ),
                        )
                        .children(visible_items.into_iter().map(|(idx, item)| {
                            let selected = idx == self.autocomplete_selected;
                            let badge_color = match item.kind {
                                CompletionKind::Table => palette.primary,
                                CompletionKind::Column => palette.success,
                                CompletionKind::Schema => palette.warning,
                                CompletionKind::Function => palette.primary_hover,
                                CompletionKind::Keyword => palette.text_secondary,
                                CompletionKind::Snippet => palette.text_primary,
                            };
                            div()
                                .id(SharedString::from(format!("ac-{idx}")))
                                .px_2()
                                .py(px(4.0))
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .when(selected, |d| d.bg(palette.primary_tint(0.22)))
                                .hover(|h| h.bg(palette.primary_tint(0.16)))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.accept_autocomplete(idx, cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .w(px(28.0))
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(badge_color)
                                                .child(item.kind.label()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(item.label.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .flex_shrink_0()
                                        .child(item.detail.clone()),
                                )
                        }))
                        .child(
                            div()
                                .px_2()
                                .py(px(3.0))
                                .border_t_1()
                                .border_color(palette.border)
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child("↑↓ navegar · Tab/Enter aceitar · Esc fechar"),
                        ),
                )
            })
    }
}
