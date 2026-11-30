//! The expression tree that the parser gives.
//!
//! The parser reads the tokens of a statement one time and adds each expression to a `Tree`.
//! The module `rules` checks a tree, and the module `compute` computes its value for a row.
//! The expressions of a statement are in one list and an operand is an index of that list.
//! So a chain of a million operators is dropped with no recursion.
//! An operator after its left operand is an `After`. Each function that walks a tree goes
//! down the left operands in a loop, so a long chain of operators is no deep recursion.

use crate::lexer::Token;

/// The place of one expression in a `Tree`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Id(usize);

/// The expressions of one statement.
#[derive(Default)]
pub(super) struct Tree<'a> {
    nodes: Vec<Expr<'a>>,
}

impl<'a> Tree<'a> {
    /// Adds an expression. Its operands are in the tree before it.
    pub(super) fn add(&mut self, expr: Expr<'a>) -> Id {
        self.nodes.push(expr);
        Id(self.nodes.len() - 1)
    }

    pub(super) fn get(&self, id: Id) -> &Expr<'a> {
        &self.nodes[id.0]
    }

    /// Adds the expressions that are directly inside the expression `id` to `into`: its
    /// operands, its arguments and its parts. The module `aggregate` walks a tree with it.
    pub(super) fn parts(&self, id: Id, into: &mut Vec<Id>) {
        match self.get(id) {
            Expr::After { left, rest } => {
                into.push(*left);
                match rest {
                    After::Arithmetic(_, right)
                    | After::Comparison(_, right)
                    | After::And(right)
                    | After::Or(right) => into.push(*right),
                    After::Between { low, high } => into.extend([*low, *high]),
                    After::In { list } => into.extend(list),
                    After::IsNull { .. }
                    | After::EmptyIn { .. }
                    | After::InSelect { .. }
                    | After::Not => {}
                }
            }
            Expr::Start(start) => match start {
                Start::Integer(_)
                | Start::Real(_)
                | Start::Null
                | Start::Column { .. }
                | Start::Outer { .. }
                | Start::Subquery { .. }
                | Start::CountStar { .. } => {}
                Start::Plus(operand) | Start::Minus(operand) | Start::Not(operand) => {
                    into.push(*operand);
                }
                Start::Call { args, .. } => into.extend(args),
                Start::Cast { operand, .. } => into.push(*operand),
                Start::Case {
                    base,
                    whens,
                    otherwise,
                } => {
                    into.extend(base);
                    into.extend(whens.iter().flat_map(|(when, then)| [*when, *then]));
                    into.extend(otherwise);
                }
                Start::Broken { parts, .. } => into.extend(parts),
            },
        }
    }
}

/// One expression.
pub(super) enum Expr<'a> {
    /// An expression that does not start with an operand.
    Start(Start<'a>),
    /// An operator after its left operand `left`.
    After { left: Id, rest: After<'a> },
}

/// An expression that does not start with an operand.
pub(super) enum Start<'a> {
    Integer(i64),
    /// A real literal.
    Real(f64),
    Null,
    /// A column of a table of the `FROM`: its index in the row of all tables.
    /// `with_table` is true for `<table> . <column>`.
    Column {
        index: usize,
        with_table: bool,
    },
    /// In a subquery, a column of a table of the `FROM` of the query around it: its index in
    /// the row of that query. `with_table` is true for `<table> . <column>`.
    Outer {
        index: usize,
        with_table: bool,
    },
    /// `( <select> )` as an operand, or `EXISTS ( <select> )` when `exists` is true.
    /// `index` is the place of the subquery in the list of the parser, `height` is the height
    /// of its highest expression, and `outer` has the columns of this query that it names.
    Subquery {
        index: usize,
        exists: bool,
        height: usize,
        outer: Vec<usize>,
    },
    /// Unary `+`.
    Plus(Id),
    /// Unary `-`.
    Minus(Id),
    /// `NOT` in front of its operand.
    Not(Id),
    /// `COUNT ( * )`, with the name as written.
    CountStar {
        name: &'a str,
    },
    /// A function call with its arguments, and the name as written.
    /// `distinct` is true for a `DISTINCT` in front of the argument of an aggregate function.
    /// Only a `SELECT` with `FROM` reads it: the module `aggregate`.
    Call {
        name: &'a str,
        function: Function,
        args: Vec<Id>,
        distinct: bool,
    },
    /// `CAST ( operand AS INTEGER )`, or `AS REAL` when `to_real` is true.
    Cast {
        operand: Id,
        to_real: bool,
    },
    /// `CASE [base] WHEN when THEN then {WHEN when THEN then} [ELSE otherwise] END`.
    Case {
        base: Option<Id>,
        whens: Vec<(Id, Id)>,
        otherwise: Option<Id>,
    },
    /// The place where the parser stopped: an error of the syntax, or a name that is no
    /// column. `parts` are the expressions that the parser read before it and that are in no
    /// other expression. `rules` gives `error` after the errors of the parts, so a statement
    /// with two errors gives the first one in the order of the tokens.
    Broken {
        parts: Vec<Id>,
        error: String,
    },
}

/// An operator after its left operand.
pub(super) enum After<'a> {
    /// `+ - * / %` and the right operand.
    Arithmetic(Token<'a>, Id),
    /// `= <> < <= > >=` and the right operand.
    Comparison(Token<'a>, Id),
    And(Id),
    Or(Id),
    /// `IS NULL`, or `IS NOT NULL` when `not` is true.
    IsNull {
        not: bool,
    },
    /// `BETWEEN low AND high`.
    Between {
        low: Id,
        high: Id,
    },
    /// `IN ( list )` with one element or more.
    In {
        list: Vec<Id>,
    },
    /// `IN ( )`, or `NOT IN ( )` when `not` is true.
    EmptyIn {
        not: bool,
    },
    /// `IN ( <select> )`. `index` is the place of the subquery in the list of the parser, and
    /// `height` is the height of the highest expression of the subquery.
    InSelect {
        index: usize,
        height: usize,
    },
    /// The `NOT` of `NOT BETWEEN` and of `NOT IN` with one element or more, or with a
    /// subquery. The left operand is the `BETWEEN` or the `IN`.
    Not,
}

/// The functions that the engine has.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Function {
    Coalesce,
    Nullif,
    Abs,
    Count,
    Min,
    Max,
    Sum,
    Avg,
}

impl Function {
    /// The function with this name. Function names are case-insensitive.
    pub(super) fn named(name: &str) -> Option<Function> {
        match name.to_ascii_uppercase().as_str() {
            "COALESCE" => Some(Function::Coalesce),
            "NULLIF" => Some(Function::Nullif),
            "ABS" => Some(Function::Abs),
            "COUNT" => Some(Function::Count),
            "MIN" => Some(Function::Min),
            "MAX" => Some(Function::Max),
            "SUM" => Some(Function::Sum),
            "AVG" => Some(Function::Avg),
            _ => None,
        }
    }

    /// True for the functions of https://www.sqlite.org/lang_aggfunc.html.
    pub(super) fn is_aggregate(self) -> bool {
        !matches!(self, Function::Coalesce | Function::Nullif | Function::Abs)
    }
}
