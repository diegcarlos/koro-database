
use gpui::{
    ClipboardItem, Context, SharedString, div, prelude::*, px,
};
use rust_dbeaver_core::{
    BottomPanelTab, ColumnSpec, IndexSpec, LogLevel, WorkspaceTab, generate_alter_table_ddl,
    generate_create_table_ddl, generate_drop_table_ddl,
};
use rust_dbeaver_sql::{
    SqlDialect, tokenize_line,
};
use uuid::Uuid;

use crate::app_view::RootView;
use crate::assets::{IconName, icon};
use crate::structure_editor::{
    DestructiveConfirmState, StructureFormField, StructureFormState, StructureSubTab,
};
use crate::theme::ThemePalette;

impl RootView {
    pub(crate) fn open_new_table_editor(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        cx: &mut Context<Self>,
    ) {
        self.structure_form = StructureFormState::default();
        self.state
            .open_new_table_tab(connection_id, database, schema);
        cx.notify();
    }

    pub(crate) fn open_table_structure(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        self.structure_form = StructureFormState::default();
        let tab_idx = self
            .state
            .open_table_structure_tab(connection_id, database, schema, table);
        self.load_table_structure_for_tab(tab_idx, cx);
    }

    pub(crate) fn load_table_structure_for_tab(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableStructure {
            connection_id,
            database,
            schema,
            table,
            loading,
            ..
        }) = self.state.tabs.get_mut(tab_idx)
        else {
            return;
        };
        *loading = true;
        let rx = self.bridge.fetch_table_structure(
            *connection_id,
            database.clone(),
            schema.clone(),
            table.clone(),
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(spec)) => {
                        if let Some(WorkspaceTab::TableStructure {
                            original,
                            draft,
                            loading,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *original = Some(spec.clone());
                            *draft = spec;
                            *loading = false;
                        }
                        this.state.push_log(
                            LogLevel::Info,
                            "ddl",
                            "Estrutura da tabela carregada.",
                        );
                    }
                    Ok(Err(err)) => {
                        if let Some(WorkspaceTab::TableStructure { loading, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *loading = false;
                        }
                        this.state.push_message(true, format!("DDL: {err}"));
                        this.state.push_log(LogLevel::Error, "ddl", err.to_string());
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_structure_ddl(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let (conn_id, database, statements, destructive, is_new) =
            match self.state.tabs.get(tab_idx) {
                Some(WorkspaceTab::TableStructure {
                    connection_id,
                    database,
                    original,
                    draft,
                    ..
                }) => {
                    if draft.is_new {
                        match generate_create_table_ddl(draft) {
                            Ok(stmts) => (*connection_id, database.clone(), stmts, false, true),
                            Err(err) => {
                                self.state.push_message(true, err.to_string());
                                self.state.select_bottom_tab(BottomPanelTab::Messages);
                                cx.notify();
                                return;
                            }
                        }
                    } else if let Some(orig) = original {
                        match generate_alter_table_ddl(orig, draft) {
                            Ok((stmts, destr)) => {
                                (*connection_id, database.clone(), stmts, destr, false)
                            }
                            Err(err) => {
                                self.state.push_message(true, err.to_string());
                                self.state.select_bottom_tab(BottomPanelTab::Messages);
                                cx.notify();
                                return;
                            }
                        }
                    } else {
                        return;
                    }
                }
                _ => return,
            };

        if statements.is_empty() {
            self.state
                .push_message(false, "Nenhuma alteração estrutural pendente.");
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        }

        if destructive {
            self.destructive_confirm = Some(DestructiveConfirmState {
                connection_id: conn_id,
                database,
                tab_idx,
                title: "Confirmar alteração estrutural destrutiva".into(),
                statements,
                closes_tab_on_success: false,
            });
            cx.notify();
            return;
        }

        self.execute_ddl_batch(conn_id, database, tab_idx, statements, false, is_new, cx);
    }

    pub(crate) fn execute_ddl_batch(
        &mut self,
        connection_id: Uuid,
        database: String,
        tab_idx: usize,
        statements: Vec<String>,
        close_tab_on_success: bool,
        was_new: bool,
        cx: &mut Context<Self>,
    ) {
        let rx = self
            .bridge
            .apply_table_changes(connection_id, database, statements.clone());
        self.state
            .push_log(LogLevel::Info, "ddl", "Aplicando DDL em transação...");
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(_)) => {
                        this.state
                            .push_message(false, "DDL aplicado com sucesso (COMMIT).");
                        this.state
                            .push_log(LogLevel::Info, "ddl", "DDL aplicado com sucesso.");
                        if close_tab_on_success {
                            this.state.close_tab(tab_idx);
                        } else if was_new {
                            if let Some(WorkspaceTab::TableStructure {
                                draft,
                                table,
                                title,
                                ..
                            }) = this.state.tabs.get_mut(tab_idx)
                            {
                                draft.is_new = false;
                                *table = draft.table.clone();
                                *title = format!("DDL {}.{}", draft.schema, draft.table);
                            }
                            this.load_table_structure_for_tab(tab_idx, cx);
                        } else {
                            this.load_table_structure_for_tab(tab_idx, cx);
                        }
                    }
                    Ok(Err(err)) => {
                        this.state
                            .push_message(true, format!("DDL revertido (ROLLBACK): {err}"));
                        this.state
                            .push_log(LogLevel::Error, "ddl", format!("DDL ROLLBACK: {err}"));
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn handle_structure_form_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.structure_form.focused_field else {
            return;
        };
        if key == "escape" {
            self.structure_form.focused_field = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = match field {
            StructureFormField::TableName => {
                if let Some(WorkspaceTab::TableStructure { draft, .. }) =
                    self.state.tabs.get_mut(self.state.active_tab)
                {
                    Self::apply_single_line_input_key(
                        &mut draft.table,
                        &mut sel_all,
                        key,
                        mods,
                        key_char,
                        false,
                        cx,
                    )
                } else {
                    false
                }
            }
            StructureFormField::NewColName => Self::apply_single_line_input_key(
                &mut self.structure_form.new_col_name,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewColType => Self::apply_single_line_input_key(
                &mut self.structure_form.new_col_type,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewColDefault => Self::apply_single_line_input_key(
                &mut self.structure_form.new_col_default,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewIdxName => Self::apply_single_line_input_key(
                &mut self.structure_form.new_idx_name,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewIdxColumns => Self::apply_single_line_input_key(
                &mut self.structure_form.new_idx_columns,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }


    pub(crate) fn render_destructive_confirm_modal(
        &self,
        confirm: &DestructiveConfirmState,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let preview = confirm.statements.join(";\n");
        let conn_id = confirm.connection_id;
        let database = confirm.database.clone();
        let tab_idx = confirm.tab_idx;
        let statements = confirm.statements.clone();
        let close_tab = confirm.closes_tab_on_success;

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
            .id("ddl-confirm-backdrop")
            .child(
                div()
                    .w(px(540.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.error)
                    .bg(palette.surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(40.0))
                            .px_4()
                            .border_b_1()
                            .border_color(palette.border)
                            .bg(palette.surface_elevated)
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::DeleteBin, 15.0, palette.error))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child(confirm.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.warning)
                                    .child(
                                        "Atenção: esta operação é destrutiva e pode causar perda permanente de dados.",
                                    ),
                            )
                            .child(
                                div()
                                    .p_3()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.background)
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(format!("{preview};")),
                            ),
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
                            .justify_end()
                            .gap_2()
                            .child(
                                div()
                                    .id("ddl-confirm-cancel")
                                    .px_3()
                                    .py_1()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.destructive_confirm = None;
                                        cx.notify();
                                    }))
                                    .child("Cancelar"),
                            )
                            .child(
                                div()
                                    .id("ddl-confirm-exec")
                                    .px_3()
                                    .py_1()
                                    .rounded(px(5.0))
                                    .bg(palette.error)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.destructive_confirm = None;
                                        this.execute_ddl_batch(
                                            conn_id,
                                            database.clone(),
                                            tab_idx,
                                            statements.clone(),
                                            close_tab,
                                            false,
                                            cx,
                                        );
                                    }))
                                    .child("Confirmar e Executar"),
                            ),
                    ),
            )
    }

    pub(crate) fn render_table_structure_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::TableStructure {
            connection_id,
            database,
            schema,
            table,
            original,
            draft,
            loading,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let conn_id = *connection_id;
        let db = database.clone();
        let schema_name = schema.clone();
        let table_name = table.clone();
        let is_new = draft.is_new;
        let loading = *loading;
        let draft_clone = draft.clone();
        let ddl_preview_lines: Vec<String> = if draft.is_new {
            generate_create_table_ddl(draft).unwrap_or_else(|e| vec![format!("-- {e}")])
        } else if let Some(orig) = original {
            generate_alter_table_ddl(orig, draft)
                .map(|(stmts, _)| {
                    if stmts.is_empty() {
                        vec!["-- Nenhuma alteração pendente.".to_string()]
                    } else {
                        stmts
                    }
                })
                .unwrap_or_else(|e| vec![format!("-- {e}")])
        } else {
            vec!["-- Carregando estrutura...".to_string()]
        };
        let sub_tab = self.structure_form.active_sub_tab;
        let focused = self.structure_form.focused_field;

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            // Toolbar DDL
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
                            .child(
                                div()
                                    .id("ddl-tbl-name")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(
                                        if focused == Some(StructureFormField::TableName) {
                                            palette.primary
                                        } else {
                                            palette.border
                                        },
                                    )
                                    .bg(palette.background)
                                    .cursor_text()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.structure_form.focused_field =
                                            Some(StructureFormField::TableName);
                                        this.editor_focused = false;
                                        this.filter_focused = false;
                                        this.grid_filter_focused = false;
                                        this.grid_page_size_focused = false;
                                        cx.notify();
                                    }))
                                    .child(format!(
                                        "{}.{}{}",
                                        schema_name,
                                        draft_clone.table,
                                        if focused == Some(StructureFormField::TableName) {
                                            "|"
                                        } else {
                                            ""
                                        }
                                    )),
                            )
                            .children(
                                [
                                    (StructureSubTab::Columns, "Colunas"),
                                    (
                                        StructureSubTab::IndexesAndConstraints,
                                        "Índices & Constraints",
                                    ),
                                    (StructureSubTab::DdlPreview, "SQL DDL"),
                                ]
                                .into_iter()
                                .map(|(st, lbl)| {
                                    let active = sub_tab == st;
                                    div()
                                        .id(SharedString::from(format!("ddl-sub-{lbl}")))
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .border_1()
                                        .border_color(if active {
                                            palette.primary
                                        } else {
                                            palette.border
                                        })
                                        .bg(if active {
                                            palette.primary_tint(0.16).into()
                                        } else {
                                            palette.surface_elevated
                                        })
                                        .text_xs()
                                        .text_color(if active {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.structure_form.active_sub_tab = st;
                                            cx.notify();
                                        }))
                                        .child(lbl)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("ddl-copy")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener({
                                        let sql_text = ddl_preview_lines.join(";\n");
                                        move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                format!("{sql_text};"),
                                            ));
                                            this.state.push_log(
                                                LogLevel::Info,
                                                "clipboard",
                                                "SQL DDL copiado.",
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child("Copiar DDL"),
                            )
                            .when(!is_new, |s| {
                                s.child(
                                    div()
                                        .id("ddl-drop-tbl")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.error)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let drop_sql =
                                                generate_drop_table_ddl(&schema_name, &table_name);
                                            this.destructive_confirm =
                                                Some(DestructiveConfirmState {
                                                    connection_id: conn_id,
                                                    database: db.clone(),
                                                    tab_idx,
                                                    title: "Confirmar exclusão de tabela".into(),
                                                    statements: vec![drop_sql],
                                                    closes_tab_on_success: true,
                                                });
                                            cx.notify();
                                        }))
                                        .child("Excluir Tabela"),
                                )
                            })
                            .child(
                                div()
                                    .id("ddl-apply")
                                    .px_3()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .hover(|h| h.bg(palette.primary_hover))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_structure_ddl(cx);
                                    }))
                                    .child(if loading {
                                        "Carregando..."
                                    } else {
                                        "Aplicar DDL"
                                    }),
                            ),
                    ),
            )
            // Conteúdo da sub-aba
            .child(
                div()
                    .id("ddl-body-scroll")
                    .flex_1()
                    .p_4()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(match sub_tab {
                        StructureSubTab::Columns => div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(draft_clone.columns.iter().enumerate().map(|(c_idx, col)| {
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface)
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
                                                    .text_color(palette.primary)
                                                    .child(col.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_color(palette.text_secondary)
                                                    .child(col.data_type.clone()),
                                            )
                                            .when_some(col.default_expr.clone(), |s, def| {
                                                s.child(
                                                    div()
                                                        .text_color(palette.text_secondary)
                                                        .child(format!("DEFAULT {def}")),
                                                )
                                            })
                                            .when(col.primary_key, |s| {
                                                s.child(
                                                    div().text_color(palette.warning).child("PK"),
                                                )
                                            })
                                            .when(col.not_null, |s| {
                                                s.child(
                                                    div()
                                                        .text_color(palette.success)
                                                        .child("NOT NULL"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-nn-{c_idx}"
                                                    )))
                                                    .cursor_pointer()
                                                    .text_color(palette.text_secondary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(WorkspaceTab::TableStructure {
                                                            draft,
                                                            ..
                                                        }) = this.state.tabs.get_mut(tab_idx)
                                                            && let Some(c) =
                                                                draft.columns.get_mut(c_idx)
                                                        {
                                                            c.not_null = !c.not_null;
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("Toggle NOT NULL"),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-rmc-{c_idx}"
                                                    )))
                                                    .cursor_pointer()
                                                    .text_color(palette.error)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(WorkspaceTab::TableStructure {
                                                            draft,
                                                            ..
                                                        }) = this.state.tabs.get_mut(tab_idx)
                                                            && c_idx < draft.columns.len()
                                                        {
                                                            draft.columns.remove(c_idx);
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("Remover"),
                                            ),
                                    )
                            }))
                            // Formulário para adicionar nova coluna
                            .child(
                                div()
                                    .mt_2()
                                    .p_3()
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .children(
                                        [
                                            (
                                                StructureFormField::NewColName,
                                                self.structure_form.new_col_name.clone(),
                                                "nome_coluna",
                                            ),
                                            (
                                                StructureFormField::NewColType,
                                                self.structure_form.new_col_type.clone(),
                                                "tipo",
                                            ),
                                            (
                                                StructureFormField::NewColDefault,
                                                self.structure_form.new_col_default.clone(),
                                                "default (opcional)",
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(field, val, placeholder)| {
                                                let is_f = focused == Some(field);
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-f-{}",
                                                        field.label()
                                                    )))
                                                    .w(px(160.0))
                                                    .h(px(26.0))
                                                    .px_2()
                                                    .rounded(px(4.0))
                                                    .border_1()
                                                    .border_color(if is_f {
                                                        palette.primary
                                                    } else {
                                                        palette.border
                                                    })
                                                    .bg(palette.background)
                                                    .cursor_text()
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(if val.is_empty() {
                                                        palette.text_secondary
                                                    } else {
                                                        palette.text_primary
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.structure_form.focused_field =
                                                            Some(field);
                                                        this.editor_focused = false;
                                                        this.filter_focused = false;
                                                        this.grid_filter_focused = false;
                                                        this.grid_page_size_focused = false;
                                                        cx.notify();
                                                    }))
                                                    .child(if val.is_empty() && !is_f {
                                                        placeholder.to_string()
                                                    } else if is_f {
                                                        format!("{val}|")
                                                    } else {
                                                        val
                                                    })
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-new-col-nn")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if self.structure_form.new_col_not_null {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.structure_form.new_col_not_null =
                                                    !this.structure_form.new_col_not_null;
                                                cx.notify();
                                            }))
                                            .child("NOT NULL"),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-new-col-pk")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if self.structure_form.new_col_pk {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.structure_form.new_col_pk =
                                                    !this.structure_form.new_col_pk;
                                                cx.notify();
                                            }))
                                            .child("PK"),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-add-col")
                                            .px_3()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let name = this
                                                    .structure_form
                                                    .new_col_name
                                                    .trim()
                                                    .to_string();
                                                let ty = this
                                                    .structure_form
                                                    .new_col_type
                                                    .trim()
                                                    .to_string();
                                                if name.is_empty() || ty.is_empty() {
                                                    return;
                                                }
                                                let default_expr = if this
                                                    .structure_form
                                                    .new_col_default
                                                    .trim()
                                                    .is_empty()
                                                {
                                                    None
                                                } else {
                                                    Some(
                                                        this.structure_form
                                                            .new_col_default
                                                            .trim()
                                                            .to_string(),
                                                    )
                                                };
                                                let col = ColumnSpec {
                                                    name,
                                                    data_type: ty,
                                                    not_null: this.structure_form.new_col_not_null,
                                                    default_expr,
                                                    primary_key: this.structure_form.new_col_pk,
                                                };
                                                if let Some(WorkspaceTab::TableStructure {
                                                    draft,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                {
                                                    draft.columns.push(col);
                                                }
                                                this.structure_form.new_col_name.clear();
                                                this.structure_form.new_col_default.clear();
                                                this.structure_form.new_col_not_null = false;
                                                this.structure_form.new_col_pk = false;
                                                cx.notify();
                                            }))
                                            .child("+ Adicionar Coluna"),
                                    ),
                            )
                            .into_any_element(),
                        StructureSubTab::IndexesAndConstraints => div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(div().text_xs().text_color(palette.primary).child("ÍNDICES"))
                            .children(draft_clone.indexes.iter().enumerate().map(|(idx_i, idx)| {
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(format!(
                                        "{} ({}) {}",
                                        idx.name,
                                        idx.columns.join(", "),
                                        if idx.unique { "[UNIQUE]" } else { "" }
                                    ))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ddl-rmi-{idx_i}")))
                                            .cursor_pointer()
                                            .text_color(palette.error)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(WorkspaceTab::TableStructure {
                                                    draft,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                    && idx_i < draft.indexes.len()
                                                {
                                                    draft.indexes.remove(idx_i);
                                                }
                                                cx.notify();
                                            }))
                                            .child("Remover"),
                                    )
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .children(
                                        [
                                            (
                                                StructureFormField::NewIdxName,
                                                self.structure_form.new_idx_name.clone(),
                                                "idx_nome",
                                            ),
                                            (
                                                StructureFormField::NewIdxColumns,
                                                self.structure_form.new_idx_columns.clone(),
                                                "col1, col2",
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(field, val, placeholder)| {
                                                let is_f = focused == Some(field);
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-idx-f-{}",
                                                        field.label()
                                                    )))
                                                    .w(px(180.0))
                                                    .h(px(26.0))
                                                    .px_2()
                                                    .rounded(px(4.0))
                                                    .border_1()
                                                    .border_color(if is_f {
                                                        palette.primary
                                                    } else {
                                                        palette.border
                                                    })
                                                    .bg(palette.background)
                                                    .cursor_text()
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(if val.is_empty() {
                                                        palette.text_secondary
                                                    } else {
                                                        palette.text_primary
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.structure_form.focused_field =
                                                            Some(field);
                                                        cx.notify();
                                                    }))
                                                    .child(if val.is_empty() && !is_f {
                                                        placeholder.to_string()
                                                    } else if is_f {
                                                        format!("{val}|")
                                                    } else {
                                                        val
                                                    })
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-idx-uniq")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if self.structure_form.new_idx_unique {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.structure_form.new_idx_unique =
                                                    !this.structure_form.new_idx_unique;
                                                cx.notify();
                                            }))
                                            .child("UNIQUE"),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-add-idx")
                                            .px_3()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let name = this
                                                    .structure_form
                                                    .new_idx_name
                                                    .trim()
                                                    .to_string();
                                                let cols: Vec<String> = this
                                                    .structure_form
                                                    .new_idx_columns
                                                    .split(',')
                                                    .map(|s| s.trim().to_string())
                                                    .filter(|s| !s.is_empty())
                                                    .collect();
                                                if name.is_empty() || cols.is_empty() {
                                                    return;
                                                }
                                                if let Some(WorkspaceTab::TableStructure {
                                                    draft,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                {
                                                    draft.indexes.push(IndexSpec {
                                                        name,
                                                        columns: cols,
                                                        unique: this.structure_form.new_idx_unique,
                                                    });
                                                }
                                                this.structure_form.new_idx_name.clear();
                                                this.structure_form.new_idx_columns.clear();
                                                this.structure_form.new_idx_unique = false;
                                                cx.notify();
                                            }))
                                            .child("+ Índice"),
                                    ),
                            )
                            .child(
                                div()
                                    .mt_2()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("FOREIGN KEYS"),
                            )
                            .children(draft_clone.foreign_keys.iter().map(|fk| {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!(
                                        "{}: ({}) -> {}.{}({})",
                                        fk.name,
                                        fk.column,
                                        fk.ref_schema,
                                        fk.ref_table,
                                        fk.ref_column
                                    ))
                            }))
                            .child(
                                div()
                                    .mt_2()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("CONSTRAINTS"),
                            )
                            .children(draft_clone.constraints.iter().map(|c| {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!("{} [{}]: {}", c.name, c.kind, c.definition))
                            }))
                            .into_any_element(),
                        StructureSubTab::DdlPreview => div()
                            .p_3()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(
                                ddl_preview_lines
                                    .into_iter()
                                    .flat_map(|stmt| {
                                        let formatted = format!("{stmt};");
                                        formatted.lines().map(ToOwned::to_owned).collect::<Vec<_>>()
                                    })
                                    .map(|line| {
                                        div().flex().items_center().text_xs().children(
                                            tokenize_line(&line, SqlDialect::PostgreSql)
                                                .into_iter()
                                                .map(|tok| {
                                                    div()
                                                        .text_color(Self::token_color(
                                                            tok.kind, palette,
                                                        ))
                                                        .child(tok.text)
                                                }),
                                        )
                                    }),
                            )
                            .into_any_element(),
                    }),
            )
            .into_any_element()
    }

}
