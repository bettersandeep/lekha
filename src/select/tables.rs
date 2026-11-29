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
mod tests;
