//! Tables: `CREATE TABLE`, `INSERT`, and `SELECT` with `FROM` and `WHERE`.
//!
//! The syntax is from https://www.sqlite.org/lang_createtable.html,
//! https://www.sqlite.org/lang_insert.html and https://www.sqlite.org/lang_select.html.
//! `docs/sqlite-measurements.md` has the measured behaviour of SQLite 3.46.1, and its section
//! `mod tables` has the tables of the measurements.
//!
//! The parser of the parent module reads the tokens of a statement one time and gives a tree
//! for each expression. A `SELECT` with `FROM` computes the trees of its items and of its
//! `WHERE` for each row combination, with the module `compute`.

use std::collections::HashSet;

use super::{Compute, Id, Limits, MAX_COLUMNS, Num, Parser, Start, is_keyword};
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
    /// The index of the first column of this table in the row of all tables.
    first: usize,
}

/// One item of the result columns of a `SELECT` with `FROM`.
enum Item {
    /// `*` or `<table>.*`: the indexes of the columns in the row of all tables.
    Columns(Vec<usize>),
    /// An expression: its place in the tree of the parser.
    Expr(Id),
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
    pub(super) fn column(&mut self, name: &'a str) -> Id {
        if is_keyword(name) {
            return self.stop_unexpected(Vec::new());
        }
        self.pos += 1;
        let (table, column) = if self.peek() == Some(Token::Dot) {
            self.pos += 1;
            match self.name() {
                Ok(column) => (Some(name), column),
                Err(error) => return self.stop(Vec::new(), error),
            }
        } else {
            (None, name)
        };
        match resolve(&self.sources, table, column) {
            Ok(index) => self.start(Start::Column {
                index,
                with_table: table.is_some(),
            }),
            Err(error) => self.stop(Vec::new(), error),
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
    /// This reads each expression one time and checks its tree. It finds each error that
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
                items.push(Item::Expr(self.checked(true)?));
                width += 1;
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

    /// `( <expr> {, <expr>} ) {, ( <expr> {, <expr>} )}`, to the end of the statement.
    /// The parser is after `VALUES`. Adds one list to `lists` for each `(`, with the trees
    /// of its values, and computes no value. `columns` is the number of values of a list.
    /// At an error, `lists` has each value that the parser read before it, so the caller
    /// knows the values that are before the error in the statement.
    fn value_lists(
        &mut self,
        table: &str,
        columns: usize,
        lists: &mut Vec<Vec<Id>>,
    ) -> Result<(), Error> {
        loop {
            if self.peek() != Some(Token::LeftParen) {
                return Err(self.unexpected());
            }
            self.pos += 1;
            lists.push(Vec::new());
            let mut values = 0;
            loop {
                let id = self.checked(true)?;
                if let Some(list) = lists.last_mut() {
                    list.push(id);
                }
                values += 1;
                match self.peek() {
                    Some(Token::Comma) => self.pos += 1,
                    Some(Token::RightParen) => break,
                    _ => return Err(self.unexpected()),
                }
            }
            self.pos += 1;
            if values != columns {
                return Err(Error(format!(
                    "table {table} has {columns} columns but {values} values were supplied"
                )));
            }
            if self.peek() != Some(Token::Comma) {
                break;
            }
            self.pos += 1;
        }
        if self.pos < self.tokens.len() {
            return Err(self.unexpected());
        }
        Ok(())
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
/// An aggregate function in a value is an error: `Rules::aggregate` has the rule.
/// Measurements: `docs/sqlite-measurements.md`, section `insert`.
pub(super) fn insert(tables: &mut [Table], tokens: Vec<Token<'_>>) -> Result<(), Error> {
    let mut parser = Parser::new(tokens);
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
    // The statement is parsed to its end or to its first error, and then the values are
    // computed: the trees of the values, and the error that stopped the parser.
    let mut lists = Vec::new();
    let stopped = parser
        .value_lists(&table.name, table.columns.len(), &mut lists)
        .err();
    // The first error of arithmetic of the statement. `Deferred::computed` has the rule.
    let mut deferred = None;
    // A value has no column in it, so it is computed with no row. `lists` has only the
    // values before the error of the parser, so a real value is an error before that
    // error, as it is before each other error that is after it in the statement.
    let mut rows = Vec::new();
    for list in &lists {
        let mut row = Vec::new();
        for id in list {
            let mut compute = Compute::new(&parser.tree);
            let value = compute.value(*id);
            deferred = deferred.or(compute.deferred.first());
            row.push(match value {
                None => None,
                Some(Num::Int(integer)) => Some(integer),
                Some(Num::Real(_)) => {
                    return Err(Error(
                        "a real value in an INSERT is not supported".to_string(),
                    ));
                }
            });
        }
        rows.push(row);
    }
    if let Some(error) = stopped {
        return Err(error);
    }
    // A value that the engine did not compute.
    if let Some(error) = deferred {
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

    // The trees of the items and of the `WHERE`. Each error that does not depend on a row
    // is an error here, so a table with no row has them too.
    parser.pos = items_at;
    let items = parser.items(from_at)?;
    let filter = match where_at {
        Some(at) => {
            parser.pos = at;
            let filter = parser.checked(true)?;
            if parser.pos < end {
                return Err(parser.unexpected());
            }
            Some(filter)
        }
        None => None,
    };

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
    let mut compute = Compute::new(&parser.tree);
    loop {
        compute.row.clear();
        for (table, index) in picked.iter().zip(&at) {
            compute.row.extend_from_slice(&table.rows[*index]);
        }
        let keep = match filter {
            Some(filter) => compute.needed(filter)?.is_some_and(Num::truth),
            None => true,
        };
        if keep {
            let mut row = Vec::new();
            for item in &items {
                match item {
                    Item::Columns(columns) => {
                        row.extend(
                            columns
                                .iter()
                                .map(|index| compute.row[*index].map(Num::Int)),
                        );
                    }
                    Item::Expr(id) => row.push(compute.needed(*id)?),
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
