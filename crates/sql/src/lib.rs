//! Motor SQL do RustDBeaver.
//!
//! Este crate será expandido na Fase 3 com tokenizer/highlighting, divisor de
//! múltiplas instruções, formatter e autocomplete/IntelliSense por dialeto.

/// Dialetos SQL suportados pelo motor de análise e formatação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SqlDialect {
    #[default]
    PostgreSql,
    Firebird,
    Sqlite,
    MySql,
    Generic,
}
