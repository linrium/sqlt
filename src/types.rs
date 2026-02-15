/// A column from `information_schema.columns`.
#[derive(Debug, Clone)]
pub struct SchemaColumn {
    pub column_name: String,
    pub data_type: String,
    pub is_nullable: bool,
}

/// The kind of SQL statement.
#[derive(Debug, Clone, PartialEq)]
pub enum QueryKind {
    Select,
    Insert,
}

/// A table reference with optional alias (e.g. `users u`).
#[derive(Debug, Clone)]
pub struct TableRef {
    pub table_name: String,
    pub alias: Option<String>,
}

/// A column in a SELECT projection, possibly qualified (e.g. `u.id`).
#[derive(Debug, Clone)]
pub struct SelectColumn {
    pub column_name: String,
    /// The alias/table qualifier used in SQL (e.g. `"u"`), None for unqualified.
    pub table_ref: Option<String>,
}

/// A named parameter extracted from `:name` syntax.
#[derive(Debug, Clone)]
pub struct NamedParam {
    pub name: String,        // the param name from :name (e.g. "user_email")
    pub column_name: String, // the actual DB column (e.g. "email")
    pub position: usize,     // $1, $2, etc.
    /// The alias/table qualifier from the WHERE clause (e.g. `"u"`), None for unqualified.
    pub table_ref: Option<String>,
}

/// Result of parsing a single `.sql` file.
#[derive(Debug)]
pub struct ParsedQuery {
    pub name: String,
    pub kind: QueryKind,
    pub tables: Vec<TableRef>,
    pub select_columns: Vec<SelectColumn>,
    pub params: Vec<NamedParam>,
    pub parameterized_sql: String,
}

/// A fully resolved query with TypeScript type information.
#[derive(Debug)]
pub struct ResolvedQuery {
    pub name: String,
    pub kind: QueryKind,
    pub pascal_name: String,
    pub parameterized_sql: String,
    pub result_columns: Vec<ResolvedColumn>,
    pub params: Vec<ResolvedParam>,
}

/// A SELECT column resolved to its TypeScript type.
#[derive(Debug)]
pub struct ResolvedColumn {
    pub name: String,
    pub ts_type: String,
    pub nullable: bool,
}

/// A parameter resolved to its TypeScript type.
#[derive(Debug)]
#[allow(dead_code)]
pub struct ResolvedParam {
    pub name: String,
    pub ts_type: String,
    pub position: usize,
}
