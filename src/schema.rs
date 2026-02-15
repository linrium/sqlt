use std::collections::HashMap;

use anyhow::{Context, Result};
use postgres::{Client, NoTls};

use crate::types::{SchemaColumn, TableRef};

/// Connect to PostgreSQL and fetch column metadata for a table.
pub fn fetch_table_columns(database_url: &str, table_name: &str) -> Result<Vec<SchemaColumn>> {
    let mut client =
        Client::connect(database_url, NoTls).context("Failed to connect to PostgreSQL")?;

    let rows = client
        .query(
            "SELECT column_name, data_type, is_nullable
             FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = $1
             ORDER BY ordinal_position",
            &[&table_name],
        )
        .context("Failed to query information_schema.columns")?;

    if rows.is_empty() {
        anyhow::bail!("No columns found for table '{table_name}' in the public schema");
    }

    let columns = rows
        .iter()
        .map(|row| {
            let column_name: String = row.get("column_name");
            let data_type: String = row.get("data_type");
            let is_nullable_str: String = row.get("is_nullable");
            SchemaColumn {
                column_name,
                data_type,
                is_nullable: is_nullable_str == "YES",
            }
        })
        .collect();

    Ok(columns)
}

/// Fetch column metadata for all tables in the query.
/// Returns a map keyed by alias (or table name if no alias).
pub fn fetch_all_table_columns(
    database_url: &str,
    tables: &[TableRef],
) -> Result<HashMap<String, Vec<SchemaColumn>>> {
    let mut map = HashMap::new();
    for table in tables {
        let key = table
            .alias
            .as_deref()
            .unwrap_or(&table.table_name)
            .to_string();
        if !map.contains_key(&key) {
            let columns = fetch_table_columns(database_url, &table.table_name)?;
            map.insert(key, columns);
        }
    }
    Ok(map)
}

/// Map a PostgreSQL data type to a TypeScript type.
pub fn pg_type_to_ts(pg_type: &str) -> &'static str {
    match pg_type {
        "integer" | "bigint" | "smallint" | "serial" | "double precision" | "real" | "numeric" => {
            "number"
        }
        "text" | "character varying" | "character" | "uuid" => "string",
        "boolean" => "boolean",
        "timestamp without time zone" | "timestamp with time zone" | "date"
        | "time without time zone" | "time with time zone" => "string",
        "json" | "jsonb" => "unknown",
        _ => "unknown",
    }
}
