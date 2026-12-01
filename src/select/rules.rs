//! The rules of an expression that do not depend on a row. They come from the tree.
//!
//! `check` walks a tree in the order of the tokens and gives the first error: the height of
//! the tree, an aggregate function where it is an error, a wrong number of arguments, and
//! the error of the place where the parser stopped.
//! Measurements: `docs/sqlite-measurements.md`, section `Shape`.

use super::tree::{After, Expr, Function, Id, Start, Tree};
use super::{MAX_EXPR_HEIGHT, MAX_FUNCTION_ARGS};
use crate::Error;

/// What an operator needs to know of an operand: its height in SQLite's expression tree.
/// Height 1: a literal, `NULL`, `COUNT(*)`, a column, and an `AND` with the integer literal 0.
/// Height 2: a column with its table in front. Parentheses add nothing. Each other form has the
/// height of its highest part plus 1, but `BETWEEN` and `IN` have rules of their own. Sections of
/// `docs/sqlite-measurements.md`: `Shape`, `Parser::column`, `Parser::between`, `Parser::in_list`.
#[derive(Clone, Copy)]
struct Shape {
    height: usize,
    /// True when the expression is the integer literal 0 for SQLite's parser.
    /// Only `AND` reads it.
    zero: bool,
    /// True when the expression has no column and no aggregate function in it.
    /// Only `IN` with one element reads it.
    constant: bool,
}

impl Shape {
    /// An expression of height 1.
    fn leaf(constant: bool) -> Shape {
        Shape {
            height: 1,
            zero: false,
            constant,
        }
    }

    /// An expression that is one level above operands, and `below` is the height of the
    /// highest operand.
    fn above(below: usize, constant: bool) -> Result<Shape, Error> {
        if below >= MAX_EXPR_HEIGHT {
            return Err(too_high());
        }
        Ok(Shape {
            height: below + 1,
            zero: false,
            constant,
        })
    }
}

/// Checks the rules of the expression `id`, and gives its height or its first error in the
/// order of the tokens. `no_aggregates` is true when an aggregate function is an error: in the `VALUES`
/// of an `INSERT`, and in the `WHERE` of a `SELECT` and of a `DELETE`. `Rules::aggregate`
/// has the reason.
pub(super) fn check(tree: &Tree<'_>, id: Id, no_aggregates: bool) -> Result<usize, Error> {
    let rules = Rules {
        tree,
        no_aggregates,
        names: true,
    };
    rules.shape(id, false).map(|shape| shape.height)
}

/// The error of SQLite for an expression tree that is higher than `MAX_EXPR_HEIGHT`.
pub(super) fn too_high() -> Error {
    Error(format!(
        "Expression tree is too large (maximum depth {MAX_EXPR_HEIGHT})"
    ))
}

#[derive(Clone, Copy)]
struct Rules<'t, 'a> {
    tree: &'t Tree<'a>,
    no_aggregates: bool,
    /// True when a name that is no column is an error. `dropped` sets it to false.
    names: bool,
}

impl Rules<'_, '_> {
    /// The shape of the expression `id`.
    /// `in_aggregate` is true for an expression in the argument of an aggregate function.
    fn shape(&self, id: Id, in_aggregate: bool) -> Result<Shape, Error> {
        // The operators above the left operand that is in work, from the top down, each with
        // its left operand.
        let mut chain = Vec::new();
        let mut at = id;
        let mut shape = loop {
            match self.tree.get(at) {
                Expr::After { left, rest } => {
                    chain.push((rest, *left));
                    at = *left;
                }
                Expr::Start(start) => break self.start(start, in_aggregate),
            }
        };
        while let Some((rest, left)) = chain.pop() {
            shape = self.after(rest, left, shape, in_aggregate);
        }
        shape
    }

    /// The shape of `left AND right`, where `left_id` has the shape `left`. An `AND` with the
    /// integer literal 0 as an operand is the literal 0 for SQLite's parser, with height 1, and
    /// a name that is no column is no error in its operands (`dropped`).
    /// Measurements: `docs/sqlite-measurements.md`, sections `Parser::and` and `Shape`.
    fn and(
        &self,
        left_id: Id,
        left: Result<Shape, Error>,
        right_id: Id,
        in_aggregate: bool,
    ) -> Result<Shape, Error> {
        let right = self.shape(right_id, in_aggregate);
        let zero = |shape: &Result<Shape, Error>| shape.as_ref().is_ok_and(|shape| shape.zero);
        if zero(&left) || zero(&right) {
            let left = self.dropped(left, left_id, in_aggregate)?;
            let right = self.dropped(right, right_id, in_aggregate)?;
            return Ok(Shape {
                height: 1,
                zero: true,
                constant: left.constant && right.constant,
            });
        }
        let (left, right) = (left?, right?);
        Shape::above(
            left.height.max(right.height),
            left.constant && right.constant,
        )
    }

    /// The shape of `left IN ()`, or of `left NOT IN ()` when `not` is true, where `left_id` has
    /// the shape `left`: the literal 0 or 1, with height 1. SQLite's parser drops the left
    /// operand (`dropped`). Measurements: `docs/sqlite-measurements.md`, `Parser::in_list`.
    fn empty_in(
        &self,
        left_id: Id,
        left: Result<Shape, Error>,
        not: bool,
        in_aggregate: bool,
    ) -> Result<Shape, Error> {
        let left = self.dropped(left, left_id, in_aggregate)?;
        Ok(Shape {
            height: 1,
            zero: !not,
            constant: left.constant,
        })
    }

    /// The shape of the operand `id` of an `AND` with the literal 0, or of `IN ()`, whose
    /// shape is `shape`. SQLite's parser drops that operand before it reads the names, so a
    /// name that is no column is no error in it. Each other error of it stays an error.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::and`.
    fn dropped(
        &self,
        shape: Result<Shape, Error>,
        id: Id,
        in_aggregate: bool,
    ) -> Result<Shape, Error> {
        match shape {
            Err(_) if self.names => Rules {
                names: false,
                ..*self
            }
            .shape(id, in_aggregate),
            shape => shape,
        }
    }

    /// The shape of an expression that does not start with an operand.
    fn start(&self, start: &Start<'_>, in_aggregate: bool) -> Result<Shape, Error> {
        match start {
            // Each spelling of zero is the literal 0 for SQLite's parser: the section `Shape`
            // has the queries with `0`, `00` and `(0)`.
            Start::Integer(integer) => Ok(Shape {
                height: 1,
                zero: *integer == 0,
                constant: true,
            }),
            // A real literal is a leaf, as an integer literal is. Its height is not measured.
            // The real literal `0.0` is not taken as the literal 0 of an `AND`, so such an
            // `AND` has the height of an operator: that gives an error and never a value.
            Start::Real(_) => Ok(Shape::leaf(true)),
            Start::Null => Ok(Shape::leaf(true)),
            Start::Column { with_table, .. } | Start::Outer { with_table, .. } => {
                if *with_table {
                    Shape::above(1, false)
                } else {
                    Ok(Shape::leaf(false))
                }
            }
            // One level above the highest expression of the subquery.
            // Measurements: `docs/sqlite-measurements.md`, section `Parser::subselect`.
            Start::Subquery { height, .. } => Shape::above(*height, false),
            Start::Plus(operand) | Start::Minus(operand) | Start::Not(operand) => {
                let operand = self.shape(*operand, in_aggregate)?;
                Shape::above(operand.height, operand.constant)
            }
            Start::CountStar { name } => {
                self.aggregate(name, in_aggregate)?;
                Ok(Shape::leaf(false))
            }
            Start::Call {
                name,
                function,
                args,
                ..
            } => {
                let aggregate = function.is_aggregate();
                if aggregate {
                    self.aggregate(name, in_aggregate)?;
                }
                // The height of the highest argument.
                let mut below = 0;
                let mut constant = !aggregate;
                for (index, arg) in args.iter().enumerate() {
                    let arg = self.shape(*arg, in_aggregate || aggregate)?;
                    below = below.max(arg.height);
                    constant &= arg.constant;
                    // The source of the limit is at `MAX_FUNCTION_ARGS`.
                    if index >= MAX_FUNCTION_ARGS {
                        return Err(Error(format!("too many arguments on function {name}")));
                    }
                }
                arguments(name, *function, args.len())?;
                Shape::above(below, constant)
            }
            Start::Cast { operand, .. } => {
                let operand = self.shape(*operand, in_aggregate)?;
                Shape::above(operand.height, operand.constant)
            }
            Start::Case {
                base,
                whens,
                otherwise,
            } => {
                // The parts in the order of the tokens.
                let parts = base
                    .iter()
                    .chain(whens.iter().flat_map(|(when, then)| [when, then]))
                    .chain(otherwise);
                // The height of the highest part.
                let mut below = 0;
                let mut constant = true;
                for part in parts {
                    let part = self.shape(*part, in_aggregate)?;
                    below = below.max(part.height);
                    constant &= part.constant;
                }
                Shape::above(below, constant)
            }
            // A name that is no column, in an operand that SQLite's parser drops: `dropped`.
            Start::Broken { name: true, .. } if !self.names => Ok(Shape::leaf(false)),
            Start::Broken { parts, error, .. } => {
                for part in parts {
                    self.shape(*part, in_aggregate)?;
                }
                Err(Error(error.clone()))
            }
        }
    }

    /// The shape of an operator after its left operand `left_id`, which has the shape `left`.
    /// The error of the left operand is before the errors of the right one.
    fn after(
        &self,
        rest: &After<'_>,
        left_id: Id,
        left: Result<Shape, Error>,
        in_aggregate: bool,
    ) -> Result<Shape, Error> {
        match rest {
            After::And(right) => self.and(left_id, left, *right, in_aggregate),
            After::EmptyIn { not } => self.empty_in(left_id, left, *not, in_aggregate),
            After::Arithmetic(_, right) | After::Comparison(_, right) | After::Or(right) => {
                let left = left?;
                let right = self.shape(*right, in_aggregate)?;
                Shape::above(
                    left.height.max(right.height),
                    left.constant && right.constant,
                )
            }
            After::IsNull { .. } | After::Not => {
                let left = left?;
                Shape::above(left.height, left.constant)
            }
            // The height is the height of the left operand plus 1.
            // Measurements: `docs/sqlite-measurements.md`, section `Parser::between`.
            After::Between { low, high } => {
                let left = left?;
                let low = self.shape(*low, in_aggregate)?;
                let high = self.shape(*high, in_aggregate)?;
                Shape::above(left.height, left.constant && low.constant && high.constant)
            }
            After::In { list } => {
                let left = left?;
                // The height of the highest element.
                let mut below = 0;
                let mut constant = true;
                for element in list {
                    let element = self.shape(*element, in_aggregate)?;
                    below = below.max(element.height);
                    constant &= element.constant;
                }
                // The unary `+` that SQLite's parser puts on one constant element.
                // An element with a column in it is not constant. Measured on SQLite 3.46.1 with a
                // table `t(a)` of one row, `~` as the operator of the chain and `1 IN (<chain> a)`:
                // a chain of 998 works and a chain of 999 is an error, so the element of height 999
                // counts with no level more. With a constant element and a column on the left,
                // `a IN (<chain> 1)`, a chain of 997 works and a chain of 998 is an error.
                // The section `Parser::in_list` has the rule for an aggregate function.
                if list.len() == 1 && constant {
                    below = Shape::above(below, constant)?.height;
                }
                Shape::above(left.height.max(below), left.constant && constant)
            }
            // The height of the highest of the left operand and the subquery, plus 1.
            // Measurements: `docs/sqlite-measurements.md`, section `Parser::subselect`.
            After::InSelect { height, .. } => Shape::above(left?.height.max(*height), false),
        }
    }

    /// The error for an aggregate function with the name `name` where it is an error: in a
    /// statement with a table, and in the argument of an aggregate function.
    /// It is an error at the name, before each error of the arguments.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::call`.
    fn aggregate(&self, name: &str, in_aggregate: bool) -> Result<(), Error> {
        // "An aggregate sees one value" is the rule of a SELECT without FROM only. In the
        // items of a SELECT with FROM, the module `aggregate` computes it over all rows.
        // In the VALUES of an INSERT, SQLite 3.46.1 gives "misuse of aggregate function
        // COUNT()" for `INSERT INTO t VALUES(COUNT(*), 1)`, and the same for `MAX(1)`.
        // In a WHERE it gives "misuse of aggregate function MAX()" for
        // `SELECT a FROM t WHERE MAX(a) > 0`.
        if self.no_aggregates {
            return Err(Error(format!(
                "the aggregate function {name} is not supported in a statement with a table"
            )));
        }
        // SQLite 3.49.1 gives "misuse of aggregate function COUNT()" for `SELECT MAX(COUNT(*))`.
        if in_aggregate {
            return Err(Error(format!("misuse of aggregate function {name}")));
        }
        Ok(())
    }
}

/// The error for a call of `function` with `count` arguments, when the engine has no such
/// call. `name` is the name as written.
/// With two or more arguments, `MIN` and `MAX` are scalar functions in SQLite: see
/// `max(X,Y,...)` in https://www.sqlite.org/lang_corefunc.html. They are not built.
fn arguments(name: &str, function: Function, count: usize) -> Result<(), Error> {
    match (function, count) {
        (Function::Coalesce, 2..) | (Function::Nullif, 2) | (Function::Abs, 1) => Ok(()),
        (Function::Changes, 0) => Ok(()),
        (Function::Count | Function::Min | Function::Max | Function::Sum | Function::Avg, 1) => {
            Ok(())
        }
        (Function::Min | Function::Max, 2..) => Err(Error(format!(
            "the function {name} with more than one argument is not supported"
        ))),
        _ => Err(Error(format!(
            "wrong number of arguments to function {name}"
        ))),
    }
}
