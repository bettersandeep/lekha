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

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use super::aggregate;
use super::changes::{Changes, Failed};
use super::compute;
use super::conflict::{self, Rule};
use super::defaults::{ColumnDefault, Now};
use super::group::Grouping;
use super::index::{self, Index, NewKeys};
use super::limit::{Cut, Limit};
use super::order::{self, Order, Top};
use super::scan::{self, Read};
use super::subquery;
use super::transaction::{Transaction, Undo};
use super::tree::Tree;
use super::value::{Cell, Num, text_in_expression};
use super::work::{Work, row_keys, unique_indexes, units};
use super::{Compute, Expr, Id, Limits, MAX_COLUMNS, Parser, Start, is_keyword};
use crate::lexer::{Token, string_text};
use crate::{Error, Value};

/// The type of a column. `VARCHAR(<n>)` is `Text`: SQLite does not use the `<n>`.
/// Measurements: `docs/sqlite-measurements.md`, section `store`.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Type {
    Integer,
    Float,
    Text,
}

/// One table of a database. Only the tests copy a table: a transaction keeps an undo log of
/// the changes, in the module `transaction`.
#[cfg_attr(test, derive(Clone, PartialEq))]
pub struct Table {
    pub(super) name: String,
    /// The names of the columns.
    pub(super) columns: Vec<String>,
    /// The type of each column.
    pub(super) types: Vec<Type>,
    /// The index of the `INTEGER PRIMARY KEY` column, when the table has one.
    pub(super) primary_key: Option<usize>,
    /// The `DEFAULT` of each column: the module `defaults`.
    pub(super) defaults: Vec<ColumnDefault>,
    /// The value of the primary key of each row, with the place of the row in `rows`, so a
    /// new row is checked with one lookup.
    pub(super) keys: HashMap<i64, usize>,
    /// The rows in the order of their inserts.
    pub(super) rows: Vec<Vec<Cell>>,
    /// The indexes of the table, in the order of their `CREATE INDEX`.
    pub(super) indexes: Vec<Index>,
    /// For each index of `indexes`, in the same order: true for an index of one column with
    /// `DESC`, false for one with no `DESC`, and `None` for an index of more columns, or one
    /// whose direction is not known. The order of the rows of the module `scan` reads it.
    pub(super) descending: Vec<Option<bool>>,
    /// For each index of `indexes`, in the same order: the place in `rows` of the row of each
    /// key of a unique index, and no key for an index that is not unique. The module
    /// `conflict` finds the row that a new row clashes with by one lookup here.
    pub(super) places: Vec<Places>,
    /// For each index of `indexes`, in the same order: the places in `rows` of the rows with
    /// each value of the first column of the index, with no entry for NULL. The module `scan`
    /// finds the rows of `<column> = <constant>` with one lookup here (`scan::lookup`).
    pub(super) firsts: Vec<Firsts>,
}

/// The place in `Table::rows` of the row of each key of a unique index.
pub(super) type Places = HashMap<Vec<Key>, usize>;

/// The places in `Table::rows` of the rows with each value of the first column of an index.
pub(super) type Firsts = HashMap<Key, BTreeSet<usize>>;

impl Table {
    /// Adds the primary key value and the places of the row at `place` to `keys`, `places`
    /// and `firsts`. The sets of the unique indexes are not changed here.
    pub(super) fn place_row(&mut self, place: usize) {
        let Table {
            rows,
            keys,
            indexes,
            places,
            firsts,
            primary_key,
            ..
        } = self;
        let Some(row) = rows.get(place) else {
            return;
        };
        if let Some(column) = primary_key
            && let Some(Cell::Int(value)) = row.get(*column)
        {
            keys.insert(*value, place);
        }
        for (index, places) in indexes.iter().zip(places.iter_mut()) {
            if index.is_unique()
                && let Some(entry) = conflict::entry(row, index.columns())
            {
                places.insert(entry, place);
            }
        }
        for (index, firsts) in indexes.iter().zip(firsts.iter_mut()) {
            if let Some(value) = first_value(row, index) {
                firsts.entry(key(value)).or_default().insert(place);
            }
        }
    }

    /// Removes the primary key value and the places of the row at `place` from `keys`,
    /// `places` and `firsts`, when they are the ones of that place.
    pub(super) fn unplace_row(&mut self, place: usize) {
        let Table {
            rows,
            keys,
            indexes,
            places,
            firsts,
            primary_key,
            ..
        } = self;
        let Some(row) = rows.get(place) else {
            return;
        };
        if let Some(column) = primary_key
            && let Some(Cell::Int(value)) = row.get(*column)
            && keys.get(value) == Some(&place)
        {
            keys.remove(value);
        }
        for (index, places) in indexes.iter().zip(places.iter_mut()) {
            if index.is_unique()
                && let Some(entry) = conflict::entry(row, index.columns())
                && places.get(&entry) == Some(&place)
            {
                places.remove(&entry);
            }
        }
        for (index, firsts) in indexes.iter().zip(firsts.iter_mut()) {
            let Some(value) = first_value(row, index) else {
                continue;
            };
            let value = key(value);
            if let Some(set) = firsts.get_mut(&value) {
                set.remove(&place);
                if set.is_empty() {
                    firsts.remove(&value);
                }
            }
        }
    }

    /// Makes `keys`, `places` and `firsts` again from the rows: after a change that moved rows
    /// to other places, a `DELETE` or a change of the list of the indexes. Its work follows the
    /// number of rows, as the work of such a change does.
    pub(super) fn replace_places(&mut self) {
        conflict::count_moved(self.rows.len());
        self.keys = HashMap::with_capacity(self.keys.len());
        self.places = self.indexes.iter().map(|_| HashMap::new()).collect();
        self.firsts = self.indexes.iter().map(|_| HashMap::new()).collect();
        for place in 0..self.rows.len() {
            self.place_row(place);
        }
    }
}

/// The value of the row in the first column of the index, when it is not NULL: a NULL is equal
/// to no value, so `<column> = <constant>` never finds it.
fn first_value<'r>(row: &'r [Cell], index: &Index) -> Option<&'r Cell> {
    let column = index.columns().first()?;
    row.get(*column)
        .filter(|value| !matches!(value, Cell::Null))
}

/// One table of a `FROM`.
#[derive(Clone, Copy)]
pub(super) struct Source<'a> {
    /// The name that an expression has for this table: the alias, or the table name when
    /// there is no alias.
    name: &'a str,
    columns: &'a [String],
    /// The index of the first column of this table in the row of all tables.
    first: usize,
}

impl<'a> Source<'a> {
    /// A table as the first table of a statement, with its alias as its name when it has one:
    /// the table of an `UPDATE` or a `DELETE`.
    pub(super) fn named(table: &'a Table, alias: Option<&'a str>) -> Self {
        Source {
            name: alias.unwrap_or(&table.name),
            columns: &table.columns,
            first: 0,
        }
    }

    /// The name that an expression has for this table.
    pub(super) fn name(&self) -> &'a str {
        self.name
    }
}

/// One item of the result columns of a `SELECT` with `FROM`.
pub(super) enum Item {
    /// `*` or `<table>.*`: the indexes of the columns in the row of all tables.
    Columns(Vec<usize>),
    /// An expression: its place in the tree of the parser.
    Expr(Id),
}

/// A value of a row combination that is no item: a term of a `GROUP BY` or of an `ORDER BY`.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Slot {
    /// A column: its index in the row of all tables. Its value can be a text.
    Column(usize),
    /// Each other expression: its place in the tree of the parser.
    Expr(Id),
}

impl Slot {
    /// The slot of the expression `id`. Parentheses are not in the tree, so `(x)` is a column.
    pub(super) fn of(tree: &super::Tree<'_>, id: Id) -> Slot {
        match tree.get(id) {
            Expr::Start(Start::Column { index, .. }) => Slot::Column(*index),
            _ => Slot::Expr(id),
        }
    }

    /// True when the two slots are the same column or the same expression: `Tree::same`.
    pub(super) fn same(self, other: Slot, tree: &super::Tree<'_>) -> bool {
        match (self, other) {
            (Slot::Column(column), Slot::Column(other)) => column == other,
            (Slot::Expr(id), Slot::Expr(other)) => tree.same(id, other),
            _ => false,
        }
    }

    /// The value of the slot for the row of `compute`.
    pub(super) fn cell(self, compute: &mut Compute<'_, '_>) -> Result<Cell, Error> {
        match self {
            Slot::Column(column) => match compute.row.get(column) {
                Some(cell) => Ok(cell.clone()),
                None => Err(Error(format!("the row has no column {column}"))),
            },
            Slot::Expr(id) => Ok(Cell::of(compute.needed(id)?)),
        }
    }
}

/// One result column of a `SELECT`, for the terms of its `GROUP BY` and `ORDER BY`.
pub(super) struct Output<'a> {
    /// The name that a term finds the column by: its alias, and the name of a column of a
    /// `*`. A column and each other expression with no alias have no such name in SQLite.
    name: Option<&'a str>,
    pub(super) slot: Slot,
}

impl<'a> Output<'a> {
    /// The index of the first result column with the name `name`. Names are case-insensitive.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod order`.
    pub(super) fn named(outputs: &[Output<'a>], name: &str) -> Option<usize> {
        outputs
            .iter()
            .position(|output| output.name.is_some_and(|n| n.eq_ignore_ascii_case(name)))
    }

    /// The result columns of a `SELECT` without `FROM`: each item with its alias.
    pub(super) fn of_items(items: &[Id], names: Vec<Option<&'a str>>) -> Vec<Output<'a>> {
        let slots = items.iter().map(|id| Slot::Expr(*id));
        names
            .into_iter()
            .zip(slots)
            .map(|(name, slot)| Output { name, slot })
            .collect()
    }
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
pub(super) fn resolve(
    sources: &[Source<'_>],
    table: Option<&str>,
    column: &str,
) -> Result<usize, Error> {
    lookup(sources, table, column)?.ok_or_else(|| match table {
        Some(table) => Error(format!("no such column: {table}.{column}")),
        None => Error(format!("no such column: {column}")),
    })
}

/// The work of `resolve`. It gives `None` for a name that matches no column: in a subquery,
/// such a name can be a column of the query around it.
pub(super) fn lookup(
    sources: &[Source<'_>],
    table: Option<&str>,
    column: &str,
) -> Result<Option<usize>, Error> {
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
    Ok(found)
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

/// The name of the column with the index `index` of the row of all tables.
fn column_name<'a>(sources: &[Source<'a>], index: usize) -> Option<&'a str> {
    let source = sources.iter().rev().find(|source| source.first <= index)?;
    let name = source.columns.get(index - source.first)?;
    Some(name.as_str())
}

/// The value of a row for `DISTINCT`. Two values are the same value when their keys are equal.
/// Section 2.5 of https://www.sqlite.org/lang_select.html: "For the purposes of detecting
/// duplicate rows, two NULL values are considered to be equal."
/// The values compare by their exact numbers, as `=` does, so a real number that is exactly
/// an integer has the key of that integer. Only a unique index makes the key of a text.
/// Measurements: `docs/sqlite-measurements.md`, section `Key`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Null,
    Integer(i64),
    /// The bits of a real number that is not exactly an integer.
    Real(u64),
    Text(Arc<str>),
}

pub(super) fn key(value: &Cell) -> Key {
    /// 2 to the power 63. A whole real number below it and not below its negative is exactly
    /// one integer, so the cast is exact.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    match value {
        Cell::Null => Key::Null,
        Cell::Int(integer) => Key::Integer(*integer),
        Cell::Real(real) if real.fract() == 0.0 && (-LIMIT..LIMIT).contains(real) => {
            Key::Integer(*real as i64)
        }
        Cell::Real(real) => Key::Real(real.to_bits()),
        Cell::Text(text) => Key::Text(Arc::clone(text)),
    }
}

/// One value of a list of the `VALUES` of an `INSERT`.
pub(super) enum Entry<'a> {
    /// An expression: its place in the tree of the parser.
    Expr(Id),
    /// A string literal that is the whole value: the text between its two outer `'`.
    Text(&'a str),
}

impl<'a> Parser<'a> {
    /// A name that is not a keyword of SQLite: the name of a table, of a column or an alias.
    /// SQLite accepts some keywords as a name. No keyword is a name here.
    pub(super) fn name(&mut self) -> Result<&'a str, Error> {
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
        match lookup(&self.sources, table, column) {
            Ok(Some(index)) => self.start(Start::Column {
                index,
                with_table: table.is_some(),
            }),
            // In a subquery, the name can be a column of the query around it.
            Ok(None) => self.outer_column(table, column),
            Err(error) => self.stop(Vec::new(), error),
        }
    }

    /// `<table> [[AS] <alias>] {(, | CROSS JOIN) <table> [[AS] <alias>]}`.
    /// The parser is after `FROM`. Fills `sources` and returns the tables in their order.
    /// Section 2.1 of https://www.sqlite.org/lang_select.html: a comma and `CROSS JOIN` give
    /// the cartesian product. Each other join, `ON`, `USING`, a schema name and a subquery are
    /// errors here: this function does not read that token, and the caller gives the error.
    /// The columns of the tables come after the columns of the sources that are there: the
    /// table of an `UPDATE` with `FROM`.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::table_list`.
    pub(super) fn table_list(&mut self, tables: &'a [Table]) -> Result<Vec<&'a Table>, Error> {
        let mut picked = Vec::new();
        let mut first = self
            .sources
            .last()
            .map_or(0, |source| source.first + source.columns.len());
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
    /// Also gives the result columns: one `Output` for each value of a result row.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::items`.
    fn items(&mut self, end: usize) -> Result<(Vec<Item>, Vec<Output<'a>>), Error> {
        let mut items = Vec::new();
        let mut outputs = Vec::new();
        loop {
            let is_star = |token: Option<&Token<'_>>| token == Some(&Token::Star);
            let table = if is_star(self.tokens.get(self.pos)) {
                self.pos += 1;
                Some(None)
            } else if self.tokens.get(self.pos + 1) == Some(&Token::Dot)
                && is_star(self.tokens.get(self.pos + 2))
            {
                let table = self.name()?;
                self.pos += 2;
                Some(Some(table))
            } else {
                None
            };
            if let Some(table) = table {
                let columns = star(&self.sources, table)?;
                for column in &columns {
                    outputs.push(Output {
                        name: column_name(&self.sources, *column),
                        slot: Slot::Column(*column),
                    });
                }
                items.push(Item::Columns(columns));
            } else {
                // An item that is only a column is a copy of its value, so it can be a text.
                // Parentheses are not in the tree, so `(x)` is such an item too.
                // An item can have aggregate functions: the module `aggregate` has them.
                let id = self.checked(false)?;
                let slot = Slot::of(&self.tree, id);
                items.push(match slot {
                    Slot::Column(index) => Item::Columns(vec![index]),
                    Slot::Expr(id) => Item::Expr(id),
                });
                // The alias has no effect on the values of the result.
                let has_as = self.keyword("AS");
                let name = match self.peek() {
                    Some(Token::Word(word)) if !is_keyword(word) => {
                        self.pos += 1;
                        Some(word)
                    }
                    _ if has_as => return Err(self.unexpected()),
                    _ => None,
                };
                outputs.push(Output { name, slot });
            }
            if outputs.len() > MAX_COLUMNS {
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
        Ok((items, outputs))
    }

    /// `( <expr> {, <expr>} ) {, ( <expr> {, <expr>} )}`, to the end of the statement.
    /// The parser is after `VALUES`. Adds one list to `lists` for each `(`, with the trees
    /// of its values, and computes no value. `columns` is the number of values of a list.
    /// At an error, `lists` has each value that the parser read before it.
    /// A string literal is a value only when it is the whole value. In an expression it is
    /// the error of `Parser::unary`.
    fn value_lists(
        &mut self,
        table: &str,
        columns: usize,
        lists: &mut Vec<Vec<Entry<'a>>>,
    ) -> Result<(), Error> {
        self.counted_lists(lists, &mut |values| {
            if values == columns {
                return Ok(());
            }
            Err(Error(format!(
                "table {table} has {columns} columns but {values} values were supplied"
            )))
        })
    }

    /// The work of `value_lists`. `counted` gets the number of values of each list at its
    /// `)`, and its error stops the parser there.
    fn counted_lists(
        &mut self,
        lists: &mut Vec<Vec<Entry<'a>>>,
        counted: &mut dyn FnMut(usize) -> Result<(), Error>,
    ) -> Result<(), Error> {
        loop {
            if self.peek() != Some(Token::LeftParen) {
                return Err(self.unexpected());
            }
            self.pos += 1;
            lists.push(Vec::new());
            let mut values = 0;
            loop {
                let after = self.tokens.get(self.pos + 1);
                let entry = match self.peek() {
                    Some(Token::Text(raw))
                        if matches!(after, Some(Token::Comma | Token::RightParen)) =>
                    {
                        self.pos += 1;
                        Entry::Text(raw)
                    }
                    _ => Entry::Expr(self.checked(true)?),
                };
                if let Some(list) = lists.last_mut() {
                    list.push(entry);
                }
                values += 1;
                match self.peek() {
                    Some(Token::Comma) => self.pos += 1,
                    Some(Token::RightParen) => break,
                    _ => return Err(self.unexpected()),
                }
            }
            self.pos += 1;
            counted(values)?;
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

impl<'a> Parser<'a> {
    /// The rows of the lists of a `VALUES`, one value for each entry.
    /// A value has no column in it, so it is computed with no row. The error is the first
    /// value of the statement that the engine did not compute: `Deferred::computed` has it.
    /// `changes` is the count of `changes()` of before the statement, and `work` the work
    /// limit, which counts the operators of the values.
    pub(super) fn computed(
        &self,
        lists: &[Vec<Entry<'a>>],
        changes: Changes,
        work: &Work,
    ) -> Result<Vec<Vec<Cell>>, Error> {
        lists
            .iter()
            .map(|list| self.computed_list(list, changes, work))
            .collect()
    }

    /// The values of one list of a `VALUES`, as `computed` gives them. A statement with a
    /// conflict rule computes its rows one at a time, as SQLite does. A list after the work
    /// limit is the error of that limit.
    pub(super) fn computed_list(
        &self,
        list: &[Entry<'a>],
        changes: Changes,
        work: &Work,
    ) -> Result<Vec<Cell>, Error> {
        work.check()?;
        let mut row = Vec::with_capacity(list.len());
        for entry in list {
            row.push(match entry {
                Entry::Text(raw) => Cell::Text(Arc::from(string_text(raw))),
                Entry::Expr(id) => {
                    let mut compute = Compute::new(&self.tree);
                    compute.changes = changes;
                    compute.work = Some(work);
                    let value = compute.value(*id);
                    if let Some(error) = compute.deferred.first() {
                        return Err(error);
                    }
                    Cell::of(value)
                }
            });
        }
        Ok(row)
    }

    /// The type of a column: `INTEGER`, `FLOAT`, `TEXT` or `VARCHAR ( <n> )`.
    /// Each other type name and no type name are errors here. SQLite accepts them.
    /// Measurements: `docs/sqlite-measurements.md`, section `create`.
    fn column_type(&mut self) -> Result<Type, Error> {
        if self.keyword("INTEGER") {
            Ok(Type::Integer)
        } else if self.keyword("FLOAT") {
            Ok(Type::Float)
        } else if self.keyword("TEXT") {
            Ok(Type::Text)
        } else if self.keyword("VARCHAR") {
            // `( <n> )` with `<n>` an integer literal. The parser stops at the first token
            // that is another one.
            for expected in 0..3 {
                let right = matches!(
                    (expected, self.peek()),
                    (0, Some(Token::LeftParen))
                        | (1, Some(Token::Integer(_)))
                        | (2, Some(Token::RightParen))
                );
                if !right {
                    return Err(self.unexpected());
                }
                self.pos += 1;
            }
            Ok(Type::Text)
        } else {
            Err(self.unexpected())
        }
    }
}

/// The error of SQLite for a row that has the values of another row in `columns`: the
/// primary key column, or the columns of a unique index.
/// Measurements: `docs/sqlite-measurements.md`, section `add_rows`.
pub(super) fn unique_failed(table: &Table, columns: &[usize]) -> Error {
    let names: Vec<String> = columns
        .iter()
        .map(|column| format!("{}.{}", table.name, table.columns[*column]))
        .collect();
    Error(format!("UNIQUE constraint failed: {}", names.join(", ")))
}

/// The value that a column of the type `ty` stores for `value`, as SQLite stores it.
/// `primary` is true for the `INTEGER PRIMARY KEY` column. A text in an `INTEGER` or `FLOAT`
/// column, a number in a `TEXT` column, and a NULL or a real number in the primary key
/// column are errors here. SQLite stores a value for each of them but one.
/// Measurements: `docs/sqlite-measurements.md`, section `store`.
pub(super) fn store(ty: Type, primary: bool, value: Cell) -> Result<Cell, Error> {
    /// 2 to the power 63. A whole real number between its negative and it is one integer.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    let unsupported = |what: &str| Err(Error(format!("{what} is not supported")));
    match (ty, value) {
        (_, Cell::Null) if primary => unsupported("NULL in an INTEGER PRIMARY KEY column"),
        (_, Cell::Real(_)) if primary => {
            unsupported("a real number in an INTEGER PRIMARY KEY column")
        }
        (_, Cell::Null) => Ok(Cell::Null),
        (Type::Integer, Cell::Int(integer)) => Ok(Cell::Int(integer)),
        (Type::Integer, Cell::Real(real))
            if real.fract() == 0.0 && real > -LIMIT && real < LIMIT =>
        {
            Ok(Cell::Int(real as i64))
        }
        (Type::Integer | Type::Float, Cell::Real(real)) => Ok(Cell::Real(real)),
        (Type::Float, Cell::Int(integer)) => Ok(Cell::Real(integer as f64)),
        (Type::Text, Cell::Text(text)) => Ok(Cell::Text(text)),
        (Type::Integer | Type::Float, Cell::Text(_)) => {
            unsupported("text in a column of the type INTEGER or FLOAT")
        }
        (Type::Text, Cell::Int(_) | Cell::Real(_)) => {
            unsupported("a number in a column of the type TEXT or VARCHAR")
        }
    }
}

/// Adds `rows`, each with one value for each column, to the table at the place `at`, and
/// gives their number. When one row is an error, the table gets no row: the rule `ABORT` of
/// the module `conflict`. The primary key is checked before `NewKeys::check`, with one lookup
/// in `Table::keys`. A constraint error sets the count of `changes()` to 0, as in SQLite.
/// The work of the rows is charged before the first check: for each row one unit, its
/// lookups and its keys, and in an open transaction the undo entry (`add_units`).
/// Measurements: `docs/sqlite-measurements.md`, sections `add_rows` and `mod changes`.
pub(super) fn add_rows(
    table: &mut Table,
    at: usize,
    rows: Vec<Vec<Cell>>,
    work: &Work,
    transaction: &mut Transaction,
) -> Result<usize, Failed> {
    work.charge(add_units(table, rows.len(), transaction))?;
    let mut stored_rows = Vec::with_capacity(rows.len());
    // The primary key values and the index keys of the rows of this statement.
    let mut keys = HashSet::new();
    let mut index_keys = NewKeys::of(table);
    for row in rows {
        let row = stored(table, row)?;
        if let Some(column) = table.primary_key
            && let Cell::Int(key) = row[column]
            && (table.keys.contains_key(&key) || !keys.insert(key))
        {
            let error = unique_failed(table, &[column]);
            return Err(Failed::constraint(error, 0, false));
        }
        if let Err(error) = index_keys.check(table, &row) {
            return Err(Failed::constraint(error, 0, false));
        }
        stored_rows.push(row);
    }
    // Each row of the statement is right, so the statement adds all of them. The undo entry
    // holds no key: its undo takes the keys from the rows that it removes.
    let count = stored_rows.len();
    if !stored_rows.is_empty() {
        transaction.record(Undo::Insert {
            table: at,
            rows: table.rows.len(),
        });
    }
    index_keys.commit(table);
    let first = table.rows.len();
    table.rows.append(&mut stored_rows);
    for place in first..table.rows.len() {
        table.place_row(place);
    }
    Ok(count)
}

/// The units of the work limit of `add_rows` for `rows` new rows of `table`: for each row one
/// unit, the lookup of its primary key value and of its key in each unique index, and its keys
/// (`row_keys`). In an open transaction, the `Undo::Insert` of the rows: its undo removes each
/// row with its keys.
fn add_units(table: &Table, rows: usize, transaction: &Transaction) -> u64 {
    if rows == 0 {
        return 0;
    }
    let lookups = u64::from(table.primary_key.is_some()) + units(unique_indexes(table));
    let each = 1 + lookups + row_keys(table);
    let undo = transaction.entry_units(units(rows).saturating_mul(1 + row_keys(table)));
    units(rows).saturating_mul(each).saturating_add(undo)
}

/// The values that the columns of `table` store for `row`, which has one value for each
/// column in their order: `store` for each one.
pub(super) fn stored(table: &Table, row: Vec<Cell>) -> Result<Vec<Cell>, Error> {
    row.into_iter()
        .enumerate()
        .map(|(column, value)| {
            let Some(ty) = table.types.get(column) else {
                let error = format!("the row has more values than {} has columns", table.name);
                return Err(Error(error));
            };
            store(*ty, table.primary_key == Some(column), value)
        })
        .collect()
}

/// Runs `CREATE TABLE <name> ( <column> <type> [PRIMARY KEY] {DEFAULT <default>} {, ...} )`,
/// with `PRIMARY KEY` and `DEFAULT` in each order after the type.
/// `Parser::column_type` has the types. `PRIMARY KEY` is for one `INTEGER` column at most.
/// Each other form of https://www.sqlite.org/lang_createtable.html is an error here, also
/// where SQLite makes a table. A table name that exists, a column name two times and a
/// table name that starts with `sqlite_` are errors, as in SQLite.
/// In an open transaction its undo entry is two units of the work limit.
/// Measurements: `docs/sqlite-measurements.md`, section `create`.
pub(super) fn create(
    tables: &mut Vec<Table>,
    work: &Work,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<(), Error> {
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
    let mut types = Vec::new();
    let mut defaults = Vec::new();
    let mut primary_key = None;
    loop {
        let column = parser.name()?;
        let ty = parser.column_type()?;
        // `PRIMARY KEY` and `DEFAULT` in each order. Of two `DEFAULT`s the last one counts,
        // as in SQLite. `Parser::column_default` has the forms of a default.
        let mut primary = false;
        let mut default = ColumnDefault::Value(Cell::Null);
        loop {
            if !primary && parser.keyword("PRIMARY") {
                if !parser.keyword("KEY") {
                    return Err(parser.unexpected());
                }
                primary = true;
            } else if parser.keyword("DEFAULT") {
                default = parser.column_default(work)?;
            } else {
                break;
            }
        }
        if columns.iter().any(|c| c.eq_ignore_ascii_case(column)) {
            return Err(Error(format!("duplicate column name: {column}")));
        }
        if primary {
            // SQLite makes a table for a primary key of another type. Its rules for the
            // values of such a column are not built.
            if ty != Type::Integer {
                return Err(Error(
                    "PRIMARY KEY on a column that is not INTEGER is not supported".to_string(),
                ));
            }
            if primary_key.is_some() {
                return Err(Error(format!(
                    "table \"{name}\" has more than one primary key"
                )));
            }
            primary_key = Some(columns.len());
        }
        columns.push(column.to_string());
        types.push(ty);
        defaults.push(default);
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
    if index::find(tables, name).is_some() {
        return Err(Error(format!("there is already an index named {name}")));
    }
    work.charge(transaction.entry_units(0))?;
    tables.push(Table {
        name: name.to_string(),
        columns,
        types,
        primary_key,
        defaults,
        keys: HashMap::new(),
        rows: Vec::new(),
        indexes: Vec::new(),
        descending: Vec::new(),
        places: Vec::new(),
        firsts: Vec::new(),
    });
    transaction.record(Undo::CreateTable);
    Ok(())
}

/// The columns of the list of an `INSERT`, as indexes of the columns of the table.
/// The parser is at the `(`. A name that is no column of the table is the error of SQLite.
/// Measurements: `docs/sqlite-measurements.md`, section `insert`.
fn insert_columns(parser: &mut Parser<'_>, table: &Table) -> Result<Vec<usize>, Error> {
    parser.pos += 1;
    let mut targets = Vec::new();
    loop {
        let column = parser.name()?;
        let found = table
            .columns
            .iter()
            .position(|name| name.eq_ignore_ascii_case(column));
        let Some(found) = found else {
            return Err(Error(format!(
                "table {} has no column named {column}",
                table.name
            )));
        };
        targets.push(found);
        match parser.peek() {
            Some(Token::Comma) => parser.pos += 1,
            Some(Token::RightParen) => break,
            _ => return Err(parser.unexpected()),
        }
    }
    parser.pos += 1;
    Ok(targets)
}

/// Where a column of a new row gets its value: the value at this place of a row of the
/// statement, or the default of the column.
enum Fill {
    Value(usize),
    Default(Cell),
}

/// The rows of an `INSERT` as the parser read them.
enum Values<'a> {
    /// The lists of a `VALUES`. Their values are computed after the parse.
    Lists(Vec<Vec<Entry<'a>>>),
    /// A `SELECT`: the rest of the tokens. It runs after the parse.
    Select,
    /// `DEFAULT VALUES`: one row with no value.
    Defaults,
}

/// The rows of an `INSERT` after the parse: lists whose values are not computed yet, or rows.
enum Pending<'a> {
    Lists(Vec<Vec<Entry<'a>>>),
    Cells(Vec<Vec<Cell>>),
}

/// The row of the table for a row of the statement: one value for each column.
fn filled(fills: &[Fill], row: &[Cell]) -> Result<Vec<Cell>, Error> {
    fills
        .iter()
        .map(|fill| match fill {
            Fill::Value(at) => row
                .get(*at)
                .cloned()
                .ok_or_else(|| Error(format!("the row has no value {at}"))),
            Fill::Default(cell) => Ok(cell.clone()),
        })
        .collect()
}

/// The error for the rows `rows` of a `SELECT` whose order the engine does not know, when the
/// rows that the `INSERT` with the rule `rule` keeps can depend on that order, and `None` when
/// they cannot. `rows` are the rows of the table, with the values that the columns store.
/// With `FAIL` a row that clashes stops the statement and keeps the rows before it, and with
/// `IGNORE` and `REPLACE` of two new rows that clash the first or the last one stays. A clash
/// of a new row with a row of the table alone is the same in each order with `IGNORE` and
/// `REPLACE`, and so is a clash of two new rows with the same value in each column: the row
/// that stays is the same. `ABORT` and `ROLLBACK` keep all rows or none.
/// Measurements: `docs/sqlite-measurements.md`, section `insert_order_known`.
fn order_counts(table: &Table, rule: Option<Rule>, rows: &[Vec<Cell>]) -> Option<Error> {
    let with_table = match rule {
        None | Some(Rule::Abort | Rule::Rollback) => return None,
        Some(Rule::Fail) => true,
        Some(Rule::Ignore | Rule::Replace) => false,
    };
    // The primary key, and then each unique index with its map of the keys of the table.
    let mut constraints: Vec<(Vec<usize>, Option<&Places>)> = Vec::new();
    constraints.extend(table.primary_key.map(|column| (vec![column], None)));
    for (index, places) in table.indexes.iter().zip(&table.places) {
        if index.is_unique() {
            constraints.push((index.columns().to_vec(), Some(places)));
        }
    }
    let same = |left: &[Cell], right: &[Cell]| {
        left.len() == right.len() && left.iter().zip(right).all(|(l, r)| l.identical(r))
    };
    for (columns, places) in constraints {
        // The first row of each key.
        let mut seen: HashMap<Vec<Key>, &[Cell]> = HashMap::new();
        for row in rows {
            let Some(entry) = conflict::entry(row, &columns) else {
                continue;
            };
            let in_table = match (places, entry.as_slice()) {
                (Some(places), _) => places.contains_key(&entry),
                (None, [Key::Integer(value)]) => table.keys.contains_key(value),
                (None, _) => false,
            };
            let clash = match seen.get(&entry) {
                None => {
                    seen.insert(entry, row);
                    false
                }
                Some(first) => with_table || !same(first, row),
            };
            if (with_table && in_table) || clash {
                return Some(Error(
                    "an INSERT of the rows of a SELECT in an order that is not known, where two \
                     rows can clash, is not supported"
                        .to_string(),
                ));
            }
        }
    }
    None
}

/// Runs `(INSERT [OR <rule>] | REPLACE) INTO <name> [AS <alias>] [( <column> {, <column>} )]
/// (VALUES <lists> | <select> | DEFAULT VALUES)` and gives the number of rows that it added.
/// A column that the list does not name gets its default. With no rule, and with `ABORT`,
/// `add_rows` adds all rows or none, and each other rule goes to the module `conflict`.
/// Each other form of https://www.sqlite.org/lang_insert.html is an error here.
/// Measurements: `docs/sqlite-measurements.md`, sections `insert` and `mod conflict`.
pub(super) fn insert(
    tables: &mut [Table],
    limits: &mut Limits,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<usize, Failed> {
    let mut parser = Parser::new(tokens);
    let rule = if parser.keyword("REPLACE") {
        Some(Rule::Replace)
    } else if parser.keyword("INSERT") {
        parser.conflict_rule()?
    } else {
        return Err(parser.unexpected().into());
    };
    if !parser.keyword("INTO") {
        return Err(parser.unexpected().into());
    }
    let name = parser.name()?;
    let at = tables
        .iter()
        .position(|table| table.name.eq_ignore_ascii_case(name));
    let Some(at) = at else {
        return Err(Failed::of_name(Error(format!("no such table: {name}"))));
    };
    let table = &tables[at];
    if parser.keyword("AS") {
        parser.name()?;
    }
    let targets = if parser.peek() == Some(Token::LeftParen) {
        let targets = insert_columns(&mut parser, table).map_err(Failed::of_name)?;
        // SQLite gives a new number to a primary key that the list does not name.
        if let Some(primary) = table.primary_key
            && !targets.contains(&primary)
        {
            let error = "an INSERT with a column list that does not name the INTEGER PRIMARY \
                         KEY column is not supported";
            return Err(Error(error.to_string()).into());
        }
        Some(targets)
    } else {
        None
    };
    // The number of values that each row must have, and the error of SQLite for a row
    // with `values` values.
    let width = targets.as_ref().map_or(table.columns.len(), Vec::len);
    let wrong_width = |values: usize| match targets {
        Some(_) => Error(format!("{values} values for {width} columns")),
        None => Error(format!(
            "table {} has {width} columns but {values} values were supplied",
            table.name
        )),
    };
    let changes = limits.changes;
    // The statement is parsed to its end, and then the values are computed. An error of the
    // syntax or of the names is the error of the statement before each error of a value.
    let mut default_values = false;
    let values = if parser.keyword("VALUES") {
        let mut lists = Vec::new();
        if targets.is_none() {
            // The error of a list with another number of values is the error of SQLite
            // before the statement runs. Each other error stops the parser before it.
            if let Err(error) = parser.value_lists(&table.name, width, &mut lists) {
                return Err(match error.0.ends_with(" values were supplied") {
                    true => Failed::before_run(error),
                    false => Failed::from(error),
                });
            }
        } else {
            let mut counts = Vec::new();
            parser.counted_lists(&mut lists, &mut |values| {
                counts.push(values);
                Ok(())
            })?;
            if counts.iter().any(|count| Some(count) != counts.first()) {
                let error = "all VALUES must have the same number of terms";
                return Err(Failed::before_run(Error(error.to_string())));
            }
            if let Some(values) = counts.first().filter(|values| **values != width) {
                return Err(Failed::before_run(wrong_width(*values)));
            }
        }
        Values::Lists(lists)
    } else if parser.keyword("DEFAULT") {
        // `DEFAULT VALUES`: one row with the default of each column. With a column list it
        // is the error of SQLite for a row of no value.
        if !parser.keyword("VALUES") || parser.pos < parser.tokens.len() {
            return Err(parser.unexpected().into());
        }
        if targets.is_some() {
            return Err(Failed::before_run(wrong_width(0)));
        }
        if table.primary_key.is_some() {
            let error = "DEFAULT VALUES on a table with an INTEGER PRIMARY KEY is not supported";
            return Err(Error(error.to_string()).into());
        }
        default_values = true;
        Values::Defaults
    } else if parser.at("SELECT") {
        Values::Select
    } else {
        return Err(parser.unexpected().into());
    };
    // The `SELECT` is read and checked before a default is computed: SQLite finds an error of
    // its names or of its number of result columns before the statement runs, and computes
    // a default one time when the statement starts, also for no row.
    // Measurements: `docs/sqlite-measurements.md`, section `insert`.
    let plan = match values {
        Values::Select => {
            let select = parser.tokens[parser.pos..].to_vec();
            let mut reader = Parser::new(select);
            reader.database = Some(&*tables);
            let sized = std::cell::Cell::new(false);
            let plan = Plan::prepare(reader, tables, &|values| {
                if values == width {
                    return Ok(());
                }
                sized.set(true);
                Err(wrong_width(values))
            });
            match plan {
                Ok(plan) => Some(plan),
                Err(error) if sized.get() => return Err(Failed::before_run(error)),
                Err(error) => return Err(error.into()),
            }
        }
        _ => None,
    };
    // Each value goes to the column with its name. When the list names a column two times,
    // SQLite takes the first value for it. Each other column gets its default.
    let named = |column: usize| match &targets {
        None if default_values => None,
        None => Some(column),
        Some(targets) => targets.iter().position(|target| *target == column),
    };
    let mut now = Now::default();
    let mut fills = Vec::with_capacity(table.columns.len());
    for (column, default) in table.defaults.iter().enumerate() {
        fills.push(match named(column) {
            Some(at) => Fill::Value(at),
            None => Fill::Default(default.cell(&mut now)?),
        });
    }
    let plain = targets.is_none() && !default_values;
    // The `SELECT` of the `INSERT` counts its work in `limits`, as a statement does.
    let rows = match values {
        Values::Lists(lists) => Pending::Lists(lists),
        Values::Defaults => Pending::Cells(vec![Vec::new()]),
        Values::Select => {
            // The rows of the `SELECT` are read before the table gets a row, so a `SELECT`
            // that reads the table of the `INSERT` reads the rows of before the statement.
            let Some(plan) = plan else {
                return Err(Error("the INSERT has no SELECT".to_string()).into());
            };
            let (rows, known) = plan.rows_for_insert(limits)?;
            if !known && rows.len() > 1 {
                let full = rows
                    .iter()
                    .map(|row| filled(&fills, row).and_then(|row| stored(table, row)));
                let full = full.collect::<Result<Vec<_>, _>>()?;
                if let Some(error) = order_counts(table, rule, &full) {
                    return Err(error.into());
                }
            }
            Pending::Cells(rows)
        }
    };
    let work = &limits.work;
    match rule {
        None | Some(Rule::Abort) => {
            let rows = match rows {
                Pending::Lists(lists) => parser.computed(&lists, changes, work)?,
                Pending::Cells(rows) => rows,
            };
            let rows = if plain {
                rows
            } else {
                let full = rows.iter().map(|row| filled(&fills, row));
                full.collect::<Result<Vec<_>, _>>()?
            };
            add_rows(&mut tables[at], at, rows, work, transaction)
        }
        Some(rule) => {
            let (lists, mut rows) = match rows {
                Pending::Lists(lists) => (lists, Vec::new().into_iter()),
                Pending::Cells(rows) => (Vec::new(), rows.into_iter()),
            };
            let mut lists = lists.iter();
            let mut next = || {
                let row = match lists.next() {
                    Some(list) => parser.computed_list(list, changes, work),
                    None => Ok(rows.next()?),
                };
                Some(row.and_then(|row| filled(&fills, &row)))
            };
            conflict::insert_rows(tables, at, rule, work, transaction, &mut next)
        }
    }
}

/// Runs `SELECT [ALL | DISTINCT] <items> FROM <tables> [WHERE <expr>]`, with the `GROUP BY`,
/// `HAVING`, `ORDER BY` and `LIMIT` of the modules `group`, `order` and `limit` after it, and
/// with the aggregate functions of the module `aggregate`. It also runs a `SELECT`
/// without `FROM`. `Plan::prepare` reads the statement, and `Plan::run` has the rules of
/// the rows.
/// Measurements and the limits: `docs/sqlite-measurements.md`, section `select_from`.
pub(super) fn select_from<'a>(
    tables: &'a [Table],
    limits: &mut Limits,
    tokens: Vec<Token<'a>>,
) -> Result<Vec<Vec<Value>>, Error> {
    let rows = select_cells(tables, limits, tokens, &|_| Ok(()))?;
    Ok(rows
        .into_iter()
        .map(|row| row.into_iter().map(Cell::value).collect())
        .collect())
}

/// The work of `select_from`: the rows as cells. `columns` gets the number of result columns
/// after the errors of the syntax and of the names, and before the `SELECT` reads a row.
/// A column with a text value gives its text when the item is only that column or a `*`.
/// In each other place a text value is the error of `text_in_expression`, also in a row of
/// a `DISTINCT`. SQLite gives a value there.
/// Measurements: `docs/sqlite-measurements.md`, sections `select_from` and `insert`.
pub(super) fn select_cells<'a>(
    tables: &'a [Table],
    limits: &mut Limits,
    tokens: Vec<Token<'a>>,
    columns: &dyn Fn(usize) -> Result<(), Error>,
) -> Result<Vec<Vec<Cell>>, Error> {
    let mut parser = Parser::new(tokens);
    parser.database = Some(tables);
    Plan::prepare(parser, tables, columns)?.run(limits, &[], Need::Result)
}

/// What the caller of `Plan::run` needs of the rows of the `SELECT`.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Need {
    /// Each row, as the result of a statement. Only here the limit of result rows counts.
    Result,
    /// Each row, for the subquery of an `IN`.
    Each,
    /// The first row, for a subquery that is an operand: `first` has the rule.
    First,
    /// A row with no value for a row that is there, for the subquery of an `EXISTS`.
    Presence,
}

/// A `SELECT` that is read to its end and checked, and that read no row yet. `run` gives its
/// rows. The statement runs it one time, and a subquery can run it more than one time.
pub(super) struct Plan<'a> {
    /// The parser of the statement: it has the tree of each expression, and the subqueries.
    pub(super) parser: Parser<'a>,
    /// The tables of the `FROM` in their order, or `None` for a `SELECT` without `FROM`.
    picked: Option<Vec<&'a Table>>,
    items: Vec<Item>,
    filter: Option<Id>,
    /// The groups: `Some` for a `SELECT` with `FROM` that has a `GROUP BY` or an aggregate
    /// function in an item.
    grouping: Option<Grouping>,
    /// The `HAVING` of a `SELECT` without `FROM`.
    having: Option<Id>,
    order: Order,
    limit: Option<Limit>,
    distinct: bool,
    /// The number of result columns.
    width: usize,
    /// The order in which SQLite reads each table of `picked`: the module `scan`.
    reads: Vec<Read>,
    /// The rows of each table of `picked` in the order of `reads`: of its index
    /// (`scan::index_order`), or of its `INTEGER PRIMARY KEY` (`key_order`). The first run that
    /// needs the order makes it, and each other run of a subquery reads it: the tables do not
    /// change while the statement runs.
    keyed: OnceCell<Vec<Option<Vec<usize>>>>,
    /// True for the `SELECT` of an `INSERT`: `run` reads a table with an `INTEGER PRIMARY
    /// KEY` in the order of the key also with no `LIMIT`, and sets `known`.
    for_insert: std::cell::Cell<bool>,
    /// After a run with `for_insert`: true when the rows came in the order of SQLite.
    known: std::cell::Cell<bool>,
}

impl<'a> Plan<'a> {
    /// Reads the `SELECT` of the tokens of `parser`, with the tables of the database.
    /// Each error that does not depend on a row is an error here, so a table with no row
    /// has them too: the syntax, the names, the heights and the rules of the modules
    /// `aggregate` and `group`. `select_cells` has `columns`.
    pub(super) fn prepare(
        mut parser: Parser<'a>,
        tables: &'a [Table],
        columns: &dyn Fn(usize) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        let Some(from_at) = from_at(&parser.tokens) else {
            let read = parser.items_without_from(columns)?;
            let (items, having, limit) = (read.items, read.having, read.limit);
            let width = items.len();
            let roots: Vec<Id> = items.iter().copied().chain(having).collect();
            subquery::own_aggregates(&parser, &roots)?;
            return Ok(Plan {
                parser,
                picked: None,
                items: items.into_iter().map(Item::Expr).collect(),
                filter: None,
                grouping: None,
                having,
                order: Order::default(),
                limit,
                distinct: false,
                width,
                reads: Vec::new(),
                keyed: OnceCell::new(),
                for_insert: std::cell::Cell::new(false),
                known: std::cell::Cell::new(false),
            });
        };
        let end = parser.tokens.len();
        if !parser.keyword("SELECT") {
            return Err(parser.unexpected());
        }
        let distinct = !parser.keyword("ALL") && parser.keyword("DISTINCT");
        let items_at = parser.pos;
        parser.pos = from_at + 1;
        let picked = parser.table_list(tables)?;
        let rest_at = parser.pos;
        let parts = ["WHERE", "GROUP", "HAVING", "ORDER", "LIMIT"];
        if rest_at < end && !parts.iter().any(|part| parser.at(part)) {
            return Err(parser.unexpected());
        }

        // The trees of the items and of the `WHERE`.
        parser.pos = items_at;
        let (items, outputs) = parser.items(from_at)?;
        parser.pos = rest_at;
        let filter = if parser.keyword("WHERE") {
            Some(parser.checked(true)?)
        } else {
            None
        };
        // The modules `group`, `order` and `limit` read their parts of the statement.
        let tree = &parser.tree;
        let aggregate = items.iter().any(|item| match item {
            Item::Columns(_) => false,
            Item::Expr(id) => !aggregate::find(tree, *id).aggregates.is_empty(),
        });
        let mut grouping = parser.group_by(&outputs, aggregate)?;
        let written = parser.order_by(&outputs)?;
        let limit = parser.limit()?;
        if parser.pos < end {
            return Err(parser.unexpected());
        }

        let width = outputs.len();
        columns(width)?;
        let tree = &parser.tree;
        let order = order::terms(tree, &written, &outputs, distinct)?;
        // The expressions that can have an aggregate function.
        let mut roots: Vec<Id> = Vec::new();
        for item in &items {
            if let Item::Expr(id) = item {
                roots.push(*id);
            }
        }
        roots.extend(grouping.as_ref().and_then(Grouping::having_expr));
        for slot in &order.hidden {
            if let Slot::Expr(id) = slot {
                roots.push(*id);
            }
        }
        subquery::own_aggregates(&parser, &roots)?;
        // The errors of the aggregate functions and of the groups.
        match &mut grouping {
            Some(grouping) => grouping.resolve(tree, &items, &order.hidden)?,
            None => order::no_aggregates(tree, &order.hidden)?,
        }
        let plain = grouping.is_none() && !distinct && order.terms.is_empty();
        let reads = scan::reads(tree, &picked, filter, &items, plain);
        Ok(Plan {
            parser,
            picked: Some(picked),
            items,
            filter,
            grouping,
            having: None,
            order,
            limit,
            distinct,
            width,
            reads,
            keyed: OnceCell::new(),
            for_insert: std::cell::Cell::new(false),
            known: std::cell::Cell::new(false),
        })
    }

    /// The rows of the `SELECT` of an `INSERT`, and true when they come in the order in which
    /// SQLite 3.46.1 reads them: a `SELECT` without `FROM`, one row, the order of `same_order`
    /// with each table with an `INTEGER PRIMARY KEY` in the order of the key and no `GROUP BY`,
    /// or an `ORDER BY` that is sure at each row, also after a `GROUP BY`. The order gives the rowids of the new rows,
    /// and with `FAIL`, `IGNORE` and `REPLACE` the rows that stay.
    /// Measurements: `docs/sqlite-measurements.md`, section `insert_order_known`.
    pub(super) fn rows_for_insert(
        &self,
        limits: &mut Limits,
    ) -> Result<(Vec<Vec<Cell>>, bool), Error> {
        self.for_insert.set(true);
        self.known.set(false);
        let rows = self.run(limits, &[], Need::Result)?;
        Ok((rows, self.known.get()))
    }

    /// The rows of each table of `picked` in the order of `reads`: of its index, as
    /// `scan::index_order` gives them, and if not of its `INTEGER PRIMARY KEY`, as `key_order`
    /// gives them. A correlated subquery runs its plan once for each row of the query around
    /// it, and the sort is made in the first run only.
    fn key_orders(&self, picked: &[&Table]) -> Result<&[Option<Vec<usize>>], Error> {
        if let Some(orders) = self.keyed.get() {
            return Ok(orders);
        }
        let mut orders = Vec::with_capacity(picked.len());
        for (number, table) in picked.iter().enumerate() {
            orders.push(match self.reads.get(number) {
                Some(Read::Index { column, descending }) => {
                    Some(scan::index_order(table, *column, *descending)?)
                }
                _ => key_order(table)?,
            });
        }
        Ok(self.keyed.get_or_init(|| orders))
    }

    /// The one row of a `SELECT` without `FROM`, when its `HAVING` and its `LIMIT` keep it.
    /// An aggregate function sees one value. An `EXISTS` computes the arguments of the
    /// aggregate functions and the `HAVING`, and no item. The terms of an `ORDER BY` are not
    /// computed: SQLite 3.46.1 gives 1 for `SELECT 1 ORDER BY abs(-9223372036854775807 - 1)`.
    /// Measurements: `docs/sqlite-measurements.md`, sections `Plan::run` and `mod order`.
    fn without_from(
        &self,
        compute: &mut Compute<'_, '_>,
        presence: bool,
    ) -> Result<Vec<Vec<Cell>>, Error> {
        let tree = &self.parser.tree;
        let cut = match &self.limit {
            Some(limit) => Some(limit.cut(compute)?),
            None => None,
        };
        let mut result = Vec::new();
        if cut.is_some_and(Cut::no_row) {
            return Ok(result);
        }
        // An offset removes the one row. Its items are then not computed, as for an `EXISTS`.
        let skipped = cut.is_some_and(|cut| cut.offset > 0);
        if presence || skipped {
            for item in &self.items {
                let Item::Expr(id) = item else {
                    continue;
                };
                for aggregate in aggregate::find(tree, *id).aggregates {
                    if let Expr::Start(Start::Call { args, .. }) = tree.get(aggregate) {
                        for arg in args {
                            compute.needed(*arg)?;
                        }
                    }
                }
            }
        }
        let keep = match self.having {
            Some(having) => compute.holds(having)?,
            None => true,
        };
        if keep && presence {
            result.push(Vec::new());
        } else if keep && !skipped {
            emit(compute, &self.items, &[], None, &mut result)?;
        }
        if let Some(cut) = cut {
            cut.apply(&mut result, &[], true, self.width, presence)?;
        }
        Ok(result)
    }

    /// The rows of the `SELECT`: one for each combination of one row of each table that the
    /// `WHERE` keeps (section 2.2 of https://www.sqlite.org/lang_select.html), then the groups,
    /// the sort and the `LIMIT`. `outer` is the row of the query around a subquery. For
    /// `Need::Presence` a row has no value: no item and no `ORDER BY` is computed, as in
    /// SQLite. For `Need::First` the result is one row at most.
    /// Measurements: `docs/sqlite-measurements.md`, sections `select_from` and `Plan::run`.
    pub(super) fn run(
        &self,
        limits: &mut Limits,
        outer: &[Cell],
        need: Need,
    ) -> Result<Vec<Vec<Cell>>, Error> {
        let tree = &self.parser.tree;
        let items = &self.items;
        let presence = need == Need::Presence;
        let mut compute = Compute::new(tree);
        compute.changes = limits.changes;
        compute.limits = Some(limits);
        // With a `LIMIT`, the limit of result rows counts the rows after the cut.
        compute.result_limit = need == Need::Result && self.limit.is_none();
        compute.subqueries = &self.parser.subqueries;
        compute.outer = outer;
        let for_insert = self.for_insert.get();
        let Some(picked) = &self.picked else {
            let result = self.without_from(&mut compute, presence)?;
            // One row at most.
            self.known.set(true);
            if need == Need::Result {
                compute.result_limit = true;
                compute.result_rows(result.len())?;
            }
            return Ok(result);
        };
        // The values of the `LIMIT`, before a row is read.
        let cut = match &self.limit {
            Some(limit) => Some(limit.cut(&mut compute)?),
            None => None,
        };
        // A count of 0: SQLite reads no row and computes no part of the `SELECT`.
        if cut.is_some_and(Cut::no_row) {
            return Ok(Vec::new());
        }
        // `reads` is the order in which SQLite reads each table (module `scan`), and
        // `known_reads` is true when the engine can read the row combinations in that order.
        // Two tables or more with a `WHERE` have no rule: SQLite picks the order of the loops.
        let filtered = self.filter.is_some();
        let known_reads =
            self.reads.iter().all(|read| read.known()) && (picked.len() == 1 || !filtered);
        // The order of the rows is seen with a `LIMIT`, in an `INSERT`, and in the result of a
        // statement with no group. Then the engine reads a table with an `INTEGER PRIMARY KEY`
        // in the order of `reads`: `keyed` has the rows of each such table in that order. Each
        // other read needs no order, and makes no sort. The run that makes the order charges
        // one unit of the work limit for each row of a table with such a key.
        let plain_result = known_reads && self.grouping.is_none() && need == Need::Result;
        let observed = cut.is_some() || for_insert || plain_result;
        // A lookup by key on one table reads only the rows of the key (`scan::lookup`), in the
        // order in which the engine reads each row with none: of the places, or where the order
        // is seen the order of `reads`. That sort charges one unit for each row that it reads,
        // and `keyed` is not made. Section `lookup` of `docs/sqlite-measurements.md`.
        let lookup = match (self.filter, &picked[..]) {
            (Some(filter), [table]) => match scan::lookup(&mut compute, tree, table, filter) {
                Some(places) if observed => {
                    if table.primary_key.is_some() {
                        compute.charge(units(places.len()))?;
                    }
                    Some(scan::in_order(table, places, self.reads.first().copied())?)
                }
                found => found,
            },
            _ => None,
        };
        let keyed: &[Option<Vec<usize>>] = if observed && lookup.is_none() {
            if self.keyed.get().is_none() {
                compute.charge(key_order_units(picked))?;
            }
            self.key_orders(picked)?
        } else {
            &[]
        };
        // `known`: the engine and SQLite read the row combinations in the same order.
        // `inserted` is the rule of before ticket #205, for a `SELECT` with no `LIMIT`.
        let known = match observed {
            true => known_reads,
            false => same_order(picked, filtered),
        };
        let inserted = insert_order(picked);
        let by = self.grouping.as_ref().is_some_and(Grouping::by);
        // The order of the groups of SQLite, for a `LIMIT` on them. `keys` are the columns of
        // the row that are an `INTEGER PRIMARY KEY`.
        let directions = match &self.grouping {
            Some(grouping) if by && known && cut.is_some() => {
                let mut keys = Vec::new();
                let mut start = 0;
                for table in picked {
                    keys.extend(table.primary_key.map(|column| start + column));
                    start += table.columns.len();
                }
                grouping.directions(tree, &self.order, &keys, picked.len())
            }
            _ => None,
        };
        // True when the rows before the sort are in the order of SQLite.
        let ordered = match cut {
            Some(_) => known && (!by || directions.is_some()),
            None => inserted && !by,
        };
        let mut groups = self.grouping.as_ref().map(|grouping| {
            let row_width = picked.iter().map(|table| table.columns.len()).sum();
            grouping.groups(tree, row_width, known, inserted)
        });
        // The rows of an `EXISTS` have no value, so no `ORDER BY` sorts them.
        let sorted = !presence && !self.order.terms.is_empty();
        // The rows that an offset removes with no sort and no `DISTINCT`, in the order of
        // SQLite: SQLite does not compute their items, so `Rows` counts them in `skip` and
        // the cut has no offset. So it is for the groups of a `GROUP BY`. Sections
        // `mod limit` and `same_order` of `docs/sqlite-measurements.md`.
        let plain = ordered && (groups.is_none() || by) && !sorted && !self.distinct && !presence;
        let (skip, cut) = match cut {
            Some(cut) if plain => (cut.offset, Some(Cut { offset: 0, ..cut })),
            cut => (0, cut),
        };
        // The number of rows after which the loop stops. A group and an `ORDER BY` need each
        // row combination. An operand needs one row when the order of the rows is sure, and
        // if not, two rows show that the first is not sure. A `LIMIT` needs the rows up to
        // its end when their order is sure, and each row if not: `Cut::apply` checks them.
        let end = cut.and_then(Cut::end).unwrap_or(usize::MAX);
        let enough = match (need, cut) {
            _ if groups.is_some() || sorted => usize::MAX,
            (Need::Presence, None) => 1,
            (Need::Presence, Some(cut)) => cut.offset.saturating_add(1).min(end),
            (Need::First, None) if inserted => 1,
            (Need::First, None) => 2,
            (Need::First, Some(cut)) if ordered => cut.offset.saturating_add(1).min(end),
            (Need::Result | Need::Each, Some(_)) if ordered => end,
            _ => usize::MAX,
        };
        // With a `LIMIT`, the limit of result rows counts the rows after the offset. `Rows`
        // checks it for each row when no later step can make the result smaller: the rows
        // are in the order of SQLite, or the count of the `LIMIT` is above the limit.
        let limit = compute.result_row_limit();
        let above = |cut: Cut| limit.is_some_and(|limit| cut.count.is_none_or(|n| n > limit));
        let checked = need == Need::Result && cut.is_some_and(|cut| ordered || above(cut));
        let mut rows = Rows {
            result: Vec::new(),
            seen: self.distinct.then(HashSet::new),
            // A sort that holds the rows of the `LIMIT` and no other row.
            top: (sorted && ordered && cut.is_some()).then(|| Top::new(&self.order.terms, end)),
            skip,
            offset: cut.map_or(0, |cut| cut.offset),
            checked,
            enough,
        };
        compute.aggregates = Some(Vec::new());
        // A table with no row makes the product 0, also when the product of the other tables
        // does not fit the type. That SELECT reads no row combination, so no limit stops it.
        // A lookup reads the rows that it found, and no other.
        let mut more = match &lookup {
            Some(places) => !places.is_empty(),
            None => !picked.iter().any(|table| table.rows.is_empty()),
        };
        if more {
            // `None` is a product that does not fit the type. `Limits::count` has the rule
            // for it.
            let combinations = match &lookup {
                Some(places) => Some(units(places.len())),
                None => picked.iter().try_fold(1u64, |product, table| {
                    product.checked_mul(u64::try_from(table.rows.len()).ok()?)
                }),
            };
            compute.count(combinations)?;
        }
        // The terms of the `WHERE` that each row computes, in the order of SQLite, when the
        // engine knows that order: `compute::where_terms`. The terms with no column are computed
        // one time before the rows, also for a table with no row, as SQLite does.
        let where_terms = match (self.filter, &picked[..]) {
            (Some(filter), [table]) if no_index(table) => compute::where_terms(tree, filter, true),
            _ => None,
        };
        let mut each = where_terms.as_ref().map(|(terms, _, _)| &terms[..]);
        // The terms that `Compute::check_fixed` checks for each row.
        let mut checked = Vec::new();
        // The terms that `Compute::holds_terms` computes for each row, in place of the `WHERE`.
        let mut others = None;
        if let Some((terms, first, fixed)) = &where_terms {
            fix(&mut compute, tree, picked, fixed);
            let decision = compute.before_rows(&terms[..*first]);
            compute.row.clear();
            match decision? {
                Some(false) => more = false,
                Some(true) => each = Some(&terms[*first..]),
                None => {}
            }
        } else if let Some(filter) = self.filter {
            // Each other `WHERE` computes the terms that SQLite computes before the rows: no
            // column, or none left with a constant in place of a column (`fixed_terms`), on one
            // table or more. So a table with no row gives their error too. For each row, the
            // other terms with such a column are checked for an error, and then each operand of
            // the terms that are not true before the rows is computed with no constant. The row
            // combinations are counted above, also when such a term is false.
            // Sections `constant_term` and `propagation` of `docs/sqlite-measurements.md`.
            let terms = compute::fixed_terms(tree, filter, true);
            fix(&mut compute, tree, picked, &terms.fixed);
            let decision = compute.before_rows(&terms.before);
            compute.row.clear();
            match decision? {
                Some(false) => more = false,
                Some(true) if !terms.before.is_empty() => others = Some(terms.each),
                _ => {}
            }
            checked = terms.checked;
        }
        // The index of the current row of each table. The last table changes fastest.
        let mut at = vec![0; picked.len()];
        while more && !rows.full() {
            // The row combinations are charged before the loop, and the operators of a row as
            // it computes them: a row after the work limit is its error.
            compute.check()?;
            compute.row.clear();
            for (number, (table, index)) in picked.iter().zip(&at).enumerate() {
                let index = match (&lookup, keyed.get(number)) {
                    (Some(places), _) => places[*index],
                    (None, Some(Some(order))) => order[*index],
                    _ => *index,
                };
                compute.row.extend_from_slice(&table.rows[index]);
            }
            if !checked.is_empty() {
                compute.check_fixed(&checked)?;
            }
            let keep = match (each, &others, self.filter) {
                (Some(terms), _, _) => compute.keeps(terms)?,
                (None, Some(terms), _) => compute.holds_terms(terms)?,
                (None, None, Some(filter)) => compute.holds(filter)?,
                (None, None, None) => true,
            };
            if keep {
                if let Some(groups) = &mut groups {
                    groups.add(&mut compute)?;
                } else if presence {
                    rows.present();
                } else if !rows.skip_one() {
                    rows.emit(&mut compute, items, &self.order.hidden)?;
                }
            }
            // The next combination of rows, or the end after the last one.
            let mut table = at.len();
            loop {
                if table == 0 {
                    more = false;
                    break;
                }
                table -= 1;
                at[table] += 1;
                let rows = match &lookup {
                    Some(places) => places.len(),
                    None => picked[table].rows.len(),
                };
                if at[table] < rows {
                    break;
                }
                at[table] = 0;
            }
        }
        // One row for each group. With no `GROUP BY`, that is one row, also when the `WHERE`
        // kept no row combination.
        if let Some(groups) = groups {
            // With a `LIMIT` and no sort, the groups after its end are not needed.
            if cut.is_some() && ordered && !sorted && !presence {
                rows.enough = end;
            }
            let hidden = &self.order.hidden;
            groups.rows(
                &mut compute,
                items,
                hidden,
                &mut rows,
                presence,
                directions.as_ref(),
            )?;
        }
        // The sort is after `DISTINCT`, `GROUP BY` and `HAVING`, and the `LIMIT` is after it.
        let terms: &[order::Term] = if sorted { &self.order.terms } else { &[] };
        let mut result = match rows.top {
            Some(top) => top.into_rows(),
            None => {
                // One unit of the work limit for each row of the sort.
                if !terms.is_empty() {
                    compute.charge(units(rows.result.len()))?;
                }
                order::sort(&mut rows.result, terms)?;
                rows.result
            }
        };
        if let Some(cut) = cut {
            cut.apply(&mut result, terms, ordered, self.width, presence)?;
        }
        if for_insert {
            // An `ORDER BY` that is sure at each row gives the order of SQLite, also for the
            // rows of the groups: section `insert_order_known`, part "GROUP BY and ORDER BY".
            let known = result.len() < 2
                || match &self.grouping {
                    _ if sorted => order::sure_everywhere(&result, terms, self.width),
                    Some(_) => false,
                    // A `DISTINCT` keeps the first one of two equal rows, in the order of the
                    // scan: section `same_order`, part "DISTINCT with no ORDER BY". A table
                    // with an index keeps the rule of ticket #250 for the clash of two rows:
                    // section `mod scan`, part "Here".
                    None => known_reads && picked.iter().all(|table| table.indexes.is_empty()),
                };
            self.known.set(known);
        }
        if need == Need::First {
            first(&mut result, terms, self.width)?;
        }
        // The values of the terms that are no result column leave the rows.
        if !self.order.hidden.is_empty() {
            for row in &mut result {
                row.truncate(self.width);
            }
        }
        if need == Need::Result {
            compute.result_limit = true;
            compute.result_rows(result.len())?;
        }
        Ok(result)
    }
}

/// True when the rows of a `SELECT` on these tables, with no `GROUP BY` and no `ORDER BY`,
/// come in the same order here and in SQLite 3.46.1: one table with no primary key and no
/// index, whose rows both read in the order of their inserts. SQLite reads a table with an
/// `INTEGER PRIMARY KEY` in the order of the key, and can read an index in place of a table.
/// Measurements: `docs/sqlite-measurements.md`, section `first`.
fn insert_order(picked: &[&Table]) -> bool {
    matches!(picked, [table] if table.primary_key.is_none() && table.indexes.is_empty())
}

/// True when SQLite reads the table with no index: it has no index and no `INTEGER PRIMARY
/// KEY`. A `WHERE` on that one table computes its terms in the order of
/// `compute::where_terms`. Measurements: `docs/sqlite-measurements.md`, section `where_terms`.
pub(super) fn no_index(table: &Table) -> bool {
    table.primary_key.is_none() && table.indexes.is_empty()
}

/// Puts the value of the constant of each column of `fixed` in `Compute::fixed`, with the type
/// of its column applied as `store` applies it, as SQLite does. The row before the rows has these
/// values and NULL in each other column. A constant with an error, or with a column whose
/// constant has one, keeps that error there: a term that uses its column has it.
/// Section `propagation` of `docs/sqlite-measurements.md`.
pub(super) fn fix(
    compute: &mut Compute,
    tree: &Tree<'_>,
    picked: &[&Table],
    fixed: &[compute::Fixed],
) {
    let types: Vec<Type> = picked
        .iter()
        .flat_map(|table| table.types.iter().copied())
        .collect();
    compute.fixed.clear();
    compute.row = vec![Cell::Null; types.len()];
    for one in fixed {
        let before = compute
            .fixed
            .iter()
            .find_map(|(column, value, _)| match value {
                Err(error) if compute::uses(tree, one.constant, *column) => Some(error.clone()),
                _ => None,
            });
        let value = match before {
            Some(error) => Err(error),
            None => compute
                .needed(one.constant)
                .and_then(|value| {
                    let value = match value {
                        None => Cell::Null,
                        Some(Num::Int(integer)) => Cell::Int(integer),
                        Some(Num::Real(real)) => Cell::Real(real),
                    };
                    store(types[one.column], false, value)
                })
                .map_err(|error| error.0),
        };
        if let Ok(value) = &value {
            compute.row[one.column] = value.clone();
        }
        compute.fixed.push((one.column, value, one.source));
    }
}

/// True when the engine and SQLite 3.46.1 read the row combinations of these tables in the
/// same order with no sort of the engine: each table comes in the order of its inserts, so it
/// has no `INTEGER PRIMARY KEY` and no index. Two tables or more come with the first one as the
/// outer loop, when no `WHERE` is there (`filtered`): with one, SQLite picks the order of the
/// loops. `Plan::run` reads the other orders of the module `scan` with `Plan::key_orders`.
/// Measurements: `docs/sqlite-measurements.md`, section `same_order`.
fn same_order(picked: &[&Table], filtered: bool) -> bool {
    let read = |table: &&Table| table.indexes.is_empty() && table.primary_key.is_none();
    picked.iter().all(read) && (picked.len() == 1 || !filtered)
}

/// The units of the work limit of the orders of `key_order` for the tables `picked`: one for
/// each row of a table with an `INTEGER PRIMARY KEY`.
fn key_order_units(picked: &[&Table]) -> u64 {
    picked
        .iter()
        .filter(|table| table.primary_key.is_some())
        .map(|table| units(table.rows.len()))
        .fold(0, u64::saturating_add)
}

/// The rows of a table with an `INTEGER PRIMARY KEY` in the order of the key, as indexes of
/// `Table::rows`, and `None` for a table with no such key. SQLite 3.46.1 reads such a table
/// in that order. `Plan::key_orders` calls it one time for a plan.
/// Measurements: `docs/sqlite-measurements.md`, section `same_order`.
pub(super) fn key_order(table: &Table) -> Result<Option<Vec<usize>>, Error> {
    key_order_of(table, 0..table.rows.len())
}

/// `key_order` for the rows at the places `places` only.
pub(super) fn key_order_of(
    table: &Table,
    places: impl ExactSizeIterator<Item = usize>,
) -> Result<Option<Vec<usize>>, Error> {
    let Some(column) = table.primary_key else {
        return Ok(None);
    };
    let mut keys = Vec::with_capacity(places.len());
    for index in places {
        match table.rows.get(index).and_then(|row| row.get(column)) {
            Some(Cell::Int(key)) => keys.push((*key, index)),
            _ => return Err(Error("a primary key that is no integer".to_string())),
        }
    }
    keys.sort_unstable();
    Ok(Some(keys.into_iter().map(|(_, index)| index).collect()))
}

/// The rows of one run of a `SELECT` with `FROM`, while `Plan::run` makes them.
pub(super) struct Rows<'t> {
    result: Vec<Vec<Cell>>,
    /// The set of a `DISTINCT`.
    seen: Option<HashSet<Vec<Key>>>,
    /// The sort that holds only the rows of a `LIMIT`. The rows are in `result` with none.
    top: Option<Top<'t>>,
    /// The number of next rows that an offset removes, and whose items are not computed.
    skip: usize,
    /// The number of first rows that the `LIMIT` removes after the sort.
    offset: usize,
    /// True when each new row is checked against the limit of result rows.
    checked: bool,
    /// The number of rows after which no other row is needed.
    enough: usize,
}

impl Rows<'_> {
    /// The number of rows that it holds.
    fn held(&self) -> usize {
        self.top.as_ref().map_or(self.result.len(), Top::held)
    }

    /// True when no other row is needed.
    pub(super) fn full(&self) -> bool {
        self.top.is_none() && self.result.len() >= self.enough
    }

    /// True for a row that an offset removes with no item computed. It counts the row.
    pub(super) fn skip_one(&mut self) -> bool {
        let skipped = self.skip > 0;
        self.skip -= usize::from(skipped);
        skipped
    }

    /// Adds a row with no value: the row of an `EXISTS`.
    pub(super) fn present(&mut self) {
        self.result.push(Vec::new());
    }

    /// Adds the row of `emit` for the row of `compute`. With a `LIMIT`, a row that takes
    /// the result above the limit of result rows is the error of that limit here, so the
    /// statement holds no more rows than that limit and the rows of the `LIMIT`.
    pub(super) fn emit(
        &mut self,
        compute: &mut Compute<'_, '_>,
        items: &[Item],
        hidden: &[Slot],
    ) -> Result<(), Error> {
        let before = self.result.len();
        emit(compute, items, hidden, self.seen.as_mut(), &mut self.result)?;
        if let Some(top) = &mut self.top
            && self.result.len() > before
            && let Some(row) = self.result.pop()
        {
            // One unit of the work limit for each row of the sort.
            compute.charge(1)?;
            top.push(row)?;
        }
        if self.checked {
            compute.held_rows(self.held().saturating_sub(self.offset))?;
        }
        Ok(())
    }
}

/// Keeps the first row of the rows of a subquery that is an operand: SQLite gives the value
/// of the first row. `terms` are the terms of the sort of the rows, and there is none with no
/// `ORDER BY`: the caller then stopped at one row when the order of the rows is sure. After
/// a sort the first row is sure when `sure` in the module `order` says so, for `width` result
/// columns. Two rows or more with a first row that is not sure are an error.
/// Measurements: `docs/sqlite-measurements.md`, section `first`.
fn first(rows: &mut Vec<Vec<Cell>>, terms: &[order::Term], width: usize) -> Result<(), Error> {
    let sure = match rows.len() {
        0 | 1 => true,
        _ => !terms.is_empty() && order::sure(rows, terms, 1, false, width),
    };
    if !sure {
        let error = "a subquery with more than one row is not supported";
        return Err(Error(error.to_string()));
    }
    rows.truncate(1);
    Ok(())
}

/// Adds the row of the items for the row of `compute` to `result`, with the values of
/// `hidden` after them: the `ORDER BY` terms that are no result column.
/// `seen` is the set of a `DISTINCT`: a row that an earlier row equals is not added.
/// A statement with no `LIMIT` stops at the first row above the limit of the database, so
/// its result and the set of `DISTINCT` do not grow with the number of row combinations.
/// The rows of a subquery do not count for that limit: `Compute::result_rows` has the rule.
pub(super) fn emit(
    compute: &mut Compute<'_, '_>,
    items: &[Item],
    hidden: &[Slot],
    seen: Option<&mut HashSet<Vec<Key>>>,
    result: &mut Vec<Vec<Cell>>,
) -> Result<(), Error> {
    let mut row = Vec::new();
    for item in items {
        match item {
            Item::Columns(columns) => {
                row.extend(columns.iter().map(|index| compute.row[*index].clone()));
            }
            Item::Expr(id) => row.push(Cell::of(compute.needed(*id)?)),
        }
    }
    if let Some(seen) = seen {
        // SQLite compares the text of two rows of a `DISTINCT`. That is not built.
        if row.iter().any(|cell| matches!(cell, Cell::Text(_))) {
            return Err(text_in_expression());
        }
        // One unit of the work limit for each row that the `DISTINCT` looks up.
        compute.charge(1)?;
        if !seen.insert(row.iter().map(key).collect()) {
            return Ok(());
        }
    }
    for slot in hidden {
        row.push(slot.cell(compute)?);
    }
    compute.result_rows(result.len() + 1)?;
    result.push(row);
    Ok(())
}

#[cfg(test)]
mod insert_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod typed_tests;
