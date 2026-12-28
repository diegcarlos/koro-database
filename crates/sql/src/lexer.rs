use crate::SqlDialect;

/// Categoria léxica de um token SQL para syntax highlighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    DataType,
    Function,
    Identifier,
    String,
    Number,
    Comment,
    Operator,
    Whitespace,
}

/// Token léxico extraído de uma linha SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlToken {
    pub kind: TokenKind,
    pub text: String,
}

const KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS",
    "NULL",
    "AS",
    "ON",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "FULL",
    "CROSS",
    "GROUP",
    "BY",
    "HAVING",
    "ORDER",
    "ASC",
    "DESC",
    "LIMIT",
    "OFFSET",
    "DISTINCT",
    "UNION",
    "ALL",
    "INTERSECT",
    "EXCEPT",
    "INSERT",
    "INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE",
    "CREATE",
    "ALTER",
    "DROP",
    "TABLE",
    "VIEW",
    "MATERIALIZED",
    "INDEX",
    "UNIQUE",
    "PRIMARY",
    "FOREIGN",
    "KEY",
    "REFERENCES",
    "CONSTRAINT",
    "DEFAULT",
    "CHECK",
    "CASCADE",
    "RESTRICT",
    "RETURNING",
    "WITH",
    "RECURSIVE",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "EXISTS",
    "BETWEEN",
    "LIKE",
    "ILIKE",
    "TRUE",
    "FALSE",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "EXPLAIN",
    "ANALYZE",
    "SCHEMA",
    "DATABASE",
    "EXTENSION",
    "ROLE",
    "GRANT",
    "REVOKE",
    "TRUNCATE",
    "IF",
    "COALESCE",
    "CAST",
];

const DATA_TYPES: &[&str] = &[
    "INT",
    "INT2",
    "INT4",
    "INT8",
    "INTEGER",
    "BIGINT",
    "SMALLINT",
    "SERIAL",
    "BIGSERIAL",
    "NUMERIC",
    "DECIMAL",
    "REAL",
    "DOUBLE",
    "PRECISION",
    "FLOAT",
    "BOOL",
    "BOOLEAN",
    "CHAR",
    "VARCHAR",
    "TEXT",
    "UUID",
    "JSON",
    "JSONB",
    "BYTEA",
    "DATE",
    "TIME",
    "TIMESTAMP",
    "TIMESTAMPTZ",
    "INTERVAL",
    "XML",
];

const FUNCTIONS: &[&str] = &[
    "COUNT",
    "SUM",
    "AVG",
    "MIN",
    "MAX",
    "COALESCE",
    "NULLIF",
    "NOW",
    "CURRENT_TIMESTAMP",
    "CURRENT_DATE",
    "LOWER",
    "UPPER",
    "TRIM",
    "SUBSTRING",
    "LENGTH",
    "CONCAT",
    "ROUND",
    "ABS",
    "FLOOR",
    "CEIL",
    "ARRAY_AGG",
    "STRING_AGG",
    "JSON_AGG",
    "JSONB_BUILD_OBJECT",
    "ROW_NUMBER",
    "RANK",
    "DENSE_RANK",
    "LAG",
    "LEAD",
    "VERSION",
];

/// Indica se uma palavra (case-insensitive) é uma keyword SQL reconhecida.
pub fn is_keyword(word: &str) -> bool {
    let upper = word.to_ascii_uppercase();
    KEYWORDS.contains(&upper.as_str())
}

/// Retorna a lista de keywords SQL conhecidas para autocomplete.
pub fn known_keywords() -> &'static [&'static str] {
    KEYWORDS
}

/// Retorna a lista de funções SQL conhecidas para autocomplete.
pub fn known_functions() -> &'static [&'static str] {
    FUNCTIONS
}

/// Tokeniza uma única linha SQL preservando exatamente o texto original.
pub fn tokenize_line(line: &str, _dialect: SqlDialect) -> Vec<SqlToken> {
    let mut tokens = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let ch = line[i..].chars().next().unwrap();

        // Comentário de linha `-- ...`
        if ch == '-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            tokens.push(SqlToken {
                kind: TokenKind::Comment,
                text: line[i..].to_string(),
            });
            break;
        }

        // Comentário de bloco em linha única `/* ... */`
        if ch == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 < bytes.len() {
                i += 2;
            } else {
                i = bytes.len();
            }
            tokens.push(SqlToken {
                kind: TokenKind::Comment,
                text: line[start..i].to_string(),
            });
            continue;
        }

        // Espaços em branco
        if ch.is_whitespace() {
            let start = i;
            while i < bytes.len() {
                let c = line[i..].chars().next().unwrap();
                if !c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            tokens.push(SqlToken {
                kind: TokenKind::Whitespace,
                text: line[start..i].to_string(),
            });
            continue;
        }

        // String literal `'...'`
        if ch == '\'' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let c = line[i..].chars().next().unwrap();
                i += c.len_utf8();
                if c == '\'' {
                    if i < bytes.len() && bytes[i] == b'\'' {
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            tokens.push(SqlToken {
                kind: TokenKind::String,
                text: line[start..i].to_string(),
            });
            continue;
        }

        // Identificador entre aspas duplas `"..."`
        if ch == '"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let c = line[i..].chars().next().unwrap();
                i += c.len_utf8();
                if c == '"' {
                    break;
                }
            }
            tokens.push(SqlToken {
                kind: TokenKind::Identifier,
                text: line[start..i].to_string(),
            });
            continue;
        }

        // Número literal
        if ch.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            tokens.push(SqlToken {
                kind: TokenKind::Number,
                text: line[start..i].to_string(),
            });
            continue;
        }

        // Identificador, keyword, tipo ou função
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            let word = &line[start..i];
            let upper = word.to_ascii_uppercase();
            let kind = if KEYWORDS.contains(&upper.as_str()) {
                TokenKind::Keyword
            } else if DATA_TYPES.contains(&upper.as_str()) {
                TokenKind::DataType
            } else if FUNCTIONS.contains(&upper.as_str()) {
                TokenKind::Function
            } else {
                TokenKind::Identifier
            };
            tokens.push(SqlToken {
                kind,
                text: word.to_string(),
            });
            continue;
        }

        // Operadores e pontuação
        let start = i;
        i += ch.len_utf8();
        tokens.push(SqlToken {
            kind: TokenKind::Operator,
            text: line[start..i].to_string(),
        });
    }

    tokens
}
