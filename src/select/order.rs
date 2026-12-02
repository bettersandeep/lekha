//! `ORDER BY <term> {, <term>}` in a `SELECT`.
//!
//! A term is `<expr> [ASC | DESC] [NULLS FIRST | NULLS LAST]`. The expression is the number
//! of a result column, the alias of one, or each other expression, also one that is no
//! result column. `COLLATE` in a term is an error here, and SQLite gives a result for it.
//! Section 2.6 of https://www.sqlite.org/lang_select.html has the rules of the sort.
//! Measurements: `docs/sqlite-measurements.md`, section `mod order`.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use super::aggregate::find;
use super::compute::zero;
use super::tables::{Output, Slot};
use super::tree::{After, Expr, Id, Start, Tree};
use super::value::{Cell, Num, order};
use super::{Error, Parser};
use crate::lexer::Token;

/// What a term sorts by, as the parser read it.
enum By {
    /// An integer literal: the number of a result column, from 1, as written.
    Number(i64),
    /// The alias of a result column: the index of the column, from 0.
    Output(usize),
    Expr(Id),
}

/// One term of an `ORDER BY`, as the parser read it.
pub(super) struct Written {
    by: By,
    descending: bool,
    nulls_first: bool,
}

/// One term of an `ORDER BY`: the index of a value of the row, from 0. The values of the
/// result columns come first in a row, and the values of `Order::hidden` after them.
pub(super) struct Term {
    column: usize,
    descending: bool,
    nulls_first: bool,
}

/// The `ORDER BY` of one `SELECT`.
#[derive(Default)]
pub(super) struct Order {
    pub(super) terms: Vec<Term>,
    /// The terms that are no result column. A row has the value of each one after the values
    /// of its result columns, until the rows are sorted and cut.
    pub(super) hidden: Vec<Slot>,
    /// True when two terms are the same result column or the same expression.
    repeats: bool,
}

impl Order {
    /// `DESC` of each term, in their order: for `Grouping::directions` in the module `group`.
    pub(super) fn descending(&self) -> Vec<bool> {
        self.terms.iter().map(|term| term.descending).collect()
    }

    /// True when two terms are the same result column or the same expression.
    pub(super) fn repeats(&self) -> bool {
        self.repeats
    }
}

/// The integer of an expression that SQLite reads as the number of a result column: an
/// integer literal of 32 bits, also in parentheses and with `+` or `-` in front. An `AND`
/// with the literal 0 is the literal 0 for SQLite's parser (`zero`), and `IN ()` is not.
/// Measurements: `docs/sqlite-measurements.md`, sections `terms` and `Parser::and`.
pub(super) fn integer(tree: &Tree<'_>, mut id: Id) -> Option<i64> {
    let mut negative = false;
    loop {
        match tree.get(id) {
            Expr::Start(Start::Plus(operand)) => id = *operand,
            Expr::Start(Start::Minus(operand)) => {
                negative = !negative;
                id = *operand;
            }
            Expr::Start(Start::Integer(integer)) if i32::try_from(*integer).is_ok() => {
                return Some(if negative { -*integer } else { *integer });
            }
            Expr::After {
                rest: After::And(_),
                ..
            } if zero(tree, id) => return Some(0),
            _ => return None,
        }
    }
}

impl<'a> Parser<'a> {
    /// The name and the number of tokens of a term that is one name, also in parentheses:
    /// the next tokens when the token after them is the end, a `,` or a word of `ends`.
    /// A `GROUP BY` and an `ORDER BY` look for the alias of a result column only there.
    pub(super) fn lone_name(&self, ends: &[&str]) -> Option<(&'a str, usize)> {
        let rest = &self.tokens[self.pos..];
        let open = rest
            .iter()
            .take_while(|token| **token == Token::LeftParen)
            .count();
        let Some(Token::Word(name)) = rest.get(open) else {
            return None;
        };
        let closed = rest[open + 1..]
            .iter()
            .take_while(|token| **token == Token::RightParen)
            .count();
        let tokens = 2 * open + 1;
        let end = match rest.get(tokens) {
            None | Some(Token::Comma) => true,
            Some(Token::Word(word)) => ends.iter().any(|end| word.eq_ignore_ascii_case(end)),
            Some(_) => false,
        };
        (closed >= open && end && !super::is_keyword(name)).then_some((*name, tokens))
    }

    /// Reads `ORDER BY <term> {, <term>}`, or nothing when the next token is not `ORDER`.
    /// A name that is the alias of a result column is that column, also when a column of the
    /// `FROM` has the name. `outputs` are the result columns.
    /// The parser stops after the last term: the caller gives the error for a token there.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod order`.
    pub(super) fn order_by(&mut self, outputs: &[Output<'a>]) -> Result<Vec<Written>, Error> {
        let mut terms = Vec::new();
        if !self.keyword("ORDER") {
            return Ok(terms);
        }
        if !self.keyword("BY") {
            return Err(self.unexpected());
        }
        loop {
            let alias = self
                .lone_name(&["ASC", "DESC", "NULLS", "LIMIT"])
                .and_then(|(name, tokens)| Some((Output::named(outputs, name)?, tokens)));
            let by = if let Some((output, tokens)) = alias {
                self.pos += tokens;
                By::Output(output)
            } else {
                let id = self.checked(false)?;
                match integer(&self.tree, id) {
                    Some(number) => By::Number(number),
                    None => By::Expr(id),
                }
            };
            let descending = !self.keyword("ASC") && self.keyword("DESC");
            // Without `NULLS`, NULL is the lowest value: first in `ASC` and last in `DESC`.
            let nulls_first = if self.keyword("NULLS") {
                if self.keyword("FIRST") {
                    true
                } else if self.keyword("LAST") {
                    false
                } else {
                    return Err(self.unexpected());
                }
            } else {
                !descending
            };
            terms.push(Written {
                by,
                descending,
                nulls_first,
            });
            if self.peek() != Some(Token::Comma) {
                return Ok(terms);
            }
            self.pos += 1;
        }
    }
}

/// The terms for the result columns `outputs`. A number that is 0 or above their number is
/// an error, as in SQLite, also when the result has no row. An expression that is the same
/// as a result column is that column. With `distinct`, for a `SELECT DISTINCT`, each other
/// expression is an error: SQLite sorts by a row that the engine does not know.
/// Measurements: `docs/sqlite-measurements.md`, section `terms`.
pub(super) fn terms(
    tree: &Tree<'_>,
    written: &[Written],
    outputs: &[Output<'_>],
    distinct: bool,
) -> Result<Order, Error> {
    let width = outputs.len();
    let mut order = Order::default();
    for (at, term) in written.iter().enumerate() {
        let column = match term.by {
            By::Output(column) => column,
            // The text of before ticket #154, when the parser read no `-` in a term.
            By::Number(number) if number < 0 => {
                return Err(Error(
                    "an ORDER BY term that is not the number of a result column is not \
                     supported"
                        .to_string(),
                ));
            }
            By::Number(number) => {
                let column = usize::try_from(number)
                    .ok()
                    .filter(|number| (1..=width).contains(number));
                let Some(column) = column else {
                    return Err(Error(format!(
                        "ORDER BY term {} out of range - should be between 1 and {width}",
                        at + 1
                    )));
                };
                column - 1
            }
            By::Expr(id) => {
                let slot = Slot::of(tree, id);
                let same = |output: &Output<'_>| output.slot.same(slot, tree);
                match outputs.iter().position(same) {
                    Some(column) => column,
                    None if distinct => {
                        return Err(Error(
                            "an ORDER BY term that is not a result column is not supported in \
                             a SELECT DISTINCT"
                                .to_string(),
                        ));
                    }
                    None => {
                        order.repeats |= order.hidden.iter().any(|other| other.same(slot, tree));
                        order.hidden.push(slot);
                        width + order.hidden.len() - 1
                    }
                }
            }
        };
        order.repeats |= order.terms.iter().any(|other| other.column == column);
        order.terms.push(Term {
            column,
            descending: term.descending,
            nulls_first: term.nulls_first,
        });
    }
    Ok(order)
}

/// The error for an aggregate function in a term of a `SELECT` with `FROM` that has no
/// `GROUP BY` and no aggregate function in an item. `hidden` are the terms that are no result
/// column. SQLite 3.46.1 gives "misuse of aggregate: MAX()" for it.
pub(super) fn no_aggregates(tree: &Tree<'_>, hidden: &[Slot]) -> Result<(), Error> {
    for slot in hidden {
        let Slot::Expr(id) = slot else {
            continue;
        };
        if let Some(aggregate) = find(tree, *id).aggregates.first() {
            let name = match tree.get(*aggregate) {
                Expr::Start(Start::CountStar { name } | Start::Call { name, .. }) => *name,
                _ => "",
            };
            return Err(Error(format!("misuse of aggregate: {name}()")));
        }
    }
    Ok(())
}

/// The order of two values of one term. NULL is before each number with `nulls_first` and
/// after each one without it. Two numbers compare by their exact numbers, as `<` does, and
/// `DESC` turns their order. `sort` gives the error for a text before.
fn compare(left: &Cell, right: &Cell, term: &Term) -> Ordering {
    let number = |cell: &Cell| match cell {
        Cell::Int(integer) => Some(Num::Int(*integer)),
        Cell::Real(real) => Some(Num::Real(*real)),
        Cell::Null | Cell::Text(_) => None,
    };
    let null_side = if term.nulls_first {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    match (number(left), number(right)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => null_side,
        (Some(_), None) => null_side.reverse(),
        (Some(left), Some(right)) if term.descending => order(left, right).reverse(),
        (Some(left), Some(right)) => order(left, right),
    }
}

/// The order of two rows: the first term decides, and a later term decides for rows that are
/// equal in each term before it.
fn compare_rows(left: &[Cell], right: &[Cell], terms: &[Term]) -> Ordering {
    for term in terms {
        let order = compare(&left[term.column], &right[term.column], term);
        if order.is_ne() {
            return order;
        }
    }
    Ordering::Equal
}

/// The error of `sort` for a row with a text value in the column of a term.
fn no_text(row: &[Cell], terms: &[Term]) -> Result<(), Error> {
    for term in terms {
        if matches!(row.get(term.column), Some(Cell::Text(_)) | None) {
            return Err(Error(
                "ORDER BY on a column with a text value is not supported".to_string(),
            ));
        }
    }
    Ok(())
}

/// Sorts the rows of a result by the terms.
/// Two rows that are equal in each term keep the order that they had: SQLite makes no promise
/// about it. A text value in a column of a term is an error here. SQLite sorts it.
/// Measurements: `docs/sqlite-measurements.md`, section `sort`.
pub(super) fn sort(rows: &mut [Vec<Cell>], terms: &[Term]) -> Result<(), Error> {
    if terms.is_empty() {
        return Ok(());
    }
    for row in rows.iter() {
        no_text(row, terms)?;
    }
    // `sort_by` keeps the order of two rows that are equal.
    rows.sort_by(|left, right| compare_rows(left, right, terms));
    Ok(())
}

/// The order of the keys of two groups: term by term, NULL first and then the numbers, and
/// with `descending` for a term the other way, NULL last.
/// Measurements: `docs/sqlite-measurements.md`, section `Grouping::directions`.
pub(super) fn compare_keys(left: &[Cell], right: &[Cell], descending: &[bool]) -> Ordering {
    for ((left, right), descending) in left.iter().zip(right).zip(descending) {
        let term = Term {
            column: 0,
            descending: *descending,
            nulls_first: !*descending,
        };
        let order = compare(left, right, &term);
        if order.is_ne() {
            return order;
        }
    }
    Ordering::Equal
}

/// One row of `Top`: `at` is its number in the order in which the rows came.
struct Ranked<'t> {
    row: Vec<Cell>,
    at: usize,
    terms: &'t [Term],
}

impl Ord for Ranked<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        compare_rows(&self.row, &other.row, self.terms).then(self.at.cmp(&other.at))
    }
}

impl PartialOrd for Ranked<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Ranked<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Ranked<'_> {}

/// The sort of a `SELECT` with a `LIMIT`, when the rows come in the order of SQLite: it holds
/// the first `end` rows of the sort and no other row. Two rows that are equal in each term
/// keep the order in which they came, as in SQLite 3.46.1 with a `LIMIT`.
/// Measurements: `docs/sqlite-measurements.md`, section `Top`.
pub(super) struct Top<'t> {
    terms: &'t [Term],
    end: usize,
    next: usize,
    /// The rows so far. The last one of the sort is at the top.
    heap: BinaryHeap<Ranked<'t>>,
}

impl<'t> Top<'t> {
    pub(super) fn new(terms: &'t [Term], end: usize) -> Self {
        Top {
            terms,
            end,
            next: 0,
            heap: BinaryHeap::new(),
        }
    }

    /// The number of rows that it holds: `end` at most.
    pub(super) fn held(&self) -> usize {
        self.heap.len()
    }

    /// Takes one row. A text value in the column of a term is the error of `sort`.
    pub(super) fn push(&mut self, row: Vec<Cell>) -> Result<(), Error> {
        no_text(&row, self.terms)?;
        self.heap.push(Ranked {
            row,
            at: self.next,
            terms: self.terms,
        });
        self.next += 1;
        if self.heap.len() > self.end {
            self.heap.pop();
        }
        Ok(())
    }

    /// The rows in the order of the sort.
    pub(super) fn into_rows(self) -> Vec<Vec<Cell>> {
        let sorted = self.heap.into_sorted_vec();
        sorted.into_iter().map(|ranked| ranked.row).collect()
    }
}

/// True when it is sure which rows are before the place `at` of the sorted `rows`, from 1 to
/// the last row: the two rows there differ in a term, or each row that is equal to them in
/// the terms has the same values in the first `width` values, with the same types. With no
/// term, `ordered` says that the order of the rows is sure. `first` in the module `tables`
/// and the module `limit` cut the rows only there.
/// Measurements: `docs/sqlite-measurements.md`, sections `first` and `mod limit`.
pub(super) fn sure(
    rows: &[Vec<Cell>],
    terms: &[Term],
    at: usize,
    ordered: bool,
    width: usize,
) -> bool {
    let (before, after) = rows.split_at(at);
    let (Some(last), Some(next)) = (before.last(), after.first()) else {
        return true;
    };
    if terms.is_empty() && ordered || compare_rows(last, next, terms).is_ne() {
        return true;
    }
    let equal = |row: &&Vec<Cell>| compare_rows(row, last, terms).is_eq();
    let same = |row: &Vec<Cell>| {
        let mut pairs = row.iter().zip(last).take(width);
        pairs.all(|(value, other)| value.identical(other))
    };
    before.iter().rev().take_while(equal).all(same) && after.iter().take_while(equal).all(same)
}

/// True when the order of the sorted `rows` is sure at each place, as `sure` says for one
/// place: two rows next to each other differ in a term, or have the same values in the first
/// `width` values, with the same types.
pub(super) fn sure_everywhere(rows: &[Vec<Cell>], terms: &[Term], width: usize) -> bool {
    rows.windows(2).all(|pair| {
        let same = |(value, other): (&Cell, &Cell)| value.identical(other);
        compare_rows(&pair[0], &pair[1], terms).is_ne()
            || pair[0].iter().zip(&pair[1]).take(width).all(same)
    })
}

#[cfg(test)]
mod tests;
