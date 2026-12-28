use gpui::{
    AnyElement, ClipboardItem, Context, ScrollStrategy, SharedString, div, point, prelude::*, px,
    uniform_list,
};
use rust_dbeaver_core::{
    BottomPanelTab, CellValue, LogLevel, PAGE_SIZE_MAX, PAGE_SIZE_MIN, QueryResultSet, SortSpec,
    TablePageRequest, TransferMode, WorkspaceTab, build_postgres_mutations, format_row_as_csv,
    format_row_as_sql_insert,
};
use uuid::Uuid;

use crate::app_view::{GRID_COL_WIDTH, GRID_ROW_NUM_WIDTH, RootView, ScrollbarTarget};
use crate::assets::{IconName, icon};
use crate::data_grid::{InlineEditState, pretty_inspect_value};
use crate::theme::ThemePalette;

impl RootView {
    pub(crate) fn open_table_data(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        self.filter_focused = false;
        self.editor_focused = false;
        self.grid_filter_focused = false;
        self.grid_page_size_focused = false;
        self.cell_edit = None;
        self.autocomplete_items.clear();
        let tab_idx = self
            .state
            .open_table_data_tab(connection_id, database, schema, table);
        let applied_page_size = self
            .state
            .settings
            .database
            .default_page_size
            .clamp(PAGE_SIZE_MIN, PAGE_SIZE_MAX);
        if let Some(WorkspaceTab::TableData { page_size, .. }) = self.state.tabs.get_mut(tab_idx) {
            *page_size = applied_page_size;
        }
        self.grid_page_size_input = applied_page_size.to_string();
        self.load_table_page_for_tab(tab_idx, cx);
    }

    pub(crate) fn load_table_page_for_tab(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            connection_id,
            database,
            schema,
            table,
            page,
            page_size,
            sort,
            filter_where,
            loading,
            pending,
            selected_cell,
            ..
        }) = self.state.tabs.get_mut(tab_idx)
        else {
            return;
        };

        *loading = true;
        pending.discard_all();
        *selected_cell = None;
        self.cell_edit = None;

        let conn_id = *connection_id;
        let request = TablePageRequest {
            database: database.clone(),
            schema: schema.clone(),
            table: table.clone(),
            page: *page,
            page_size: *page_size,
            sort: sort.clone(),
            filter_where: filter_where.clone(),
        };
        let rx = self.bridge.fetch_table_page(conn_id, request);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(page_res)) => {
                        let count = page_res.result.rows.len();
                        let elapsed = page_res.result.elapsed_ms;
                        let sql_used = page_res.result.statement.clone();
                        if let Some(WorkspaceTab::TableData {
                            primary_key_columns,
                            result,
                            has_more,
                            loading,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *primary_key_columns = page_res.primary_key_columns;
                            *result = Some(page_res.result);
                            *has_more = page_res.has_more;
                            *loading = false;
                        }
                        this.state.push_log(
                            LogLevel::Info,
                            "data_grid",
                            format!(
                                "Página carregada: {count} linha(s) em {elapsed} ms | SQL: {sql_used}"
                            ),
                        );
                    }
                    Ok(Err(err)) => {
                        if let Some(WorkspaceTab::TableData { loading, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *loading = false;
                        }
                        this.state.push_message(true, format!("Data Grid: {err}"));
                        this.state
                            .push_log(LogLevel::Error, "data_grid", err.to_string());
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {
                        if let Some(WorkspaceTab::TableData { loading, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *loading = false;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_cell_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.cell_edit.take() else {
            return;
        };
        let new_val = edit.into_cell_value();
        if let Some(WorkspaceTab::TableData {
            result, pending, ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            let orig_len = result.as_ref().map(|r| r.rows.len()).unwrap_or(0);
            if edit.row_index < orig_len {
                pending.stage_cell_edit(edit.row_index, edit.col_index, new_val);
            } else {
                let ins_idx = edit.row_index - orig_len;
                if let Some(row) = pending.inserted_rows.get_mut(ins_idx)
                    && let Some(slot) = row.get_mut(edit.col_index)
                {
                    *slot = new_val;
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn save_table_changes(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let payload = match self.state.tabs.get(tab_idx) {
            Some(WorkspaceTab::TableData {
                connection_id,
                database,
                schema,
                table,
                primary_key_columns,
                result,
                pending,
                ..
            }) => {
                let Some(res) = result.as_ref() else {
                    return;
                };
                if pending.is_empty() {
                    return;
                }
                match build_postgres_mutations(
                    schema,
                    table,
                    &res.columns,
                    primary_key_columns,
                    &res.rows,
                    pending,
                ) {
                    Ok(stmts) => (*connection_id, database.clone(), stmts),
                    Err(err) => {
                        self.state.push_message(true, err.to_string());
                        self.state
                            .push_log(LogLevel::Error, "data_grid", err.to_string());
                        self.state.select_bottom_tab(BottomPanelTab::Messages);
                        cx.notify();
                        return;
                    }
                }
            }
            _ => return,
        };

        let (conn_id, database, stmts) = payload;
        let rx = self.bridge.apply_table_changes(conn_id, database, stmts);
        self.state.push_log(
            LogLevel::Info,
            "data_grid",
            "Aplicando alterações em transação...",
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(affected)) => {
                        this.state.push_message(
                            false,
                            format!(
                                "Transação concluída (COMMIT): {affected} linha(s) afetada(s)."
                            ),
                        );
                        this.state.push_log(
                            LogLevel::Info,
                            "data_grid",
                            format!("COMMIT ok ({affected} linha(s))."),
                        );
                        this.load_table_page_for_tab(tab_idx, cx);
                    }
                    Ok(Err(err)) => {
                        this.state
                            .push_message(true, format!("Alterações revertidas (ROLLBACK): {err}"));
                        this.state.push_log(
                            LogLevel::Error,
                            "data_grid",
                            format!("ROLLBACK: {err}"),
                        );
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn effective_row(
        result: &QueryResultSet,
        pending: &rust_dbeaver_core::PendingChanges,
        row_index: usize,
    ) -> Vec<CellValue> {
        if row_index < result.rows.len() {
            let mut row = result.rows[row_index].clone();
            for (c_idx, slot) in row.iter_mut().enumerate() {
                if let Some(updated) = pending.updated_cells.get(&(row_index, c_idx)) {
                    *slot = updated.clone();
                }
            }
            row
        } else {
            let ins_idx = row_index - result.rows.len();
            pending
                .inserted_rows
                .get(ins_idx)
                .cloned()
                .unwrap_or_default()
        }
    }

    pub(crate) fn copy_selected_cell(&mut self, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            result: Some(res),
            pending,
            selected_cell: Some((r_idx, c_idx)),
            ..
        }) = self.state.active_tab_ref()
        else {
            return;
        };
        let row = Self::effective_row(res, pending, *r_idx);
        if let Some(cell) = row.get(*c_idx) {
            cx.write_to_clipboard(ClipboardItem::new_string(cell.display_text()));
            self.state
                .push_log(LogLevel::Info, "clipboard", "Valor da célula copiado.");
            cx.notify();
        }
    }

    pub(crate) fn copy_selected_row_csv(&mut self, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            result: Some(res),
            pending,
            selected_cell: Some((r_idx, _)),
            ..
        }) = self.state.active_tab_ref()
        else {
            return;
        };
        let row = Self::effective_row(res, pending, *r_idx);
        let csv = format_row_as_csv(&res.columns, &row);
        cx.write_to_clipboard(ClipboardItem::new_string(csv));
        self.state
            .push_log(LogLevel::Info, "clipboard", "Linha copiada como CSV.");
        cx.notify();
    }

    pub(crate) fn copy_selected_row_insert(&mut self, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            schema,
            table,
            result: Some(res),
            pending,
            selected_cell: Some((r_idx, _)),
            ..
        }) = self.state.active_tab_ref()
        else {
            return;
        };
        let row = Self::effective_row(res, pending, *r_idx);
        let sql = format_row_as_sql_insert(schema, table, &res.columns, &row);
        cx.write_to_clipboard(ClipboardItem::new_string(sql));
        self.state.push_log(
            LogLevel::Info,
            "clipboard",
            "Linha copiada como SQL INSERT.",
        );
        cx.notify();
    }

    pub(crate) fn handle_grid_nav_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if mods.control || mods.alt || mods.platform {
            return;
        }
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::TableData {
            result: Some(res),
            pending,
            selected_cell,
            hidden_columns,
            ..
        }) = self.state.tabs.get_mut(tab_idx)
        else {
            return;
        };

        let total_rows = res.rows.len() + pending.inserted_rows.len();
        if total_rows == 0 {
            return;
        }
        let visible_cols: Vec<usize> = (0..res.columns.len())
            .filter(|idx| !hidden_columns.contains(idx))
            .collect();
        if visible_cols.is_empty() {
            return;
        }

        let (cur_row, cur_col) = selected_cell.unwrap_or((0, visible_cols[0]));
        let cur_col_pos = visible_cols.iter().position(|c| *c == cur_col).unwrap_or(0);

        match key {
            "up" => {
                let next_row = cur_row.saturating_sub(1);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "down" => {
                let next_row = (cur_row + 1).min(total_rows - 1);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "pageup" => {
                let next_row = cur_row.saturating_sub(10);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "pagedown" => {
                let next_row = (cur_row + 10).min(total_rows - 1);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "home" => {
                *selected_cell = Some((0, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
            "end" => {
                let last = total_rows - 1;
                *selected_cell = Some((last, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(last, ScrollStrategy::Bottom);
                cx.notify();
            }
            "left" => {
                let next_pos = cur_col_pos.saturating_sub(1);
                *selected_cell = Some((cur_row, visible_cols[next_pos]));
                self.scroll_grid_col_into_view(next_pos);
                cx.notify();
            }
            "right" => {
                let next_pos = (cur_col_pos + 1).min(visible_cols.len() - 1);
                *selected_cell = Some((cur_row, visible_cols[next_pos]));
                self.scroll_grid_col_into_view(next_pos);
                cx.notify();
            }
            "tab" => {
                let next_pos = if mods.shift {
                    cur_col_pos.saturating_sub(1)
                } else {
                    (cur_col_pos + 1).min(visible_cols.len() - 1)
                };
                *selected_cell = Some((cur_row, visible_cols[next_pos]));
                self.scroll_grid_col_into_view(next_pos);
                cx.notify();
            }
            "enter" | "f2" => {
                let row = Self::effective_row(res, pending, cur_row);
                let val = row
                    .get(visible_cols[cur_col_pos])
                    .unwrap_or(&CellValue::Null);
                *selected_cell = Some((cur_row, visible_cols[cur_col_pos]));
                self.cell_edit = Some(InlineEditState::from_cell(
                    cur_row,
                    visible_cols[cur_col_pos],
                    val,
                ));
                cx.notify();
            }
            _ => {}
        }
    }

    /// Ajusta o scroll horizontal do Data Grid para manter a coluna selecionada visível.
    pub(crate) fn scroll_grid_col_into_view(&self, col_pos: usize) {
        let col_left = GRID_ROW_NUM_WIDTH + (col_pos as f32) * GRID_COL_WIDTH;
        let col_right = col_left + GRID_COL_WIDTH;
        let cur_scroll_x = (-f32::from(self.grid_x_scroll_handle.offset().x)).max(0.0);
        let view_w = f32::from(self.grid_x_scroll_handle.bounds().size.width);
        let max_x = f32::from(self.grid_x_scroll_handle.max_offset().x).max(0.0);
        if view_w <= 0.0 {
            return;
        }
        let next_x = if col_left < cur_scroll_x {
            col_left
        } else if col_right > cur_scroll_x + view_w {
            (col_right - view_w).max(0.0)
        } else {
            return;
        };
        let clamped = next_x.clamp(0.0, max_x);
        self.grid_x_scroll_handle
            .set_offset(point(px(-clamped), px(0.0)));
    }

    /// Aplica edição padrão de linha única (`Ctrl+A/C/X/V/Backspace`, substituição de seleção).

    pub(crate) fn apply_grid_page_size(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        let fallback = self
            .state
            .tabs
            .get(tab_idx)
            .and_then(|t| match t {
                WorkspaceTab::TableData { page_size, .. } => Some(*page_size),
                _ => None,
            })
            .unwrap_or(50);
        let parsed = self
            .grid_page_size_input
            .trim()
            .parse::<usize>()
            .unwrap_or(fallback)
            .clamp(PAGE_SIZE_MIN, PAGE_SIZE_MAX);
        if let Some(WorkspaceTab::TableData {
            page, page_size, ..
        }) = self.state.tabs.get_mut(tab_idx)
        {
            *page_size = parsed;
            *page = 0;
        }
        self.grid_page_size_input = parsed.to_string();
        self.grid_page_size_focused = false;
        self.input_select_all = false;
        self.load_table_page_for_tab(tab_idx, cx);
    }

    pub(crate) fn handle_grid_page_size_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.state.active_tab;
        if key == "escape" {
            if let Some(WorkspaceTab::TableData { page_size, .. }) = self.state.tabs.get(tab_idx) {
                self.grid_page_size_input = page_size.to_string();
            }
            self.grid_page_size_focused = false;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.apply_grid_page_size(tab_idx, cx);
            return;
        }
        // Permite apenas dígitos e comandos de edição/clipboard
        let ctrl_or_cmd = mods.control || mods.platform;
        if !ctrl_or_cmd && key != "backspace" {
            if let Some(ch) = key_char
                && !ch.is_empty()
                && !ch.chars().all(|c| c.is_ascii_digit())
            {
                return;
            }
        }
        let mut sel_all = self.input_select_all;
        let changed = Self::apply_single_line_input_key(
            &mut self.grid_page_size_input,
            &mut sel_all,
            key,
            mods,
            key_char,
            false,
            cx,
        );
        self.input_select_all = sel_all;
        if changed {
            // Garante apenas dígitos após colar (Ctrl+V)
            self.grid_page_size_input.retain(|c| c.is_ascii_digit());
            if self.grid_page_size_input.len() > 5 {
                self.grid_page_size_input.truncate(5);
            }
            cx.notify();
        }
    }

    pub(crate) fn handle_grid_filter_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.state.active_tab;
        if key == "escape" {
            self.grid_filter_focused = false;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            if let Some(WorkspaceTab::TableData { page, .. }) = self.state.tabs.get_mut(tab_idx) {
                *page = 0;
            }
            self.grid_filter_focused = false;
            self.input_select_all = false;
            self.load_table_page_for_tab(tab_idx, cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(WorkspaceTab::TableData { filter_where, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            Self::apply_single_line_input_key(
                filter_where,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            )
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn handle_cell_edit_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.cell_edit = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.input_select_all = false;
            self.apply_cell_edit(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(edit) = self.cell_edit.as_mut() {
            let ok = Self::apply_single_line_input_key(
                &mut edit.buffer,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            );
            if ok {
                edit.set_null = false;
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

    pub(crate) fn truncate_grid_cell(text: &str, max_chars: usize) -> String {
        let mut out = String::with_capacity(text.len().min(max_chars + 4));
        let mut count = 0usize;
        for ch in text.chars() {
            if count >= max_chars {
                out.push('…');
                return out;
            }
            if ch == '\n' || ch == '\r' {
                out.push(' ');
            } else {
                out.push(ch);
            }
            count += 1;
        }
        out
    }

    pub(crate) fn render_table_data_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::TableData {
            connection_id: dg_conn_id,
            database: dg_database,
            schema: dg_schema,
            table: dg_table,
            page,
            page_size,
            sort,
            filter_where,
            primary_key_columns,
            result,
            has_more,
            loading,
            pending,
            selected_cell,
            hidden_columns,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let dg_conn_id = *dg_conn_id;
        let dg_database = dg_database.clone();
        let dg_schema = dg_schema.clone();
        let dg_table = dg_table.clone();

        let page = *page;
        let page_size = *page_size;
        let has_more = *has_more;
        let loading = *loading;
        let filter_where = filter_where.clone();
        let pending_count = pending.total_count();
        let has_pk = !primary_key_columns.is_empty();
        let hidden_count = hidden_columns.len();
        let selected_cell = *selected_cell;
        let sort_clone = sort.clone();

        let (visible_cols, total_rows, inspector_info) = match result {
            Some(res) => {
                let cols: Vec<(usize, String, String)> = res
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| !hidden_columns.contains(idx))
                    .map(|(idx, c)| (idx, c.name.clone(), c.type_name.clone()))
                    .collect();
                let total = res.rows.len() + pending.inserted_rows.len();
                let insp = selected_cell.and_then(|(r_idx, c_idx)| {
                    let col = res.columns.get(c_idx)?;
                    let row = Self::effective_row(res, pending, r_idx);
                    let cell = row.get(c_idx).unwrap_or(&CellValue::Null);
                    Some((
                        col.name.clone(),
                        col.type_name.clone(),
                        pretty_inspect_value(cell, &col.type_name),
                        cell.clone(),
                    ))
                });
                (cols, total, insp)
            }
            None => (Vec::new(), 0, None),
        };

        let list_element: AnyElement = match result {
            None => div()
                .flex_1()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child(if loading {
                    "Carregando registros do servidor..."
                } else {
                    "Sem dados carregados."
                })
                .into_any_element(),
            Some(res) => {
                let res_clone = res.clone();
                let pending_clone = pending.clone();
                let cols_clone = visible_cols.clone();
                let palette_copy = *palette;
                let entity = cx.entity().clone();

                uniform_list("table-data-virtual-list", total_rows, move |range, _, _| {
                    range
                        .map(|r_idx| {
                            let is_inserted = r_idx >= res_clone.rows.len();
                            let is_deleted =
                                !is_inserted && pending_clone.deleted_rows.contains(&r_idx);
                            let row = Self::effective_row(&res_clone, &pending_clone, r_idx);
                            let bg = if is_deleted {
                                palette_copy.background
                            } else if r_idx % 2 == 1 {
                                palette_copy.background
                            } else {
                                palette_copy.surface
                            };

                            div()
                                .id(SharedString::from(format!("td-row-{r_idx}")))
                                .h(px(26.0))
                                .w_full()
                                .bg(bg)
                                .border_b_1()
                                .border_color(palette_copy.border)
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .w(px(GRID_ROW_NUM_WIDTH))
                                        .flex_shrink_0()
                                        .px_2()
                                        .text_xs()
                                        .text_color(if is_deleted {
                                            palette_copy.error
                                        } else if is_inserted {
                                            palette_copy.success
                                        } else {
                                            palette_copy.text_secondary
                                        })
                                        .child(if is_deleted {
                                            format!("-{}", r_idx + 1)
                                        } else if is_inserted {
                                            "+".to_string()
                                        } else {
                                            format!("{}", page * page_size + r_idx + 1)
                                        }),
                                )
                                .children(cols_clone.iter().map(|(c_idx, _, _)| {
                                    let c_idx = *c_idx;
                                    let cell = row.get(c_idx).unwrap_or(&CellValue::Null);
                                    let is_edited =
                                        pending_clone.updated_cells.contains_key(&(r_idx, c_idx));
                                    let is_sel = selected_cell == Some((r_idx, c_idx));
                                    let entity_clone = entity.clone();

                                    div()
                                        .id(SharedString::from(format!("td-c-{r_idx}-{c_idx}")))
                                        .w(px(GRID_COL_WIDTH))
                                        .flex_shrink_0()
                                        .h_full()
                                        .px_2()
                                        .border_r_1()
                                        .border_color(palette_copy.border)
                                        .when(is_sel, |s| s.bg(palette_copy.primary_tint(0.22)))
                                        .when(!is_sel && is_edited, |s| {
                                            s.bg(palette_copy.primary_tint(0.12))
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_xs()
                                        .truncate()
                                        .text_color(if is_deleted {
                                            palette_copy.error
                                        } else if cell.is_null() {
                                            palette_copy.warning
                                        } else if is_inserted {
                                            palette_copy.success
                                        } else {
                                            palette_copy.text_primary
                                        })
                                        .on_click(move |_, _, cx| {
                                            entity_clone.update(cx, |this, cx| {
                                                this.grid_filter_focused = false;
                                                this.grid_page_size_focused = false;
                                                this.editor_focused = false;
                                                this.cell_edit = None;
                                                if let Some(WorkspaceTab::TableData {
                                                    selected_cell,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                {
                                                    *selected_cell = Some((r_idx, c_idx));
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .child(Self::truncate_grid_cell(&cell.display_text(), 120))
                                }))
                        })
                        .collect()
                })
                .track_scroll(&self.grid_scroll_handle)
                .size_full()
                .into_any_element()
            }
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(palette.background)
            .flex()
            .flex_col()
            // Toolbar de filtro, paginação, edição e cópia
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("dg-filter")
                                    .w(px(240.0))
                                    .h(px(26.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if self.grid_filter_focused {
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
                                        this.grid_filter_focused = true;
                                        this.grid_page_size_focused = false;
                                        this.filter_focused = false;
                                        this.editor_focused = false;
                                        this.cell_edit = None;
                                        cx.notify();
                                    }))
                                    .child(icon(IconName::Filter, 12.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(if filter_where.is_empty() {
                                                palette.text_secondary
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(if filter_where.is_empty() {
                                                "Filtro WHERE (Enter)".to_string()
                                            } else {
                                                filter_where
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("dg-refresh")
                                    .p_1()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .hover(|h| h.border_color(palette.primary))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.load_table_page_for_tab(tab_idx, cx);
                                    }))
                                    .child(icon(IconName::Refresh, 13.0, palette.primary)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("dg-add-row")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::TableData {
                                            result: Some(res),
                                            pending,
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            pending.stage_insert_row(res.columns.len());
                                            cx.notify();
                                        }
                                    }))
                                    .child("+ Linha"),
                            )
                            .child(
                                div()
                                    .id("dg-dup-row")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::TableData {
                                            result: Some(res),
                                            pending,
                                            selected_cell: Some((r_idx, _)),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            let dup = Self::effective_row(res, pending, *r_idx);
                                            pending.stage_duplicate_row(dup);
                                            cx.notify();
                                        }
                                    }))
                                    .child("Duplicar"),
                            )
                            .child(
                                div()
                                    .id("dg-del-row")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.error)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.error)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::TableData {
                                            result: Some(res),
                                            pending,
                                            selected_cell: Some((r_idx, _)),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                            && *r_idx < res.rows.len()
                                        {
                                            pending.toggle_delete_row(*r_idx);
                                            cx.notify();
                                        }
                                    }))
                                    .child("Excluir"),
                            )
                            .when(pending_count > 0, |s| {
                                s.child(
                                    div()
                                        .id("dg-save")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .bg(palette.primary)
                                        .hover(|h| h.bg(palette.primary_hover))
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_table_changes(cx);
                                        }))
                                        .child(format!("Salvar ({pending_count})")),
                                )
                                .child(
                                    div()
                                        .id("dg-discard")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.border)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(WorkspaceTab::TableData {
                                                pending, ..
                                            }) = this.state.tabs.get_mut(tab_idx)
                                            {
                                                pending.discard_all();
                                                this.cell_edit = None;
                                                cx.notify();
                                            }
                                        }))
                                        .child("Descartar"),
                                )
                            })
                            .child(
                                div()
                                    .id("dg-copy-csv")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_selected_row_csv(cx);
                                    }))
                                    .child("CSV"),
                            )
                            .child(
                                div()
                                    .id("dg-copy-ins")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_selected_row_insert(cx);
                                    }))
                                    .child("INSERT"),
                            )
                            .child({
                                let db = dg_database.clone();
                                let sc = dg_schema.clone();
                                let tbl = dg_table.clone();
                                div()
                                    .id("dg-export")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.primary)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let res = match this.state.tabs.get(tab_idx) {
                                            Some(WorkspaceTab::TableData { result, .. }) => {
                                                result.clone()
                                            }
                                            _ => None,
                                        };
                                        this.open_data_transfer(
                                            Some(dg_conn_id),
                                            db.clone(),
                                            sc.clone(),
                                            tbl.clone(),
                                            res,
                                            TransferMode::Export,
                                            cx,
                                        );
                                    }))
                                    .child("Exportar")
                            })
                            .child({
                                let db = dg_database.clone();
                                let sc = dg_schema.clone();
                                let tbl = dg_table.clone();
                                div()
                                    .id("dg-import")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_data_transfer(
                                            Some(dg_conn_id),
                                            db.clone(),
                                            sc.clone(),
                                            tbl.clone(),
                                            None,
                                            TransferMode::Import,
                                            cx,
                                        );
                                    }))
                                    .child("Importar")
                            })
                            .when(hidden_count > 0, |s| {
                                s.child(
                                    div()
                                        .id("dg-show-cols")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.primary)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(WorkspaceTab::TableData {
                                                hidden_columns,
                                                ..
                                            }) = this.state.tabs.get_mut(tab_idx)
                                            {
                                                hidden_columns.clear();
                                                cx.notify();
                                            }
                                        }))
                                        .child(format!("Mostrar +{hidden_count}")),
                                )
                            }),
                    ),
            )
            // Área do grid com scroll horizontal (X) sincronizado entre cabeçalho e linhas,
            // scroll vertical (Y) virtualizado e barras de rolagem visuais arrastáveis
            .child({
                let total_grid_width_f32 =
                    GRID_ROW_NUM_WIDTH + (visible_cols.len() as f32) * GRID_COL_WIDTH;
                let total_grid_width = px(total_grid_width_f32);
                let grid_y_handle = self.grid_scroll_handle.0.borrow().base_handle.clone();
                let y_scrollbar = self.render_vertical_scrollbar(
                    "dg-scroll-y",
                    &grid_y_handle,
                    ScrollbarTarget::GridY,
                    palette,
                    cx,
                );
                let x_scrollbar = self.render_horizontal_scrollbar(
                    "dg-scroll-x",
                    &self.grid_x_scroll_handle,
                    total_grid_width_f32,
                    ScrollbarTarget::GridX,
                    palette,
                    cx,
                );

                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("table-data-scroll-x")
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_x_scroll()
                                    .track_scroll(&self.grid_x_scroll_handle)
                                    .on_scroll(cx.listener(|_, _, _, cx| {
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .min_w(total_grid_width)
                                            .w_full()
                                            .h_full()
                                            .flex()
                                            .flex_col()
                                            // Cabeçalho de colunas clicável (sort no banco + ocultar)
                                            .child(
                                                div()
                                                    .h(px(28.0))
                                                    .w_full()
                                                    .bg(palette.surface_elevated)
                                                    .border_b_1()
                                                    .border_color(palette.border)
                                                    .flex()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .w(px(GRID_ROW_NUM_WIDTH))
                                                            .flex_shrink_0()
                                                            .px_2()
                                                            .text_xs()
                                                            .text_color(palette.text_secondary)
                                                            .child("#"),
                                                    )
                                                    .children(visible_cols.iter().map(
                                                        |(c_idx, name, ty)| {
                                                            let col_idx = *c_idx;
                                                            let col_name = name.clone();
                                                            let sort_indicator = sort_clone
                                                                .as_ref()
                                                                .filter(|s| s.column == *name)
                                                                .map(|s| s.direction.as_sql())
                                                                .unwrap_or("");

                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "dg-hdr-{col_idx}"
                                                                )))
                                                                .w(px(GRID_COL_WIDTH))
                                                                .flex_shrink_0()
                                                                .h_full()
                                                                .px_2()
                                                                .border_r_1()
                                                                .border_color(palette.border)
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        if let Some(
                                                                            WorkspaceTab::TableData {
                                                                                sort,
                                                                                page,
                                                                                ..
                                                                            },
                                                                        ) = this
                                                                            .state
                                                                            .tabs
                                                                            .get_mut(tab_idx)
                                                                        {
                                                                            *sort = SortSpec::toggle_for_column(
                                                                                sort.as_ref(),
                                                                                &col_name,
                                                                            );
                                                                            *page = 0;
                                                                            this.load_table_page_for_tab(
                                                                                tab_idx, cx,
                                                                            );
                                                                        }
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap_1()
                                                                        .min_w_0()
                                                                        .child(
                                                                            div()
                                                                                .text_xs()
                                                                                .text_color(
                                                                                    palette.primary,
                                                                                )
                                                                                .truncate()
                                                                                .child(
                                                                                    name.clone(),
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .text_xs()
                                                                                .text_color(
                                                                                    palette
                                                                                        .text_secondary,
                                                                                )
                                                                                .child(ty.clone()),
                                                                        )
                                                                        .when(
                                                                            !sort_indicator
                                                                                .is_empty(),
                                                                            |s| {
                                                                                s.child(
                                                                                    div()
                                                                                        .text_xs()
                                                                                        .text_color(
                                                                                            palette
                                                                                                .warning,
                                                                                        )
                                                                                        .child(
                                                                                            sort_indicator,
                                                                                        ),
                                                                                )
                                                                            },
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id(SharedString::from(
                                                                            format!(
                                                                                "dg-hide-{col_idx}"
                                                                            ),
                                                                        ))
                                                                        .p(px(2.0))
                                                                        .hover(|h| {
                                                                            h.bg(palette.background)
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                if let Some(
                                                                                    WorkspaceTab::TableData {
                                                                                        hidden_columns,
                                                                                        ..
                                                                                    },
                                                                                ) = this
                                                                                    .state
                                                                                    .tabs
                                                                                    .get_mut(tab_idx)
                                                                                {
                                                                                    hidden_columns
                                                                                        .insert(
                                                                                            col_idx,
                                                                                        );
                                                                                    cx.notify();
                                                                                }
                                                                            },
                                                                        ))
                                                                        .child(icon(
                                                                            IconName::Eye,
                                                                            11.0,
                                                                            palette.text_secondary,
                                                                        )),
                                                                )
                                                        },
                                                    )),
                                            )
                                            // Área virtualizada com scroll Y explícito
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_h_0()
                                                    .w_full()
                                                    .overflow_hidden()
                                                    .flex()
                                                    .flex_col()
                                                    .child(list_element),
                                            ),
                                    ),
                            )
                            .child(y_scrollbar),
                    )
                    .child(x_scrollbar)
            })
            // Barra de edição inline + Inspetor de Valor (JSON/texto/NULL)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(match (&self.cell_edit, inspector_info) {
                                (Some(edit), Some((col_name, ty, _, _))) => div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.primary)
                                            .child(format!("{col_name} ({ty}):")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .h(px(26.0))
                                            .px_2()
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.primary)
                                            .bg(palette.background)
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .text_color(if edit.set_null {
                                                palette.warning
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(if edit.set_null {
                                                "NULL".to_string()
                                            } else {
                                                format!("{}|", edit.buffer)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("dg-set-null")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.warning)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.warning)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(e) = this.cell_edit.as_mut() {
                                                    e.set_null = true;
                                                }
                                                this.apply_cell_edit(cx);
                                            }))
                                            .child("NULL"),
                                    )
                                    .child(
                                        div()
                                            .id("dg-apply-cell")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.apply_cell_edit(cx);
                                            }))
                                            .child("Aplicar"),
                                    )
                                    .into_any_element(),
                                (None, Some((col_name, ty, pretty, cell_val))) => div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_xs()
                                            .truncate()
                                            .text_color(palette.text_secondary)
                                            .child(format!("{col_name} ({ty}): {pretty}")),
                                    )
                                    .when_some(selected_cell, |s, (r_idx, c_idx)| {
                                        let cv = cell_val.clone();
                                        s.child(
                                            div()
                                                .id("dg-edit-cell-btn")
                                                .px_2()
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .border_1()
                                                .border_color(palette.primary)
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(palette.primary)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.grid_filter_focused = false;
                                                    this.grid_page_size_focused = false;
                                                    this.editor_focused = false;
                                                    this.cell_edit = Some(
                                                        InlineEditState::from_cell(
                                                            r_idx, c_idx, &cv,
                                                        ),
                                                    );
                                                    cx.notify();
                                                }))
                                                .child("Editar (Enter)"),
                                        )
                                    })
                                    .into_any_element(),
                                _ => div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(if has_pk {
                                        "Clique em uma célula para inspecionar ou editar."
                                    } else {
                                        "Tabela sem PRIMARY KEY (somente leitura para UPDATE/DELETE)."
                                    })
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        div()
                            .id("dg-copy-cell")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_selected_cell(cx);
                            }))
                            .child("Copiar célula"),
                    ),
            )
            // Barra de paginação dedicada (Prev / Next / Limite configurável)
            .child({
                let range_label = if total_rows == 0 {
                    "0 registros".to_string()
                } else {
                    let start = page * page_size + 1;
                    let end = page * page_size + total_rows;
                    let plus = if has_more { "+" } else { "" };
                    format!("Exibindo {start}–{end}{plus}")
                };
                let page_size_display = if self.grid_page_size_focused {
                    if self.grid_page_size_input.is_empty() {
                        "|".to_string()
                    } else {
                        format!("{}|", self.grid_page_size_input)
                    }
                } else {
                    page_size.to_string()
                };

                div()
                    .w_full()
                    .px_3()
                    .py(px(6.0))
                    .border_t_1()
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
                            .child(
                                div()
                                    .id("dg-prev")
                                    .px_3()
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if page > 0 {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(if page > 0 {
                                        palette.primary_tint(0.14)
                                    } else {
                                        gpui::Hsla::from(palette.background)
                                    })
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(if page > 0 {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.grid_page_size_focused = false;
                                        if let Some(WorkspaceTab::TableData { page, .. }) =
                                            this.state.tabs.get_mut(tab_idx)
                                            && *page > 0
                                        {
                                            *page -= 1;
                                            this.load_table_page_for_tab(tab_idx, cx);
                                        }
                                    }))
                                    .child("◀ Prev"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!("Página {} · {range_label}", page + 1)),
                            )
                            .child(
                                div()
                                    .id("dg-next")
                                    .px_3()
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if has_more {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(if has_more {
                                        palette.primary_tint(0.14)
                                    } else {
                                        gpui::Hsla::from(palette.background)
                                    })
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(if has_more {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.grid_page_size_focused = false;
                                        if has_more
                                            && let Some(WorkspaceTab::TableData { page, .. }) =
                                                this.state.tabs.get_mut(tab_idx)
                                        {
                                            *page += 1;
                                            this.load_table_page_for_tab(tab_idx, cx);
                                        }
                                    }))
                                    .child("Next ▶"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Limite:"),
                            )
                            .child(
                                div()
                                    .id("dg-page-size")
                                    .w(px(64.0))
                                    .h(px(24.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if self.grid_page_size_focused {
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
                                        cx.stop_propagation();
                                        this.grid_page_size_focused = true;
                                        this.grid_filter_focused = false;
                                        this.filter_focused = false;
                                        this.editor_focused = false;
                                        this.cell_edit = None;
                                        this.grid_page_size_input = page_size.to_string();
                                        this.input_select_all = true;
                                        cx.notify();
                                    }))
                                    .child(page_size_display),
                            )
                            .child(
                                div()
                                    .id("dg-page-size-apply")
                                    .px_2()
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .hover(|h| h.bg(palette.primary_hover))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply_grid_page_size(tab_idx, cx);
                                    }))
                                    .child("Aplicar"),
                            ),
                    )
            })
            .into_any_element()
    }
}
