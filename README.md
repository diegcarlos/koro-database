<p align="center">
  <img src="assets/logos/logo.png" alt="KORO - Database Studio" width="420">
</p>

<h1 align="center">KORO - Database Studio</h1>

<p align="center">
  Cliente desktop nativo de gerenciamento de bancos de dados construído em <strong>Rust</strong> e <strong>GPUI</strong> (GPU-accelerated UI framework), sem Electron, Tauri ou WebView.
</p>

<p align="center">
  Identidade visual em laranja Rust (<code>#F97316</code>), temas Claro e Escuro, ícones <strong>Remix Icon</strong> e operações assíncronas em runtime Tokio para manter a interface sempre responsiva.
</p>

---

## Funcionalidades Implementadas

O projeto busca paridade funcional com o **DBeaver Community Edition (CE)**, mantendo um registro honesto do estado de cada recurso em [`FEATURE_PARITY.md`](FEATURE_PARITY.md).

### Interface Nativa (GPUI)
- Janela desktop sem borda padrão (*client-side decorations*) com barra de título arrastável, duplo clique para maximizar/restaurar e botões nativos de minimizar, maximizar/restaurar e fechar.
- Temas **Dark** e **Light** com paleta laranja Rust (`#F97316` / `#EA580C`) e alternância em tempo real.
- Ícones exclusivamente em **Remix Icon** (SVGs embutidos) e logos dos SGBDs reamostrados com `Lanczos3` para nitidez em alta densidade.
- **Database Navigator** lateral e **Painel Inferior** (Resultados, Logs, Mensagens, Histórico) recolhíveis e redimensionáveis via *drag handles*.
- **Command Palette** (`Ctrl+Shift+P`), Menu Bar, Toolbar principal, sistema de abas e Status Bar.

### Gerenciamento de Conexões e Database Navigator
- CRUD completo de conexões (criar, editar, duplicar, excluir, testar, conectar/desconectar) com múltiplas sessões simultâneas.
- Suporte a **SSL/TLS** via `rustls` (`Disable`, `Prefer`, `Require`, `VerifyCa`, `VerifyFull`).
- Armazenamento separado de credenciais em `secrets.json` com permissão restrita (`0o600` no Unix).
- Seletor visual de SGBD no diálogo de conexão (adapta campos automaticamente para bancos em arquivo, como SQLite) e logos dos bancos na listagem lateral com indicador de status.
- Favoritos, filtro textual, exportação/importação de conexões e árvore *lazy-loading* (databases, schemas, tabelas, views, materialized views, colunas, índices, PK/FK, constraints, sequences, triggers, functions, procedures, roles e extensions conforme suporte do SGBD).

### SQL Editor e Query Manager
- Editor multi-abas com numeração de linhas, indentação automática e **syntax highlighting** por dialeto SQL.
- **Autocomplete / IntelliSense** (`Ctrl+Space`) alimentado pelo catálogo carregado na árvore, palavras-chave e funções.
- Execução da instrução atual (`Ctrl+Enter`) ou script completo (`Ctrl+Shift+Enter`) sem bloquear a UI.
- **Formatter SQL** (`Ctrl+Shift+F`), alternância de comentário (`Ctrl+/`) e salvamento de scripts `.sql` (`Ctrl+S`).
- Seleção completa de texto e área de transferência (`Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Ctrl+Backspace`, `Shift+Setas`, `Shift+Click`) tanto no editor SQL quanto nos campos de texto da interface.
- Histórico persistido no Query Manager (data/hora, conexão, duração em ms, linhas afetadas, status, reabrir consulta e limpar histórico).

### Data Grid Virtualizado
- Renderização virtualizada (`uniform_list`) com paginação no banco (`LIMIT page_size + 1 OFFSET`).
- Rolagem vertical (Y) e horizontal (X) com barras de rolagem visuais clicáveis e arrastáveis, além de navegação por setas/Tab entre células.
- Ordenação clicável no cabeçalho (`ASC` / `DESC` / nenhuma) e filtro `WHERE` executado no banco.
- Edição inline, inserção, duplicação e exclusão de registros com controle de alterações pendentes e **transações reais** (`BEGIN` / `COMMIT` / `ROLLBACK`), exigindo PK para `UPDATE`/`DELETE`.
- Cópia de célula/linha em **CSV** ou SQL **`INSERT`**, destaque para valores `NULL`, ocultação de colunas e inspetor JSON com *pretty-print*.

### Database Structure Editor (DDL)
- Visualização e edição de tabelas, colunas, tipos, defaults, `NOT NULL`, índices e constraints.
- Pré-visualização de SQL DDL com *syntax highlighting*.
- Modal obrigatório de confirmação antes de aplicar operações destrutivas (`DROP`, alteração de tipo, etc.).

### Ferramentas Avançadas
- **Execution Plans**: `EXPLAIN` / `EXPLAIN ANALYZE` em árvore com barra de custo proporcional e alternância para JSON bruto.
- **Monitoramento**: Sessões ativas, locks e estatísticas de banco (com cancelamento/encerramento de backend no PostgreSQL).
- **ER Diagram**: Canvas interativo com pan, zoom, arrastar cards de tabelas, auto-layout, exibição de chaves primárias/estrangeiras e exportação em **Mermaid**.
- **Data Transfer**: Exportação em **CSV, JSON, SQL, XML e TXT** e importação transacional de **CSV, TXT e JSON**.
- **Usuários, Roles e Grants**: Listagem, criação e exclusão de roles (com confirmação destrutiva) e aplicação de `GRANT` / `REVOKE` onde suportado.

### Preferências e Recuperação de Sessão
- Tela de Preferências (`Ctrl+,`) organizada em **7 categorias**: Geral, Aparência, SQL Editor, Banco de Dados, Formatos de Dados, Segurança e Atalhos.
- Atalhos de teclado editáveis e recarregados dinamicamente em tempo de execução (`KeyBinding::load`).
- Persistência e recuperação automática do estado das abas e sessão (`session.json`).

> **Nota de transparência:** recursos planejados mas ainda não implementados incluem runtime de **SSH Tunnel**, exportação/importação em **XLSX/Parquet**, menu de contexto com botão direito na árvore e busca/substituição inline no editor.

---

## Bancos de Dados Suportados

| SGBD | Crate | Status | Observações |
|---|---|---|---|
| **PostgreSQL** | `crates/drivers/postgres` | Implementado | `tokio-postgres` + `rustls`; introspecção completa, DDL, EXPLAIN, sessões/locks, roles/grants e ERD. Inclui teste de integração `#[ignore]` via `TEST_POSTGRES_URL`. |
| **SQLite** | `crates/drivers/sqlite` | Testado | `rusqlite` (*bundled*) em `spawn_blocking`; introspecção, CRUD, PK/FK, transações, `EXPLAIN QUERY PLAN` e ERD validados ponta a ponta. |
| **MySQL** | `crates/drivers/mysql` | Implementado | `mysql_async` com pool e TLS; introspecção via `information_schema`, paginação, transações, EXPLAIN, processlist e ERD. |
| **MariaDB** | `crates/drivers/mysql` | Implementado | Compartilha o driver `mysql_async` com registro e capacidades dedicadas para MariaDB. |
| **Firebird** | `crates/drivers/firebird` | Implementado | `rsfbclient` (*pure Rust*, sem `libfbclient`); introspecção `RDB$*`, paginação `FIRST/SKIP`, transações, DDL, `MON$ATTACHMENTS` e ERD. |
| **SQL Server** | `crates/drivers/mssql` | Implementado | `tiberius` (*pure Rust* TDS + `rustls`); introspecção `sys.*`/`INFORMATION_SCHEMA`, paginação `OFFSET/FETCH`, transações, DDL, `dm_exec_sessions`/`KILL` e ERD. |
| **Oracle Database** | `crates/drivers/oracle` | Implementado | `oracle-rs` (*pure Rust* TNS, sem Instant Client/OCI); introspecção `ALL_*`, paginação `OFFSET/FETCH`, transações, DDL, `EXPLAIN PLAN`/`DBMS_XPLAN`, `V$SESSION` e ERD. |

Consulte [`FEATURE_PARITY.md`](FEATURE_PARITY.md) para a matriz detalhada de recursos por SGBD.

---

## Arquitetura do Workspace

O projeto é organizado em um Cargo Workspace com separação rígida entre interface gráfica e regras de negócio. Os crates `core`, `storage`, `sql` e `drivers/*` **não dependem do `gpui`**.

```text
rust-dbeaver/
├── assets/
│   ├── icons/remix/          # Ícones SVG Remix Icon embutidos
│   └── logos/                # Logo, ícone do app e logos dos SGBDs (assets/logos/database/)
├── crates/
│   ├── core/                 # Domínio, estado, grid, DDL, ERD, transferência, preferências e traits de driver
│   ├── storage/              # Persistência local atômica (XDG JSON, cofre 0o600, scripts, transfer_io, sessão)
│   ├── sql/                  # Lexer, splitter, formatter, comentários e autocomplete SQL (puro Rust)
│   ├── drivers/
│   │   ├── postgres/         # Driver PostgreSQL (tokio-postgres + rustls)
│   │   ├── sqlite/           # Driver SQLite (rusqlite bundled)
│   │   ├── mysql/            # Driver MySQL e MariaDB (mysql_async + rustls)
│   │   ├── firebird/         # Driver Firebird (rsfbclient pure-Rust)
│   │   ├── mssql/            # Driver Microsoft SQL Server (tiberius TDS + rustls)
│   │   └── oracle/           # Driver Oracle Database (oracle-rs TNS pure-Rust)
│   └── app/                  # Aplicação desktop nativa GPUI (binário: rust-dbeaver)
├── docs/
│   └── architecture/         # ADRs (ex.: 001-workspace-and-boundaries.md)
├── packaging/
│   └── linux/                # Arquivo .desktop para empacotamento Linux
├── scripts/
│   └── build-rpm.sh          # Script de build e empacotamento .rpm
├── FEATURE_PARITY.md         # Inventário vivo de paridade com o DBeaver CE
└── rust-toolchain.toml       # Toolchain fixada em Rust 1.100.0
```

---

## Requisitos e Como Executar

### Pré-requisitos
- **Rust `1.100.0`** (selecionado automaticamente pelo [`rust-toolchain.toml`](rust-toolchain.toml) ao executar comandos de dentro de `rust-dbeaver/`).
- **Linux com Wayland ou X11** (`gpui_platform` habilita ambas as *features*).
- Bibliotecas de desenvolvimento do sistema exigidas pelo GPUI/compilação C (`gcc`/`cc`, dependências gráficas/Wayland/X11 e `pkg-config`).

### Executar em desenvolvimento

```bash
cd rust-dbeaver
cargo run
```

### Executar testes

```bash
cd rust-dbeaver
cargo test --workspace
```

Atualmente a suíte possui **41 testes unitários e de integração** passando (`app`, `core`, `firebird`, `mssql`, `mysql`, `oracle`, `postgres`, `sql`, `sqlite` e `storage`), além de **1 teste de integração PostgreSQL** marcado com `#[ignore]` que pode ser executado contra uma instância real:

```bash
TEST_POSTGRES_URL="postgres://usuario:senha@localhost:5432/banco" \
  cargo test -p rust_dbeaver_postgres -- --ignored
```

---

## Gerar Pacote `.rpm` (Fedora / RHEL / openSUSE)

O repositório inclui metadados `[package.metadata.generate-rpm]` em [`crates/app/Cargo.toml`](crates/app/Cargo.toml), arquivo [`.desktop`](packaging/linux/koro-database-studio.desktop) e script automatizado:

```bash
cd rust-dbeaver
./scripts/build-rpm.sh
```

O script instala `cargo-generate-rpm` caso não esteja disponível, compila em modo `--release`, remove símbolos de debug com `strip` e gera o pacote em `target/generate-rpm/`.

Para instalar localmente no Fedora:

```bash
sudo dnf install ./target/generate-rpm/koro-database-studio-*.rpm
```

O binário é instalado como `/usr/bin/koro-database-studio`, acompanhado do ícone em `/usr/share/icons/hicolor/256x256/apps/koro-database-studio.png` e da entrada de menu em `/usr/share/applications/koro-database-studio.desktop`.

---

## GitHub Actions e Releases Multiplataforma

O workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) compila automaticamente o aplicativo para **Linux** e **Windows** e publica os artefatos no **GitHub Releases** com `SHA256SUMS.txt`.

### Como gerar um release

```bash
git tag v0.1.0
git push origin v0.1.0
```

Também é possível disparar manualmente pela aba **Actions → Release Multiplataforma → Run workflow** (criando um *draft release*).

### Artefatos gerados

| Plataforma | Arquivo | Ferramenta |
|---|---|---|
| **Linux** | `koro-database-studio-*.rpm` | `cargo-generate-rpm` |
| **Linux** | `koro-database-studio-*.deb` | `cargo-deb` |
| **Linux** | `koro-database-studio-*-x86_64.AppImage` | [`scripts/build-appimage.sh`](scripts/build-appimage.sh) (`appimagetool`) |
| **Windows** | `koro-database-studio-*-x86_64-portable.exe` | Binário release portátil |
| **Windows** | `koro-database-studio-*-x86_64-setup.exe` | Inno Setup ([`packaging/windows/koro.iss`](packaging/windows/koro.iss)) |
| **Windows** | `koro-database-studio-*-x86_64.msi` | WiX Toolset ([`packaging/windows/koro.wxs`](packaging/windows/koro.wxs)) |
| **Todos** | `SHA256SUMS.txt` | `sha256sum` |

---

## Atalhos de Teclado Padrão

Todos os atalhos globais abaixo podem ser personalizados em **Preferências → Atalhos** (`Ctrl+,`):

| Ação | Atalho Padrão |
|---|---|
| Abrir Command Palette | `Ctrl+Shift+P` |
| Abrir Preferências | `Ctrl+,` |
| Alternar Database Navigator | `Ctrl+B` |
| Alternar Painel Inferior | `Ctrl+J` |
| Alternar Tema Claro/Escuro | `Ctrl+Shift+T` |
| Nova aba SQL | `Ctrl+T` |
| Fechar aba ativa | `Ctrl+W` |
| Executar instrução SQL | `Ctrl+Enter` |
| Executar script completo | `Ctrl+Shift+Enter` |
| Formatar SQL | `Ctrl+Shift+F` |
| Comentar/Descomentar linha | `Ctrl+/` |
| Acionar Autocomplete SQL | `Ctrl+Space` |
| Salvar script SQL | `Ctrl+S` |
| Encerrar aplicação | `Ctrl+Q` |
| Fechar diálogo/overlay | `Esc` |

No editor SQL e campos de texto também estão disponíveis: `Ctrl+A` (selecionar tudo), `Ctrl+C` (copiar), `Ctrl+X` (recortar), `Ctrl+V` (colar), `Ctrl+Backspace` (apagar palavra), `Shift+Setas` e `Shift+Click` (seleção).

---

## Armazenamento Local (XDG)

Os arquivos de configuração e estado ficam em `~/.config/rust-dbeaver/`:

| Arquivo / Pasta | Conteúdo |
|---|---|
| `settings.json` | Preferências de tema, layout, editor, banco, formatos, segurança e atalhos |
| `connections.json` | Definições de conexões salvas (sem senhas) |
| `secrets.json` | Credenciais isoladas com permissão `0o600` (Unix) |
| `query_history.json` | Histórico persistido do Query Manager |
| `session.json` | Estado da sessão e abas para recuperação na inicialização |
| `scripts/` | Diretório padrão de scripts `.sql` salvos |
| `exports/` | Diretório padrão de arquivos de exportação/importação |

---

## Licença

Distribuído sob a licença **Apache-2.0**.
