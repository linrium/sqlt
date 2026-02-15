mod codegen;
mod parser;
mod schema;
mod types;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::Parser;

use crate::schema::{fetch_all_table_columns, pg_type_to_ts};
use crate::types::{
    ParsedQuery, QueryKind, ResolvedColumn, ResolvedParam, ResolvedQuery, SchemaColumn,
};

#[derive(Parser)]
#[command(name = "sqlt", about = "Generate typed TypeScript from SQL queries")]
struct Cli {
    /// Directory containing .sql files
    #[arg(short, long)]
    input: PathBuf,

    /// Output directory for generated .ts files
    #[arg(short, long)]
    output: PathBuf,

    /// PostgreSQL connection string
    #[arg(short, long)]
    database_url: String,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Discover .sql files
    let sql_files = discover_sql_files(&cli.input)?;
    if sql_files.is_empty() {
        println!("No .sql files found in {:?}", cli.input);
        return Ok(());
    }

    // Create output directory
    fs::create_dir_all(&cli.output)
        .with_context(|| format!("Failed to create output directory {:?}", cli.output))?;

    println!("Found {} SQL file(s)", sql_files.len());

    for sql_file in &sql_files {
        let file_stem = sql_file
            .file_stem()
            .and_then(|s| s.to_str())
            .context("Invalid file name")?;

        let sql = fs::read_to_string(sql_file)
            .with_context(|| format!("Failed to read {sql_file:?}"))?;

        println!("Processing {file_stem}.sql ...");

        // Parse SQL
        let parsed = parser::parse_sql(file_stem, &sql)
            .with_context(|| format!("Failed to parse {sql_file:?}"))?;

        // Fetch schema for all tables
        let schema_map = fetch_all_table_columns(&cli.database_url, &parsed.tables)
            .with_context(|| {
                let table_names: Vec<_> =
                    parsed.tables.iter().map(|t| t.table_name.as_str()).collect();
                format!("Failed to fetch schema for tables: {}", table_names.join(", "))
            })?;

        // Resolve types
        let resolved = resolve_query(&parsed, &schema_map)?;

        // Generate TypeScript
        let ts_code = codegen::generate_typescript(&resolved)?;

        // Write output
        let output_path = cli.output.join(format!("{file_stem}.ts"));
        fs::write(&output_path, &ts_code)
            .with_context(|| format!("Failed to write {output_path:?}"))?;

        println!("  → {:?}", output_path);
    }

    println!("Done!");
    Ok(())
}

/// Discover all .sql files in a directory.
fn discover_sql_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(dir)
        .with_context(|| format!("Failed to read directory {:?}", dir))?;

    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "sql"))
        .collect();

    files.sort();
    Ok(files)
}

/// Convert a camelCase name to PascalCase.
fn to_pascal_case(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => c.to_uppercase().to_string() + chars.as_str(),
    }
}

/// Convert a snake_case name to camelCase.
fn snake_to_camel(name: &str) -> String {
    let mut result = String::new();
    let mut capitalize_next = false;
    for ch in name.chars() {
        if ch == '_' {
            capitalize_next = true;
        } else if capitalize_next {
            result.extend(ch.to_uppercase());
            capitalize_next = false;
        } else {
            result.push(ch);
        }
    }
    result
}

/// Look up a column in the schema map by name and optional table qualifier.
fn find_schema_column<'a>(
    column_name: &str,
    table_ref: Option<&str>,
    schema_map: &'a HashMap<String, Vec<SchemaColumn>>,
) -> Result<&'a SchemaColumn> {
    if let Some(tref) = table_ref {
        // Qualified: look up in specific table
        let columns = schema_map
            .get(tref)
            .with_context(|| format!("Table alias/name '{tref}' not found in schema map"))?;
        columns
            .iter()
            .find(|sc| sc.column_name == column_name)
            .with_context(|| format!("Column '{column_name}' not found in table '{tref}'"))
    } else {
        // Unqualified: search all tables, error if ambiguous
        let mut found: Option<(&str, &SchemaColumn)> = None;
        for (key, columns) in schema_map {
            if let Some(sc) = columns.iter().find(|sc| sc.column_name == column_name) {
                if found.is_some() {
                    bail!(
                        "Column '{column_name}' is ambiguous — found in multiple tables. \
                         Use a table alias to qualify it."
                    );
                }
                found = Some((key.as_str(), sc));
            }
        }
        found
            .map(|(_, sc)| sc)
            .with_context(|| format!("Column '{column_name}' not found in any table"))
    }
}

/// Resolve a parsed query against the database schema to produce TypeScript types.
fn resolve_query(
    parsed: &ParsedQuery,
    schema_map: &HashMap<String, Vec<SchemaColumn>>,
) -> Result<ResolvedQuery> {
    // Resolve SELECT columns (only for SELECT queries)
    let result_columns = match parsed.kind {
        QueryKind::Select => parsed
            .select_columns
            .iter()
            .map(|col| {
                let schema_col = find_schema_column(
                    &col.column_name,
                    col.table_ref.as_deref(),
                    schema_map,
                )?;

                Ok(ResolvedColumn {
                    name: col.column_name.clone(),
                    ts_type: pg_type_to_ts(&schema_col.data_type).to_string(),
                    nullable: schema_col.is_nullable,
                })
            })
            .collect::<Result<Vec<_>>>()?,
        QueryKind::Insert => Vec::new(),
    };

    // Check for duplicate column names in result
    let mut seen = std::collections::HashSet::new();
    for col in &result_columns {
        if !seen.insert(&col.name) {
            bail!(
                "Duplicate column name '{}' in SELECT. Use column aliases to disambiguate.",
                col.name
            );
        }
    }

    // Resolve params
    let params: Vec<ResolvedParam> = parsed
        .params
        .iter()
        .map(|p| {
            let schema_col = find_schema_column(
                &p.column_name,
                p.table_ref.as_deref(),
                schema_map,
            )?;

            Ok(ResolvedParam {
                name: snake_to_camel(&p.name),
                ts_type: pg_type_to_ts(&schema_col.data_type).to_string(),
                position: p.position,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(ResolvedQuery {
        name: parsed.name.clone(),
        kind: parsed.kind.clone(),
        pascal_name: to_pascal_case(&parsed.name),
        parameterized_sql: parsed.parameterized_sql.clone(),
        result_columns,
        params,
    })
}
