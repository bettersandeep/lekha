//! Tables: `CREATE TABLE`, `INSERT`, and `SELECT` with `FROM` and `WHERE`.
//!
//! The syntax is from https://www.sqlite.org/lang_createtable.html,
//! https://www.sqlite.org/lang_insert.html and https://www.sqlite.org/lang_select.html.
//! Each behaviour that a comment gives as "measured" is the answer of SQLite 3.46.1, on these
//! tables: `t(a, b)` with the rows `(1, 2)` and `(3, NULL)`, `u(a, c)` with the rows `(1, 10)`
//! and `(5, 50)`, and `v(d)` with the row `(8)`.
//!
//! The parser of the parent module computes a value while it reads the tokens, and it builds
//! no tree. So a `SELECT` with `FROM` reads the tokens of an expression one time for each row.
//! ponytail: that costs the number of rows times the number of tokens. A tree that is built
//! one time is the faster design, when tables get large.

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
///
/// `table` is the name in front of the `.`, when there is one. It names a table of the `FROM`
/// by its alias, and by its table name only when the table has no alias. Measured:
/// - `SELECT t.a FROM t AS x` and `SELECT t.a FROM t x` give "no such column: t.a", and
///   `SELECT x.a FROM t AS x` and `SELECT a FROM t AS x` give the rows 1 and 3.
/// - The names are case-insensitive: `SELECT T.A, X.B FROM T, t AS X` gives four rows, and
///   `SELECT t.a FROM t AS T` gives the rows 1 and 3.
/// - A name that matches a column of two tables is an error: `SELECT a FROM t, u` gives
///   "ambiguous column name: a", and `SELECT b, c FROM t, u` gives four rows.
/// - The same table two times with no alias is not an error on its own:
///   `SELECT 1 FROM t, t` gives four rows. A column of it is: `SELECT a FROM t, t` and
///   `SELECT t.a FROM t, t` give "ambiguous column name".
/// - The same alias two times is the same: `SELECT 1 FROM t AS x, t AS x` gives four rows,
///   and `SELECT x.a FROM t AS x, t AS x` gives "ambiguous column name: x.a". With two
///   different tables, `SELECT x.b FROM t AS x, u AS x` and `SELECT x.c FROM t AS x, u AS x`
///   give four rows, and `SELECT x.a FROM t AS x, u AS x` gives "ambiguous column name: x.a".
/// - An alias that is the name of another table of the `FROM`: `SELECT u.b FROM t AS u, u`
///   and `SELECT u.c FROM t AS u, u` give four rows, `SELECT u.a FROM t AS u, u` gives
///   "ambiguous column name: u.a", and `SELECT t.a FROM t AS u, u` gives
///   "no such column: t.a". `SELECT t.a FROM t AS x, t` gives four rows of the second table.
/// - `SELECT nosuch FROM t`, `SELECT t.nosuch FROM t` and `SELECT x.a FROM t` give
///   "no such column".
///
/// So the rule is one: the column must be in exactly one table of the `FROM` that has the
/// name `table`, or in exactly one table of the `FROM` when there is no `table`.
/// One table has no two columns of one name, because `create` gives an error for that.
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
///
/// Section 2.3 of https://www.sqlite.org/lang_select.html: "If an expression is the special
/// expression "*" then the text of that expression is replaced by one expression for each
/// column of the input data. If the expression is the alias of a table or subquery in the
/// FROM clause followed by ".*" then all columns from the named table or subquery are
/// substituted for the single expression."
///
/// Each column is found by the name of its table and its own name, with the rule of
/// `resolve`. Measured:
/// - `SELECT * FROM t, u` gives the columns `a, b, a, c`, and `SELECT * FROM u, t` gives
///   `a, c, a, b`: the order of the `FROM`.
/// - `SELECT *, t.*, u.c, 7 FROM t, u`, `SELECT 1, * FROM t`, `SELECT t.*, * FROM t` and
///   `SELECT *, * FROM v` work: a `*` can stand next to other items.
/// - `SELECT * FROM t, t`, `SELECT t.* FROM t, t`, `SELECT * FROM t AS x, t AS x`,
///   `SELECT * FROM t AS x, u AS x`, `SELECT x.* FROM t AS x, u AS x` and
///   `SELECT u.* FROM t AS u, u` give "ambiguous column name".
/// - `SELECT * FROM t AS x, v AS x` and `SELECT x.* FROM t AS x, v AS x` give the columns
///   `a, b, d`: two tables with one name and no common column name are not an error.
/// - `SELECT t.* FROM t AS x, t` gives the columns of the second table.
/// - `SELECT nosuch.* FROM t` gives "no such table: nosuch", and `SELECT t.* FROM t AS x`
///   gives "no such table: t".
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
///
/// Section 2.5 of https://www.sqlite.org/lang_select.html: "For the purposes of detecting
/// duplicate rows, two NULL values are considered to be equal."
/// Measured on a table `n(a, b)` with the rows `(NULL, 1)`, `(NULL, 2)`, `(1, 3)`, `(1, 4)`
/// and `(2, 5)`:
/// - `SELECT DISTINCT a FROM n` gives `NULL, 1, 2`, and `SELECT DISTINCT a, NULL FROM n`
///   gives three rows.
/// - An integer and a real number with the same value are one value, and the row that comes
///   first stays: `SELECT DISTINCT CASE WHEN b = 3 THEN a ELSE CAST(a AS REAL) END FROM n`
///   gives `NULL, 1, 2.0`, and with `b = 4` it gives `NULL, 1.0, 2.0`.
/// - The negative zero is the value 0:
///   `SELECT DISTINCT CASE WHEN b = 3 THEN 0 ELSE 0 * - CAST(1 AS REAL) END FROM n` gives
///   one row.
/// - The values compare by their exact numbers, as `=` does. On a table `g(a, b)` with the
///   rows `(9007199254740993, 1)`, `(9007199254740993, 2)` and `(9007199254740992, 3)`,
///   `SELECT DISTINCT CASE WHEN b = 1 THEN a ELSE CAST(a AS REAL) END FROM g` gives
///   `9007199254740993, 9007199254740992.0`, and with `b = 3` it gives one row.
///
/// So a real number that is exactly an integer has the key of that integer.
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
    ///
    /// A name with a schema in front, `main.t.a`, gives a value in SQLite and an error
    /// here. So do the hidden columns `rowid`, `oid` and `_rowid_`, and the names `true` and
    /// `false` when no column has that name: measured, `SELECT rowid FROM t` gives `1, 2`
    /// and `SELECT true FROM t` gives `1, 1`. Here they are names that match no column.
    ///
    /// The height in SQLite's expression tree, measured on a table `t(a)` with one row and
    /// with a chain of `~` in front: `<999 times ~> a` works and 1000 times is an error, so a
    /// column has height 1. `<998 times ~> t.a` works and 999 times is an error, so a column
    /// with its table in front has height 2. The same holds in a `WHERE`.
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
    ///
    /// Section 2.1 of https://www.sqlite.org/lang_select.html: for a comma and for
    /// `CROSS JOIN` with no `ON` and no `USING`, "the result of the join is simply the
    /// cartesian product of the left and right-hand datasets".
    /// Measured: `SELECT * FROM t, u` and `SELECT * FROM t CROSS JOIN u` give the same four
    /// rows, and `SELECT * FROM nosuch` gives "no such table: nosuch".
    /// SQLite gives rows for `JOIN`, `INNER JOIN`, `LEFT JOIN` and `NATURAL JOIN`, for `ON`
    /// and `USING` after a join, for `main.t` and for a subquery. Each of them is an error
    /// here: the token after a table is then not one that this function reads, and the
    /// caller gives the error.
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
    ///
    /// This reads each expression one time, with a row of NULLs. It finds each error that
    /// does not depend on the values of a row: the syntax, the names and the heights.
    /// Measured: `SELECT * x FROM t`, `SELECT t.* AS x FROM t` and `SELECT (*) FROM t` are
    /// syntax errors, so a `*` has no alias and is no operand.
    /// The limit on the result columns counts the columns of a `*`. The source of the limit
    /// is at `MAX_COLUMNS`: it bounds "the number of columns in the result set".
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

/// The table with this name. Table names are case-insensitive: measured,
/// `CREATE TABLE T(z INTEGER)` after `CREATE TABLE t(a INTEGER)` gives "table T already exists".
fn find<'a>(tables: &'a [Table], name: &str) -> Option<&'a Table> {
    tables
        .iter()
        .find(|table| table.name.eq_ignore_ascii_case(name))
}

/// Runs `CREATE TABLE <name> ( <column> INTEGER {, <column> INTEGER} )`.
///
/// Each other form of https://www.sqlite.org/lang_createtable.html is an error here, also
/// where SQLite makes a table: another type or no type, a constraint, `IF NOT EXISTS`, `TEMP`,
/// `AS SELECT`, a schema name, `WITHOUT ROWID` and `STRICT`. A name that is a keyword of
/// SQLite is an error for the table and for a column.
/// Measured on SQLite 3.46.1:
/// - `CREATE TABLE t(a INTEGER)` for a table that exists gives "table t already exists".
/// - `CREATE TABLE d(a INTEGER, A INTEGER)` gives "duplicate column name: A".
/// - `CREATE TABLE sqlite_x(a INTEGER)` and `CREATE TABLE SQLITE_y(a INTEGER)` give "object
///   name reserved for internal use", and `CREATE TABLE sqlitex(a INTEGER)` and a column with
///   the name `sqlite_a` work.
/// - `CREATE TABLE e()` and `CREATE TABLE k(a INTEGER,)` are syntax errors.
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
///
/// Each other form of https://www.sqlite.org/lang_insert.html is an error here, also where
/// SQLite adds a row: a column list after the table name, `DEFAULT VALUES`, a `SELECT`,
/// `INSERT OR REPLACE`, `REPLACE INTO`, a schema name, an alias and `RETURNING`.
/// A value is an integer or NULL. A real value is an error: SQLite stores it in a column of
/// the type INTEGER as an integer when that loses nothing, and that rule is not built.
/// Measured on SQLite 3.46.1, for `t(a, b)`:
/// - `INSERT INTO t VALUES(1)` gives "table t has 2 columns but 1 values were supplied", and
///   so do three values.
/// - `INSERT INTO t VALUES(7,8),(9)` and `INSERT INTO t VALUES(7,8),(9,nosuch)` are errors,
///   and the table has no new row after them.
/// - `INSERT INTO t VALUES(1 + 2, - NULL)` adds the row `(3, NULL)`.
/// - `INSERT INTO t VALUES(a, 1)` and `INSERT INTO t VALUES(t.a, 1)` give "no such column".
/// - `INSERT INTO nosuch VALUES(1)` gives "no such table: nosuch", and
///   `INSERT INTO t VALUES()` is a syntax error.
///
/// `Parser::call` has the measured rule for an aggregate function in a value.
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
/// `from_at` is the index of the `FROM`. `Parser::items` and `Parser::table_list` have the
/// syntax of the two lists.
///
/// The result has one row for each combination of one row of each table, in this order: the
/// rows of one table in the order of their inserts, and the first table of the `FROM` as the
/// outer loop. SQLite makes no promise about the order of the rows of a `SELECT` with no
/// `ORDER BY`. Measured, SQLite 3.46.1 gives this order for `SELECT * FROM t, u` and for
/// `SELECT * FROM u, t`.
///
/// Section 2.2 of https://www.sqlite.org/lang_select.html: "If a WHERE clause is specified,
/// the WHERE expression is evaluated for each row in the input data as a boolean expression.
/// Only rows for which the WHERE clause expression evaluates to true are included".
/// A value is true when it is not 0 and not NULL. Measured: `SELECT * FROM t WHERE b` gives
/// the row `(1, 2)`, `WHERE NOT b`, `WHERE 0` and `WHERE NULL` give no row, `WHERE - 3` gives
/// two rows, `WHERE b IS NULL` gives the row `(3, NULL)`, `WHERE CAST(a AS REAL) / 4` gives
/// two rows and `WHERE CAST(a AS REAL) * 0` gives no row.
/// A name in the `WHERE` is a column of a table. SQLite also takes the alias of a result
/// column there: `SELECT a AS z FROM t WHERE z = 1` gives the row 1. That is an error here.
///
/// The items of a row are computed only when the `WHERE` keeps the row, so a table with no
/// row gives no row and no error of arithmetic. Measured on a table `emp(a)` with no row:
/// `SELECT 9223372036854775807 + 1 FROM emp` and `SELECT * FROM t, emp` give no row, and
/// `SELECT nosuch FROM emp` and `SELECT * FROM emp WHERE nosuch` give "no such column".
///
/// An aggregate function is an error. SQLite gives one row for `SELECT COUNT(*) FROM t`, and
/// `Parser::call` has the reason for the error.
///
/// `limits` has the two limits of the database. They are limits of this engine and not of
/// SQLite. The number of row combinations is the product of the row counts of the tables of
/// the `FROM`, also when a `WHERE` keeps few of them: the engine reads each one. The
/// statement is an error before it reads the first one when that number takes the count of
/// the database above the limit. Each error of the syntax and of the names comes first.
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
mod tests {
    use super::super::{execute, execute_one};
    use super::*;

    /// A database with the tables of the measurements: `t`, `u`, `v`, and `emp` with no row.
    fn tables() -> Vec<Table> {
        let mut tables = Vec::new();
        for sql in [
            "CREATE TABLE t(a INTEGER, b INTEGER)",
            "CREATE TABLE u(a INTEGER, c INTEGER)",
            "CREATE TABLE v(d INTEGER)",
            "CREATE TABLE emp(a INTEGER)",
            "INSERT INTO t VALUES(1,2),(3,NULL)",
            "INSERT INTO u VALUES(1,10),(5,50)",
            "INSERT INTO v VALUES(8)",
        ] {
            assert_eq!(run(&mut tables, sql), "");
        }
        tables
    }

    /// The result of a statement as text: the values of a row with `,` between them, the
    /// rows with ` | ` between them, and `error: <text>` for an error.
    fn run(tables: &mut Vec<Table>, sql: &str) -> String {
        match execute(tables, sql) {
            Err(error) => format!("error: {error}"),
            Ok(rows) => rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|value| match value {
                            Value::Null => "NULL".to_string(),
                            Value::Integer(integer) => integer.to_string(),
                            Value::Real(real) => format!("{real:?}"),
                            Value::Text(text) => format!("'{text}'"),
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect::<Vec<_>>()
                .join(" | "),
        }
    }

    /// Checks each statement against its result, on the tables of `tables`.
    fn check(cases: &[(&str, &str)]) {
        let mut tables = tables();
        for (sql, want) in cases {
            assert_eq!(run(&mut tables, sql), *want, "{sql}");
        }
    }

    /// Checks that each statement is an error, on the tables of `tables`.
    fn errors(cases: &[&str]) {
        let mut tables = tables();
        for sql in cases {
            assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
        }
    }

    // The expected results of the tests of this module are the answers of SQLite 3.46.1 for
    // the same statements on the same tables, except where a comment says that SQLite gives
    // a value and this engine an error. Where SQLite gives an error, the engine gives an
    // error too, and its text can differ: SQLite has `main.t.a` where the engine has `t.a`.
    #[test]
    fn create_table_makes_an_empty_table() {
        check(&[
            (
                "CREATE TABLE tab0(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
                "",
            ),
            ("SELECT * FROM tab0", ""),
            ("INSERT INTO tab0 VALUES(97,1,99)", ""),
            ("SELECT * FROM tab0", "97,1,99"),
            ("create table Tab1 ( x integer )", ""),
            ("SELECT * FROM tab1", ""),
            // `sqlitex` and a column `sqlite_a` are not reserved names.
            ("CREATE TABLE sqlitex(sqlite_a INTEGER)", ""),
            ("CREATE TABLE t(a INTEGER)", "error: table t already exists"),
            ("CREATE TABLE T(z INTEGER)", "error: table T already exists"),
            (
                "CREATE TABLE d(a INTEGER, A INTEGER)",
                "error: duplicate column name: A",
            ),
            (
                "CREATE TABLE sqlite_x(a INTEGER)",
                "error: object name reserved for internal use: sqlite_x",
            ),
            (
                "CREATE TABLE SQLITE_y(a INTEGER)",
                "error: object name reserved for internal use: SQLITE_y",
            ),
            // No failed statement made a table.
            ("SELECT * FROM d", "error: no such table: d"),
            ("SELECT * FROM t", "1,2 | 3,NULL"),
        ]);
    }

    #[test]
    fn other_forms_of_create_table_are_errors() {
        errors(&[
            // SQLite makes a table or a view for each one up to `CREATE VIEW`.
            "CREATE TABLE w3(a INTEGER) STRICT",
            "CREATE TABLE w4(a INT)",
            "CREATE TABLE w5(a)",
            "CREATE TABLE w6(a INTEGER PRIMARY KEY)",
            "CREATE TABLE w7(a INTEGER NOT NULL)",
            "CREATE TABLE IF NOT EXISTS w8(a INTEGER)",
            "CREATE TEMP TABLE w9(a INTEGER)",
            "CREATE TEMPORARY TABLE w9(a INTEGER)",
            "CREATE TABLE main.w10(a INTEGER)",
            "CREATE TABLE w11 AS SELECT 1",
            "CREATE TABLE w12(a INTEGER, b INTEGER, UNIQUE(a))",
            "CREATE TABLE w13(a INTEGER, b REAL)",
            "CREATE TABLE w14(a INTEGER INTEGER)",
            // `key` and `replace` are keywords that SQLite accepts as a name.
            "CREATE TABLE key(a INTEGER)",
            "CREATE TABLE k3(key INTEGER, replace INTEGER)",
            "CREATE VIEW kv AS SELECT 1",
            // SQLite gives an error for the rest.
            "CREATE TABLE w2(a INTEGER) WITHOUT ROWID",
            "CREATE TABLE e()",
            "CREATE TABLE k(a INTEGER,)",
            "CREATE TABLE k(a INTEGER",
            "CREATE TABLE k",
            "CREATE TABLE",
            "CREATE",
            "CREATE TABLE table(a INTEGER)",
            "CREATE TABLE k(select INTEGER)",
            "CREATE TABLE k(a INTEGER) k2(a INTEGER)",
        ]);
        // A name is free after a statement that is an error: the statement made no table.
        let mut tables = tables();
        for name in ["w3", "w4", "w13", "k"] {
            let failed = format!("CREATE TABLE {name}(a INTEGER, b INT)");
            assert!(execute(&mut tables, &failed).is_err(), "{name}");
            let sql = format!("CREATE TABLE {name}(a INTEGER)");
            assert_eq!(run(&mut tables, &sql), "", "{name}");
        }
    }

    #[test]
    fn insert_adds_one_row_for_each_list() {
        check(&[
            ("INSERT INTO t VALUES(1 + 2, - NULL)", ""),
            ("insert into T values ( 7 , 8 ) , ( NULL , 9 )", ""),
            ("SELECT * FROM t", "1,2 | 3,NULL | 3,NULL | 7,8 | NULL,9"),
            (
                "INSERT INTO v VALUES(CASE WHEN 1 THEN 2 END), (COALESCE(NULL, 5)), \
                 (CAST(CAST(7 AS REAL) / 2 AS INTEGER))",
                "",
            ),
            ("SELECT * FROM v", "8 | 2 | 5 | 3"),
            (
                "INSERT INTO t VALUES(1)",
                "error: table t has 2 columns but 1 values were supplied",
            ),
            (
                "INSERT INTO t VALUES(1,2,3)",
                "error: table t has 2 columns but 3 values were supplied",
            ),
            (
                "INSERT INTO nosuch VALUES(1)",
                "error: no such table: nosuch",
            ),
        ]);
    }

    #[test]
    fn insert_with_an_error_adds_no_row() {
        let mut tables = tables();
        for sql in [
            "INSERT INTO t VALUES(7,8),(9)",
            "INSERT INTO t VALUES(7,8),(9,nosuch)",
            "INSERT INTO t VALUES(7,8),(9,10,11)",
            "INSERT INTO t VALUES(7,8),",
            "INSERT INTO t VALUES(7,8) (9,10)",
            "INSERT INTO t VALUES(7,8),(9,10",
            "INSERT INTO t VALUES()",
            "INSERT INTO t VALUES",
            "INSERT INTO t",
            "INSERT INTO",
            "INSERT",
            // A column is no value of a new row.
            "INSERT INTO t VALUES(a, 1)",
            "INSERT INTO t VALUES(t.a, 1)",
            "INSERT INTO t VALUES(7,8),(b, 1)",
            // An aggregate function is an error in SQLite too.
            "INSERT INTO t VALUES(COUNT(*), 1)",
            "INSERT INTO t VALUES(MAX(1), 1)",
            "INSERT INTO t VALUES(7,8),(1, SUM(2) + 1)",
            "INSERT INTO t VALUES(7,8),(1, AVG(2))",
            // SQLite adds a row for each one from here.
            // A real value, and an integer overflow that is a real number there. SQLite
            // 3.46.1 stores `CAST(1 AS REAL)` as the integer 1 and `CAST(7 AS REAL) / 2` as
            // the real number 3.5 in a column of the type INTEGER.
            "INSERT INTO t VALUES(CAST(1 AS REAL), 2)",
            "INSERT INTO t VALUES(7,8),(1, CAST(7 AS REAL) / 2)",
            "INSERT INTO t VALUES(7,8),(9223372036854775807 + 1, 2)",
            // The other forms of INSERT.
            "INSERT INTO t(a, b) VALUES(1, 2)",
            "INSERT INTO t DEFAULT VALUES",
            "INSERT INTO t SELECT 1, 2",
            "INSERT INTO t SELECT * FROM u",
            "INSERT OR REPLACE INTO t VALUES(1, 2)",
            "INSERT OR IGNORE INTO t VALUES(1, 2)",
            "REPLACE INTO t VALUES(1, 2)",
            "INSERT INTO main.t VALUES(1, 2)",
            "INSERT INTO t AS z VALUES(1, 2)",
            "INSERT INTO t VALUES(1, 2) RETURNING a",
            "INSERT INTO t VALUES(1, 2) ON CONFLICT DO NOTHING",
        ] {
            assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
            assert_eq!(run(&mut tables, "SELECT * FROM t"), "1,2 | 3,NULL", "{sql}");
        }
        assert_eq!(
            run(&mut tables, "INSERT INTO t VALUES(Count(*), 1)"),
            "error: the aggregate function Count is not supported in a statement with a table"
        );
        assert_eq!(
            run(&mut tables, "INSERT INTO t VALUES(CAST(1 AS REAL), 2)"),
            "error: a real value in an INSERT is not supported"
        );
    }

    #[test]
    fn select_gives_one_row_for_each_combination() {
        check(&[
            ("SELECT * FROM t", "1,2 | 3,NULL"),
            ("select all * from T", "1,2 | 3,NULL"),
            (
                "SELECT * FROM t, u",
                "1,2,1,10 | 1,2,5,50 | 3,NULL,1,10 | 3,NULL,5,50",
            ),
            (
                "SELECT * FROM u, t",
                "1,10,1,2 | 1,10,3,NULL | 5,50,1,2 | 5,50,3,NULL",
            ),
            (
                "SELECT * FROM t CROSS JOIN u",
                "1,2,1,10 | 1,2,5,50 | 3,NULL,1,10 | 3,NULL,5,50",
            ),
            (
                "SELECT * FROM t cross join u , v",
                "1,2,1,10,8 | 1,2,5,50,8 | 3,NULL,1,10,8 | 3,NULL,5,50,8",
            ),
            ("SELECT b, c FROM t, u", "2,10 | 2,50 | NULL,10 | NULL,50"),
            ("SELECT 1 FROM t, t", "1 | 1 | 1 | 1"),
            ("SELECT 1 FROM t AS x, t AS x", "1 | 1 | 1 | 1"),
            (
                "SELECT x.a, y.a, z.a FROM t x, t AS y CROSS JOIN t z",
                "1,1,1 | 1,1,3 | 1,3,1 | 1,3,3 | 3,1,1 | 3,1,3 | 3,3,1 | 3,3,3",
            ),
            // A table with no row.
            ("SELECT * FROM emp", ""),
            ("SELECT * FROM t, emp", ""),
            ("SELECT * FROM emp, t", ""),
            ("SELECT 9223372036854775807 + 1 FROM emp", ""),
            ("SELECT nosuch FROM emp", "error: no such column: nosuch"),
            (
                "SELECT * FROM emp WHERE nosuch",
                "error: no such column: nosuch",
            ),
            ("SELECT * FROM nosuch", "error: no such table: nosuch"),
            ("SELECT * FROM t, nosuch", "error: no such table: nosuch"),
            // Expressions on the columns.
            (
                "SELECT - a, a + b, COALESCE(b, 0), CASE WHEN b IS NULL THEN 5 ELSE b END, \
                 a * 2 AS a FROM t",
                "-1,3,2,2,2 | -3,NULL,0,5,6",
            ),
            ("SELECT a a FROM t", "1 | 3"),
            (
                "SELECT a IN (1, b), a BETWEEN b AND 3, NULLIF(a, 3) FROM t",
                "1,0,1 | NULL,NULL,NULL",
            ),
        ]);
    }

    #[test]
    fn other_forms_of_from_are_errors() {
        errors(&[
            // SQLite gives rows for each one up to the subquery in the items.
            "SELECT * FROM t JOIN u",
            "SELECT * FROM t INNER JOIN u",
            "SELECT * FROM t LEFT JOIN u",
            "SELECT * FROM t LEFT OUTER JOIN u",
            "SELECT * FROM t NATURAL JOIN u",
            "SELECT * FROM t CROSS JOIN u ON t.a = u.a",
            "SELECT * FROM t CROSS JOIN u USING (a)",
            "SELECT * FROM t, u ON t.a = u.a",
            "SELECT * FROM main.t",
            "SELECT * FROM (SELECT 1)",
            "SELECT * FROM (t)",
            "SELECT * FROM t ORDER BY a",
            "SELECT * FROM t LIMIT 1",
            "SELECT a FROM t GROUP BY a",
            "SELECT * FROM t UNION SELECT * FROM t",
            "SELECT * FROM t WHERE a IN (SELECT a FROM u)",
            "SELECT (SELECT a FROM u) FROM t",
            // SQLite gives an error for the rest.
            "SELECT * FROM t,",
            "SELECT * FROM t CROSS u",
            "SELECT * FROM t CROSS JOIN",
            "SELECT * FROM t AS",
            "SELECT * FROM t AS x y",
            "SELECT * FROM t AS select",
            "SELECT * FROM",
            "SELECT * FROM t WHERE",
            "SELECT * FROM t WHERE 1 1",
            "SELECT * FROM t WHERE 1 WHERE 1",
            "SELECT * FROM t FROM u",
            "SELECT FROM t",
            "SELECT DISTINCT FROM t",
            "SELECT a, FROM t",
            "SELECT * x FROM t",
            "SELECT t.* AS x FROM t",
            "SELECT (*) FROM t",
            "SELECT * 2 FROM t",
            "SELECT t. FROM t",
            "SELECT t.select FROM t",
            "SELECT .a FROM t",
            "INSERT INTO t VALUES(1, 2) FROM t",
        ]);
    }

    #[test]
    fn column_names_follow_sqlite() {
        check(&[
            // A table that has an alias and is named by its table name.
            ("SELECT t.a FROM t AS x", "error: no such column: t.a"),
            ("SELECT t.a FROM t x", "error: no such column: t.a"),
            ("SELECT x.a FROM t AS x", "1 | 3"),
            ("SELECT a FROM t AS x", "1 | 3"),
            ("SELECT t.a FROM t t", "1 | 3"),
            ("SELECT t . a FROM t", "1 | 3"),
            // Table names, aliases and column names are case-insensitive.
            (
                "SELECT T.A, X.B FROM T, t AS X",
                "1,2 | 1,NULL | 3,2 | 3,NULL",
            ),
            ("SELECT t.a FROM t AS T", "1 | 3"),
            ("SELECT A, t.B FROM t", "1,2 | 3,NULL"),
            // A name that matches a column of two tables.
            ("SELECT a FROM t, u", "error: ambiguous column name: a"),
            ("SELECT t.a, u.a FROM t, u", "1,1 | 1,5 | 3,1 | 3,5"),
            // The same table two times with no alias.
            ("SELECT a FROM t, t", "error: ambiguous column name: a"),
            ("SELECT t.a FROM t, t", "error: ambiguous column name: t.a"),
            // The same alias two times.
            (
                "SELECT x.a FROM t AS x, t AS x",
                "error: ambiguous column name: x.a",
            ),
            (
                "SELECT x.b FROM t AS x, t AS x",
                "error: ambiguous column name: x.b",
            ),
            ("SELECT x.b FROM t AS x, u AS x", "2 | 2 | NULL | NULL"),
            ("SELECT x.c FROM t AS x, u AS x", "10 | 50 | 10 | 50"),
            ("SELECT c FROM t AS x, u AS x", "10 | 50 | 10 | 50"),
            (
                "SELECT x.a FROM t AS x, u AS x",
                "error: ambiguous column name: x.a",
            ),
            ("SELECT x.d, x.a FROM t AS x, v AS x", "8,1 | 8,3"),
            // An alias that is the name of another table of the FROM.
            (
                "SELECT u.a FROM t AS u, u",
                "error: ambiguous column name: u.a",
            ),
            ("SELECT u.b FROM t AS u, u", "2 | 2 | NULL | NULL"),
            ("SELECT u.c FROM t AS u, u", "10 | 50 | 10 | 50"),
            ("SELECT t.a FROM t AS u, u", "error: no such column: t.a"),
            ("SELECT t.a FROM t AS x, t", "1 | 3 | 1 | 3"),
            ("SELECT a FROM t AS x, t", "error: ambiguous column name: a"),
            // A name that matches no column.
            ("SELECT nosuch FROM t", "error: no such column: nosuch"),
            ("SELECT t.nosuch FROM t", "error: no such column: t.nosuch"),
            ("SELECT x.a FROM t", "error: no such column: x.a"),
            ("SELECT c FROM t", "error: no such column: c"),
            ("SELECT 1 + nosuch FROM t", "error: no such column: nosuch"),
            // SQLite gives a value for the next three: `1 | 2`, `1 | 1` and `0 | 0`.
            ("SELECT rowid FROM t", "error: no such column: rowid"),
            ("SELECT true FROM t", "error: no such column: true"),
            (
                "SELECT nosuch AND 0 FROM t",
                "error: no such column: nosuch",
            ),
        ]);
        // SQLite gives the rows 1 and 3.
        errors(&["SELECT main.t.a FROM t"]);
    }

    #[test]
    fn star_gives_the_columns_in_the_order_of_the_from() {
        check(&[
            (
                "SELECT *, t.*, u.c, 7 FROM t, u",
                "1,2,1,10,1,2,10,7 | 1,2,5,50,1,2,50,7 | 3,NULL,1,10,3,NULL,10,7 | \
                 3,NULL,5,50,3,NULL,50,7",
            ),
            ("SELECT 1, * FROM t", "1,1,2 | 1,3,NULL"),
            ("SELECT t.*, * FROM t", "1,2,1,2 | 3,NULL,3,NULL"),
            ("SELECT *, * FROM v", "8,8"),
            ("SELECT v.*, x.* FROM v, v AS x", "8,8"),
            (
                "SELECT u.*, T.* FROM t, u",
                "1,10,1,2 | 5,50,1,2 | 1,10,3,NULL | 5,50,3,NULL",
            ),
            ("SELECT x . * FROM t AS x", "1,2 | 3,NULL"),
            ("SELECT * FROM t AS x, v AS x", "1,2,8 | 3,NULL,8"),
            ("SELECT x.* FROM t AS x, v AS x", "1,2,8 | 3,NULL,8"),
            ("SELECT t.* FROM t AS x, t", "1,2 | 3,NULL | 1,2 | 3,NULL"),
            ("SELECT nosuch.* FROM t", "error: no such table: nosuch"),
            ("SELECT t.* FROM t AS x", "error: no such table: t"),
        ]);
        let mut tables = tables();
        for (sql, name) in [
            ("SELECT * FROM t, t", "t.a"),
            ("SELECT t.* FROM t, t", "t.a"),
            ("SELECT * FROM t AS x, t AS x", "x.a"),
            ("SELECT x.* FROM t AS x, t AS x", "x.a"),
            ("SELECT * FROM t AS x, u AS x", "x.a"),
            ("SELECT x.* FROM t AS x, u AS x", "x.a"),
            ("SELECT u.* FROM t AS u, u", "u.a"),
            ("SELECT DISTINCT * FROM t, t", "t.a"),
        ] {
            assert_eq!(
                run(&mut tables, sql),
                format!("error: ambiguous column name: {name}"),
                "{sql}"
            );
        }
    }

    #[test]
    fn where_keeps_the_rows_that_are_true() {
        check(&[
            ("SELECT * FROM t WHERE b", "1,2"),
            ("SELECT * FROM t WHERE NOT b", ""),
            ("SELECT * FROM t WHERE b IS NULL", "3,NULL"),
            ("SELECT * FROM t WHERE 0", ""),
            ("SELECT * FROM t WHERE NULL", ""),
            ("SELECT * FROM t WHERE - 3", "1,2 | 3,NULL"),
            ("SELECT a FROM t WHERE CAST(a AS REAL) / 4", "1 | 3"),
            ("SELECT a FROM t WHERE CAST(a AS REAL) * 0", ""),
            ("SELECT a FROM t WHERE a IN (1, b)", "1"),
            ("SELECT a FROM t WHERE a BETWEEN 2 AND 5", "3"),
            ("SELECT a FROM t WHERE a = 1 OR a = 3", "1 | 3"),
            ("SELECT a FROM t WHERE t.a = 3 AND b IS NULL", "3"),
            ("SELECT a FROM t t2 WHERE t2.b = 2", "1"),
            ("SELECT t.a, c FROM t, u WHERE t.a = u.a", "1,10"),
            (
                "SELECT a AS z FROM t WHERE nosuch = 1",
                "error: no such column: nosuch",
            ),
            // SQLite gives the row 1: it takes the alias of a result column in a WHERE.
            (
                "SELECT a AS z FROM t WHERE z = 1",
                "error: no such column: z",
            ),
            // The items of a row that the WHERE removes are not computed.
            ("SELECT 9223372036854775807 + a FROM t WHERE 0", ""),
            (
                "SELECT 9223372036854775806 + a FROM t WHERE a = 1",
                "9223372036854775807",
            ),
            // SQLite gives two rows for the next two. The overflow is a real number there.
            (
                "SELECT 9223372036854775806 + a FROM t",
                "error: integer overflow",
            ),
            (
                "SELECT a FROM t WHERE 9223372036854775806 + a > 0",
                "error: integer overflow",
            ),
        ]);
    }

    #[test]
    fn distinct_removes_a_row_that_an_earlier_row_equals() {
        let mut tables = tables();
        for (sql, want) in [
            ("CREATE TABLE n(a INTEGER, b INTEGER)", ""),
            (
                "INSERT INTO n VALUES(NULL,1),(NULL,2),(1,3),(1,4),(2,5)",
                "",
            ),
            ("SELECT DISTINCT a FROM n", "NULL | 1 | 2"),
            ("SELECT ALL a FROM n", "NULL | NULL | 1 | 1 | 2"),
            ("SELECT a FROM n", "NULL | NULL | 1 | 1 | 2"),
            (
                "SELECT DISTINCT a, NULL FROM n",
                "NULL,NULL | 1,NULL | 2,NULL",
            ),
            ("SELECT DISTINCT a, a FROM n", "NULL,NULL | 1,1 | 2,2"),
            (
                "SELECT DISTINCT a, b FROM n",
                "NULL,1 | NULL,2 | 1,3 | 1,4 | 2,5",
            ),
            ("SELECT DISTINCT 5 FROM n", "5"),
            ("SELECT DISTINCT a FROM n WHERE a IS NOT NULL", "1 | 2"),
            ("SELECT distinct n.a FROM n, t", "NULL | 1 | 2"),
            // An integer and a real number with the same value: the first row stays.
            (
                "SELECT DISTINCT CASE WHEN b = 3 THEN a ELSE CAST(a AS REAL) END FROM n",
                "NULL | 1 | 2.0",
            ),
            (
                "SELECT DISTINCT CASE WHEN b = 4 THEN a ELSE CAST(a AS REAL) END FROM n",
                "NULL | 1.0 | 2.0",
            ),
            // The negative zero is the value 0.
            (
                "SELECT DISTINCT CASE WHEN b = 3 THEN 0 ELSE 0 * - CAST(1 AS REAL) END FROM n",
                "-0.0",
            ),
            (
                "SELECT DISTINCT CASE WHEN b = 1 THEN 0 ELSE 0 * - CAST(1 AS REAL) END FROM n",
                "0",
            ),
            (
                "SELECT DISTINCT CAST(a AS REAL) / 2 FROM n",
                "NULL | 0.5 | 1.0",
            ),
            // The values compare by their exact numbers.
            ("CREATE TABLE g(a INTEGER, b INTEGER)", ""),
            (
                "INSERT INTO g VALUES(9007199254740993,1),(9007199254740993,2),\
                 (9007199254740992,3)",
                "",
            ),
            (
                "SELECT DISTINCT CASE WHEN b = 1 THEN a ELSE CAST(a AS REAL) END FROM g",
                "9007199254740993 | 9007199254740992.0",
            ),
            (
                "SELECT DISTINCT CASE WHEN b = 3 THEN a ELSE CAST(a AS REAL) END FROM g",
                "9007199254740992.0",
            ),
        ] {
            assert_eq!(run(&mut tables, sql), want, "{sql}");
        }
    }

    #[test]
    fn aggregate_function_with_from_is_an_error() {
        // SQLite gives one row for each one up to the WHERE lines, and an error for those.
        errors(&[
            "SELECT COUNT(*) FROM t",
            "SELECT COUNT(a) FROM t",
            "SELECT SUM(a) FROM t",
            "SELECT MIN(a) FROM t",
            "SELECT MAX(a) FROM t",
            "SELECT AVG(a) FROM t",
            "SELECT count(*) FROM emp",
            "SELECT 1 + MAX(1) FROM t",
            "SELECT a, COALESCE(SUM(b), 0) FROM t",
            "SELECT CASE WHEN 1 THEN 2 ELSE COUNT(*) END FROM t",
            "SELECT COUNT(DISTINCT a) FROM t, u",
            "SELECT a FROM t WHERE COUNT(*) > 0",
            "SELECT a FROM t WHERE MAX(a) > 0",
            "SELECT a FROM t WHERE a IN (SUM(1))",
        ]);
        let mut tables = tables();
        assert_eq!(
            run(&mut tables, "SELECT Max(a) FROM t"),
            "error: the aggregate function Max is not supported in a statement with a table"
        );
        // A SELECT without FROM works as before, also after a table exists.
        // SQLite gives the row 1 for `SELECT 1 WHERE 1`.
        assert_eq!(
            run(&mut tables, "SELECT COUNT(*), MAX(3), AVG(1)"),
            "1,3,1.0"
        );
        assert_eq!(
            run(&mut tables, "SELECT a"),
            "error: unsupported syntax at Word(\"a\")"
        );
        assert_eq!(
            run(&mut tables, "SELECT 1 WHERE 1"),
            "error: unsupported syntax at Word(\"WHERE\")"
        );
        assert_eq!(
            run(&mut tables, "SELECT *"),
            "error: unsupported syntax at Star"
        );
    }

    // The comments of `Parser::column` and `Parser::in_list` have the answers of SQLite
    // 3.46.1. There the deep operand is a chain of `~`. Here it is a sum, with the same height.
    #[test]
    fn height_of_a_column() {
        let mut tables = tables();
        let too_high = "error: Expression tree is too large (maximum depth 1000)";
        // A sum of `terms` terms with `first` as the first one. Its height is `terms` when
        // `first` has height 1, and `terms + 1` when it has height 2.
        let sum = |terms: usize, first: &str| format!("{first}{}", " + 0".repeat(terms - 1));
        for (sql, works) in [
            (format!("SELECT {} FROM v", sum(1000, "d")), true),
            (format!("SELECT {} FROM v", sum(1001, "d")), false),
            (format!("SELECT {} FROM v", sum(999, "v.d")), true),
            (format!("SELECT {} FROM v", sum(1000, "v.d")), false),
            (format!("SELECT 5 FROM v WHERE {}", sum(1000, "d")), true),
            (format!("SELECT 5 FROM v WHERE {}", sum(1001, "d")), false),
            (format!("SELECT 5 FROM v WHERE {}", sum(999, "v.d")), true),
            (format!("SELECT 5 FROM v WHERE {}", sum(1000, "v.d")), false),
            // One element with a column in it is not constant, and has no level more.
            (format!("SELECT 1 IN ({}) FROM v", sum(999, "d")), true),
            (format!("SELECT 1 IN ({}) FROM v", sum(1000, "d")), false),
            (format!("SELECT 1 IN ({}) FROM v", sum(998, "v.d")), true),
            (format!("SELECT 1 IN ({}) FROM v", sum(999, "v.d")), false),
            (format!("SELECT 1 NOT IN ({}) FROM v", sum(998, "d")), true),
            (format!("SELECT 1 NOT IN ({}) FROM v", sum(999, "d")), false),
            // A constant element has one level more, also with a column on the left.
            (format!("SELECT d IN ({}) FROM v", sum(998, "1")), true),
            (format!("SELECT d IN ({}) FROM v", sum(999, "1")), false),
            (format!("SELECT d IN ({}, 2) FROM v", sum(999, "1")), true),
            (format!("SELECT d IN ({}, 2) FROM v", sum(1000, "1")), false),
        ] {
            let got = run(&mut tables, &sql);
            if works {
                assert!(!got.starts_with("error"), "{got}: {sql}");
            } else {
                assert_eq!(got, too_high, "{sql}");
            }
        }
    }

    #[test]
    fn result_column_limit_counts_the_columns_of_a_star() {
        let mut tables = tables();
        // `v` has one column.
        let stars = |count: usize| format!("SELECT {} FROM v", vec!["*"; count].join(", "));
        assert_eq!(
            run(&mut tables, &stars(MAX_COLUMNS)),
            vec!["8"; MAX_COLUMNS].join(",")
        );
        assert_eq!(
            run(&mut tables, &stars(MAX_COLUMNS + 1)),
            "error: too many columns in result set"
        );
        // `t` has two columns.
        let pairs = vec!["t.*"; MAX_COLUMNS / 2].join(", ");
        assert!(execute(&mut tables, &format!("SELECT {pairs} FROM t")).is_ok());
        assert_eq!(
            run(&mut tables, &format!("SELECT {pairs}, a FROM t")),
            "error: too many columns in result set"
        );
    }

    #[test]
    fn from_in_a_database_with_no_table_is_no_such_table() {
        // Measured on SQLite 3.46.1: `SELECT 1 FROM t` in a new database gives
        // "no such table: t". The special text of ticket #74 for this case is gone.
        let mut none = Vec::new();
        for sql in [
            "SELECT 1 FROM t",
            "SELECT * from t WHERE a = 1",
            "SELECT t.a FROM t, u",
        ] {
            assert_eq!(run(&mut none, sql), "error: no such table: t", "{sql}");
        }
        assert_eq!(run(&mut none, "CREATE TABLE u(a INTEGER)"), "");
        assert_eq!(run(&mut none, "SELECT 1 FROM t"), "error: no such table: t");
    }

    /// A database with a table `d` of 10 rows and a table `s` of 6 rows.
    fn ten_and_six() -> Vec<Table> {
        let mut tables = Vec::new();
        for sql in [
            "CREATE TABLE d(a INTEGER)",
            "CREATE TABLE s(b INTEGER)",
            "INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
            "INSERT INTO s VALUES(0),(1),(2),(3),(4),(5)",
        ] {
            assert_eq!(run(&mut tables, sql), "", "{sql}");
        }
        tables
    }

    /// The number of rows of a statement, or its error text.
    fn count(tables: &mut Vec<Table>, limits: &mut Limits, sql: &str) -> Result<usize, String> {
        match execute_one(tables, limits, sql) {
            Ok(rows) => Ok(rows.len()),
            Err(error) => Err(error.to_string()),
        }
    }

    #[test]
    fn row_combinations_are_the_product_of_the_row_counts() {
        let mut tables = ten_and_six();
        let mut limits = Limits {
            combination_limit: Some(1000),
            ..Limits::default()
        };
        // Each statement that works adds its product to the count: 10, 60, 600 and 100.
        for (sql, rows) in [
            ("SELECT a FROM d", 10),
            ("SELECT a, b FROM d, s", 60),
            // A WHERE keeps few rows, and the SELECT still reads each combination.
            ("SELECT 1 FROM d, d AS e, s WHERE 0", 0),
            ("SELECT 1 FROM d x CROSS JOIN d y WHERE x.a = y.a", 10),
            // No table, no INSERT and no CREATE TABLE adds to the count.
            ("SELECT 1, 2", 1),
            ("INSERT INTO s VALUES(6)", 0),
            ("CREATE TABLE emp(z INTEGER)", 0),
            // A table with no row makes the product 0.
            ("SELECT 1 FROM d, d, d, d, d, d, emp", 0),
        ] {
            assert_eq!(count(&mut tables, &mut limits, sql), Ok(rows), "{sql}");
        }
        // The count is 770. `s` has 7 rows now: 70 more is 840, and 10 * 7 * 7 is too many.
        assert_eq!(
            count(&mut tables, &mut limits, "SELECT 1 FROM d, s, s"),
            Err(
                "too many row combinations: this SELECT reads 490, the statements before it \
                 read 770, and the limit is 1000"
                    .to_string()
            )
        );
        // The SELECT that is an error adds nothing, so a smaller one still works. The count
        // is then 840, and 16 times 10 more make it 1000.
        assert_eq!(
            count(&mut tables, &mut limits, "SELECT 1 FROM d, s"),
            Ok(70)
        );
        for _ in 0..16 {
            assert_eq!(count(&mut tables, &mut limits, "SELECT 1 FROM d"), Ok(10));
        }
        // The count is exactly the limit. One row more is above it.
        assert_eq!(count(&mut tables, &mut limits, "SELECT 1 FROM emp"), Ok(0));
        assert_eq!(
            count(&mut tables, &mut limits, "INSERT INTO emp VALUES(1)"),
            Ok(0)
        );
        assert_eq!(
            count(&mut tables, &mut limits, "SELECT 1 FROM emp"),
            Err(
                "too many row combinations: this SELECT reads 1, the statements before it \
                 read 1000, and the limit is 1000"
                    .to_string()
            )
        );
    }

    #[test]
    fn select_above_the_combination_limit_reads_no_row() {
        let mut tables = ten_and_six();
        // 10 to the power 24 does not fit 64 bits. The SELECT ends at once with an error:
        // a SELECT that reads its rows first does not end.
        let from = vec!["d"; 24].join(", ");
        let mut limits = Limits {
            combination_limit: Some(u64::MAX - 1),
            ..Limits::default()
        };
        let error = count(&mut tables, &mut limits, &format!("SELECT 1 FROM {from}"));
        assert!(
            error
                .as_ref()
                .is_err_and(|text| text.starts_with("too many row combinations: ")),
            "{error:?}"
        );
        // The first combination has an integer overflow. The limit is the error, so the
        // SELECT did not compute that row.
        let mut limits = Limits {
            combination_limit: Some(59),
            ..Limits::default()
        };
        let sql = "SELECT 9223372036854775807 + 1 FROM d, s";
        assert_eq!(
            count(&mut tables, &mut limits, sql),
            Err(
                "too many row combinations: this SELECT reads 60, the statements before it \
                 read 0, and the limit is 59"
                    .to_string()
            )
        );
        // An error of the names comes before the limit, and with no limit the SELECT runs.
        assert_eq!(
            count(&mut tables, &mut limits, "SELECT nosuch FROM d, s"),
            Err("no such column: nosuch".to_string())
        );
        assert_eq!(
            count(&mut tables, &mut Limits::default(), sql),
            Err("integer overflow".to_string())
        );
    }

    // A finding of the review of ticket #79: the product of the tables before an empty
    // table did not fit 64 bits, and the SELECT was an error of the limit. It reads no row.
    #[test]
    fn empty_table_reads_no_row_combination_when_the_other_tables_do_not_fit() {
        let mut tables = ten_and_six();
        assert_eq!(run(&mut tables, "CREATE TABLE emp(z INTEGER)"), "");
        // 10 to the power 20 does not fit 64 bits.
        let twenty = vec!["d"; 20].join(", ");
        for limit in [0, 1000, u64::MAX] {
            let mut limits = Limits {
                combination_limit: Some(limit),
                ..Limits::default()
            };
            for sql in [
                format!("SELECT 1 FROM {twenty}, emp"),
                format!("SELECT 1 FROM emp, {twenty}"),
                format!("SELECT z FROM {twenty}, emp, {twenty} WHERE 1"),
            ] {
                assert_eq!(count(&mut tables, &mut limits, &sql), Ok(0), "{limit}");
            }
            // The SELECTs added nothing to the count: one that reads the whole limit works.
            if limit == 1000 {
                assert_eq!(
                    count(&mut tables, &mut limits, "SELECT 1 FROM d, d, d"),
                    Ok(1000)
                );
            }
        }
        // With no limit too.
        let sql = format!("SELECT 1 FROM {twenty}, emp");
        assert_eq!(count(&mut tables, &mut Limits::default(), &sql), Ok(0));
    }

    // A finding of the review of ticket #79: with the largest limit, a product that does not
    // fit 64 bits was not above the limit, and the SELECT started to read. Before the fix,
    // the first SELECT of this test does not end.
    #[test]
    fn product_that_does_not_fit_is_above_the_largest_limit() {
        let mut tables = ten_and_six();
        let mut limits = Limits {
            combination_limit: Some(u64::MAX),
            ..Limits::default()
        };
        let from = vec!["d"; 24].join(", ");
        assert_eq!(
            count(&mut tables, &mut limits, &format!("SELECT 1 FROM {from}")),
            Err("too many row combinations: this SELECT reads more than \
                 18446744073709551615, the statements before it read 0, and the limit is \
                 18446744073709551615"
                .to_string())
        );
        // It added nothing to the count, so a SELECT that fits still works.
        assert_eq!(count(&mut tables, &mut limits, "SELECT 1 FROM d"), Ok(10));
    }

    #[test]
    fn result_row_limit_stops_a_select_at_the_first_row_above_it() {
        let mut tables = ten_and_six();
        let mut limits = Limits {
            result_row_limit: Some(10),
            ..Limits::default()
        };
        let too_many = Err("the result has more than 10 rows".to_string());
        for (sql, want) in [
            ("SELECT a FROM d", Ok(10)),
            ("SELECT a, b FROM d, s", too_many.clone()),
            ("SELECT a, b FROM d, s WHERE a = b", Ok(6)),
            ("SELECT a, b FROM d, s WHERE b < 2", too_many.clone()),
            // DISTINCT counts the rows of the result, not the rows that it reads.
            ("SELECT DISTINCT a FROM d, s", Ok(10)),
            ("SELECT DISTINCT a + b FROM d, s", too_many.clone()),
            ("SELECT 1", Ok(1)),
        ] {
            assert_eq!(count(&mut tables, &mut limits, sql), want, "{sql}");
        }
        // The row 11 is the error, so the SELECT did not compute the rows after it: the
        // row 12 has `a = 1` and `b = 5`, and its sum is an integer overflow.
        let sql = "SELECT 9223372036854775797 + (a * 6 + b) FROM d, s";
        assert_eq!(count(&mut tables, &mut limits, sql), too_many);
        assert_eq!(
            count(&mut tables, &mut Limits::default(), sql),
            Err("integer overflow".to_string())
        );
        let mut none = Limits {
            result_row_limit: Some(0),
            ..Limits::default()
        };
        let no_rows = Err("the result has more than 0 rows".to_string());
        assert_eq!(count(&mut tables, &mut none, "SELECT 1"), no_rows);
        assert_eq!(count(&mut tables, &mut none, "SELECT a FROM d"), no_rows);
        assert_eq!(
            count(&mut tables, &mut none, "SELECT a FROM d WHERE 0"),
            Ok(0)
        );
    }

    #[test]
    fn records_of_the_select_test_file() {
        // The tables of `tests/slt/random/select/slt_good_0.test` and its records at the
        // lines 84, 2138, 2701, 4626, 7647, 8299 and 14110. The values are those of the
        // file. The file sorts them, and here they are in the order of the rows.
        let mut tables = Vec::new();
        for sql in [
            "CREATE TABLE tab0(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
            "CREATE TABLE tab1(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
            "CREATE TABLE tab2(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
            "INSERT INTO tab0 VALUES(89,91,82)",
            "INSERT INTO tab0 VALUES(35,97,1)",
            "INSERT INTO tab0 VALUES(24,86,33)",
            "INSERT INTO tab1 VALUES(64,10,57)",
            "INSERT INTO tab1 VALUES(3,26,54)",
            "INSERT INTO tab1 VALUES(80,13,96)",
            "INSERT INTO tab2 VALUES(7,31,27)",
            "INSERT INTO tab2 VALUES(79,17,38)",
            "INSERT INTO tab2 VALUES(78,59,26)",
        ] {
            assert_eq!(run(&mut tables, sql), "", "{sql}");
        }
        for (sql, want) in [
            (
                "SELECT - col2 / - col0 - + 69 AS col0 FROM tab1 AS cor0",
                "-69 | -51 | -68",
            ),
            ("SELECT 21 * col0 + 85 FROM tab1", "1429 | 148 | 1765"),
            (
                "SELECT DISTINCT col0 * tab1.col0 FROM tab1",
                "4096 | 9 | 6400",
            ),
            (
                "SELECT DISTINCT ( + 52 ) * + cor0.col0 AS col2 FROM tab0, tab1 AS cor0",
                "3328 | 156 | 4160",
            ),
            ("SELECT * FROM tab1 WHERE NULL NOT IN ( col0 * col0 )", ""),
            (
                "SELECT - col0 FROM tab0 WHERE - col2 < col2 / col0",
                "-89 | -35 | -24",
            ),
            (
                "SELECT ALL col0 * - col1 + + col2 - + col1 * + col1 FROM tab0 WHERE - col0 <> \
                 col0 + + col2",
                "-16298 | -12803 | -9427",
            ),
        ] {
            assert_eq!(run(&mut tables, sql), want, "{sql}");
        }
    }
}
