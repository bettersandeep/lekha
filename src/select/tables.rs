//! Tables: `CREATE TABLE`, `INSERT`, and `SELECT` with `FROM` and `WHERE`.
//!
//! The syntax is from https://www.sqlite.org/lang_createtable.html,
//! https://www.sqlite.org/lang_insert.html and https://www.sqlite.org/lang_select.html.
//! `docs/sqlite-measurements.md` has the measured behaviour of SQLite 3.46.1, and its section
//! `mod tables` has the tables of the measurements.
//!
//! The parser of the parent module computes a value while it reads the tokens, and it builds
//! no tree. So a `SELECT` with `FROM` reads the tokens of an expression one time for each row.
//! ponytail: the cost is rows times tokens. A tree that is built one time is faster.

use std::collections::HashSet;

use super::{Limits, MAX_COLUMNS, Node, Num, Parser, is_keyword};
use crate::lexer::Token;
use crate::{Error, Value};

/// One table of a database.
pub struct Table {
    name: String,
    /// The names of the columns. Each column has the type INTEGER.
    columns: Vec<String>,
    /// The rows in the order of their inserts. `None` is the SQL NULL.
    rows: Vec<Vec<Option<i64>>>,
}

/// One table of a `FROM`.
pub(super) struct Source<'a> {
    /// The name that an expression has for this table: the alias, or the table name when
    /// there is no alias.
    name: &'a str,
    columns: &'a [String],
    /// The index of the first column of this table in the row of the parser.
    first: usize,
}

/// One item of the result columns of a `SELECT` with `FROM`.
enum Item {
    /// `*` or `<table>.*`: the indexes of the columns in the row of the parser.
    Columns(Vec<usize>),
    /// An expression, and the index of its first token.
    Expr(usize),
}

/// The index of the `FROM` of a `SELECT`: the first one that is not inside parentheses.
pub(super) fn from_at(tokens: &[Token<'_>]) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::LeftParen => depth += 1,
            Token::RightParen => depth = depth.saturating_sub(1),
            Token::Word(word) if depth == 0 && word.eq_ignore_ascii_case("FROM") => {
                return Some(index);
            }
            _ => {}
        }
    }
    None
}

/// The column of the row for a name in an expression, as an index.
/// `table` is the name in front of the `.`, when there is one. It names a table of the `FROM`
/// by its alias, and by its table name only when the table has no alias. The names are
/// case-insensitive. The column must be in exactly one table of the `FROM` that has the
/// name `table`, or in exactly one table of the `FROM` when there is no `table`.
/// Measurements: `docs/sqlite-measurements.md`, section `resolve`.
fn resolve(sources: &[Source<'_>], table: Option<&str>, column: &str) -> Result<usize, Error> {
    let shown = || match table {
        Some(table) => format!("{table}.{column}"),
        None => column.to_string(),
    };
    let mut found = None;
    for source in sources {
        if table.is_some_and(|table| !table.eq_ignore_ascii_case(source.name)) {
            continue;
        }
        let index = source
            .columns
            .iter()
            .position(|name| name.eq_ignore_ascii_case(column));
        if let Some(index) = index {
            if found.is_some() {
                return Err(Error(format!("ambiguous column name: {}", shown())));
            }
            found = Some(source.first + index);
        }
    }
    found.ok_or_else(|| Error(format!("no such column: {}", shown())))
}

/// The columns of `*`, or of `<table>.*` when `table` is a name, as indexes of the row.
/// Section 2.3 of https://www.sqlite.org/lang_select.html has the rule: one expression for
/// each column of the input data, or of the named table, in the order of the `FROM`.
/// Each column is found by the name of its table and its own name, with the rule of `resolve`.
/// Measurements: `docs/sqlite-measurements.md`, section `star`.
fn star(sources: &[Source<'_>], table: Option<&str>) -> Result<Vec<usize>, Error> {
    let mut indexes = Vec::new();
    let mut matched = false;
    for source in sources {
        if table.is_some_and(|table| !table.eq_ignore_ascii_case(source.name)) {
            continue;
        }
        matched = true;
        for column in source.columns {
            indexes.push(resolve(sources, Some(source.name), column)?);
        }
    }
    match table {
        Some(table) if !matched => Err(Error(format!("no such table: {table}"))),
        _ => Ok(indexes),
    }
}

/// The value of a row for `DISTINCT`. Two values are the same value when their keys are equal.
/// Section 2.5 of https://www.sqlite.org/lang_select.html: "For the purposes of detecting
/// duplicate rows, two NULL values are considered to be equal."
/// The values compare by their exact numbers, as `=` does, so a real number that is exactly
/// an integer has the key of that integer.
/// Measurements: `docs/sqlite-measurements.md`, section `Key`.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Null,
    Integer(i64),
    /// The bits of a real number that is not exactly an integer.
    Real(u64),
}

fn key(value: Option<Num>) -> Key {
    /// 2 to the power 63. A whole real number below it and not below its negative is exactly
    /// one integer, so the cast is exact.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    match value {
        None => Key::Null,
        Some(Num::Int(integer)) => Key::Integer(integer),
        Some(Num::Real(real)) if real.fract() == 0.0 && (-LIMIT..LIMIT).contains(&real) => {
            Key::Integer(real as i64)
        }
        Some(Num::Real(real)) => Key::Real(real.to_bits()),
    }
}

impl<'a> Parser<'a> {
    /// A name that is not a keyword of SQLite: the name of a table, of a column or an alias.
    /// SQLite accepts some keywords as a name. No keyword is a name here.
    fn name(&mut self) -> Result<&'a str, Error> {
        match self.peek() {
            Some(Token::Word(word)) if !is_keyword(word) => {
                self.pos += 1;
                Ok(word)
            }
            _ => Err(self.unexpected()),
        }
    }

    /// `<column>` or `<table> . <column>` in an expression. The parser is at the first name.
    /// `resolve` has the rules for the names.
    /// A schema in front, the hidden columns `rowid`, `oid` and `_rowid_`, and the names `true`
    /// and `false` give a value in SQLite. Here they are names that match no column.
    /// In SQLite's expression tree a column has height 1, and height 2 with its table in front.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::column`.
    pub(super) fn column(&mut self, name: &'a str) -> Result<Node, Error> {
        if is_keyword(name) {
            return Err(self.unexpected());
        }
        self.pos += 1;
        let (table, column) = if self.peek() == Some(Token::Dot) {
            self.pos += 1;
            (Some(name), self.name()?)
        } else {
            (None, name)
        };
        self.names += 1;
        let index = resolve(&self.sources, table, column)?;
        let Some(value) = self.row.get(index) else {
            return Err(Error(format!("the row has no column {index}")));
        };
        let value = value.map(Num::Int);
        match table {
            None => Ok(Node::leaf(value)),
            Some(_) => Node::above(value, 1),
        }
    }

    /// `<table> [[AS] <alias>] {(, | CROSS JOIN) <table> [[AS] <alias>]}`.
    /// The parser is after `FROM`. Fills `sources` and returns the tables in their order.
    /// Section 2.1 of https://www.sqlite.org/lang_select.html: a comma and `CROSS JOIN` give
    /// the cartesian product. Each other join, `ON`, `USING`, a schema name and a subquery are
    /// errors here: this function does not read that token, and the caller gives the error.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::table_list`.
    fn table_list(&mut self, tables: &'a [Table]) -> Result<Vec<&'a Table>, Error> {
        let mut picked = Vec::new();
        let mut first = 0;
        loop {
            let name = self.name()?;
            let Some(table) = find(tables, name) else {
                return Err(Error(format!("no such table: {name}")));
            };
            let has_as = self.keyword("AS");
            let alias = match self.peek() {
                Some(Token::Word(word)) if !is_keyword(word) => {
                    self.pos += 1;
                    Some(word)
                }
                _ if has_as => return Err(self.unexpected()),
                _ => None,
            };
            self.sources.push(Source {
                name: alias.unwrap_or(&table.name),
                columns: &table.columns,
                first,
            });
            first += table.columns.len();
            picked.push(table);
            if self.peek() == Some(Token::Comma) {
                self.pos += 1;
            } else if self.at("CROSS") && self.word_at(1, "JOIN") {
                self.pos += 2;
            } else {
                return Ok(picked);
            }
        }
    }

    /// `<item> {, <item>}`, where an item is `*`, `<table> . *` or `<expr> [[AS] <alias>]`.
    /// The items end at the token with the index `end`, which is the `FROM`.
    /// This reads each expression one time, with a row of NULLs. It finds each error that
    /// does not depend on the values of a row: the syntax, the names and the heights.
    /// A `*` has no alias and is no operand. `MAX_COLUMNS` counts the columns of a `*`.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::items`.
    fn items(&mut self, end: usize) -> Result<Vec<Item>, Error> {
        let mut items = Vec::new();
        let mut width = 0;
        loop {
            let is_star = |token: Option<&Token<'_>>| token == Some(&Token::Star);
            if is_star(self.tokens.get(self.pos)) {
                self.pos += 1;
                let columns = star(&self.sources, None)?;
                width += columns.len();
                items.push(Item::Columns(columns));
            } else if self.tokens.get(self.pos + 1) == Some(&Token::Dot)
                && is_star(self.tokens.get(self.pos + 2))
            {
                let table = self.name()?;
                self.pos += 2;
                let columns = star(&self.sources, Some(table))?;
                width += columns.len();
                items.push(Item::Columns(columns));
            } else {
                items.push(Item::Expr(self.pos));
                width += 1;
                self.expr()?;
                // The alias has no effect on the result.
                let has_as = self.keyword("AS");
                match self.peek() {
                    Some(Token::Word(word)) if !is_keyword(word) => self.pos += 1,
                    _ if has_as => return Err(self.unexpected()),
                    _ => {}
                }
            }
            if width > MAX_COLUMNS {
                return Err(Error("too many columns in result set".to_string()));
            }
            if self.peek() != Some(Token::Comma) {
                break;
            }
            self.pos += 1;
        }
        if self.pos != end {
            return Err(self.unexpected());
        }
        Ok(items)
    }

    /// The value of the expression that starts at the token `at`, for the row of the parser.
    /// A value that the engine does not compute is an error. `Parser::computed` has the rule.
    fn value_at(&mut self, at: usize) -> Result<Option<Num>, Error> {
        self.pos = at;
        self.deferred.clear();
        let node = self.expr()?;
        if self.deferred.is_empty() {
            Ok(node.value)
        } else {
            Err(self.deferred.remove(0))
        }
    }
}

/// The table with this name. Table names are case-insensitive.
/// Measurements: `docs/sqlite-measurements.md`, section `find`.
fn find<'a>(tables: &'a [Table], name: &str) -> Option<&'a Table> {
    tables
        .iter()
        .find(|table| table.name.eq_ignore_ascii_case(name))
}

/// Runs `CREATE TABLE <name> ( <column> INTEGER {, <column> INTEGER} )`.
/// Each other form of https://www.sqlite.org/lang_createtable.html is an error here, also
/// where SQLite makes a table. A name that is a keyword of SQLite is an error for the table
/// and for a column. A table name that exists, a column name two times and a table name
/// that starts with `sqlite_` are errors, as in SQLite.
/// Measurements: `docs/sqlite-measurements.md`, section `create`.
pub(super) fn create(tables: &mut Vec<Table>, tokens: Vec<Token<'_>>) -> Result<(), Error> {
    let mut parser = Parser::new(tokens);
    if !(parser.keyword("CREATE") && parser.keyword("TABLE")) {
        return Err(parser.unexpected());
    }
    let name = parser.name()?;
    if name
        .get(..7)
        .is_some_and(|start| start.eq_ignore_ascii_case("sqlite_"))
    {
        return Err(Error(format!(
            "object name reserved for internal use: {name}"
        )));
    }
    if parser.peek() != Some(Token::LeftParen) {
        return Err(parser.unexpected());
    }
    parser.pos += 1;
    let mut columns: Vec<String> = Vec::new();
    loop {
        let column = parser.name()?;
        if !parser.keyword("INTEGER") {
            return Err(parser.unexpected());
        }
        if columns.iter().any(|c| c.eq_ignore_ascii_case(column)) {
            return Err(Error(format!("duplicate column name: {column}")));
        }
        columns.push(column.to_string());
        match parser.peek() {
            Some(Token::Comma) => parser.pos += 1,
            Some(Token::RightParen) => break,
            _ => return Err(parser.unexpected()),
        }
    }
    parser.pos += 1;
    if parser.pos < parser.tokens.len() {
        return Err(parser.unexpected());
    }
    if find(tables, name).is_some() {
        return Err(Error(format!("table {name} already exists")));
    }
    tables.push(Table {
        name: name.to_string(),
        columns,
        rows: Vec::new(),
    });
    Ok(())
}

/// Runs `INSERT INTO <name> VALUES ( <expr> {, <expr>} ) {, ( <expr> {, <expr>} )}`.
/// Each other form of https://www.sqlite.org/lang_insert.html is an error here, also where
/// SQLite adds a row. A value is an integer or NULL, and a real value is an error.
/// Each list has one value for each column. When one row is an error, no row is added.
/// `Parser::call` has the rule for an aggregate function in a value.
/// Measurements: `docs/sqlite-measurements.md`, section `insert`.
pub(super) fn insert(tables: &mut [Table], tokens: Vec<Token<'_>>) -> Result<(), Error> {
    let mut parser = Parser::new(tokens);
    parser.no_aggregates = true;
    if !(parser.keyword("INSERT") && parser.keyword("INTO")) {
        return Err(parser.unexpected());
    }
    let name = parser.name()?;
    let table = tables
        .iter_mut()
        .find(|table| table.name.eq_ignore_ascii_case(name));
    let Some(table) = table else {
        return Err(Error(format!("no such table: {name}")));
    };
    if !parser.keyword("VALUES") {
        return Err(parser.unexpected());
    }
    let mut rows = Vec::new();
    loop {
        if parser.peek() != Some(Token::LeftParen) {
            return Err(parser.unexpected());
        }
        parser.pos += 1;
        let mut row = Vec::new();
        loop {
            row.push(match parser.expr()?.value {
                None => None,
                Some(Num::Int(integer)) => Some(integer),
                Some(Num::Real(_)) => {
                    return Err(Error(
                        "a real value in an INSERT is not supported".to_string(),
                    ));
                }
            });
            match parser.peek() {
                Some(Token::Comma) => parser.pos += 1,
                Some(Token::RightParen) => break,
                _ => return Err(parser.unexpected()),
            }
        }
        parser.pos += 1;
        if row.len() != table.columns.len() {
            return Err(Error(format!(
                "table {} has {} columns but {} values were supplied",
                table.name,
                table.columns.len(),
                row.len()
            )));
        }
        rows.push(row);
        if parser.peek() != Some(Token::Comma) {
            break;
        }
        parser.pos += 1;
    }
    if parser.pos < parser.tokens.len() {
        return Err(parser.unexpected());
    }
    // A value that the engine did not compute. `Parser::computed` has the rule.
    if let Some(error) = parser.deferred.into_iter().next() {
        return Err(error);
    }
    // Each row of the statement is right, so the statement adds all of them.
    table.rows.append(&mut rows);
    Ok(())
}

/// Runs `SELECT [ALL | DISTINCT] <items> FROM <tables> [WHERE <expr>]`.
/// `from_at` is the index of the `FROM`. The result has one row for each combination of one
/// row of each table, with the first table of the `FROM` as the outer loop.
/// The `WHERE` keeps a row when it is true (section 2.2 of
/// https://www.sqlite.org/lang_select.html), and the items of a row are computed only then.
/// Measurements and the limits: `docs/sqlite-measurements.md`, section `select_from`.
pub(super) fn select_from<'a>(
    tables: &'a [Table],
    limits: &mut Limits,
    tokens: Vec<Token<'a>>,
    from_at: usize,
) -> Result<Vec<Vec<Value>>, Error> {
    let end = tokens.len();
    let mut parser = Parser::new(tokens);
    parser.no_aggregates = true;
    if !parser.keyword("SELECT") {
        return Err(parser.unexpected());
    }
    let distinct = !parser.keyword("ALL") && parser.keyword("DISTINCT");
    let items_at = parser.pos;
    parser.pos = from_at + 1;
    let picked = parser.table_list(tables)?;
    let where_at = if parser.keyword("WHERE") {
        Some(parser.pos)
    } else if parser.pos < end {
        return Err(parser.unexpected());
    } else {
        None
    };

    // The errors that do not depend on a row, so that a table with no row has them too.
    let width: usize = picked.iter().map(|table| table.columns.len()).sum();
    parser.row = vec![None; width];
    parser.pos = items_at;
    let items = parser.items(from_at)?;
    if let Some(at) = where_at {
        parser.pos = at;
        parser.expr()?;
        if parser.pos < end {
            return Err(parser.unexpected());
        }
    }

    // A table with no row makes the product 0, also when the product of the other tables
    // does not fit the type. That SELECT reads no row combination, so no limit stops it.
    let mut result = Vec::new();
    if picked.iter().any(|table| table.rows.is_empty()) {
        return Ok(result);
    }
    // `None` is a product that does not fit the type. `Limits::count` has the rule for it.
    let combinations = picked.iter().try_fold(1u64, |product, table| {
        product.checked_mul(u64::try_from(table.rows.len()).ok()?)
    });
    limits.count(combinations)?;
    let mut seen = HashSet::new();
    // The index of the current row of each table. The last table changes fastest.
    let mut at = vec![0; picked.len()];
    loop {
        parser.row.clear();
        for (table, index) in picked.iter().zip(&at) {
            parser.row.extend_from_slice(&table.rows[*index]);
        }
        let keep = match where_at {
            Some(where_at) => parser.value_at(where_at)?.is_some_and(Num::truth),
            None => true,
        };
        if keep {
            let mut row = Vec::new();
            for item in &items {
                match item {
                    Item::Columns(columns) => {
                        row.extend(columns.iter().map(|index| parser.row[*index].map(Num::Int)));
                    }
                    Item::Expr(start) => row.push(parser.value_at(*start)?),
                }
            }
            if !distinct || seen.insert(row.iter().copied().map(key).collect::<Vec<_>>()) {
                // The statement stops at the first row above the limit, so the result and
                // the set of `DISTINCT` do not grow with the number of row combinations.
                limits.result_rows(result.len() + 1)?;
                result.push(
                    row.into_iter()
                        .map(|value| value.map_or(Value::Null, Num::value))
                        .collect(),
                );
            }
        }
        // The next combination of rows, or the end after the last one.
        let mut table = at.len();
        loop {
            if table == 0 {
                return Ok(result);
            }
            table -= 1;
            at[table] += 1;
            if at[table] < picked[table].rows.len() {
                break;
            }
            at[table] = 0;
        }
    }
}

#[cfg(test)]
mod tests;
