# ADR 001 — Arquitetura em Cargo Workspace e Limites de Dependência

- **Status:** Aceito
- **Data:** 2026-12-21

## Contexto

O projeto `rust-dbeaver` tem como objetivo reimplementar funcional e visualmente o DBeaver Community Edition em Rust com GPUI nativo, buscando alta performance, extensibilidade para múltiplos SGBDs e manutenção de longo prazo.

A versão protótipo inicial concentrava toda a UI e dados simulados em um único crate binário (`src/main.rs` e `src/theme.rs`), o que inviabilizava evolução modular, testes independentes da interface e plugabilidade de drivers.

## Decisão

Adotar um **Cargo Workspace** com separação estrita de responsabilidades seguindo o princípio:

> **GPUI apresenta. Core coordena. Database Engine executa. Drivers conhecem os bancos.**

Estrutura adotada:

```text
crates/
├── core/               # Regras de negócio, modelos, traits, capabilities e AppState (SEM dependência de gpui)
├── storage/            # Persistência local atômica em XDG config dir (settings, conexões futuras)
├── sql/                # Motor SQL (dialetos, tokenizer, formatter, autocomplete nas próximas fases)
├── drivers/
│   └── postgres/       # Driver de referência implementando DatabaseDriver
└── app/                # Binário GPUI (apresentação, tema, ícones Remix, atalhos e estado visual)
```

### Regras de dependência

1. `rust_dbeaver_core` **nunca** depende de `gpui` ou de drivers específicos.
2. `rust_dbeaver_storage` e `rust_dbeaver_sql` podem depender de `rust_dbeaver_core`, mas **nunca** de `gpui`.
3. `rust_dbeaver_postgres` (e futuros drivers) dependem de `rust_dbeaver_core`, implementando a trait `DatabaseDriver` e declarando suas `DatabaseCapabilities`.
4. Apenas `rust_dbeaver_app` depende de `gpui` e `gpui_platform` (com features `wayland` e `x11` explicitamente habilitadas para evitar modo headless no Linux).

## Decisões complementares

- **Ícones:** Exclusivamente SVGs oficiais do **Remix Icon** (`assets/icons/remix/`), embutidos no binário via `include_bytes!` e servidos por `RemixAssets: gpui::AssetSource`. Nenhum emoji ou símbolo unicode é usado como ícone de interface.
- **Design System:** Paleta laranja (`#F97316` / `#EA580C`) com suporte a **Dark Theme** e **Light Theme** alternáveis em tempo real.
- **Persistência:** Escrita atômica (`.tmp` + `rename`) em `<XDG_CONFIG_HOME>/rust-dbeaver/settings.json`, com sanitização de valores ao carregar e fallback seguro quando o arquivo ainda não existe.
- **Execução assíncrona:** A partir da Fase 2, operações de banco serão executadas em runtime `tokio` dedicado em thread de background, comunicando-se com a camada GPUI por canais assíncronos sem bloquear a thread de renderização.
- **Paridade e honestidade:** Funcionalidades ainda não implementadas são explicitamente sinalizadas (ex.: `[Fase 2]`, `[Fase 3]`) e rastreadas em `FEATURE_PARITY.md`. Nenhum dado fictício substitui funcionalidades reais.

## Consequências

- Testes unitários de `core`, `storage`, `sql` e `drivers/postgres` executam rapidamente sem exigir ambiente gráfico ou servidor Wayland/X11.
- O mesmo Core poderá ser reutilizado futuramente por uma CLI ou outros frontends sem reescrever regras de negócio.
- Novos SGBDs podem ser adicionados como novos crates em `crates/drivers/` sem alterar o núcleo da aplicação.
