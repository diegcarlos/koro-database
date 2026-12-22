# Matriz de Paridade — RustDBeaver vs DBeaver Community Edition

> Documento vivo de acompanhamento conforme Seção 11.5 de `IMPLEMENTAÇÃO.md`.
>
> **Estados permitidos:**
> - `NOT_STARTED` — não iniciada
> - `IN_PROGRESS` — em desenvolvimento
> - `PARTIAL` — parcialmente implementada
> - `IMPLEMENTED` — implementada
> - `TESTED` — implementada e validada com testes
> - `NOT_APPLICABLE` — não aplicável ao SGBD/contexto

---

## 1. Fundação e Design System (Fase 1)

| Funcionalidade | Categoria | Prioridade | SGBDs | Status | Referência DBeaver | Testes | Observações |
|---|---|---|---|---|---|---|---|
| Arquitetura modular Cargo Workspace (Core sem GPUI) | Fundação | Alta | Todos | TESTED | Plugins OSGi (`dbeaver.core` vs `dbeaver.ui`) | `cargo test --workspace` | Workspace com `core`, `storage`, `sql`, `drivers/postgres`, `app` |
| Inicialização GPUI Wayland/X11 (não-headless) | Fundação | Alta | Todos | IMPLEMENTED | Launcher SWT/Eclipse RCP | Compilado; requer validação visual local | `gpui_platform` com features `wayland`, `x11` |
| Dark Theme e Light Theme com identidade laranja (`#F97316`) | Aparência | Alta | Todos | IMPLEMENTED | Temas CSS e4 (`e4-dark-dbeaver-widgets.css`) | Transição testada em `core` | Alternância em tempo real e persistência |
| Biblioteca de ícones Remix Icon (zero emojis) | Aparência | Alta | Todos | IMPLEMENTED | Ícones Eclipse/DBeaver UI | 19 SVGs verificados | 19 SVGs oficiais embutidos via `AssetSource` |
| Menu Bar superior | Layout | Alta | Todos | IMPLEMENTED | `org.eclipse.ui.main.menu` | Compilado | Ações futuras marcadas com `[Fase 2]` / `[Fase 3]` / `[Fase 5]` / `[Fase 6]` / `[Fase 7]` |
| Barra de ferramentas principal | Layout | Alta | Todos | IMPLEMENTED | `org.eclipse.ui.main.toolbar` | Compilado | Ações da Fase 1 operacionais |
| Database Navigator lateral recolhível e redimensionável | Layout | Alta | Todos | IMPLEMENTED | `org.jkiss.dbeaver.ui.navigator` | Clamping testado em `core` | Drag handle vertical; exibe drivers registrados e estado vazio real |
| Área central com sistema de abas | Layout | Alta | Todos | TESTED | Editor Stack Eclipse e4 | `app_state_manages_tabs_safely` | Abrir, trocar e fechar abas |
| Painéis inferiores (Resultados, Logs, Mensagens) recolhíveis e redimensionáveis | Layout | Alta | Todos | IMPLEMENTED | Bottom PartStack (Results/Query Log/Output) | Clamping e logs testados em `core` | Drag handle horizontal; logs reais da sessão |
| Status Bar | Layout | Média | Todos | IMPLEMENTED | TrimBar inferior | Compilado | Tema clicável, aba ativa, drivers e persistência |
| Command Palette (`Ctrl+Shift+P`) | Navegação | Alta | Todos | IMPLEMENTED | Quick Access (`Ctrl+3`) | Compilado | Overlay modal com ações reais da Fase 1 |
| Sistema de atalhos de teclado | Navegação | Alta | Todos | IMPLEMENTED | Key Bindings Eclipse | Compilado | `Ctrl+Shift+P`, `Ctrl+B`, `Ctrl+J`, `Ctrl+Shift+T`, `Ctrl+T`, `Ctrl+W`, `Ctrl+Q`, `Esc` |
| Persistência local atômica de configurações (XDG) | Storage | Alta | Todos | TESTED | Workspace Preferences | 4 testes em `rust_dbeaver_storage` | Escrita `.tmp` + `rename` com sanitização |
| Contrato `DatabaseDriver` e `DatabaseCapabilities` | Drivers | Alta | Todos | TESTED | `DBPDriver` / `DBPDataSourceProvider` | `driver_registry_*` + `registers_postgres_driver_*` | `PostgresDriver` registrado como referência |

---

## 2. Gerenciamento de Conexões e Drivers (Fase 2)

| Funcionalidade | Categoria | Prioridade | SGBDs | Status | Referência DBeaver | Testes | Observações |
|---|---|---|---|---|---|---|---|
| Criar / editar / duplicar / excluir conexão | Conexões | Alta | Todos | IMPLEMENTED | Connection Wizard | CRUD testado em `core` e `storage` | Modal GPUI nativo editável por teclado + persistência atômica |
| Testar conexão | Conexões | Alta | PostgreSQL | IMPLEMENTED | Test Connection button | Teste de integração pronto (`#[ignore]`) | Executa `SELECT version()` no runtime Tokio e mede latência |
| Abrir e fechar conexão / múltiplas simultâneas | Conexões | Alta | PostgreSQL | IMPLEMENTED | Connect/Disconnect | Sessões por `Uuid` no `AsyncBridge` | Sem bloquear thread principal do GPUI |
| Reconexão automática | Conexões | Média | Todos | NOT_STARTED | Invalidate/Reconnect | — | Planejado para próxima iteração |
| SSL/TLS (`Disable`, `Prefer`, `Require`, `VerifyCa`, `VerifyFull`) | Conexões | Alta | PostgreSQL | IMPLEMENTED | SSL tab | Compilado com `rustls` + `aws-lc-rs` | Fallback para `NoTls` apenas em `Prefer` |
| SSH Tunnel | Conexões | Alta | PG, MySQL, MariaDB | NOT_STARTED | Network/SSH tab | — | Modelo `SshTunnelConfig` criado no `core` |
| Propriedades específicas do driver e timeouts | Conexões | Média | Todos | PARTIAL | Driver Properties | Timeout validado em `core` | Timeout configurável no diálogo; mapa de propriedades no `core` |
| Cofre seguro de credenciais (`SecretStore`) | Segurança | Alta | Todos | TESTED | Secure Storage | `local_secret_store_roundtrip_and_permissions` | `secrets.json` isolado com permissão `0o600` no Unix |
| Pastas, favoritos, histórico, import/export | Conexões | Média | Todos | PARTIAL | Navigator Folders | Favoritos, filtro e export/import testados | Pastas na UI ainda pendentes; histórico salvo em `connections.json` |
| Driver PostgreSQL completo | Drivers | Alta | PostgreSQL | IMPLEMENTED | `org.jkiss.dbeaver.ext.postgresql` | 2 unitários ok; 1 integração `#[ignore]` | Introspecção real pronta (`TEST_POSTGRES_URL`); `podman` sem `/etc/subuid` no host |
| Driver Firebird | Drivers | Alta | Firebird | IMPLEMENTED | `org.jkiss.dbeaver.ext.firebird` | `registers_firebird_driver_with_expected_defaults` | `rsfbclient` pure-Rust (`builder_pure_rust`) via `spawn_blocking`: introspecção `RDB$*`, paginação `FIRST/SKIP`, transações, DDL, `MON$ATTACHMENTS` e ERD |
| Driver SQLite | Drivers | Média | SQLite | TESTED | `org.jkiss.dbeaver.ext.sqlite` | `sqlite_end_to_end_introspection_crud_explain_and_erd` | `rusqlite` bundled em `spawn_blocking`: CRUD, PK/FK, transações, `EXPLAIN QUERY PLAN` e ERD |
| Driver MySQL / MariaDB | Drivers | Média | MySQL, MariaDB | IMPLEMENTED | `org.jkiss.dbeaver.ext.mysql` | `registers_mysql_and_mariadb_drivers` | `mysql_async` com pool e TLS: introspecção `information_schema`, paginação, transações, EXPLAIN, processlist e ERD |
| Driver Microsoft SQL Server | Drivers | Média | SQL Server | IMPLEMENTED | `org.jkiss.dbeaver.ext.mssql` | `registers_mssql_driver_with_expected_defaults` | `tiberius` pure-Rust (TDS + `rustls`): introspecção `sys.*`/`INFORMATION_SCHEMA`, paginação `OFFSET/FETCH`, transações, DDL, `dm_exec_sessions`/`KILL` e ERD |
| Driver Oracle Database | Drivers | Baixa | Oracle | IMPLEMENTED | `org.jkiss.dbeaver.ext.oracle` | `registers_oracle_driver_with_expected_defaults` | `oracle-rs` pure-Rust (TNS sem Instant Client): introspecção `ALL_*`, paginação `OFFSET/FETCH`, transações, DDL, `EXPLAIN PLAN`/`DBMS_XPLAN`, `V$SESSION` e ERD |
| Driver CockroachDB | Drivers | Baixa | CockroachDB | NOT_STARTED | `org.jkiss.dbeaver.ext.postgresql` | — | Planejado |
| Driver DuckDB | Drivers | Média | DuckDB | NOT_STARTED | `org.jkiss.dbeaver.ext.duckdb` | — | Planejado |
| Driver H2 | Drivers | Baixa | H2 | NOT_STARTED | `org.jkiss.dbeaver.ext.h2` | — | Planejado |

---

## 3. Database Navigator (Fase 2)

| Funcionalidade | Categoria | Prioridade | SGBDs | Status | Referência DBeaver | Testes | Observações |
|---|---|---|---|---|---|---|---|
| Árvore lazy-loading (DB, Schema, Tables, Views, MatViews) | Navigator | Alta | PostgreSQL | IMPLEMENTED | `DatabaseNavigatorTree` | Fluxo lazy testado em `core` | Carregamento sob demanda via `AsyncBridge` com 36 ícones Remix Icon |
| Columns, Indexes, PK, FK, Constraints, Sequences, Triggers | Navigator | Alta | PostgreSQL | IMPLEMENTED | Object folders | Queries `pg_catalog`/`information_schema` prontas | Aguardando validação contra servidor PostgreSQL real |
| Functions, Procedures, Roles, Extensions | Navigator | Média | PostgreSQL | IMPLEMENTED | Object folders | Queries `pg_proc`/`pg_roles`/`pg_extension` prontas | `Events` e `Users` separados pendentes |
| Busca, filtros, favoritos e menu de contexto | Navigator | Alta | Todos | PARTIAL | Navigator Filter/Context Menu | Filtro textual e favoritos testados em `core` | Ações inline implementadas; menu de contexto com botão direito pendente |
| Criar, renomear, excluir objetos, copiar nome/SQL | Navigator | Média | Todos | NOT_STARTED | Object Actions | — | Planejado junto à Fase 5 (DDL) |

---

## 4. SQL Editor e Query Manager (Fase 3)

| Funcionalidade | Categoria | Prioridade | SGBDs | Status | Referência DBeaver | Testes | Observações |
|---|---|---|---|---|---|---|---|
| Editor de texto real multi-abas com numeração de linhas | SQL Editor | Alta | Todos | IMPLEMENTED | `SQLEditor` | Cursor, indent e edição implementados | Suporta setas, Home/End, Enter auto-indent, Tab, Backspace, Delete |
| Syntax highlighting por dialeto | SQL Editor | Alta | PostgreSQL e outros | TESTED | `SQLSyntaxManager` | `lexer_classifies_sql_tokens_correctly` | Keywords, tipos, funções, strings, números e comentários |
| Autocomplete / IntelliSense (tabelas, colunas, funções) | SQL Editor | Alta | Todos | TESTED | `SQLCompletionProcessor` | `autocomplete_prioritizes_catalog_and_matches_keywords` | Popup com `Ctrl+Space` alimentado pelo catálogo carregado na árvore |
| Execução de instrução atual, script e cancelamento | SQL Editor | Alta | PostgreSQL | IMPLEMENTED | Execute SQL / Stop | `splitter_*` + `statement_at_offset_*` + integração PG `#[ignore]` | Execução assíncrona via `AsyncBridge` (`Ctrl+Enter`, `Ctrl+Shift+Enter`) |
| Comentários (`Ctrl+/`) e formatação SQL (`Ctrl+Shift+F`) | SQL Editor | Média | Todos | TESTED | SQL Formatter | `formatter_*` + `toggle_line_comment_*` | Busca/substituição inline ainda pendente |
| Salvar `.sql` (`Ctrl+S`) | SQL Editor | Média | Todos | TESTED | Script Manager | `history_store_and_script_io_roundtrip` | Salva em `<config>/rust-dbeaver/scripts/`; abrir arquivo, templates e snippets pendentes |
| Code folding, bracket matching, múltiplos cursores | SQL Editor | Baixa | Todos | NOT_STARTED | Eclipse TextEditor | — | Planejado para evolução posterior do editor |
| Query Manager / histórico persistido | Query Manager | Alta | Todos | TESTED | `QueryManagerView` | `app_state_records_query_history_and_messages` + `history_store_*` | Aba `Histórico` com status, ms, linhas, conexão, reabrir e limpar |

---

## 5. Data Grid (Fase 4)

| Funcionalidade | Categoria | Prioridade | SGBDs | Status | Referência DBeaver | Testes | Observações |
|---|---|---|---|---|---|---|---|
| Grid virtualizado com paginação no banco | Data Grid | Alta | PostgreSQL | IMPLEMENTED | `ResultSetViewer` | `uniform_list` + `LIMIT page_size+1 OFFSET` | Também aplicado nos resultados do SQL Editor |
| Ordenação e filtros executados no banco | Data Grid | Alta | PostgreSQL | TESTED | ResultSet Filter/Sort | `sort_spec_cycles_asc_desc_none` | Cabeçalho clicável (`ASC`/`DESC`/`None`) + filtro `WHERE` |
| Edição inline, insert, delete, duplicar e pending changes | Data Grid | Alta | PostgreSQL | TESTED | ResultSet Editing | `grid_builds_mutations_and_rejects_updates_without_pk` | Transação real (`BEGIN`/`COMMIT`/`ROLLBACK`); exige PK para UPDATE/DELETE |
| Copiar célula/linha/INSERT/CSV e exibição de NULL/tipos | Data Grid | Média | Todos | TESTED | Advanced Copy | CSV e `INSERT` validados em `core` | Copiar via `ClipboardItem`; `NULL` destacado em amarelo |
| Ocultar e exibir colunas | Data Grid | Média | Todos | IMPLEMENTED | Grid Columns | Compilado | Redimensionar, reordenar e fixar colunas pendentes |
| Visualizadores JSON, XML, binário e imagem | Data Grid | Baixa | Todos | PARTIAL | Value Panel | Pretty-print JSON no inspetor | XML, binário e imagem dedicados pendentes |

---

## 6. Database Structure Editor / DDL (Fase 5)

| Funcionalidade | Categoria | Prioridade | SGBDs | Status | Referência DBeaver | Testes | Observações |
|---|---|---|---|---|---|---|---|
| Criar/alterar/excluir tabelas, colunas, tipos, defaults | DDL | Alta | PostgreSQL | TESTED | Object Editor | `ddl_generates_create_alter_and_flags_destructive` | Sub-aba `Colunas` + criação/exclusão via `WorkspaceTab::TableStructure` |
| Gerenciar PK, FK, índices e constraints | DDL | Alta | PostgreSQL | IMPLEMENTED | Constraints/Indexes Tab | Introspecção `pg_constraint`/`pg_index` pronta | Edição visual de colunas/índices; criação de novas FKs na UI pendente |
| Gerar SQL DDL e confirmação de ações destrutivas | DDL | Alta | PostgreSQL | TESTED | Save DDL Dialog | `ddl_generates_create_alter_and_flags_destructive` | Preview com syntax highlighting + modal obrigatório para `DROP`/mudança de tipo |

---

## 7. Ferramentas Avançadas e Preferências (Fases 6 e 7)

| Funcionalidade | Categoria | Prioridade | SGBDs | Status | Referência DBeaver | Testes | Observações |
|---|---|---|---|---|---|---|---|
| ER Diagram interativo (pan, zoom, layout, exportar) | ERD | Média | PostgreSQL | TESTED | `org.jkiss.dbeaver.ui.editors.erd` | `erd_auto_layout_and_mermaid_export` | Canvas GPUI com arrastar cards/pan/zoom, lista de FKs e exportação Mermaid |
| Data Transfer (CSV, JSON, SQL, XML, TXT) | Data Transfer | Média | PostgreSQL | PARTIAL | Export/Import Data Wizard | `data_transfer_export_import_roundtrip` + `transfer_io_roundtrip` | Exportação CSV/JSON/SQL/XML/TXT e importação CSV/TXT/JSON transacional; XLSX e Parquet pendentes |
| Execution Plans (`EXPLAIN` / `EXPLAIN ANALYZE`) | Monitoramento | Média | PostgreSQL | TESTED | Explain Plan Tab | `parses_postgres_explain_json_nested_plan` | Visualização em árvore com barra de custo proporcional + toggle JSON bruto |
| Sessions, Locks e Database Stats | Monitoramento | Média | PostgreSQL | IMPLEMENTED | Session Manager | Compilado; requer servidor PG real | `pg_stat_activity`, `pg_locks`, `pg_stat_database` e cancel/terminate de backend |
| Gerenciamento de Usuários, Roles e Grants | Segurança | Média | PostgreSQL | TESTED | Users/Roles Editor | `generates_role_and_grant_sql` | Listar/criar/excluir roles (modal destrutivo) e `GRANT`/`REVOKE` de privilégios |
| Tela completa de Preferências por categoria | Configurações | Média | Todos | TESTED | Eclipse Preferences | `settings_sanitize_clamps_phase7_fields` | 7 categorias (Geral, Aparência, SQL Editor, Banco, Formatos, Segurança, Atalhos) integradas ao app |
| Recuperação de sessão e atalhos configuráveis | Acabamento | Média | Todos | TESTED | Workbench State | `session_snapshot_capture_and_restore_roundtrip` + `session_store_roundtrip_and_clear` | Persistência atômica `session.json` + recarga dinâmica de atalhos com `KeyBinding::load` |
