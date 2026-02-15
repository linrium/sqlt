use anyhow::{bail, Context, Result};
use sqlparser::ast::{
    BinaryOperator, Expr, Query, SelectItem, SetExpr, Statement, TableFactor, Value,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::parser::Parser;

use crate::types::{NamedParam, ParsedQuery, QueryKind, SelectColumn, TableRef};

/// A raw param from pre-processing (before column mapping is known).
struct RawParam {
    name: String,
    position: usize,
}

/// Info about a column matched in WHERE: column name + optional table qualifier.
struct ColumnRef {
    column_name: String,
    table_ref: Option<String>,
}

/// Pre-process SQL to replace `:name` parameters with `$N` placeholders.
fn preprocess_named_params(sql: &str) -> (String, Vec<RawParam>) {
    let mut params = Vec::new();
    let mut result = String::with_capacity(sql.len());
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    let mut in_single_quote = false;

    while i < chars.len() {
        let ch = chars[i];

        if ch == '\'' {
            in_single_quote = !in_single_quote;
            result.push(ch);
            i += 1;
            continue;
        }

        if !in_single_quote && ch == ':' && i + 1 < chars.len() && is_ident_start(chars[i + 1]) {
            let start = i + 1;
            let mut end = start;
            while end < chars.len() && is_ident_char(chars[end]) {
                end += 1;
            }

            let name: String = chars[start..end].iter().collect();
            let position = params.len() + 1;
            params.push(RawParam { name, position });
            result.push_str(&format!("${position}"));
            i = end;
        } else {
            result.push(ch);
            i += 1;
        }
    }

    (result, params)
}

fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Parse a SQL file and extract query metadata.
pub fn parse_sql(name: &str, sql: &str) -> Result<ParsedQuery> {
    let (processed_sql, raw_params) = preprocess_named_params(sql);

    let dialect = PostgreSqlDialect {};
    let statements =
        Parser::parse_sql(&dialect, &processed_sql).context("Failed to parse SQL")?;

    if statements.len() != 1 {
        bail!(
            "Expected exactly one SQL statement, found {}",
            statements.len()
        );
    }

    let stmt = &statements[0];

    match stmt {
        Statement::Query(query) => {
            let (tables, select_columns) = extract_select_info(query)?;
            let column_map = extract_where_column_map(query);
            let params = resolve_params(raw_params, &column_map)?;
            Ok(ParsedQuery {
                name: name.to_string(),
                kind: QueryKind::Select,
                tables,
                select_columns,
                params,
                parameterized_sql: processed_sql.trim().to_string(),
            })
        }
        Statement::Insert(insert) => {
            let table_name = insert.table.to_string();
            let column_map = extract_insert_column_map(insert);
            let params = resolve_params(raw_params, &column_map)?;
            Ok(ParsedQuery {
                name: name.to_string(),
                kind: QueryKind::Insert,
                tables: vec![TableRef {
                    table_name,
                    alias: None,
                }],
                select_columns: Vec::new(),
                params,
                parameterized_sql: processed_sql.trim().to_string(),
            })
        }
        _ => bail!("Unsupported SQL statement type. Only SELECT and INSERT are supported."),
    }
}

/// Build NamedParams by matching each raw param to its column from the AST.
fn resolve_params(
    raw_params: Vec<RawParam>,
    column_map: &std::collections::HashMap<usize, ColumnRef>,
) -> Result<Vec<NamedParam>> {
    raw_params
        .into_iter()
        .map(|rp| {
            let col_ref = column_map
                .get(&rp.position)
                .with_context(|| {
                    format!(
                        "Could not determine which column parameter ':{}' (${}) maps to",
                        rp.name, rp.position
                    )
                })?;
            Ok(NamedParam {
                name: rp.name,
                column_name: col_ref.column_name.clone(),
                position: rp.position,
                table_ref: col_ref.table_ref.clone(),
            })
        })
        .collect()
}

/// Extract a map of placeholder position → column ref from INSERT columns/VALUES.
fn extract_insert_column_map(
    insert: &sqlparser::ast::Insert,
) -> std::collections::HashMap<usize, ColumnRef> {
    let mut map = std::collections::HashMap::new();
    let columns = &insert.columns;

    // The VALUES source contains the placeholders in positional order
    if let Some(source) = &insert.source {
        if let SetExpr::Values(values) = source.body.as_ref() {
            if let Some(row) = values.rows.first() {
                for (i, expr) in row.iter().enumerate() {
                    if let Expr::Value(val) = expr {
                        if let Value::Placeholder(p) = &val.value {
                            if let Some(pos) = parse_placeholder(&p) {
                                if let Some(col) = columns.get(i) {
                                    map.insert(
                                        pos,
                                        ColumnRef {
                                            column_name: col.value.clone(),
                                            table_ref: None,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    map
}

/// Extract a map of placeholder position → column ref from WHERE clause.
fn extract_where_column_map(query: &Query) -> std::collections::HashMap<usize, ColumnRef> {
    let mut map = std::collections::HashMap::new();
    if let SetExpr::Select(select) = query.body.as_ref() {
        if let Some(ref selection) = select.selection {
            collect_where_column_map(selection, &mut map);
        }
    }
    map
}

fn collect_where_column_map(
    expr: &Expr,
    map: &mut std::collections::HashMap<usize, ColumnRef>,
) {
    match expr {
        Expr::BinaryOp { left, op, right } => match op {
            BinaryOperator::Eq => {
                try_extract_column_placeholder(left, right, map);
                try_extract_column_placeholder(right, left, map);
            }
            BinaryOperator::And | BinaryOperator::Or => {
                collect_where_column_map(left, map);
                collect_where_column_map(right, map);
            }
            _ => {}
        },
        Expr::Nested(inner) => {
            collect_where_column_map(inner, map);
        }
        _ => {}
    }
}

/// Try to match (column_expr, placeholder_expr) and insert into map.
fn try_extract_column_placeholder(
    col_side: &Expr,
    val_side: &Expr,
    map: &mut std::collections::HashMap<usize, ColumnRef>,
) {
    let placeholder = match val_side {
        Expr::Value(val) => match &val.value {
            Value::Placeholder(p) => parse_placeholder(p),
            _ => None,
        },
        _ => None,
    };

    let Some(pos) = placeholder else { return };

    match col_side {
        Expr::Identifier(ident) => {
            map.insert(
                pos,
                ColumnRef {
                    column_name: ident.value.clone(),
                    table_ref: None,
                },
            );
        }
        Expr::CompoundIdentifier(parts) if parts.len() == 2 => {
            map.insert(
                pos,
                ColumnRef {
                    column_name: parts[1].value.clone(),
                    table_ref: Some(parts[0].value.clone()),
                },
            );
        }
        _ => {}
    }
}

/// Parse "$N" into N.
fn parse_placeholder(p: &str) -> Option<usize> {
    p.strip_prefix('$')?.parse().ok()
}

/// Extract table references and SELECT columns from the query.
fn extract_select_info(query: &Query) -> Result<(Vec<TableRef>, Vec<SelectColumn>)> {
    let SetExpr::Select(select) = query.body.as_ref() else {
        bail!("Expected a simple SELECT query");
    };

    if select.from.len() != 1 {
        bail!("Expected exactly one FROM clause");
    }

    let from = &select.from[0];

    // Primary table
    let mut tables = Vec::new();
    match &from.relation {
        TableFactor::Table { name, alias, .. } => {
            tables.push(TableRef {
                table_name: name.to_string(),
                alias: alias.as_ref().map(|a| a.name.value.clone()),
            });
        }
        _ => bail!("Expected a simple table reference in FROM"),
    }

    // JOINed tables
    for join in &from.joins {
        match &join.relation {
            TableFactor::Table { name, alias, .. } => {
                tables.push(TableRef {
                    table_name: name.to_string(),
                    alias: alias.as_ref().map(|a| a.name.value.clone()),
                });
            }
            _ => bail!("Expected a simple table reference in JOIN"),
        }
    }

    // SELECT columns
    let mut columns = Vec::new();
    for item in &select.projection {
        match item {
            SelectItem::UnnamedExpr(Expr::Identifier(ident)) => {
                columns.push(SelectColumn {
                    column_name: ident.value.clone(),
                    table_ref: None,
                });
            }
            SelectItem::UnnamedExpr(Expr::CompoundIdentifier(parts)) if parts.len() == 2 => {
                columns.push(SelectColumn {
                    column_name: parts[1].value.clone(),
                    table_ref: Some(parts[0].value.clone()),
                });
            }
            SelectItem::Wildcard(_) => {
                bail!("SELECT * is not supported — please list columns explicitly");
            }
            _ => {
                bail!("Unsupported SELECT item: {item}. Only simple column references are supported.");
            }
        }
    }

    Ok((tables, columns))
}
