# SQLite measurements

This file has the measurements of SQLite that the engine copies its rules from.
A measurement is a query, and what SQLite gave for it.
They are the evidence for rule 5 of `AGENTS.md`: take SQLite's behaviour from a source, not from memory.

- Each section has the name of one item of the code in `src/`: a module, a constant, a type or a function.
- The first line of a section names the file of the item.
- The comment above the item in the code has the rule in short, and it names its section here.
- Each section names the version of SQLite of its measurements. Most are from SQLite 3.46.1.
- "Here" in a section is this engine, and "there" is SQLite.
- A new measurement goes into the section of its item. A new item gets a new section.

The text of each section was the comment of the item before ticket #102.
A comment inside a function body is still in the code. A section has a copy of each such comment that has a measurement.
The comments of the unit tests are not in this file.

## mod select

In `src/select.rs`: the module comment.

Before ticket #199 each function argument and each part of a `CASE` was computed.
SQLite 3.49.1 does not compute the arguments of `COALESCE` after the first one that is not NULL:
`SELECT COALESCE(1, abs(-9223372036854775807 - 1))` gives 1 there.
SQLite 3.46.1 does not compute the parts of a `CASE` after the first match:
`SELECT CASE WHEN 1 THEN 2 ELSE abs(-9223372036854775807 - 1) END` gives 2 there.
Since ticket #199 the engine gives the same two values. A `CASE`, `COALESCE`, a list of `IN`
and an `AND` or `OR` in a condition of a `CASE` compute their parts up to the one that decides.
Since ticket #219 so does the `WHERE` of one table that SQLite reads with no index.
The sections `Parser::case`, `Parser::call`, `Parser::expr`, `Parser::in_list`,
`Compute::holds` and `where_terms` have the measurements.

## MAX_DEPTH

In `src/select.rs`.

ponytail: a fixed limit on nested parentheses and unary operators.
Deeper input is an error and not a stack overflow.
This is the engine's own limit on the recursion of the parser. It is not a limit of SQLite,
and it is not the height that `MAX_EXPR_HEIGHT` bounds.
SQLite 3.46.1 gives 7 for `SELECT (((7)))` with 1001 pairs of parentheses and with 1002
pairs, so SQLite has no limit of 1000 there. It also accepts 999 unary minus signs.
This limit stops both at 100. Raise the limit if real queries need it.

## MAX_COLUMNS

In `src/select.rs`.

The highest number of result columns of a SELECT.
https://www.sqlite.org/limits.html: "The default setting for SQLITE_MAX_COLUMN is 2000",
and it bounds "the number of columns in the result set of a SELECT statement".
SQLite 3.46.1 gives a row for a SELECT with 2000 columns and
"too many columns in result set" for 2001.

## MAX_FUNCTION_ARGS

In `src/select.rs`.

The highest number of arguments of a function call.
https://www.sqlite.org/limits.html, SQLITE_MAX_FUNCTION_ARG: "the default was raised to 1000
beginning with SQLite version 3.48.0 (2025-01-14)".
SQLite 3.46.1 has the older limit of 127, so this value is from the document only.

## Deferred::computed

In `src/select/value.rs`. Before ticket #103 the item was `Parser::computed` in `src/select.rs`.

The value of arithmetic. An error is kept in the `Deferred`, and the value is then NULL.

Each error of arithmetic here is a value that this engine does not compute and SQLite
does: a real number after an integer overflow, or an infinity.
SQLite 3.46.1 gives `real` five times for `SELECT typeof(9223372036854775807 + 1),
typeof((-9223372036854775807 - 1) / -1), typeof(- (-9223372036854775807 - 1)),
typeof(9223372036854775807 * 2), typeof(-9223372036854775807 - 2)`, and `real` for the
`typeof` of the product of 17 times `CAST(9223372036854775807 AS REAL)`.
So the statement is an error when a result needs that value, and it is not an error
when SQLite's result does not depend on it. An `IN` removes such an error, and since ticket
#199 an `AND` or an `OR` whose other operand decides: the section `Parser::expr`.
The NULL is a placeholder: a statement with an error that is left returns no value.

## Parser::expr

In `src/select.rs`.

`and {OR and}`

The precedence of the operators is the table in section 2 of
https://www.sqlite.org/lang_expr.html. From the lowest to the highest:
`OR`, `AND`, `NOT`, the row of `=`, `IS`, `BETWEEN` and `IN`, the row of `<`, `+ -`,
`* / %`, unary.
Operators of one row group from left to right.

The three-valued logic is from https://www.sqlite.org/nulls.html and from SQLite 3.46.1:
`SELECT NULL OR 1, 1 OR NULL, NULL OR 0, 0 OR NULL, NULL OR NULL` gives
`1, 1, NULL, NULL, NULL`.
A value is true when it is not 0 and not NULL: `SELECT 0 OR - 3` gives 1.

Ticket #199 measured when SQLite computes the right operand, on SQLite 3.46.1 with `yt sqlite`.
`E` is `abs(-9223372036854775807 - 1)`, which is "integer overflow" in SQLite too. `t(a, b)` has
the rows `(1, 10)`, `(2, 20)` and `(NULL, 30)`, and `R` is `abs(-9223372036854775807 - (b = 10))`:
"integer overflow" on the row with `b = 10`, and 9223372036854775807 on the other rows.

Outside a condition (an item, an operand, a `WHEN` of a `CASE` with a base) SQLite computes
both operands, but for an `AND` with the literal 0 (the section `Parser::and`):
- `SELECT 1 OR E`, `SELECT E OR 1`, `SELECT NULL AND E`, `SELECT 1 AND E`, `SELECT 0 OR E` and
  `SELECT NULL OR E` give "integer overflow".
- `SELECT a, a = 1 OR R FROM t`, `SELECT a, a <> 1 AND R FROM t`, `SELECT a, 1 OR R FROM t`,
  `SELECT a, R OR a = 1 FROM t`, `SELECT a, NOT (a = 1 OR R) FROM t` and
  `SELECT a, (a = 1 OR R) + 0 FROM t` give "integer overflow": the right operand is computed on
  the row where the left one decides.
- `SELECT 1 OR 9223372036854775807 + 1`, `SELECT 9223372036854775807 + 1 OR 1`,
  `SELECT 1 - 1 AND 9223372036854775807 + 1` and `SELECT 9223372036854775807 + 1 AND 1 - 1` give
  `1, 1, 0, 0`. The overflow is a real number there, and the other operand decides.
- `SELECT 1 OR (SELECT a FROM u)` and `SELECT 1 OR (SELECT a FROM u GROUP BY a)` give 1 for a
  table `u(a)` with the rows 1 and 2.
So the engine computes both operands there. When one operand has no error and is 0 for an
`AND`, or true for an `OR`, the errors of the other operand that `Deferred::computed` keeps are
removed. So the engine gives the result of SQLite for each statement of the four points, but
one: an error of `abs`, of a text and of a subquery stays, and `SELECT 1 OR (SELECT a FROM u
GROUP BY a)` is an error here, because the order of the groups is not sure (the section `first`).

In a condition SQLite computes the right operand only when the decision depends on it. A
condition is a `WHEN` of a `CASE` without a base, a `WHERE` and a `HAVING`:
- `SELECT a, CASE WHEN a = 1 OR R THEN 1 ELSE 0 END FROM t` gives `(1, 1)`, `(2, 1)` and
  `(NULL, 1)`, and `SELECT a, CASE WHEN a <> 1 AND R THEN 1 ELSE 0 END FROM t` gives `(1, 0)`,
  `(2, 1)` and `(NULL, 0)`.
- `SELECT a FROM t WHERE a = 1 OR R` gives the three rows, `SELECT a FROM t WHERE a <> 1 AND R`
  gives `2`, `SELECT a FROM t WHERE R AND a <> 1` gives "integer overflow", and
  `SELECT a FROM t WHERE (a = 1 OR R) = 1` gives "integer overflow": under `=` the `OR` is an
  operand.
- `SELECT a FROM t GROUP BY a HAVING a <> 1 AND abs(-9223372036854775807 - (a = 1))` gives `2`.
The section `Parser::case` has the rule of a condition of a `CASE`, and the engine follows it.

Before ticket #219 a `WHERE` did not follow it here. SQLite's planner picks the order of the
terms of a `WHERE`, so the order of the tokens does not tell which term SQLite computes first:
- A term with no column is computed one time before the rows: `SELECT a FROM t WHERE a = 5 AND
  E`, `SELECT a FROM t WHERE a = 5 AND E > 0` and `SELECT a FROM e WHERE E` (a table `e` with no
  row) give "integer overflow".
- A term with a subquery that names the outer query comes after the other terms:
  `SELECT a FROM t WHERE (SELECT abs(-9223372036854775807 - (t.b = 10))) AND a <> 1` gives `2`.
- `SELECT a FROM t WHERE a = 1 OR a = 2 OR abs(-9223372036854775807 - (b = 30))` gives "integer
  overflow". The row `(NULL, 30)` needs the third operand there, so this one follows the order
  of the tokens too.
So the engine computed both operands of `AND` and `OR` in a `WHERE` and in a `HAVING`, and it
gave "integer overflow" for `SELECT a FROM t WHERE a <> 1 AND R`, where SQLite gives `2`.
Since ticket #219 a `WHERE` on one table that SQLite reads with no index follows the order of
SQLite: the section `where_terms` has the rules and the measurements. Each other `WHERE` and
each `HAVING` computes both operands as before: an error and never a value that SQLite does not
give.

## Parser::and

In `src/select.rs`.

`equality {AND equality}`

SQLite 3.46.1: `SELECT NULL AND 0, 0 AND NULL, NULL AND 1, 1 AND NULL, NULL AND NULL` gives
`0, 0, NULL, NULL, NULL`, and `SELECT 2 AND - 3` gives 1.
There is no level for `NOT` between this one and `equality`.
A `NOT` is read in `unary`, and the comment there says why.

An `AND` with the integer literal 0 as an operand is the literal 0 for SQLite's parser,
with height 1. The section `Shape` has the queries.

So SQLite computes no operand of such an `AND`, and it does not read the names in them.
Measured on SQLite 3.46.1 for ticket #199, with `E` as `abs(-9223372036854775807 - 1)`, the table
`t` and `R` of the section `Parser::expr`, and a table `u(a)` with the rows 1 and 2:
- `SELECT 0 AND E`, `SELECT E AND 0`, `SELECT 0 AND 9223372036854775807 + 1`,
  `SELECT 0 AND (SELECT a FROM u)`, `SELECT (1 IN ()) AND E`, `SELECT E AND (2 IN ())` and
  `SELECT 1 IN (1, E) AND 0` give 0, and `SELECT a, 0 AND R FROM t` gives 0 for each row.
- `SELECT 0 AND nosuch`, `SELECT nosuch AND 0`, `SELECT 0 AND (SELECT nosuch FROM u)`,
  `SELECT 0 AND (SELECT a FROM nosuch)`, `SELECT 0 AND abs(1, 2)` and
  `SELECT 0 AND max(count(*))` give 0, and `SELECT a, 0 AND nosuch FROM t` gives 0 for each row.
- `SELECT CASE WHEN 0 AND E THEN 1 ELSE 2 END` gives 2, and `SELECT a FROM t WHERE 0 AND E`
  gives no row.
The function `zero` in `src/select/compute.rs` is the rule of such an `AND`, and `Compute::value`
computes no operand of it: the statements of the first and third points give the values of
SQLite here. Before ticket #219 the parser read the names, and `rules` checked each part, before
a value was computed, so the second point was an error here: "no such column: nosuch" for the
table `t`.

A name that is no column, ticket #219. Measured on SQLite 3.46.1 with `yt sqlite`, with the
table `t` of the section `Parser::expr`, a table `e(a INTEGER, b INTEGER)` with no row, and `E`:
- With no `FROM`: `SELECT 0 AND nosuch`, `SELECT nosuch AND 0`, `SELECT 0 AND nosuch.x`,
  `SELECT 0 AND t.a`, `SELECT 0 AND (1 AND nosuch)`, `SELECT nosuch AND (1 AND 0)`,
  `SELECT 0 AND nosuch AND nosuch2`, `SELECT 0 AND (nosuch + abs(1, 2))` and
  `SELECT 0 AND nosuch(1)` give 0, and `SELECT (0 AND nosuch) + 1` gives 1.
- The left operand of `IN ()` is dropped too: `SELECT nosuch IN ()` and `SELECT nosuch NOT IN ()`
  give `0` and `1`, and `SELECT a, nosuch IN () FROM t` gives 0 for each row.
- `SELECT 1 AND nosuch`, `SELECT 1 OR nosuch`, `SELECT 1 IN (1, nosuch)`,
  `SELECT 1 BETWEEN 2 AND nosuch` and `SELECT 0 AND nosuch, nosuch` give "no such column:
  nosuch": SQLite drops no other operand before it reads the names.
- `SELECT 0 AND (` and `SELECT 0 AND nosuch +` give "incomplete input".
- With `FROM`: `SELECT a, 0 AND nosuch FROM t`, `SELECT a, nosuch AND 0 FROM t`,
  `SELECT a, 0 AND t.nosuch FROM t` and `SELECT a, 0 AND x.a FROM t` give 0 for each row,
  `SELECT a FROM t WHERE 0 AND nosuch`, `SELECT a FROM t WHERE nosuch AND 0` and
  `SELECT 0 AND nosuch FROM e` give no row, `SELECT a FROM t WHERE a = 1 OR (0 AND nosuch)`
  gives `1`, `SELECT COUNT(*) FROM t WHERE 0 AND nosuch` gives 0, and
  `SELECT a FROM t GROUP BY a HAVING 0 AND nosuch` gives no row.
- `SELECT a FROM t WHERE a = 1 OR nosuch`, `SELECT a FROM t WHERE a <> 1 AND nosuch` and
  `SELECT a, 1 AND nosuch FROM t` give "no such column: nosuch".
- In each other place of an expression: `SELECT CASE WHEN 0 AND nosuch THEN 1 ELSE 2 END` gives 2,
  `SELECT COALESCE(NULL, 0 AND nosuch)` gives 0, `SELECT 1 IN (1, 0 AND nosuch)` gives 1,
  `SELECT (SELECT 0 AND nosuch)` gives 0, `SELECT a, (SELECT 0 AND nosuch FROM e) FROM t` gives
  NULL for each row, and `SELECT a FROM t LIMIT 0 AND nosuch` and `SELECT 1 LIMIT 0 AND nosuch`
  give no row. `SELECT a FROM t LIMIT 1 OFFSET 0 AND nosuch` gives `1`.
- `DELETE FROM t WHERE 0 AND nosuch` and `DELETE FROM t WHERE a = 9 AND (0 AND nosuch)` remove
  no row, and `INSERT INTO e VALUES (0 AND nosuch, 1)` adds the row `(0, 1)`.
- In an `ORDER BY` and a `GROUP BY` such an `AND` is the number 0: the section `terms`.
- `SELECT 0 AND COUNT(*) FROM t`, `SELECT nosuch IN () AND COUNT(*) FROM t` and
  `SELECT 0 AND SUM(nosuch) FROM t` give 0 for each of the three rows: a dropped aggregate
  function makes no aggregate query.
Since ticket #219 the parser reads on after a name that is no column (`Parser::no_column`), and
`rules` gives its error only outside the operands of such an `AND` and of `IN ()`.
`aggregate::find` looks into no such operand. Before ticket #219 `SELECT 0 AND COUNT(*) FROM t`
gave one row here. The engine gives the value of SQLite for each statement above, but
`SELECT 0 AND (nosuch + abs(1, 2))` and `SELECT 0 AND nosuch(1)`. They are errors here: only a
name is no error in a dropped operand, and the other errors of the rules stay. With no `FROM`,
the error for a name here is the one of a token that the grammar does not permit, as before:
"unsupported syntax at Word("nosuch")".

## Parser::equality

In `src/select.rs`.

`comparison {(= | == | <> | !=) comparison | IS [NOT] NULL
| [NOT] BETWEEN equality AND comparison | [NOT] IN ( [expr {, expr}] )}`

`BETWEEN` and `IN` are in the row of `=` too. `between` and `in_list` have their rules.
SQLite 3.46.1: `SELECT 2 = 2 BETWEEN 1 AND 1, 3 < 2 BETWEEN 0 AND 0, 1 = 2 IN (0),
1 < 2 IN (1), 1 IS NULL IN (0), 2 IN (2) BETWEEN 1 AND 1` gives `1, 1, 1, 1, 1, 1`.

`IS` and `IS NOT` are in the row of `=`, so they group from left to right with it.
SQLite 3.46.1: `SELECT 1 = 2 IS NULL, NULL IS NULL = 1, NULL IS NULL IS NULL` gives `0, 1, 0`.
`IS NULL` and `IS NOT NULL` give 1 or 0, and never NULL.

The right side of `IS` is an expression in SQLite, and only the literal `NULL` is supported.
An operator of a higher row after that `NULL` belongs to the right side:
SQLite 3.46.1 reads `1 IS NULL + 1` as `1 IS (NULL + 1)` and gives 0.
That is an error here. So are `IS DISTINCT FROM` and each other right side.

A comment in the function body, above the lines that read the operators after the list of an `IN`:

The IN with all that is on its left is the left operand of an operator
of a higher row that comes after the list. Those operators then group
by their own rows, and the next operator of the row of `=` has all of
it as its left operand. Measured on SQLite 3.46.1:
- `SELECT 1 IN (1) + 1, 3 + 1 IN (4) * 2, 1 IN (1) < 1, 1 IN (1) * 5`
  gives `2, 2, 0, 5`.
- `SELECT 1 IN (1) + 2 * 3, 1 IN (1) * 2 + 3, 1 IN (1) + 1 = 2,
  0 = 1 IN (1) + 1, 2 + 1 IN (3) + 1, 5 < 1 IN (1) + 1` gives
  `7, 5, 1, 1, 2, 1`.
- `SELECT NOT 1 IN (1) + 1, 1 IN (1) + 1 IN (2), 1 NOT IN (2) + 1,
  1 IN () + 1, 1 IN (1) - 1 AND 1, 1 IN (1) < 2 + 3` gives
  `0, 1, 2, 1, 0, 1`.
- `SELECT 1 IN (1) + 1 BETWEEN 2 AND 2, 1 BETWEEN 0 AND 1 IN (1) + 1,
  1 IN (1) + 1 IS NULL, 1 IN (1) + 4 / 2, 1 IN (1) >= 1 < 1` gives
  `1, 2, 0, 3, 0`.

The height is the height of a binary operator: with `G` of height 999
and `F` of height 998, `1 IN (2, G) + 1`, `1 IN (2, F) + 1 < 5` and
`1 IN (2) + H` are errors, and `1 IN (2, F) + 1`, `1 IN (2) + G` and
`1 IN () + G` work.

## Parser::between

In `src/select.rs`.

The rest of `x [NOT] BETWEEN y AND z`. The parser is after `BETWEEN`.

Section 6 of https://www.sqlite.org/lang_expr.html: "The BETWEEN operator is logically
equivalent to a pair of comparisons. "x BETWEEN y AND z" is equivalent to
"x>=y AND x<=z" except that with BETWEEN, the x expression is only evaluated once."
So the result is the three-valued `AND` of the two comparisons, and `compare` has the
rules for an integer and a real number.
SQLite 3.46.1 gives `1, 1, 1, 0, 0` for `SELECT 1 BETWEEN 0 AND 2, 0 BETWEEN 0 AND 2,
2 BETWEEN 0 AND 2, 3 BETWEEN 0 AND 2, 1 BETWEEN 2 AND 0`, and `NULL, NULL, NULL, 0, 0`
for `SELECT NULL BETWEEN 0 AND 2, 1 BETWEEN NULL AND 2, 1 BETWEEN 0 AND NULL,
1 BETWEEN 2 AND NULL, 1 BETWEEN NULL AND 0`.
`NOT BETWEEN` is the `NOT` of that: 0 and 1 change places and NULL stays NULL.

`BETWEEN` is in the row of `=` in the precedence table of section 2 of that document.
The parts, measured on SQLite 3.46.1:
- `y` takes each operator above the logical `AND`, also a `NOT` and one of the row of
  `=`: `SELECT 1 BETWEEN 2 = 2 AND 2, 1 BETWEEN 1 BETWEEN 0 AND 2 AND 3,
  1 BETWEEN NOT 0 AND 2` gives `1, 1, 1`. With an `OR` in `y` there is no `AND` for the
  `BETWEEN`: `SELECT 1 BETWEEN 0 OR 1 AND 2` gives "incomplete input".
- `z` takes the operators of the rows above the row of `=`, and the next operator of
  the row of `=` has the whole `BETWEEN` as its left operand:
  `SELECT 0 BETWEEN 0 AND 2 < 1, 5 BETWEEN 0 AND 2 + 3, 1 BETWEEN 0 AND 2 = 1,
  1 BETWEEN 0 AND 2 IS NULL` gives `1, 1, 1, 0`.
- So the `AND` after `z` is the logical one:
  `SELECT 1 BETWEEN 0 AND 2 AND 0, 3 BETWEEN 0 AND 5 AND 1` gives `0, 1`.

The height, measured on SQLite 3.46.1 with the `H` and `G` of the section `Shape`:
`BETWEEN` has the height of `x` plus 1, and `y` and `z` do not count.
`H BETWEEN 1 AND 2` and `- (G BETWEEN 1 AND 2)` are errors, and `G BETWEEN 1 AND 2`,
`- (1 BETWEEN H AND 2)` and `- (1 BETWEEN 1 AND H)` work.
`NOT BETWEEN` is one level more: `G NOT BETWEEN 1 AND 2` is an error, the same with an
`x` of height 998 works, and `- - (1 NOT BETWEEN H AND H)` works.

A `BETWEEN` in `y` is a recursion of the parser that does not go through `unary`, so
it counts for `MAX_DEPTH` here.
The three operands are computed in each case. SQLite 3.46.1 does that too:
`SELECT 1 BETWEEN 2 AND abs(-9223372036854775807 - 1)` gives "integer overflow".

Ticket #219, measured on SQLite 3.46.1 with `yt sqlite`, with `E` and the table `t` and `R` of
the section `Parser::expr`. Outside a condition each operand is computed, and a comparison
that is 0 decides with each value of the other bound:
- `SELECT 3 BETWEEN abs(-9223372036854775807 - 1) AND 2`, `SELECT a, a BETWEEN 2 AND R FROM t`
  and `SELECT a, a BETWEEN R AND 0 FROM t` give "integer overflow".
- `SELECT 1 BETWEEN 2 AND 9223372036854775807 + 1`, `SELECT 3 BETWEEN 9223372036854775807 + 1
  AND 2`, `SELECT 1 BETWEEN 2 AND (-9223372036854775807 - 1) / -1`,
  `SELECT 1 BETWEEN (-9223372036854775807 - 1) / -1 AND 0`,
  `SELECT 1 BETWEEN 2 AND 9223372036854775807 * 2` and `SELECT 1 BETWEEN 2 AND 1 / 0` give 0, and
  `SELECT 1 NOT BETWEEN 2 AND 9223372036854775807 + 1` and `SELECT 3 NOT BETWEEN
  9223372036854775807 + 1 AND 2` give 1. The overflow is a real number there.
- `SELECT a, a BETWEEN 5 AND 9223372036854775807 + b FROM t WHERE a IS NOT NULL` and
  `SELECT a, a BETWEEN 9223372036854775807 + b AND 0 FROM t WHERE a IS NOT NULL` give `(1, 0)`
  and `(2, 0)`, and the first with `NOT BETWEEN` gives `(1, 1)` and `(2, 1)`.
- `SELECT 1 BETWEEN 0 AND 9223372036854775807 + 1` gives 1,
  `SELECT 1 BETWEEN 9223372036854775807 + 1 AND 2`,
  `SELECT 9223372036854775807 + 1 BETWEEN 2 AND 3` and `SELECT 1 AND 9223372036854775807 + 1
  BETWEEN 2 AND 3` give 0, and `SELECT NULL BETWEEN 2 AND 9223372036854775807 + 1` and
  `SELECT 1 BETWEEN NULL AND 9223372036854775807 + 1` give NULL.
`Compute::between_value` in `src/select/compute.rs` follows this: when one comparison is 0 and
has no error, the errors of the other bound that `Deferred::forget` removes are removed, as
for an operand of `AND`. The engine gives the value of SQLite for the statements of the first
three points. The statements of the last point are "integer overflow" here: the result needs
the real number, or `x` has the error. `Compute::between` has the rule in a condition: the
sections `Parser::case` and `where_terms`.

## Parser::in_list

In `src/select.rs`.

The rest of `x [NOT] IN ( [expr {, expr}] )`. The parser is after `IN`.

Section 8 of https://www.sqlite.org/lang_expr.html: "When the right operand is an empty
set, the result of IN is false and the result of NOT IN is true, regardless of the left
operand and even if the left operand is NULL." The matrix of that section, for a list
that is not empty:
- the left operand is NULL: `IN` and `NOT IN` are NULL;
- the left operand is found in the list: `IN` is true and `NOT IN` is false, also when
  the list has a NULL;
- the left operand is not found and the list has a NULL: both are NULL;
- the left operand is not found and the list has no NULL: `IN` is false and `NOT IN`
  is true.

SQLite 3.46.1 gives `1, 0, 1, NULL, NULL, NULL, 1, NULL` for `SELECT 1 IN (1), 1 IN (2),
1 IN (2, 1), NULL IN (1), NULL IN (NULL), 1 IN (NULL), 1 IN (NULL, 1), 1 IN (2, NULL)`
and `0, 1, 0, 1` for `SELECT 1 IN (), 1 NOT IN (), NULL IN (), NULL NOT IN ()`.
An integer and a real number are equal by their exact numbers, as for `=`:
`SELECT CAST(9007199254740993 AS REAL) IN (9007199254740993), 1 IN (CAST(1 AS REAL))`
gives `0, 1`.
`IN` is in the row of `=` in the precedence table of section 2 of that document.

A list in parentheses is supported here, and a subquery in parentheses: the section
`mod subquery`. A table name on the right side gives a value in SQLite and an error here,
and so does a row value on a side.

A value that this engine does not compute is an error of arithmetic that a `Deferred`
keeps, and `Deferred::computed` says why SQLite has a value there. `Compute::after` and
`Compute::in_list` in `src/select/compute.rs` remove the errors that a result does not need.
Two results do not depend on such a value:
- An empty list. SQLite 3.46.1 gives `0, 1, 0, 0` for `SELECT
  9223372036854775807 + 1 IN (), 9223372036854775807 + 1 NOT IN (),
  1 = 9223372036854775807 + 1 IN (), 2 * (9223372036854775807 + 1) IN ()`. It does not
  compute the left operand at all: `SELECT abs(-9223372036854775807 - 1) IN ()` gives 0.
  So the errors of the left operand are removed.
- A list with an element that is equal to a left operand that is not NULL. The result
  is true for each value of the other elements. SQLite 3.46.1 gives `1, 1, 1, 1, 0` for
  `SELECT 1 IN (1, 9223372036854775807 + 1), 1 IN (9223372036854775807 + 1, 1),
  1 IN (9223372036854775807 + 1, 1, 2), 1 IN (2, 1, 9223372036854775807 + 1),
  1 NOT IN (9223372036854775807 + 1, 1)`. So the errors of the elements are removed.
  An element with an error has no value, so it is never the element that is equal:
  `SELECT 1 IN (COALESCE(9223372036854775807 + 1, 1))` gives 0 there and an error here.

In each other case the error stays: SQLite 3.46.1 gives `0, NULL` for
`SELECT 1 IN (2, 9223372036854775807 + 1), NULL IN (9223372036854775807 + 1)`, and they
are errors here.
This is not the rule for an element that is an error in SQLite too. For
`abs(-9223372036854775807 - 1)` as `E`, SQLite 3.46.1 gives 1 for
`1 IN (1, E)` and "integer overflow" for `1 IN (E, 1)`, `1 IN (2, 1, E)` and
`NULL IN (1, E)`. Since ticket #119 the engine has `abs`. Its overflow is an error that
stays, as the error of a subquery (the section `Compute::subquery`).
A list has no limit on its length here. SQLite 3.46.1 gives 1 for a list of 2001
elements, so the limit of the result columns is not a limit of the list.

Which elements SQLite computes, measured on SQLite 3.46.1 for ticket #199 with `E`, and with the
table `t` and `R` of the section `Parser::expr`:
- It computes the elements in order and stops at the first one that is equal:
  `SELECT 1 IN (1, E)`, `SELECT 1 NOT IN (1, E)` and `SELECT a, a IN (1, E) FROM t WHERE a = 1`
  give `1`, `0` and `(1, 1)`. `SELECT a, a IN (1, R) FROM t`, `SELECT a, 1 IN (a, R) FROM t` and
  `SELECT a, a IN (1, 2, R) FROM t` give `(1, 1)` on the row with the error, and
  `SELECT a, a IN (NULL, 1, R) FROM t` gives `(1, 1)`, `(2, NULL)` and `(NULL, NULL)`.
  `SELECT a, a IN (2, R, 1) FROM t` gives "integer overflow".
- With a list of three or more elements that is constant, it computes each element:
  `SELECT 1 IN (2, 1, E)`, `SELECT 1 IN (1, 2, E)`, `SELECT 1 IN (1, 2, 3, E)`,
  `SELECT 1 IN (1, NULL, E)`, `SELECT NULL IN (1, 2, E)`, `SELECT 1 IN (1, 1.5, E)`,
  `SELECT 1 IN (1, 2, - E)`, `SELECT 1 IN (1, 2, 1 + E)`, `SELECT 1 IN (1, 2, CAST(E AS REAL))`,
  `SELECT 1 IN (1, 2, COALESCE(NULL, E))`, `SELECT 1 IN (1, 2, CASE WHEN 0 THEN 3 ELSE E END)`
  and, for a table `w(a)` with the row 1 two times, `SELECT a, a IN (1, 2, E) FROM w WHERE a = 1`
  give "integer overflow". `SELECT 1 IN (1, 2, CASE WHEN 1 THEN 3 ELSE E END)` gives 1, and
  `SELECT a, a IN (1, 2, E) FROM w WHERE 0` gives no row.
- A column, a subquery, an `EXISTS` and an aggregate function make the list not constant:
  `SELECT 1 IN (1, (SELECT E))`, `SELECT 1 IN (1, 2, (SELECT E))`,
  `SELECT 1 IN (1, 2, 3, (SELECT E))`, `SELECT 1 IN ((SELECT 1), 2, E)`,
  `SELECT 1 IN (1, 2, EXISTS (SELECT E))`, `SELECT 1 IN (1, 2, abs(-9223372036854775807 -
  COUNT(*)))` and `SELECT 1 IN (1, 2, abs(-9223372036854775805 - COUNT(*))) FROM t` give 1.
  `SELECT a, a IN (1, 2, (SELECT abs(-9223372036854775807 - (t.b = 10)))) FROM t` gives `(1, 1)`,
  `(2, 1)` and `(NULL, NULL)`.
- `IN ()` and an `AND` with the literal 0 are literals for SQLite's parser, so constant:
  `SELECT a IN (1, 2, (0 AND a), E) FROM w`, `SELECT a IN (1, 2, a IN (), E) FROM w` and
  `SELECT a IN (1, 2, a NOT IN (), E) FROM w` give "integer overflow", and
  `SELECT a IN (1, 2, (1 AND a), E) FROM w` gives 1 for each row. `SELECT 1 IN (1, 2, 0 AND E)`
  gives 1, and `SELECT 1 IN (1, 2, (0 AND E), E)` gives "integer overflow".
- `SELECT 1 IN (1, (SELECT a FROM u GROUP BY a))` gives 1 for a table `u(a)` with 1 and 2, and
  `SELECT a, 1 IN (1, nosuch) FROM t` gives "no such column: nosuch".
`Compute::in_list` follows these rules, and the function `constant` there is the rule of a
constant list. The engine gives the result of SQLite for each statement above.
An `IN` in a `WHERE` and in a `HAVING` can compute each element: the section `Compute::holds`.

The height, measured on SQLite 3.46.1 with the `H` and `G` of the section `Shape`,
and with `F` of height 998:
- A list of two or more elements: the height of the highest of `x` and the elements,
  plus 1. `H IN (1, 2)`, `1 IN (2, H)`, `1 IN (H, 2)` and `- (G IN (1, 2))` are errors,
  `G IN (1, 2)`, `1 IN (2, G)` and `1 IN (G, 2)` work.
- A list of one element with an aggregate function in it: the same.
  `1 IN (COUNT(*) + G)` and `H IN (COUNT(*))` are errors, `1 IN (COUNT(*) + F)`,
  `1 IN (SUM(F))`, `1 IN (COALESCE(COUNT(*), F))` and `G IN (COUNT(*))` work.
- A list of one element with no aggregate function in it: the element counts with one
  level more. SQLite's parser reads `x IN (e)` as `x = + e` when `e` is a constant.
  `1 IN (G)`, `1 IN (COALESCE(NULL, F))`, `1 IN (CAST(F AS INTEGER))`,
  `1 IN (CASE WHEN 1 THEN F END)` and `H IN (1)` are errors, `1 IN (F)` and `G IN (1)`
  work.
- `NOT IN` is one level more: `G NOT IN (1)`, `G NOT IN (1, 2)`, `1 NOT IN (2, G)` and
  `1 NOT IN (F)` are errors, `F NOT IN (1)`, `F NOT IN (1, 2)` and `1 NOT IN (2, F)`
  work.
- An empty list makes the literal 0 for `IN` and the literal 1 for `NOT IN`, with
  height 1: 999 `~` before `(1 IN ())` and before `(1 NOT IN ())` work, and `H IN ()`
  works. The 0 is the literal 0 for `AND`: `H AND 1 IN ()` and `1 IN () AND H` work,
  and `H AND 1 NOT IN ()` and `H AND 1 IN (2)` are errors.

A comment in the body of `Rules::after` in `src/select/rules.rs`, above the lines that count one element with one level more:

The unary `+` that SQLite's parser puts on one constant element.
An element with a column in it is not constant. Measured on SQLite 3.46.1 with a
table `t(a)` of one row, `~` as the operator of the chain and `1 IN (<chain> a)`:
a chain of 998 works and a chain of 999 is an error, so the element of height 999
counts with no level more. With a constant element and a column on the left,
`a IN (<chain> 1)`, a chain of 997 works and a chain of 998 is an error.

## mod subquery

In `src/select/subquery.rs`: the module comment, and `Parser::in_select`. Ticket #119, part
"IN with a subquery". Measured on SQLite 3.46.1 with `yt sqlite`.

The tables of the measurements: `t(a INTEGER, b INTEGER)` with the rows `(1, 10)`, `(2, 20)`
and `(NULL, 30)`, `u(a INTEGER, c INTEGER)` with `(1, 100)`, `(1, 200)` and `(5, 500)`,
`e(a INTEGER)` with no row, `r(x FLOAT)` with `1.0` and `2.5`, and `tx(s TEXT)` with `'a'`.

`<expr> [NOT] IN ( <select> )` follows the matrix of section 8 of
https://www.sqlite.org/lang_expr.html (section `Parser::in_list`), with the rows of the
subquery as the list:
- `SELECT 1 IN (SELECT 1), 2 IN (SELECT 1), 1 NOT IN (SELECT 1), 2 NOT IN (SELECT 1)` gives
  `1, 0, 0, 1`.
- A subquery with no row, also with NULL on the left: `SELECT 1 IN (SELECT a FROM e),
  NULL IN (SELECT a FROM e), 1 NOT IN (SELECT a FROM e), NULL NOT IN (SELECT a FROM e)` gives
  `0, 0, 1, 1`, and `SELECT 1 IN (SELECT 1 FROM t WHERE a = 5),
  NULL IN (SELECT 1 FROM t WHERE a = 5)` gives `0, 0`.
- A row that is NULL: `SELECT 1 IN (SELECT a FROM t), 3 IN (SELECT a FROM t),
  NULL IN (SELECT a FROM t), 3 NOT IN (SELECT a FROM t), 1 NOT IN (SELECT a FROM t),
  NULL NOT IN (SELECT a FROM t)` gives `1, NULL, NULL, NULL, 0, NULL`.
  `SELECT 3 IN (SELECT NULL), NULL IN (SELECT 1), NULL IN (SELECT NULL),
  3 NOT IN (SELECT NULL), 5 IN (SELECT a FROM u), 2 IN (SELECT a FROM u),
  2 NOT IN (SELECT a FROM u), NULL IN (SELECT a FROM u)` gives
  `NULL, NULL, NULL, NULL, 1, 0, 1, NULL`.
- `NOT IN` is the `NOT` of the `IN`, also for no row: the lines above.
- The integer 1 and the real number 1.0: `SELECT 1 IN (SELECT x FROM r), 1.0 IN (SELECT 1),
  CAST(1 AS REAL) IN (SELECT a FROM t), 2.5 IN (SELECT x FROM r), 2 IN (SELECT x FROM r),
  1 NOT IN (SELECT x FROM r)` gives `1, 1, 1, 1, 0, 0`. The section `Rows` has the one case
  where the engine gives an error.

In a `SELECT` with `FROM`:
- `SELECT a FROM t WHERE a IN (SELECT a FROM t)` gives `1` and `2`, and
  `SELECT a FROM t WHERE a IN (SELECT a FROM u)` gives `1`.
- `SELECT a, a IN (SELECT a FROM u), a NOT IN (SELECT a FROM u), a IN (SELECT a FROM e) FROM t`
  gives `(1, 1, 0, 0)`, `(2, 0, 1, 0)` and `(NULL, NULL, NULL, 0)`.
- `SELECT a FROM t WHERE a IN (SELECT a FROM u) AND b IN (SELECT b FROM t WHERE b > 10) OR
  a IN (SELECT a FROM e)` gives no row, `SELECT a FROM t WHERE a IN (SELECT a FROM t AS x WHERE
  x.b >= 20)` gives `2`, and `SELECT a FROM t WHERE a IN (SELECT t.a FROM t)` gives `1` and `2`.
- A subquery in a subquery: `SELECT a FROM t WHERE a IN (SELECT a FROM u WHERE c IN (SELECT c
  FROM u WHERE c > 100))` gives `1`.
- `SELECT COUNT(*) FROM t WHERE a IN (SELECT a FROM u)` gives 1,
  `SELECT SUM(a IN (SELECT a FROM u)), MAX(a) IN (SELECT a FROM t) FROM t` gives `1, 1`, and
  `SELECT a FROM t GROUP BY a HAVING a IN (SELECT a FROM u)` gives `1`.
- `INSERT INTO e SELECT a FROM t WHERE a IN (SELECT a FROM u)` adds the row `1`.

The `IN` is in the row of `=`, and it is the left operand of an operator after it, as an `IN`
with a list is: `SELECT 1 IN (SELECT 1) + 1, NOT 1 IN (SELECT 1), 1 IN (SELECT 1) = 1,
2 * 1 IN (SELECT 2), 1 IN (SELECT 1) IN (SELECT 1), 1 + 1 IN (SELECT 2) * 2` gives
`2, 0, 1, 1, 1, 2`.

A name in the subquery. SQLite takes a name that is no column of the `FROM` of the subquery
as a column of the outer query: `SELECT a FROM t WHERE 100 IN (SELECT c FROM u WHERE u.a =
t.a)` gives `1`, `SELECT a FROM t WHERE b IN (SELECT b FROM u)` gives three rows, and
`SELECT a FROM t WHERE a IN (SELECT c / b FROM u)` gives no row. In the subquery of an `IN`
a name is only a column of its own `FROM` here, so the three are "no such column" here.
That is the decision of ticket #119, and it makes the subquery of an `IN` run one time.
`SELECT a FROM t WHERE c IN (SELECT a FROM u)` and `SELECT 1 IN (SELECT nosuch FROM t)` give
"no such column" there and here, and `SELECT 1 IN (SELECT a FROM nosuch)` gives
"no such table: nosuch".

A text value in a row of the subquery: `SELECT 1 IN (SELECT s FROM tx)` gives 0 and
`SELECT NULL IN (SELECT s FROM tx)` gives NULL. Both are the error of the section `Cell` here.

An error of arithmetic. `SELECT 9223372036854775807 + 1 IN (SELECT a FROM e),
1 IN (SELECT 9223372036854775807 + 1)` gives `0, 0`: the overflow is a real number there.
Here a subquery with no row removes the errors of its left operand, as an empty list does, so
the first one is 0. The second one is an error here, and so is each error in a subquery.

A list of one subquery, `Parser::in_one_subquery`. SQLite reads `x IN ( ( <select> ) )` as
`x IN ( <select> )`: the rows of the subquery are the list, and not its one value.
- `SELECT 1 IN ((SELECT a FROM e)), 1 IN (((SELECT a FROM e))), NULL IN ((SELECT a FROM e)),
  1 NOT IN ((SELECT a FROM e)), NULL NOT IN ((SELECT a FROM e))` gives `0, 0, 0, 1, 1`. As a
  list with the one value NULL, the first one is NULL.
- `SELECT 1 IN ((SELECT a FROM u)), 5 IN ((SELECT a FROM u)), 2 IN ((SELECT a FROM u)),
  5 NOT IN ((SELECT a FROM u)), 3 IN ((SELECT a FROM t))` gives `1, 1, 0, 0, NULL`.
- Each other list has the value of the subquery as an element: `SELECT 1 IN ((SELECT a FROM e)
  + 0), 1 IN (+(SELECT a FROM e)), 1 IN ((SELECT a FROM e), 2), 5 IN ((SELECT a FROM u) + 0),
  5 IN (+ (SELECT a FROM u))` gives `NULL, NULL, NULL, 0, 0`, and `SELECT 1 IN ((SELECT 1)),
  1 IN ((SELECT 2), 1), 1 IN ((SELECT a FROM e)), 1 IN ((SELECT 2), (SELECT NULL))` gives
  `1, 1, 0, NULL`.
- `SELECT 1 IN ((SELECT 1, 2))` gives "sub-select returns 2 columns - expected 1".
- `SELECT a FROM t WHERE 100 IN ((SELECT c FROM u WHERE u.a = t.a))` gives `1`. It is an error
  here, as a name of the outer query is in the subquery of each `IN`.

Forms that are errors here:
- `SELECT 1 IN e` gives 0 and `SELECT 1 IN t` gives "sub-select returns 2 columns - expected
  1": SQLite reads a table name as a subquery. `SELECT 1 IN nosuch` gives "no such table".
  The three are the error of `Parser::in_list` for a right side with no parentheses.
- A row value: `SELECT (1, 2) IN (SELECT 1, 2)` gives 1 and
  `SELECT (1, 2) IN (SELECT a, b FROM t)` gives 0.
- `INSERT INTO e VALUES(1 IN (SELECT 1))` and `INSERT INTO e VALUES((SELECT 7))` store 1 and 7,
  and `DELETE FROM e WHERE a IN (SELECT 1)` removes the row 1. A subquery is supported only in
  a `SELECT` here: the criteria of ticket #119 name the `VALUES` of an `INSERT`, and the
  `WHERE` of a `DELETE` is the smallest reading of "each expression of a `SELECT`".
- `SELECT * FROM (SELECT 1)` gives 1. A subquery in `FROM` is the error of
  `Parser::table_list`.
- `SELECT 1 IN (SELECT 1,)`, `SELECT 1 IN (SELECT 1) (2)`, `SELECT 1 IN (SELECT)`,
  `SELECT 1 IN (SELECT 1` and `SELECT 1 IN SELECT 1` are errors there and here.

## Parser::subselect

In `src/select/subquery.rs`. `Parser::measured` in that file has the rule of the heights.
Measured on SQLite 3.46.1 with `yt sqlite`, on the tables of the section `mod subquery`.

Reads a subquery to its `)`. The subquery is each `SELECT` that the engine runs:
- `SELECT 1 IN (SELECT COUNT(*) FROM u), 3 IN (SELECT COUNT(*) FROM u),
  0 IN (SELECT COUNT(*) FROM e), 1 IN (SELECT DISTINCT a FROM u ORDER BY 1),
  5 IN (SELECT a FROM u GROUP BY a), NULL IN (SELECT MAX(a) FROM e),
  1 IN (SELECT MAX(a) FROM e)` gives `0, 1, 1, 1, 1, NULL, NULL`.
- `SELECT 1 IN (SELECT ALL 1), 1 IN (SELECT DISTINCT 1), 1 IN (SELECT 1 AS x),
  1 IN (SELECT 1 ORDER BY 1)` gives `1, 1, 1, 1`, and `SELECT 1 IN (SELECT 1 FROM t)` gives 1.

A subquery with two or more result columns, where one is needed:
`SELECT 1 IN (SELECT 1, 2)`, `SELECT 1 IN (SELECT * FROM t)`, `SELECT 1 IN (SELECT a, a FROM e)`,
`SELECT 1 NOT IN (SELECT 1, 2)` and `SELECT 1 IN (SELECT 1, 2 FROM e)` give
"sub-select returns 2 columns - expected 1", also for a table with no row. So it is an error
before a row is read, with this text. `SELECT 1 IN (SELECT * FROM e)` gives 0.

The heights. `T(n)` is `n` times `~` before the next operand, so `T(n) 1` has the height
`n + 1`. SQLite gives "Expression tree is too large (maximum depth 1000)" in two cases.
The first one is the rule of the section `Shape`: a subquery, and an `IN` with a subquery, is
one level above the highest expression of the subquery, and the `IN` also above its left
operand. The second one is a sum: SQLite adds the height of each expression of a subquery to
the height of the whole expression around the subquery, and the sum is 1000 at most. With a
subquery in a subquery it adds the three heights.
- `T(997) (1 IN (SELECT 1))` works and `T(998) (1 IN (SELECT 1))` is an error: the `IN` has
  the height 2, the expression around it 999, and the `1` of the subquery adds 1.
- `T(997) 1 IN (SELECT 1)` works and `T(998) 1 IN (SELECT 1)` is an error.
- `1 IN (SELECT T(498) 1)` works and `1 IN (SELECT T(499) 1)` is an error: the expression of
  the subquery has the height 499, the `IN` 500, and the sum is 999. With 500 and 501 it is 1001.
- `NOT IN` is one level more: `T(996) (1 NOT IN (SELECT 1))` and `T(996) 1 NOT IN (SELECT 1)`
  work, and the two with `T(997)` are errors.
- The other expressions of the subquery count too, measured with a subquery as an operand
  (section `Compute::subquery`): `T(995) (SELECT 1 FROM t WHERE 1 = 1)` works and `T(996)` is an
  error, and so for `GROUP BY a HAVING 1 = 1`. A column with its table has the height 2:
  `T(995) (SELECT t.a FROM t)` works and `T(996)` is an error, and with `GROUP BY t.a` for
  `SELECT a` the chain `T(996)` is an error. A `*`, a column, `COUNT(*)`, a `GROUP BY a` and
  an `ORDER BY 1` have the height 1: `T(997)` works and `T(998)` is an error for each of them.
- `SELECT (SELECT 1) + (SELECT T(498) 1)` works and `SELECT (SELECT 1) + (SELECT T(498) 1) + 1`
  is an error: the height that SQLite adds to is the height of the whole expression.
- A subquery in a subquery: `T(994) (SELECT (SELECT 1))` works and `T(995)` is an error.

The engine has no `~`, and its own limit `MAX_DEPTH` stops a chain of unary operators at 100.
A sum of `n` terms has the height `n`, and the unit tests hold the rules with it.
Not measured: the height of a `*` on two or more tables, and of the terms of a `GROUP BY`
with more than one term. They count as 1, and as 2 for a term with its table.
A subquery in a subquery counts for `MAX_DEPTH`, so deep input is an error here. SQLite gives
a value for a deeper one that is not too high.

## Rows

In `src/select/subquery.rs`. Measured on SQLite 3.46.1 with `yt sqlite`, on the tables of the
section `mod subquery`.

The rows of the subquery of an `IN`, as a set. Two values are the same value by the rule of
the section `Key`: an integer and a real number are equal by their exact numbers.

SQLite has one more rule there. It compares the two sides as real numbers when one side is
a column of a real type, or a cast to REAL, and the other side has no type of its own. Then
an integer that no real number is equal to is equal to the nearest real number:
- `SELECT CAST(9007199254740993 AS REAL) IN (SELECT 9007199254740993),
  CAST(9007199254740993 AS REAL) + 0 IN (SELECT 9007199254740993),
  CAST(9007199254740993 AS REAL) IN (9007199254740993)` gives `1, 0, 0`.
- With the row `9007199254740992.0` more in `r`: `SELECT 9007199254740993 IN (SELECT x FROM r),
  9007199254740993 IN (SELECT x + 0 FROM r), 9007199254740992 IN (SELECT x + 0 FROM r)` gives
  `1, 0, 1`.

The engine does not have these types of SQLite. So `Rows::has` gives an error when the left
operand is a real number and a row is an integer that no real number is equal to, and when
the left operand is such an integer and a row is a real number. In each other case the two
rules of SQLite give the same value, and so does the engine. SQLite gives a value in each case.

The engine runs the subquery of an `IN` one time for a statement, on the first row that
needs it, and keeps the set. The count of row combinations counts that one run.

## Parser::outer_column

In `src/select/subquery.rs`. `Parser::column` in `src/select/tables.rs` calls it. Ticket #119,
part "Scalar subquery and EXISTS". Measured on SQLite 3.46.1 with `yt sqlite`, on the tables
of the section `mod subquery`.

A name in a subquery that is an operand or an `EXISTS` is a column of the `FROM` of the
subquery when one of its tables has it. If not, it is a column of the outer query.
- A name that both have is the column of the subquery: `SELECT a, (SELECT a FROM u) FROM t`
  gives `(1, 1)`, `(2, 1)` and `(NULL, 1)`, where 1 is `u.a` of the first row of `u`, and
  `SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.a = a)` gives the three rows of `t`.
- `<table>.<column>` with the outer table: `SELECT a, (SELECT t.a FROM u) FROM t` gives
  `(1, 1)`, `(2, 2)` and `(NULL, NULL)`.
- A name that only the outer query has: `SELECT a, (SELECT b FROM u) FROM t` gives `(1, 10)`,
  `(2, 20)` and `(NULL, 30)`, and `SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.c =
  b * 10)` gives `1` and `2`.
- An alias of the subquery that hides an outer table: `SELECT a, (SELECT t.a FROM u AS t)
  FROM t` gives `(1, 1)`, `(2, 1)` and `(NULL, 1)`, so `t.a` is `u.a`, and
  `SELECT a, (SELECT t.c FROM u AS t WHERE t.c > 100) FROM t` gives 200 for each row.
  A column that the hidden table does not have is still the outer column:
  `SELECT a, (SELECT t.b FROM u AS t) FROM t` and
  `SELECT a, (SELECT x.b FROM u AS t) FROM t AS x` give `(1, 10)`, `(2, 20)` and `(NULL, 30)`.
- A subquery without `FROM`: `SELECT (SELECT t.a), (SELECT b), (SELECT a + b) FROM t` gives
  `(1, 10, 11)`, `(2, 20, 22)` and `(NULL, 30, NULL)`.
- `SELECT a, (SELECT t.b FROM u) FROM t AS x` gives "no such column: t.b",
  `SELECT (SELECT a FROM u, u AS u2) FROM t` gives "ambiguous column name: a", and
  `SELECT (SELECT b FROM e) FROM t, t AS t2` gives "ambiguous column name: b": the rule of the
  section `resolve` holds for the outer tables too. `SELECT (SELECT t.b FROM e) FROM t, t AS t2`
  gives nine rows.
- The alias of an item is no name there: `SELECT (SELECT x), (SELECT 1 AS x)` and
  `SELECT a AS z, (SELECT z) FROM t` give "no such column".

A subquery in a subquery. SQLite takes a name from each level:
`SELECT a, (SELECT (SELECT t.a)) FROM t` gives `(1, 1)`, `(2, 2)` and `(NULL, NULL)`,
`SELECT a, (SELECT (SELECT t.a FROM e) FROM u) FROM t` gives NULL for each row,
`SELECT a FROM t WHERE a IN (SELECT (SELECT t.a))` gives `1` and `2`, and
`SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.a IN (SELECT t.a))` gives `1`.
Here a name is a column of the query directly around the subquery and no further, so the four
are errors. That is the decision of ticket #119.
A name of the query directly around works there and here:
`SELECT a, (SELECT (SELECT u.c + 1) FROM u WHERE u.a = 5) FROM t` gives 501 for each row,
`SELECT a, (SELECT (SELECT COUNT(*) FROM u WHERE u.a = x.a) FROM t AS x WHERE x.b = 10) FROM t`
gives 2 for each row, `SELECT a, a IN (SELECT (SELECT u.a) FROM u) FROM t` gives `(1, 1)`,
`(2, 0)` and `(NULL, NULL)`, and `SELECT 1 FROM t WHERE a IN (SELECT u.a FROM u WHERE
EXISTS(SELECT 1 FROM e WHERE e.a = u.a))` gives no row.

## Compute::subquery

In `src/select/subquery.rs`. `Parser::operand_select` and `Parser::exists` in that file read the
two forms. Measured on SQLite 3.46.1 with `yt sqlite`, on the tables of the section
`mod subquery`.

`( <select> )` as an operand. https://www.sqlite.org/lang_expr.html has a section on subquery
expressions and one on `EXISTS`. This run had no network, so no text of them is copied here:
each rule below is from a measurement.
- `SELECT (SELECT 1), (SELECT NULL), (SELECT a FROM e), (SELECT 1) + 1, typeof((SELECT 1.5)),
  (SELECT 1.5), - (SELECT 2), (SELECT 2) * (SELECT 3), ((SELECT 4))` gives
  `1, NULL, NULL, 2, real, 1.5, -2, 6, 4`.
- `SELECT (SELECT a FROM t WHERE a > 5), (SELECT x FROM r WHERE x > 2)` gives `NULL, 2.5`, and
  `SELECT (SELECT b FROM t WHERE a = 2), (SELECT c FROM u WHERE a = 9)` gives `20, NULL`.
- In each place of an expression: `SELECT (SELECT 1) IN (SELECT 1), 1 IN (SELECT (SELECT 1)),
  (SELECT 2) IN (1, (SELECT 2)), (SELECT 1) BETWEEN (SELECT 0) AND (SELECT 2)` gives
  `1, 1, 1, 1`, `SELECT (SELECT a FROM u WHERE c = 500) = 5, (SELECT a FROM u WHERE c = 500)
  IS NULL, (SELECT a FROM e) IS NULL, COALESCE((SELECT a FROM e), 9), abs((SELECT - 3))` gives
  `1, 0, 1, 9, 3`, and `SELECT CASE WHEN EXISTS(SELECT 1 FROM e) THEN 1 ELSE 2 END,
  CASE (SELECT 1) WHEN 1 THEN 5 END, CAST((SELECT 7) AS REAL)` gives `2, 5, 7.0`.
  `SELECT (SELECT (SELECT (SELECT (SELECT 7))))` gives 7.
- With `FROM`: `SELECT a FROM t WHERE b > (SELECT AVG(b) FROM t)` gives the row NULL,
  `SELECT a, CASE WHEN b > (SELECT AVG(b) FROM t) THEN a * 2 ELSE b * 10 END FROM t` gives
  `(1, 100)`, `(2, 200)` and `(NULL, NULL)`, `SELECT a FROM t WHERE a = (SELECT MAX(a) FROM t)`
  gives `2`, `SELECT a FROM t WHERE (SELECT 1)` gives three rows and `WHERE (SELECT 0)` none,
  `SELECT a, (SELECT a FROM u WHERE c = 500) FROM t WHERE a = 1` gives `(1, 5)`, and
  `SELECT (SELECT 1) FROM e` gives no row.
- Two or more result columns: `SELECT (SELECT 1, 2)`, `SELECT (SELECT * FROM t)`,
  `SELECT (SELECT 1, 2) + 1` and `SELECT (SELECT a, a FROM e)` give
  "sub-select returns 2 columns - expected 1". It is the same error here, so a row value such
  as `(SELECT 1, 2)` stays an error.
- Two or more rows: `SELECT (SELECT a FROM u), (SELECT c FROM u)` gives `1, 100`, the first row.
  `SELECT (SELECT a FROM t ORDER BY 1), (SELECT DISTINCT a FROM u), (SELECT a FROM u GROUP BY
  a)` gives `NULL, 1, 1`, and `SELECT a, (SELECT c FROM u WHERE u.a = t.a) FROM t` gives
  `(1, 100)`, `(2, NULL)` and `(NULL, NULL)`. Ticket #119 made each of them the error "a
  subquery with more than one row is not supported". Since ticket #201 the engine gives the
  value of the first row where the first row is sure, and that error for the rest: the
  section `first` has the rule and its measurements.
- A text: `SELECT (SELECT s FROM tx)` gives `a`. It is the error of the section `Cell` here.
- `SELECT (SELECT 9223372036854775807 + 1)` gives a real number, and an error here.
  In an `EXISTS` it is no error: the section `Plan::run`.
- `SELECT (SELECT 1) (SELECT 2)`, `SELECT (SELECT 1` and `SELECT (SELECT)` are errors.

`EXISTS ( <select> )` gives the integer 1 or 0:
- `SELECT EXISTS(SELECT 1), EXISTS(SELECT a FROM e), NOT EXISTS(SELECT a FROM e),
  EXISTS(SELECT NULL), EXISTS (SELECT 1, 2), EXISTS(SELECT a FROM t), NOT EXISTS(SELECT 1),
  EXISTS(SELECT * FROM t), EXISTS(SELECT 0)` gives `1, 0, 1, 1, 1, 1, 0, 1, 1`. So a row of
  NULL or 0 is a row, and the number of result columns does not count.
- `SELECT EXISTS(SELECT COUNT(*) FROM e), EXISTS(SELECT MAX(a) FROM e),
  EXISTS(SELECT a FROM u WHERE a > 5), typeof(EXISTS(SELECT 1)), EXISTS(SELECT 1) + 1,
  - EXISTS(SELECT 1), exists(select 1)` gives `1, 1, 0, integer, 2, -1, 1`.
- `NOT EXISTS` is the `NOT` of `Parser::unary`, with its row in the precedence table:
  `SELECT EXISTS(SELECT 1) = 1, NOT EXISTS(SELECT 1) = 1, NOT EXISTS(SELECT 1) + 5,
  1 = EXISTS(SELECT 1), EXISTS(SELECT 1) IN (1), EXISTS(SELECT 1) IS NULL` gives
  `1, 0, 0, 1, 1, 0`.
- `SELECT EXISTS(SELECT 1 FROM e), (SELECT 1 FROM e), EXISTS(SELECT a FROM t GROUP BY a),
  EXISTS(SELECT a FROM t GROUP BY a HAVING a > 5)` gives `0, NULL, 1, 0`.
- A row with a text is a row: `SELECT EXISTS(SELECT s FROM tx), EXISTS(SELECT * FROM tx)` gives
  `1, 1`, and `EXISTS(SELECT s FROM tx WHERE 0)` gives 0.
- `SELECT EXISTS (1)` and `SELECT EXISTS 1` are syntax errors, and
  `SELECT EXISTS(SELECT nosuch FROM t)` gives "no such column: nosuch".

A subquery that names a column of the outer query gives its value for each row of that query:
- `SELECT a, (SELECT COUNT(*) FROM t AS x WHERE x.a < t.a), (SELECT COUNT(*) FROM u WHERE
  u.a = t.a), EXISTS(SELECT 1 FROM u WHERE u.a = t.a), (SELECT MAX(c) FROM u WHERE u.a = t.a)
  FROM t` gives `(1, 0, 2, 1, 200)`, `(2, 1, 0, 0, NULL)` and `(NULL, 0, 0, 0, NULL)`.
- `SELECT a, b, (SELECT COUNT(*) FROM t AS x WHERE x.b < t.b), (SELECT COUNT(*) FROM t AS x
  WHERE x.a > t.a AND x.b < t.b) FROM t` gives `(1, 10, 0, 0)`, `(2, 20, 1, 0)` and
  `(NULL, 30, 2, 0)`.
- `SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.a = t.a)` gives `1`, with `NOT EXISTS`
  it gives `2` and `NULL`, and `SELECT a FROM t WHERE EXISTS(SELECT 1 FROM t AS x WHERE
  x.b < t.b)` gives `2` and `NULL`.
- `SELECT x.a, (SELECT COUNT(*) FROM t AS y WHERE y.b > x.b) FROM t AS x` gives `(1, 2)`,
  `(2, 1)` and `(NULL, 0)`, `SELECT a, (SELECT t.a + u.c FROM u WHERE u.a = 5),
  (SELECT a FROM e WHERE e.a = t.a) FROM t` gives `(1, 501, NULL)`, `(2, 502, NULL)` and
  `(NULL, NULL, NULL)`, `SELECT a, (SELECT b FROM t AS y WHERE y.a = t.a) FROM t` gives
  `(1, 10)`, `(2, 20)` and `(NULL, NULL)`, and `SELECT a, EXISTS(SELECT 1 FROM u WHERE u.c >
  t.b * 10) FROM t` gives 1 for each row.
- Two outer tables: `SELECT t.a, u.a, (SELECT COUNT(*) FROM e WHERE e.a = t.a + u.a),
  EXISTS(SELECT 1 FROM t AS z WHERE z.a = u.a) FROM t, u WHERE t.a = 1` gives `(1, 1, 0, 1)`
  two times and `(1, 5, 0, 0)`.
- A subquery in a subquery: `SELECT a, (SELECT COUNT(*) FROM u WHERE c > (SELECT MAX(b) FROM
  t)) FROM t` gives 3 for each row, and `SELECT a, (SELECT COUNT(*) FROM u WHERE u.a = t.a AND
  EXISTS(SELECT 1 FROM t AS z WHERE z.a = u.a)) FROM t` gives `(1, 2)`, `(2, 0)` and `(NULL, 0)`.

With the aggregate functions and the groups of the outer query:
- `SELECT COUNT(*), (SELECT COUNT(*) FROM u) FROM t` gives `3, 3`, and
  `SELECT SUM((SELECT 1)), COUNT(*) + (SELECT 1), MAX((SELECT COUNT(*) FROM u WHERE u.a = t.a))
  FROM t` gives `3, 4, 2`.
- `SELECT a, (SELECT COUNT(*) FROM u WHERE u.a = t.a) FROM t GROUP BY a` gives `(NULL, 0)`,
  `(1, 2)` and `(2, 0)`, `SELECT a, (SELECT COUNT(*) FROM u) FROM t GROUP BY a` gives 3 for
  each group, `SELECT a FROM t GROUP BY a HAVING EXISTS(SELECT 1 FROM u WHERE u.a = t.a)` gives
  `1`, and `SELECT DISTINCT (SELECT COUNT(*) FROM u WHERE u.a = t.a) FROM t` gives `2` and `0`.
- `SELECT (SELECT COUNT(*) FROM u WHERE u.a = t.a), COUNT(*) FROM t` gives `2, 3`: the value of
  one row of `t`. Here a subquery that names a column of the outer query is a column outside
  an aggregate function, so it is the error of the section `mod aggregate`. With `GROUP BY`,
  it can name only the terms, by the rule of the section `mod group`.
- `INSERT INTO e SELECT (SELECT MAX(c) FROM u) FROM t WHERE EXISTS(SELECT 1 FROM u WHERE
  u.a = t.a)` adds the row `500`.

The engine runs a subquery that names no column of the outer query one time for a statement,
on the first row that needs it, and keeps the value. It runs each other subquery for each
row that needs it. The count of row combinations adds each run. An `EXISTS` stops at the
first row, when the subquery has no aggregate function and no `GROUP BY`. An operand stops at
the first row when the order of the rows is sure with no `ORDER BY`, and at the second one
when it is not: the section `first`. With an aggregate function, a `GROUP BY` or an
`ORDER BY`, it reads each row combination. The count has the whole product of each run.
Each error of a subquery that runs is an error of the statement, and no `IN` removes it.
Since ticket #199 a subquery in a part that is not computed does not run, and adds nothing to
the count: `SELECT 1 IN (1, (SELECT a FROM u GROUP BY a))` gives 1 there and here, and so does
`SELECT CASE WHEN 1 THEN 1 ELSE (SELECT a FROM u GROUP BY a) END` (the section `Parser::case`).
An `EXISTS` does not compute the items of its subquery: the section `Plan::run`.

The two limits of the database are limits of this engine, so no measurement of SQLite is
behind them. Since ticket #201 the rows of a subquery do not count for the limit of result
rows: `Compute::result_rows` in `src/select/compute.rs` has the rule, and the limit of row
combinations is the bound of a subquery.

The heights are in the section `Parser::subselect`. An operand and an `EXISTS` are one level
above the highest expression of the subquery, and SQLite adds the heights of the two
expressions. With the `T(n)` of that section:
- `T(997) (SELECT 1)` and `T(997) EXISTS(SELECT 1)` work, and the two with `T(998)` are errors.
- `(SELECT T(498) 1)` and `EXISTS(SELECT T(498) 1)` work, and the two with `T(499)` are errors.
- `T(996) (NOT EXISTS(SELECT 1))` and `T(996) abs((SELECT 1))` work, and the two with
  `T(997)` are errors.
- `SELECT 1 FROM t WHERE T(997) (SELECT 1)` works and with `T(998)` it is an error.
The engine follows these rules.

## Compute::holds

In `src/select/compute.rs`. Ticket #199. The value of a `WHERE` and of a `HAVING`, for
`Plan::run` and `Groups::rows` in `src/select/tables.rs` and `src/select/group.rs`, and for
`kept` in `src/select/remove.rs`.

SQLite can read an `IN` of a `WHERE` with an index, and then it computes each element of the
list, also after the first equal one. In each other place a list stops at the first equal
element: the section `Parser::in_list`.
Measured on SQLite 3.46.1 with `yt sqlite`, `E` as `abs(-9223372036854775807 - 1)`, a table `w(a)`
with the row 1 two times, and a table `v(a)` with the row 1:
- With no index: `SELECT a FROM w WHERE a IN (1, E)` gives the two rows,
  `SELECT a FROM w GROUP BY a HAVING a IN (1, E)` gives `1`, and `DELETE FROM v WHERE a IN (1, E)`
  removes the row.
- After `CREATE INDEX wi ON w(a)`: `SELECT a FROM w WHERE a IN (1, E)`,
  `SELECT a FROM w WHERE a IN (1, E) AND a > 0`, `SELECT a FROM w WHERE 1 = 1 AND a IN (1, E)`,
  `SELECT a FROM w WHERE a IN (1, E) OR a = 5`, `SELECT a FROM w WHERE a IN (1, (SELECT E))`,
  `SELECT a FROM w WHERE a = 1 OR a = E`, `SELECT a FROM w GROUP BY a HAVING a IN (1, E)` and
  `DELETE FROM w WHERE a IN (1, E)` give "integer overflow", and the `DELETE` removes no row.
- With the index, these do not read it: `SELECT a, a IN (1, E) FROM w` gives `(1, 1)` two times,
  `SELECT a FROM w WHERE a + 0 IN (1, E)`, `SELECT a FROM w WHERE (a IN (1, E)) = 1`,
  `SELECT a FROM w WHERE CASE WHEN a IN (1, E) THEN 1 END` and
  `SELECT a FROM w WHERE COALESCE(a, E)` give the two rows, and
  `SELECT a FROM w WHERE a NOT IN (1, E)` and `SELECT a FROM w WHERE NOT (a IN (1, E))` give no
  row.
- An `INTEGER PRIMARY KEY`: for `p(id INTEGER PRIMARY KEY, v INTEGER)` with the row `(1, 5)`,
  `SELECT v FROM p WHERE id IN (1, E)` gives "integer overflow" and
  `SELECT v FROM p WHERE v IN (5, E)` gives `5`.
- With a column of the same table in the list there is no index: `SELECT a FROM t WHERE a IN
  (1, R)` gives `1` for the `t` and `R` of the section `Parser::expr`.

This engine does not know which `IN` SQLite reads with an index. So each `IN` with a column on
its left and a list, with only `AND` and `OR` above it in a `WHERE` or a `HAVING`, computes each
element here. That gives the results of SQLite with the index, and an error where SQLite reads
no index and gives rows: `SELECT v FROM p WHERE v IN (5, E)` is "integer overflow" here.
Before ticket #219 so were `SELECT a FROM w WHERE a IN (1, E)` with no index and
`SELECT a FROM t WHERE a IN (1, R)`. `AND` and `OR` compute both operands in a `WHERE` and a
`HAVING` here: the section `Parser::expr` says why.

Since ticket #219 a `WHERE` on one table with no index and no `INTEGER PRIMARY KEY` does not
go through `Compute::holds`: SQLite reads no index there, and `Compute::keeps` follows its order
(the section `where_terms`). So an `IN` there stops at the first equal element, as in each
other place. Measured on SQLite 3.46.1 with `yt sqlite`, with a table `w(a INTEGER)` with the row
1 two times and no index: `SELECT a FROM w WHERE a IN (1, E)` gives `1, 1`, and so does the
engine.

## where_terms

In `src/select/compute.rs`. Ticket #219. The terms of a `WHERE` in the order in which SQLite
computes them, for `Plan::run` in `src/select/tables.rs` and `kept` in `src/select/remove.rs`.
`Compute::keeps`, `Compute::before_rows`, `Compute::decide` and `Compute::after_error` compute
them, and `no_index` in `src/select/tables.rs` says when.

Measured on SQLite 3.46.1 with `yt sqlite`, with `E`, the table `t` and `R` of the section
`Parser::expr`, and a table `e(a INTEGER, b INTEGER)` with no row. Each table has no index.

The terms are the operands of the `AND`s at the top of the `WHERE`. A term with a column is
computed for each row in the order of the tokens, and the first term that is false or NULL
stops the `WHERE`:
- `SELECT a FROM t WHERE a <> 1 AND R` gives `2`, and `SELECT a FROM t WHERE R AND a <> 1` gives
  "integer overflow".
- `SELECT a FROM t WHERE a <> 1 AND a <> 2 AND R` gives no row, and
  `SELECT a FROM t WHERE a IS NOT NULL AND a <> 1 AND R` and
  `SELECT a FROM t WHERE NOT (a = 1) AND R` give `2`.
- On a table `t` with the rows `(2, 10)`, `(1, 20)` and `(3, 30)`:
  `SELECT a FROM t WHERE (a > 1 AND 1 = 1) AND abs(-9223372036854775807 - (b = 20))` and
  `SELECT a FROM t WHERE a > 1 AND (1 = 1 AND abs(-9223372036854775807 - (b = 20)))` give `2, 3`,
  `SELECT a FROM t WHERE abs(-9223372036854775807 - (b = 20)) AND 1 = 0`,
  `SELECT a FROM t WHERE 0 AND E` and `SELECT a FROM t WHERE a IN () AND E` give no row, and
  `SELECT a, b FROM t WHERE a <> 2 AND R GROUP BY a` gives `(1, 20)` and `(3, 30)`.
Each term is a condition, as a `WHEN` of a `CASE` (the section `Parser::case`): `AND`, `OR` and
`BETWEEN` compute their right part only when the decision depends on it, and an `IN` stops at the
first equal element:
- `SELECT a FROM t WHERE a = 1 OR R` gives the three rows, and
  `SELECT a FROM t WHERE R OR a = 1` gives "integer overflow".
- `SELECT a FROM t WHERE a <> 1 AND (R OR a = 5)`, `SELECT a FROM t WHERE (a <> 1 AND R) OR
  a = 7` and `SELECT a FROM t WHERE a = 7 OR (a <> 1 AND R)` give `2`, and
  `SELECT a FROM t WHERE NOT (a = 1 OR R)` gives no row.
- `SELECT a FROM t WHERE a BETWEEN 2 AND R` gives `2`, `SELECT a FROM t WHERE a NOT BETWEEN 2
  AND R` gives `1`, `SELECT a FROM t WHERE b BETWEEN 15 AND R` gives `2, NULL`, and
  `SELECT a FROM t WHERE a BETWEEN R AND 0` gives "integer overflow".
- `SELECT a FROM t WHERE a IN (1, R)` gives `1`, `SELECT a FROM t WHERE a NOT IN (1, R)` gives
  `2`, `SELECT a FROM t WHERE a <> 1 AND a IN (2, R)` gives `2`, `SELECT a FROM t WHERE a IN
  (1, 2, R)` gives `1, 2`, and `SELECT a FROM t WHERE a IN (R, 1)` gives "integer overflow".
- A constant list of three or more computes each element (the section `Parser::in_list`):
  `SELECT a FROM t WHERE a IN (1, 2, E)` gives "integer overflow", and so does
  `SELECT a FROM t WHERE a IN (1, E)`, where the row 2 needs `E`.
A term with no column is computed one time before the rows, also for a table with no row, and
in the order of the tokens before each other term:
- `SELECT a FROM t WHERE a = 5 AND E`, `SELECT COUNT(*) FROM t WHERE a = 5 AND E`,
  `SELECT a FROM e WHERE E` and `SELECT a FROM e WHERE a = 5 AND E` give "integer overflow".
- `SELECT a FROM t WHERE R AND 1 = 2`, `SELECT a FROM t WHERE R AND 1 - 1`,
  `SELECT a FROM t WHERE R AND NULL` and `SELECT a FROM e WHERE 1 = 2 AND E` give no row, and
  `SELECT a FROM t WHERE 1 AND a <> 1 AND R` gives `2`.
- `SELECT a FROM t WHERE 1 OR E` gives the three rows, and
  `SELECT a FROM t WHERE a = 1 OR E` gives "integer overflow": that term has a column.
- An `AND` with the literal 0 is the literal 0 (the section `Parser::and`), and so is `IN ()`:
  the queries with `0 AND E` and `a IN () AND E` on the table with the row `(2, 10)` above.
A constant part of a term with a column is computed with that term, not before the rows:
`SELECT a FROM t WHERE a = 5 AND b = E`, `... AND b + E > 0`, `... AND (b = 1 OR E)`,
`... AND b BETWEEN 1 AND E`, `... AND b IN (1, E)`, `... AND b IN (1, 2, E)`,
`... AND CASE WHEN b > 0 THEN 1 ELSE E END`, `... AND COALESCE(b, E)` and `... AND b = - E` give
no row. `SELECT a FROM t WHERE a = 5 AND 1 IN (1, 2, E)` gives "integer overflow": that term has
no column.
An overflow is a real number in SQLite, so a term with it has a value there:
- `SELECT a FROM t WHERE 9223372036854775807 + b > 0 AND a = 5`,
  `SELECT a FROM t WHERE a = 5 AND 9223372036854775807 + b > 0`,
  `SELECT a FROM t WHERE a BETWEEN 9223372036854775807 + b AND 0` and
  `SELECT a FROM t WHERE a = 1 AND 9223372036854775807 + 1 < 0` give no row.
- `SELECT a FROM t WHERE a <> 1 AND 9223372036854775807 + 1 > 0`,
  `SELECT a FROM t WHERE a BETWEEN 2 AND 9223372036854775807 + b` and
  `SELECT a FROM t WHERE 9223372036854775807 + b < 0 OR a = 2` give `2`, and
  `SELECT a FROM t WHERE a = 5 OR 9223372036854775807 + b > 0` gives the three rows.
- `SELECT a FROM t WHERE 9223372036854775807 + 1 < 0 AND R` gives no row, and
  `SELECT a FROM t WHERE 9223372036854775807 + 1 > 0 AND R` gives "integer overflow".
The rest of the statement does not change the order: `SELECT COUNT(*) FROM t WHERE a <> 1 AND
R` gives 1, and `SELECT a FROM t WHERE a <> 1 AND R` with `ORDER BY b`, with `LIMIT 5`, with
`DISTINCT` and with the alias `x` of `t` gives `2`. A `GROUP BY` is above, on the table with the
row `(2, 10)`. In a
subquery: `SELECT a, (SELECT COUNT(*) FROM t AS y WHERE y.a <> 1 AND abs(-9223372036854775807 -
(y.b = 10))) FROM t` gives 1 for each row.
A `DELETE` follows the same order: `DELETE FROM t WHERE a <> 1 AND R AND a = 9` removes no row,
and `DELETE FROM t WHERE R AND a = 9`, `DELETE FROM e WHERE E` and `DELETE FROM t WHERE a = 9 AND
E` give "integer overflow".

`SELECT` puts a constant in place of a column. For a term `column = constant` at the top,
SQLite puts the constant in place of that column in the other terms, and a term with no column
left is computed before the rows:
- `SELECT a FROM t WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))`, the same with the terms
  the other way round, with `7 = a`, with `a == 7`, with `a = 3 + 4`, and with `a > 6` in place
  of `a = 7` in the `abs`, give "integer overflow", and so do the same on a table with no column
  types and `SELECT a FROM t WHERE a = NULL AND abs(-9223372036854775807 - (a IS NULL))`.
- `SELECT a FROM t WHERE a = 1 AND R AND b = 10` and `SELECT a FROM t WHERE a <> 1 AND R AND
  a = 9` give "integer overflow", and `SELECT a FROM t WHERE a > 1 AND a = 2 AND R` gives `2`.
- `SELECT a FROM t WHERE a = 7 AND b + abs(-9223372036854775807 - (a = 7)) > 0`,
  `SELECT a FROM t WHERE (a = 7 OR b = 1) AND abs(-9223372036854775807 - (a = 7))` and
  `SELECT a FROM t WHERE a = 7 AND R` give no row.
- `SELECT (SELECT COUNT(*) FROM t AS y WHERE y.a = 7 AND abs(-9223372036854775807 - (y.a =
  7)))` gives "integer overflow".
- A `DELETE` does not: `DELETE FROM t WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))` and
  the same with the terms the other way round remove no row.

Where SQLite reads an index, or more than one table, or a subquery, the planner picks another
order: the sections `Compute::holds` and `Parser::expr`. Measured with a table `s(c INTEGER)`
with the row 1: `SELECT t.a FROM t, s WHERE t.a <> 1 AND R`, `SELECT t.a FROM s, t WHERE t.a <>
1 AND R`, `SELECT a FROM t WHERE a <> 1 AND R AND (SELECT 1)` and `SELECT a FROM t WHERE a <> 1
AND R AND EXISTS (SELECT 1)` give `2`, `SELECT a FROM t WHERE (SELECT 0) AND R` gives no row,
and `SELECT a FROM t GROUP BY a HAVING a <> 1 AND abs(-9223372036854775807 - (a = 1))` gives `2`
and `... HAVING a = 1 OR abs(-9223372036854775807 - (a = 1))` gives `1, 2`.

The engine follows these rules for a `WHERE` on one table with no index and no `INTEGER PRIMARY
KEY`, and with no subquery and no column of the query around it. `where_terms` gives the terms
with no column first, `Compute::before_rows` computes them one time before the rows, and
`Compute::keeps` computes the other ones for each row. A term with an error that
`Deferred::forget` removes (a real number in SQLite) does not stop them, and a later term that
is false decides with each value of it. Each other `WHERE` and each `HAVING` computes each operand
of `AND` and `OR`, as before (`Compute::holds`), so it gives an error where SQLite can give rows:
for each statement of the last paragraph.
In a `SELECT` with a term `column = constant`, the engine puts the constant in place of the
column as SQLite does: the section `propagation`. So `SELECT a FROM t WHERE a > 1 AND a = 2 AND
R` gives `2` here too since finding 4 of the review of ticket #219, and an error before it.
These give an error here where SQLite gives a value, because the result needs the real number:
`SELECT a FROM t WHERE a <> 1 AND 9223372036854775807 + 1 > 0`,
`SELECT a FROM t WHERE a BETWEEN 2 AND 9223372036854775807 + b`,
`SELECT a FROM t WHERE 9223372036854775807 + b < 0 OR a = 2` and
`SELECT a FROM t WHERE a = 5 OR 9223372036854775807 + b > 0`.

## propagation

In `src/select/compute.rs`, with `where_terms`, `fixed_terms`, `source`, `Compute::decide_term`
and `fix` in `src/select/tables.rs`. Finding 4 of the review of ticket #219. A `SELECT` puts the
constant of a term `column = constant` at the top of its `WHERE` in place of that column in the
other terms.

Measured on SQLite 3.46.1 with `yt sqlite` on 1 Dec 2026, with `t(a INTEGER, b INTEGER)` with
`(1, 10)`, `(2, 20)` and `(NULL, 30)`, `e(a INTEGER, b INTEGER)` with no row, `u(a INTEGER)` with
`1` and `2`, `w(a INTEGER)` with `1` two times and an index on `a`, `p(id INTEGER PRIMARY KEY, v
INTEGER)` with `(1, 5)`, `r(a REAL, b INTEGER)` with `(1, 1)` and `x(a TEXT, b INTEGER)` with
`('1', 1)`. `A7` is `abs(-9223372036854775807 - (a = 7))`, `P7` is
`abs(-9223372036854775807 - (a = 7) * (b = 10))` and `P2` the same with `a = 2`.

A term that has no column left is computed one time before the rows, also for a table with no
row, in the order of the terms, and up to the first that is false:
- `SELECT a FROM t WHERE a = 7 AND A7`, `... WHERE A7 AND a = 7`, `... WHERE 7 = a AND A7`,
  `... WHERE a = 1 + 6 AND A7`, `SELECT a FROM e WHERE a = 7 AND A7`,
  `SELECT COUNT(*) FROM t WHERE ... ` of the same, `... WHERE (a = 7 AND b = 1) AND A7`,
  `... WHERE a = 7 AND A7 GROUP BY a` and
  `... WHERE a = 7 AND abs(-9223372036854775807 - (a = 7) + 0 * a)` give "integer overflow".
- `... WHERE a = NULL AND abs(-9223372036854775807 - (a IS NULL))` gives "integer overflow".
- `... WHERE a = 7 AND 1 = 2 AND A7` gives no row, and `... WHERE a = 7 AND A7 AND 1 = 2` gives
  "integer overflow". So do `SELECT a FROM t WHERE 1 = 2 AND abs(-9223372036854775807 - 1)` (no
  row) and `... WHERE abs(-9223372036854775807 - 1) AND 1 = 2` ("integer overflow").
- `... WHERE a = 7 AND A7 LIMIT 0` gives no row.
The last term `column = constant` of a column gives its constant:
`... WHERE abs(-9223372036854775807 - (a = 8)) AND a = 7 AND a = 8` gives "integer overflow",
and `... WHERE A7 AND a = 7 AND a = 8`, `... WHERE A7 AND 7 = a AND a = 8` and
`... WHERE A7 AND a = 7 AND 8 = a` give no row.
A constant that is a `CAST` or a column is not put in place, and a constant with a column that
has a constant in its place is, after it:
- `... WHERE a = CAST(7 AS INTEGER) AND A7` and
  `... WHERE a = 7 AND b = a AND abs(-9223372036854775807 - (b = 7))` give no row.
- `... WHERE a = CAST(7 AS INTEGER) + 0 AND A7`,
  `... WHERE a = 7 AND b = a + 0 AND abs(-9223372036854775807 - (b = 7))`,
  `... WHERE abs(-9223372036854775807 - (b = 7)) AND b = a + 0 AND a = 7` and
  `... WHERE a = 7 AND b = +a AND abs(-9223372036854775807 - (b = 7))` give "integer overflow".
- `... WHERE b = 7 AND b = a + 0 AND abs(-9223372036854775807 - (a = 1) * (b = 7))` gives no row.
The constant gets the type of the column, as a stored value (the section `store`):
`SELECT a FROM r WHERE a = 7 AND A7` gives "integer overflow" and
`SELECT a FROM r WHERE a = 7 AND abs(-9223372036854775807 - (a / 2 = 3))` gives no row, and
`SELECT a FROM t WHERE a = 7.0 AND abs(-9223372036854775807 - (a / 2 = 3))`,
`... WHERE a = 7.5 AND abs(-9223372036854775807 - (a * 2 = 15))` and
`SELECT a FROM x WHERE a = 7 AND abs(-9223372036854775807 - (a = '7'))` give
"integer overflow".
A term that keeps a column is computed for each row, on one table in the order of the terms:
- `... WHERE a = 7 AND P7`, `... WHERE a = 7 AND b > 0 AND P7`,
  `... WHERE a = 7 AND (b = 1 OR A7)` and `... WHERE (a = 7) = 1 AND A7` give no row.
- `... WHERE P7 AND a = 7`, `... WHERE b > 0 AND P7 AND a = 7` and `... WHERE P2 AND a = 2` give
  "integer overflow", and `... WHERE a = 2 AND P2` gives `2`.
- `... WHERE a = 7 OR A7` gives `1, 2`: that term is no `column = constant` at the top.
- `... WHERE a = 7 AND (SELECT abs(-9223372036854775807 - (t.a = 7)))` gives no row: a subquery
  has no constant in place of a column of the query around it.
- `... WHERE a = abs(-9223372036854775807 - 1)` on `e` gives no row, and the section
  `where_terms` has `SELECT a FROM t WHERE a = 5 AND b = E`, which gives no row: no other term
  has `b`.
On an index, a key, two tables and in a subquery, the terms with no column left:
`SELECT a FROM w WHERE a = 7 AND A7`, `SELECT v FROM p WHERE id = 7 AND abs(-9223372036854775807 -
(id = 7))`, the same with `v`, `SELECT t.a FROM t, u WHERE t.a = 7 AND abs(-9223372036854775807 -
(t.a = 7))` and `SELECT (SELECT u.a FROM t AS u WHERE u.a = 7 AND abs(-9223372036854775807 -
(u.a = 7)))` give "integer overflow".
On two tables a term that keeps a column: `SELECT t.a FROM t, u WHERE t.a = 7 AND P7` with `t.`
in front of each column gives no row, and the same with `P7` first gives "integer overflow";
`SELECT t.a FROM t, u WHERE u.a = 7 AND abs(-9223372036854775807 - (u.a = 7) + t.b - t.b)` gives
"integer overflow".
A `DELETE` does not: `DELETE FROM t WHERE a = 7 AND A7` removes no row (the section `where_terms`).

An `UPDATE` with `FROM` does, as a `SELECT` on two tables. Finding 1 of the review of ticket
#251, measured on SQLite 3.46.1 with `yt sqlite` on 2 Dec 2026, with `r(a INTEGER, b INTEGER)`
with `(1, 10)` and `(2, 20)`, `s(c INTEGER)` with `1` and `2`, and `t(a INTEGER, b INTEGER)` and
`u(c INTEGER)` with no row. `S7` is `abs(-9223372036854775807 - (s.c = 7))`.
- `UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND S7`, `... WHERE S7 AND s.c = 7`,
  `... WHERE r.b = 7 AND abs(-9223372036854775807 - (r.b = 7))`,
  `UPDATE t SET a = 1 FROM s WHERE s.c = 7 AND S7`, `UPDATE t SET a = 1 FROM u WHERE u.c = 7 AND
  abs(-9223372036854775807 - (u.c = 7))`, the same on `r` with `FROM u`, and
  `SELECT a FROM t, u WHERE c = 7 AND abs(-9223372036854775807 - (c = 7))` give
  "integer overflow".
- `UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND 1 = 2 AND S7` and
  `... WHERE s.c = 7 AND abs(-9223372036854775807 - (s.c = 8))` change no row, and
  `... WHERE s.c = 7 AND S7 AND 1 = 2` gives "integer overflow".
- A term that keeps a column: `UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND S7 + r.a`,
  `UPDATE r SET a = 1 FROM s WHERE s.c = 1 AND abs(-9223372036854775807 - (s.c = 1)) + r.a` and
  `SELECT a FROM r, s WHERE c = 1 AND abs(-9223372036854775807 - (c = 1)) + a` give
  "integer overflow". `UPDATE r SET a = 1 FROM s WHERE r.a = 7 AND abs(-9223372036854775807 -
  (r.a = 7) * (r.b = 10))` changes no row, and the same with the terms in the other order gives
  "integer overflow".
- An assignment has no constant in place: `UPDATE r SET a = s.c + 4 FROM s WHERE s.c = 2 AND
  r.b = 10 * s.c` gives `(1, 10)`, `(6, 20)`.

The engine follows this with `propagation`: the terms `column = constant` from the last one, in
rounds, so a constant with a column that has a constant in its place comes in a later round.
`fix` computes each constant one time and applies the type of its column with `store`.
`Compute::decide_term` puts each value in place of its column in each term but the one that
gives it. On one table with no index, `where_terms` gives the terms with no column left first,
and `Compute::keeps` computes the others for each row in their order. Each other `SELECT`, and
`update` in `src/select/update.rs` for an `UPDATE` with `FROM`, computes the terms with no column
left before the rows (`fixed_terms`). For each row,
`Compute::check_fixed` then computes each other term with a constant in place and no subquery,
and an error that stays is the error of the statement: the engine does not know the order of
SQLite there. Then each operand of the `WHERE` is computed with no constant in place
(`Compute::holds`).
Known differences, each one an error here and never a value that SQLite does not give:
- A constant with an error is an error of each term that uses its column, also where SQLite
  gives a value for it: SQLite gives no row for
  `SELECT a FROM t WHERE a = -(-9223372036854775807 - 1) AND abs(-9223372036854775807 - 1 +
  (a > 0))`, a real number in place of `a`, and the engine gives "integer overflow".
- A number in place of a `TEXT` column is an error here, as in `store`.
- On two tables or with an index, the check of each row gives "integer overflow" where SQLite
  computes the term `column = constant` first: SQLite gives no row for
  `SELECT t.a FROM t, u WHERE t.a = 7 AND P7` with `t.` in front of each column. So in an
  `UPDATE` with `FROM`: `UPDATE r SET a = 1 FROM s WHERE r.a = 7 AND abs(-9223372036854775807 -
  (r.a = 7) * (r.b = 10))` gives "integer overflow" here, and SQLite changes no row. The engine
  changed no row for it before finding 1 of the review of ticket #251, which added the check.

## constant_term

In `src/select/compute.rs`, with `fixed_terms`, `OtherTerms`, `Compute::holds_terms`,
`Plan::run` in `src/select/tables.rs`, `decisions` and `before` in `src/select/target.rs`, and
`update` in `src/select/update.rs`. Tickets #231 and #251. A term of a `WHERE` that reads no
column of a row is computed one time before the first row, on each plan of one table or more,
also when a table has no row, and in an `UPDATE` and a `DELETE` on each plan.

Measured on SQLite 3.46.1 with `yt sqlite` on 2 Dec 2026. `X` is `abs(-9223372036854775807 - 1)`.
Each table is `(a INTEGER, b INTEGER, c INTEGER)`: `t` with no row and no index, `ti` with no row
and `CREATE INDEX ib ON ti(b)`, `ta` with no row and `CREATE INDEX ia ON ta(a)`, `r` with the
rows `(1, 10, 100)` and `(2, 20, 200)` and no index, and `ri` with the same rows and an index on
`b`.

The term alone, and in `AND`, `NOT`, `IN` and `BETWEEN`, on each of `t`, `ti` and `ta`:
- `SELECT a FROM <table> WHERE X`, `... WHERE (NOT X)` and `... WHERE (X IN (20))` give
  "integer overflow" on `t`, `ti` and `ta`.
- `SELECT a FROM ti WHERE a = 1 AND X`, `SELECT a FROM ta WHERE a = 1 AND X` (the index reads
  `a`), `SELECT a FROM ta WHERE X AND a = 1`, `SELECT a FROM ti WHERE b = 1 AND X` (the index
  reads `b`), `SELECT a FROM ti WHERE X AND b = 1`, `SELECT a FROM ti WHERE 1 AND NOT X` and
  `SELECT a FROM ti WHERE X AND 1 = 2` give "integer overflow".
- `SELECT a FROM ti WHERE 1 = 2 AND X` and `SELECT a FROM ti WHERE b = 1 AND 1 = 2 AND X` give no
  row: the terms with no column are computed in their order, up to the first that is false.
- `SELECT a FROM ti WHERE 20 IN (X)`, `... 20 IN (1, X)` and `... 20 IN (20, 2, X)` give
  "integer overflow", and `... 20 IN (20, X)` gives no row (the section `Parser::in_list`).
- `SELECT a FROM ti WHERE X BETWEEN 1 AND 2`, `... 5 BETWEEN 1 AND X`, `... 5 BETWEEN X AND 9`
  and `SELECT a FROM t WHERE X BETWEEN 1 AND 2` give "integer overflow", and
  `... 5 BETWEEN 9 AND X` on `t` and on `ti` gives no row.
- `SELECT count(*) FROM t WHERE X`, `SELECT count(*) FROM ti WHERE X` and
  `SELECT count(*) FROM ta WHERE a = 1 AND X` give "integer overflow".
- With `GROUP BY b`, `ORDER BY b`, `LIMIT 1` and `DISTINCT` on `ti` the `WHERE X` gives
  "integer overflow", and with `LIMIT 0` no row. `SELECT EXISTS (SELECT 1 FROM ti WHERE X)` gives
  "integer overflow".
In `OR`:
- `SELECT a FROM ti WHERE 0 OR X` gives "integer overflow", and `... 1 OR X` gives no row.
- `SELECT a FROM ti WHERE a = 1 OR X`, `... b = 1 OR X` and `... X OR b = 1` give no row: that
  term has a column, so it is computed with the rows, and the table has none. With rows,
  `SELECT a FROM ri WHERE b = 10 OR X` and `... X OR b = 10` give "integer overflow".
- `SELECT a FROM ti WHERE X OR 1` and `SELECT a FROM t WHERE X OR 1` give no row: the section
  `always`.
A constant in the `SELECT` list is computed for each row: `SELECT X FROM t`, `SELECT X FROM ti`
and `SELECT X FROM ta WHERE a = 1` give no row, `SELECT a, X FROM ri WHERE b = 99` gives no row,
and `SELECT a, X FROM ri WHERE b = 10` gives "integer overflow".
With rows: `SELECT a FROM ri WHERE b = 10 AND X` and `SELECT count(*) FROM ri WHERE X` give
"integer overflow", `SELECT a FROM ri WHERE b > 0 AND 1 = 1` gives `1, 2`,
`SELECT a FROM ri WHERE b = 10 AND (1 OR X)` and `... b = 10 AND 5 NOT BETWEEN 9 AND X` give `1`,
and `... b = 10 AND NOT (1 OR X)` and `... b = 10 AND 20 NOT IN (20, X)` give no row.
With a constant in place of a column (the section `propagation`):
`SELECT a FROM ta WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))` gives "integer overflow",
and `SELECT a FROM ri WHERE a = 1 AND abs(-9223372036854775807 - (a = 7))` gives `1`.
A term with a subquery is computed with the rows, and the term with no column before it:
- `SELECT a FROM ti WHERE (SELECT 0) AND X`, `SELECT a FROM t WHERE (SELECT 0) AND X`,
  `... X AND (SELECT 0)`, `... (SELECT 1) AND X`, `... a IN (SELECT 1) AND X` and
  `... EXISTS (SELECT 1) AND X` give "integer overflow".
- `SELECT a FROM ti WHERE (SELECT X)` gives no row, `SELECT a FROM ri WHERE (SELECT X)` gives
  "integer overflow", `SELECT a FROM ri WHERE 1 = 2 AND (SELECT X)` gives no row, and
  `SELECT a FROM ri WHERE (SELECT 0) AND (SELECT X)` gives no row.
A term with `changes()` is computed with the rows: after `INSERT INTO r VALUES (1, 10, 100), (2,
20, 200)`, `SELECT a FROM r WHERE changes() = 0 AND X` gives "integer overflow" and
`SELECT a FROM r WHERE changes() = 2 AND a = 1` gives `1`. With `changes()` at 1,
`SELECT a FROM r WHERE changes() = 0 AND X` on the table `r` and on `ri` gives "integer overflow".
An overflow of `+` is a real number in SQLite: `SELECT a FROM ti WHERE 9223372036854775807 + 1 < 0
AND X` and the same on `t` give no row, and `SELECT a FROM ri WHERE 9223372036854775807 + 1 > 0 AND
b = 10` and `... b = 10 AND 9223372036854775807 + 1 > 0` give `1`.

A column of the query around a subquery is a constant there, measured on 2 Dec 2026 for finding 2
of the review of ticket #231. With a table `o(x INTEGER)` with the row 1, and `X1` as
`abs(-9223372036854775807 - (o.x = 1))`:
- `SELECT (SELECT 1 FROM t WHERE o.x + X) FROM o`, the same with `ti`,
  `SELECT (SELECT 1 FROM ti WHERE X) FROM o`, `... WHERE X1`, `... WHERE NOT X1`,
  `... WHERE o.x IN (X)`, `... WHERE o.x BETWEEN 0 AND X`, `... WHERE X AND o.x = 2`,
  `SELECT (SELECT 1 FROM ri WHERE b = 99 AND X1) FROM o`,
  `SELECT (SELECT count(*) FROM ti WHERE X1) FROM o`,
  `SELECT EXISTS (SELECT 1 FROM ti WHERE X1) FROM o`,
  `SELECT x FROM o WHERE EXISTS (SELECT 1 FROM ti WHERE X1)`,
  `SELECT x FROM o WHERE x IN (SELECT a FROM ti WHERE X1)` and
  `SELECT (SELECT 1 FROM ti WHERE (SELECT 0) AND X1) FROM o` give "integer overflow".
- `SELECT (SELECT 1 FROM ti WHERE abs(-9223372036854775807 - (o.x = 2))) FROM o`,
  `... WHERE o.x = 2 AND X` on `ti` and on `t`, `... WHERE o.x BETWEEN 5 AND X`,
  `... WHERE b = 1 OR X1` and `... WHERE X1 OR 1` give `NULL`.
- `SELECT (SELECT a FROM ri WHERE b = 10 AND o.x = 1) FROM o` gives `1`, and the same with
  `o.x = 2` gives `NULL`. `SELECT (SELECT 1 FROM ri WHERE b = 10 OR X1) FROM o` gives `1`.
- After `DELETE FROM o`, `SELECT (SELECT 1 FROM ti WHERE X1) FROM o` gives no row.

Measured with ticket #231 and built by ticket #251:
- Two tables: `SELECT t.a FROM t, ti WHERE X` and
  `SELECT ri.a FROM ri, r WHERE ri.b = r.b AND X` give "integer overflow".
- `DELETE FROM ti WHERE X`, `DELETE FROM ta WHERE a = 1 AND X`, `UPDATE ti SET a = 1 WHERE X` and
  `UPDATE t SET a = 1 WHERE X` give "integer overflow".
Measured, and not built (see the known differences below):
- `SELECT a FROM r GROUP BY a HAVING X OR 1` gives `1, 2`.

Ticket #251, measured on SQLite 3.46.1 with `yt sqlite` on 2 Dec 2026, with `X` as above. The
tables are `t(a INTEGER, b INTEGER)` and `u(c INTEGER)` with no row, `ti(a INTEGER, b INTEGER)`
with no row and `CREATE INDEX ib ON ti(b)`, `r(a INTEGER, b INTEGER)` with the rows `(1, 10)` and
`(2, 20)`, `ri` the same with `CREATE INDEX rib ON ri(b)`, and `s(c INTEGER)` with the rows 1
and 2. Each statement that gives an error changes no row. `UPDATE ri SET a = 1 WHERE
9223372036854775807 + 1 < 0 AND X` ran after `DELETE FROM ri WHERE 1 AND b = 20`, on `ri` with
the one row `(1, 10)`.
Two tables or more, with no row and with rows:
- `SELECT a FROM t, u WHERE X`, `... WHERE X AND 1 = 2`, `SELECT a FROM t, u, s WHERE X`,
  `SELECT count(*) FROM t, u WHERE X` and `SELECT a FROM t, u WHERE 0 OR X` give
  "integer overflow".
- `SELECT a FROM t, u WHERE 1 = 2 AND X`, `... WHERE NULL AND X`, `... WHERE X OR 1` and
  `... WHERE a = 1 OR X` give no row: the last term has a column, and the tables have no row.
- `SELECT a FROM r, s WHERE X`, `... WHERE X AND 1 = 2`, `... WHERE a = c AND X`,
  `... WHERE X AND a = c`, `... WHERE a = c AND NOT X`, `... WHERE a = c AND X IN (1)`,
  `... WHERE a = 1 OR X`, `... WHERE changes() = 0 AND X`, `... WHERE c = 1 AND (SELECT 0) AND
  X`, `SELECT a FROM ri, s WHERE X`, `SELECT a FROM ri, s WHERE b = 10 AND X` and
  `SELECT a FROM r, s, u WHERE X` give "integer overflow".
- `SELECT a FROM r, s WHERE 1 = 2 AND X`, `... WHERE 1 = 2 AND X AND a = c`,
  `... WHERE a = c AND 1 = 2 AND X` and `... WHERE a = c AND 9223372036854775807 + 1 < 0 AND X`
  give no row.
- `SELECT a FROM r, s WHERE 1 = 1 AND a = 1 AND c = 1` gives `1`, `... WHERE 1 AND a = c` gives
  `1, 2`, `... WHERE X OR 1` gives `1, 1, 2, 2`, and `... WHERE c = 1 AND (X OR 1)` gives `1, 2`.
- In a subquery: `SELECT (SELECT 1 FROM t, u WHERE X)`,
  `SELECT (SELECT 1 FROM t, u WHERE s.c + X) FROM s` and
  `SELECT (SELECT 1 FROM t, u WHERE s.c = 2 AND X) FROM s` give "integer overflow".
`UPDATE` and `DELETE`, with and without an index, with no row and with rows:
- `UPDATE t SET a = 1 WHERE X`, `UPDATE ti SET a = 1 WHERE X`, `DELETE FROM t WHERE X`,
  `DELETE FROM ti WHERE X`, and the same four on `r` and `ri`, give "integer overflow".
- `UPDATE ti SET a = 1 WHERE 1 = 2 AND X`, `DELETE FROM ti WHERE 1 = 2 AND X`, and the same on
  `ri`, change no row, and with `X AND 1 = 2` they give "integer overflow".
- `UPDATE ti SET a = 1 WHERE b = 1 AND X`, `... WHERE X AND b = 1`, `... WHERE NOT X`,
  `DELETE FROM ti WHERE b = 1 AND X`, `DELETE FROM ti WHERE 0 OR X`,
  `UPDATE ri SET a = 1 WHERE b = 10 AND X`, `DELETE FROM ri WHERE b = 99 AND X`,
  `DELETE FROM ri WHERE X BETWEEN 1 AND 2` and `UPDATE ri SET a = 1 WHERE b = 10 OR X` give
  "integer overflow".
- `UPDATE ti SET a = 1 WHERE b = 1 OR X` and `DELETE FROM ti WHERE X OR 1` change no row.
- `UPDATE ri SET a = 1 WHERE (X OR 1) AND b = 10` changes no value of `ri`, then
  `UPDATE ri SET a = 5 WHERE 1 = 1 AND b = 20` gives `(1, 10)`, `(5, 20)`, and
  `DELETE FROM ri WHERE 1 AND b = 20` leaves `(1, 10)`.
- `UPDATE ri SET a = 1 WHERE 9223372036854775807 + 1 < 0 AND X` changes no row.
`UPDATE` with `FROM`:
- `UPDATE t SET a = 1 FROM u WHERE X`, `UPDATE t SET a = 1 FROM s WHERE X`,
  `UPDATE r SET a = 1 FROM u WHERE X`, `UPDATE r SET a = 1 FROM s WHERE X`,
  `UPDATE ri SET a = 1 FROM s WHERE X`, `UPDATE r SET a = 1 FROM s WHERE X AND 1 = 2`,
  `UPDATE r SET a = 1 FROM s WHERE r.a = s.c AND X` and `UPDATE r SET a = 1 FROM s WHERE NOT X`
  give "integer overflow", and `r` keeps `(1, 10)`, `(2, 20)`.
- `UPDATE r SET a = 1 FROM s WHERE 1 = 2 AND X` and `UPDATE t SET a = 1 FROM s WHERE 1 = 2 AND X`
  change no row, and `UPDATE r SET a = 1 FROM s WHERE X OR 1` gives `(1, 10)`, `(1, 20)`.
- With a constant in place of a column, as in a `SELECT` (the section `propagation`):
  `UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND abs(-9223372036854775807 - (s.c = 7))`, the same
  with `r.b` in place of `s.c`, and `SELECT a FROM r, s WHERE c = 7 AND
  abs(-9223372036854775807 - (c = 7))` give "integer overflow".
The plain `SELECT 1 FROM d, d WHERE d.a < 0` gives "ambiguous column name: d.a", and
`SELECT 1 FROM d, d WHERE changes() < 0` gives no row.

The engine follows this for a `SELECT` on one table or more, and for an `UPDATE` and a `DELETE`.
On one table with no index the order of the terms is known (the section `where_terms`). On each
other plan, `fixed_terms` gives the terms with no column, or none left after `propagation` in a
`SELECT` and in an `UPDATE` with `FROM`, and `Compute::before_rows` computes them one time before
the rows, in their order: an error is the error of the statement, and a term that is false keeps
no row. When they are true,
`Compute::holds_terms` computes the other terms for each row, so a term such as `X OR 1` is not
computed again with each operand. `constant_term` leaves out a term with `changes()`, on each
plan. Before ticket #231 a table with an index computed these terms only for each row, so a
table with no row gave no row, and `count(*)` gave 0. Before ticket #251 the same was so for two
tables or more (but for a term with a column of `propagation`), for an `UPDATE` with `FROM`, and
for an `UPDATE` and a `DELETE` on a table with an index (but for a `WHERE` that reads nothing of a
row and is false with no error, since finding 3 of the review of ticket #218).
The work limit (ticket #218): a `SELECT` and an `UPDATE` with `FROM` count their row
combinations before these terms (`Limits::count`), also when a term is false. Then a term that
is false reads no row, and adds no unit for a row. Each row that a statement reads is one unit,
and the operators of the terms before the rows are counted one time. The unit test
`constant_where_term_is_computed_one_time_on_each_plan` in `src/lib.rs` has the numbers.
In a subquery, `fixed_terms` counts a column of the query around it as a constant, on one table
or more, so its term comes before the rows of the subquery, for each row of the query around it.
Before finding 2 of the review of ticket #231, `SELECT (SELECT 1 FROM t WHERE o.x + X) FROM o` and
the same with `ti` gave `NULL`, and before ticket #251 so did
`SELECT (SELECT 1 FROM t, u WHERE s.c + X) FROM s`. The unit test
`term_with_a_column_of_the_query_around_is_computed_before_the_rows` has the statements above.
Known differences, measured here on 2 Dec 2026 with the same statements:
- An error here where SQLite gives a value, because a term with an overflow that is a real
  number in SQLite has no value here: `SELECT a FROM ti WHERE 9223372036854775807 + 1 < 0 AND X`
  and the same on `t` give "integer overflow" here, and so do
  `SELECT a FROM ri WHERE 9223372036854775807 + 1 > 0 AND b = 10` and
  `... b = 10 AND 9223372036854775807 + 1 > 0`, where SQLite gives `1`. The same on two tables
  and in an `UPDATE` (ticket #251): `SELECT a FROM r, s WHERE a = c AND 9223372036854775807 + 1 <
  0 AND X` and `UPDATE ri SET a = 1 WHERE 9223372036854775807 + 1 < 0 AND X` give
  "integer overflow" here, where SQLite gives no row and changes no row.
- An error here where SQLite gives no row: `SELECT a FROM ri WHERE (SELECT 0) AND (SELECT X)`.
  A table with an index computes each operand of the `WHERE` for each row (`Compute::holds`).
- `SELECT x FROM o WHERE x IN (SELECT a FROM ti WHERE X1)` gives "no such column: o.x" here:
  this engine has no column of the query around in an `IN (SELECT ...)`.
- `SELECT (SELECT 1 FROM ri WHERE b = 10 OR X1) FROM o` gives "integer overflow" here, where
  SQLite gives `1`: a table with an index computes each operand of the `OR` (`Compute::holds`).
  So does `DELETE FROM ri WHERE b = 10 OR X` on `ri` with the one row `(1, 10)`, where SQLite
  gives no error. On the rows `(1, 10)` and `(2, 20)`, SQLite gives "integer overflow" for
  `UPDATE ri SET a = 1 WHERE b = 10 OR X`, as here.
- A `HAVING` computes each operand: `SELECT a FROM r GROUP BY a HAVING X OR 1` gives "integer
  overflow" here.
Before finding 1 of the review of ticket #251, an `UPDATE` with `FROM` put no constant in place
of a column: `UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND abs(-9223372036854775807 - (s.c = 7))`
and the same with `r.b` changed no row, where SQLite gives "integer overflow". Now it follows the
section `propagation`, as a `SELECT` on two tables does.

## always

In `src/select/compute.rs`, for `Compute::decide`. Ticket #231. In a condition (a term of a
`WHERE`, a `WHEN` of a `CASE`) SQLite replaces an `OR` with an operand that is an integer literal
that is not 0 with that literal, and an `AND` with an operand that is the literal 0 with 0, after
it replaced its operands the same way. Then the other operand is not computed. The `AND`s at the
top of a `WHERE` are terms first (the section `where_terms`), so this is for an `AND` inside a term.

Measured on SQLite 3.46.1 with `yt sqlite` on 2 Dec 2026, with `X`, `t`, `ti`, `r` and `ri` of the
section `constant_term`:
- `SELECT a FROM r WHERE X OR 1`, `SELECT a FROM ri WHERE X OR 1`, `... X OR 2`, `... X OR (1)`,
  `... X OR (2 OR 1)`, `... X OR (X OR 1)`, `... a = 1 OR X OR 1`, `... X BETWEEN 1 AND 2 OR 1`
  and `SELECT a FROM ri WHERE X OR (1 AND 2)` give `1, 2`, and `SELECT a FROM t WHERE X OR 1` and
  `SELECT a FROM ti WHERE X OR 1` give no row.
- `SELECT a FROM r WHERE (X OR 1) AND a = 1`, `... a = 1 AND (X OR 1)` and
  `SELECT a FROM ri WHERE (X OR 1) AND a = 1` give `1`.
- `SELECT a FROM r WHERE NOT (X OR 1)` gives no row, and `... NOT (X AND 0)`,
  `... NOT (X AND (0 OR 0))`, `SELECT a FROM ri WHERE NOT (X AND (0 OR 0))` and
  `... NOT (X AND (1 AND 0 OR 0))` give `1, 2`.
- `SELECT a FROM r WHERE a = 1 OR (X AND (0 OR 0))`, the same on `ri`, and
  `SELECT a FROM r WHERE (X AND (0 OR 0)) OR a = 1` give `1`.
- `SELECT CASE WHEN X OR 1 THEN 1 ELSE 2 END` gives `1`, `SELECT CASE WHEN X AND (0 OR 0) THEN 1
  ELSE 2 END` gives `2`, and `SELECT a FROM r WHERE CASE WHEN X OR (1 AND 2) THEN 1 END` gives
  `1, 2`.
- `DELETE FROM r WHERE X OR 1` removes each row.
Not an integer literal that is not 0, so `X` is computed and gives "integer overflow":
`... X OR 1 = 1`, `... X OR -1`, `... X OR 1.5`, `... X OR 0`, `... X OR NULL`, `... X AND 1`,
`... X OR a = 1` and `SELECT a FROM ri WHERE X OR (0 OR 0)`. `SELECT a FROM r WHERE X OR TRUE`
gives `1, 2`, and this engine has no `TRUE`.
`X AND (0 OR 0)` at the top is two terms: `SELECT a FROM r WHERE X AND (0 OR 0)`, the same on
`ri` and on `t` give "integer overflow".
Outside a condition SQLite computes each operand: `SELECT X OR 1` gives "integer overflow".

`Compute::decide` follows this: an `OR` whose right operand `always` finds true is true, and an
`AND` whose right operand it finds false is false, with no other operand computed. A left operand
that is an integer literal decides as before. Known difference: a `WHERE` that `Compute::holds`
computes (two tables or more, an `UPDATE`, a `DELETE` on a table with an index, a `HAVING`)
computes each operand, so `SELECT a FROM ri WHERE a = 1 OR (X AND (0 OR 0))` gives
"integer overflow" here, where SQLite gives `1`.

## Plan::run

In `src/select/tables.rs`. The rule of `Need::Presence`, the value of the parameter `need`
for an `EXISTS`, also in `Groups::rows` in `src/select/group.rs`:
an `EXISTS` needs no value of its subquery, so SQLite does not compute the items.
Measured on SQLite 3.46.1 with `yt sqlite`, on the tables of the section `mod subquery` and a
table `w(a INTEGER)` with the rows `9223372036854775807` and `1`. `L` is
`abs(-9223372036854775807 - 1)`: `SELECT L` gives "integer overflow".
- `SELECT EXISTS(SELECT 9223372036854775807 + 1), EXISTS(SELECT L), EXISTS(SELECT L FROM t),
  EXISTS(SELECT L FROM e), EXISTS(SELECT L FROM t WHERE a > 5), NOT EXISTS(SELECT L FROM t)`
  gives `1, 1, 1, 0, 0, 0`. So an item is not computed.
- `SELECT EXISTS(SELECT DISTINCT L FROM t), EXISTS(SELECT L FROM t ORDER BY 1),
  EXISTS(SELECT L, a FROM t ORDER BY 2), EXISTS(SELECT (SELECT a FROM u) FROM t),
  EXISTS(SELECT s + 1 FROM tx), EXISTS(SELECT 1, L)` gives 1 for each one. So `DISTINCT` and
  `ORDER BY` do not compute an item.
- With an aggregate function and no `GROUP BY`: `SELECT EXISTS(SELECT abs(MIN(a) -
  9223372036854775807 - 2) FROM t), EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 4)
  FROM t), EXISTS(SELECT SUM(L) FROM e), EXISTS(SELECT SUM(L) FROM t WHERE a > 5)` gives
  `1, 1, 1, 1`. The first two with no `EXISTS` around them give "integer overflow". So the
  expression around the function is not computed.
- For each row of the outer query: `SELECT a, EXISTS(SELECT L FROM u WHERE u.a = t.a),
  EXISTS(SELECT abs(t.a - 9223372036854775807 - 2)) FROM t` gives `(1, 1, 1)`, `(2, 0, 1)` and
  `(NULL, 0, 1)`, and `SELECT a FROM t WHERE EXISTS(SELECT abs(x.a - 9223372036854775807 - 2)
  FROM t AS x WHERE x.b < t.b)` gives `2` and `NULL`.
- These parts are computed, and each one gives "integer overflow":
  `SELECT EXISTS(SELECT 1 FROM t WHERE L > 0)`, `SELECT EXISTS(SELECT SUM(L) FROM t)`,
  `SELECT EXISTS(SELECT SUM(L))`, `SELECT EXISTS(SELECT SUM(a) FROM w)`,
  `SELECT EXISTS(SELECT a FROM t GROUP BY a HAVING L > 0)` and
  `SELECT EXISTS(SELECT a FROM t GROUP BY L)`. So the `WHERE`, the argument of an aggregate
  function, the sum, the `HAVING` and the terms of the `GROUP BY` are computed.
- An operand and an `IN` compute the item: `SELECT (SELECT L)`, `SELECT 1 IN (SELECT L)` and
  `SELECT (SELECT L FROM t WHERE a = 1)` give "integer overflow".

With `GROUP BY`, with `HAVING`, and with an aggregate function and no `FROM`. Measured for
ticket #201 on SQLite 3.46.1 with `yt sqlite`, on the same tables:
- `SELECT EXISTS(SELECT L FROM t GROUP BY a)` gives 1,
  `SELECT EXISTS(SELECT L FROM t GROUP BY a HAVING a > 5)` gives 0, and so does the same with
  `HAVING 0`. `SELECT EXISTS(SELECT L FROM e GROUP BY a)` and
  `SELECT EXISTS(SELECT L FROM t WHERE a > 5 GROUP BY a)` give 0.
- `SELECT EXISTS(SELECT abs(a - 9223372036854775807 - 2) FROM t GROUP BY a)` gives 1, and so
  does `SELECT EXISTS(SELECT DISTINCT abs(a - 9223372036854775807 - 2) FROM t GROUP BY a
  ORDER BY 1)`. `SELECT EXISTS(SELECT (SELECT L) FROM t GROUP BY a)` gives 1. So an item of a
  group is not computed.
- `SELECT EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2))` gives 1, and so does
  `SELECT EXISTS(SELECT 1, abs(MAX(1) - 9223372036854775807 - 2))`. So the expression around
  an aggregate function is not computed with no `FROM` too.
- For each row of the outer query: `SELECT a, EXISTS(SELECT L FROM u WHERE u.a = t.a GROUP BY
  c) FROM t` gives `(1, 1)`, `(2, 0)` and `(NULL, 0)`, and `SELECT a, EXISTS(SELECT
  abs(COUNT(*) + t.a - 9223372036854775807 - 3)) FROM t` gives 1 for each row.
- These parts are computed, and each one gives "integer overflow":
  `SELECT EXISTS(SELECT SUM(L))`, `SELECT EXISTS(SELECT abs(SUM(L)))`,
  `SELECT EXISTS(SELECT COUNT(L))`, `SELECT EXISTS(SELECT MIN(L), 1)`,
  `SELECT EXISTS(SELECT MAX((SELECT L)))`,
  `SELECT EXISTS(SELECT a FROM t GROUP BY a HAVING L > 0)`,
  `SELECT EXISTS(SELECT a FROM t GROUP BY a HAVING abs(a - 9223372036854775807 - 2) > 0)`,
  the same with `HAVING a IS NULL OR abs(a - 9223372036854775807 - 2) > 0`, and
  `SELECT EXISTS(SELECT a FROM t WHERE L > 0 GROUP BY a)`.
  So the argument of an aggregate function, the `HAVING` and the `WHERE` are computed.

The engine follows these rules. For a subquery with `GROUP BY` it computes the `HAVING` of
each group and no item. For a subquery with no `FROM` it computes the arguments of the
aggregate functions and no item. SQLite makes its groups in an order of its own and can stop
at the first group that the `HAVING` keeps. No measurement above shows a `HAVING` that it
does not compute, so the engine computes each one: an error there is an error, never a guess.

A `HAVING` with no `GROUP BY`:
`SELECT EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2) HAVING 0)` gives 0, the same
with `HAVING 1` gives 1, and the same with `FROM t HAVING 0` gives 0. Before ticket #154 each
one was the error "unsupported syntax" at the `HAVING` here. Since that ticket the engine
gives `0, 1, 0`: an `EXISTS` computes the `HAVING` and no item, with and without `FROM`.

The terms of an `ORDER BY` and a `LIMIT`, ticket #154. Measured on SQLite 3.46.1 with
`yt sqlite`, on the table `o` of the section `mod order`:
- `SELECT EXISTS(SELECT 1 FROM o ORDER BY abs(-9223372036854775807 - 1))` gives 1, and so does
  `SELECT EXISTS(SELECT a FROM o ORDER BY abs(b - 9223372036854775807 - 2))`. So an `EXISTS`
  computes no term, and neither does the engine.
- `SELECT EXISTS(SELECT 1 FROM o LIMIT 0), EXISTS(SELECT 1 FROM o LIMIT 1 OFFSET 7),
  EXISTS(SELECT 1 FROM o LIMIT 1 OFFSET 6), EXISTS(SELECT 1 LIMIT 0)` gives `0, 0, 1, 0`, and
  `SELECT EXISTS(SELECT 1 FROM emp LIMIT NULL)` gives "datatype mismatch". So the `LIMIT` is
  computed, also for a table with no row. The rows of an `EXISTS` have no value, so each cut
  of them is sure: section `mod limit`.

`Plan::without_from` runs a `SELECT` without `FROM`. It computes no term of an `ORDER BY`,
as SQLite: the section `mod order` has the measurement.

## first

In `src/select/tables.rs`, with `insert_order` in that file. The value of a subquery as an
operand with two rows or more: SQLite gives the value of the first row. The section
`select_from` says that SQLite makes no promise about the order of the rows of a `SELECT`
with no `ORDER BY`. This run had no network, so no text of a document is copied here: each
rule below is from a measurement, and a form is "sure" only where the measurements show one
order and the engine has the same one.
Measured for ticket #201 on SQLite 3.46.1 with `yt sqlite`, on the tables `t` and `u` of the
section `mod subquery`, and on these tables:
- `v(a INTEGER, b INTEGER)` with the rows `(7, 1)`, `(3, 2)`, `(9, 3)`, `(3, 4)`, `(NULL, 5)`
  and `(1, 6)`. `x(a INTEGER, b INTEGER)` has the same rows.
- `p(k INTEGER PRIMARY KEY, v INTEGER)` with the rows `(5, 50)`, `(2, 20)`, `(9, 90)` and
  `(1, 10)`, in this order of the inserts.
- `mix(a INTEGER, x FLOAT)` with the rows `(1, 1.0)`, `(1, 2.0)` and `(2, 1.0)`.

One table with no primary key and no index, and no `ORDER BY`: the first row in the order of
the inserts.
- `SELECT (SELECT a FROM v), (SELECT b FROM v), (SELECT a + b FROM v), (SELECT a FROM u),
  (SELECT c FROM u)` gives `7, 1, 8, 1, 100`.
- With `WHERE`: `SELECT (SELECT a FROM v WHERE b > 1), (SELECT a FROM v WHERE a < 5),
  (SELECT b FROM v WHERE a = 3), (SELECT b FROM v WHERE a IS NULL OR a = 1),
  (SELECT a FROM v WHERE b IN (6, 3))` gives `3, 3, 2, 5, 9`.
- With `DISTINCT`: `SELECT (SELECT DISTINCT a FROM v), (SELECT DISTINCT a FROM v WHERE b > 1),
  (SELECT ALL a FROM v WHERE b > 2), (SELECT DISTINCT a FROM u)` gives `7, 3, 9, 1`.
- `SELECT (SELECT 1 FROM v), (SELECT NULL FROM v), (SELECT 1.5 FROM v),
  (SELECT a FROM u WHERE a = 1)` gives `1, NULL, 1.5, 1`.
- For each row of the outer query: `SELECT a, (SELECT c FROM u WHERE u.a = t.a),
  (SELECT b FROM v WHERE v.a > t.a), (SELECT b FROM v WHERE v.a > t.a ORDER BY 1 DESC),
  (SELECT v.a + t.a FROM v WHERE v.b > 1) FROM t` gives `(1, 100, 1, 4, 4)`,
  `(2, NULL, 1, 4, 5)` and five NULLs.
- With a subquery in the `WHERE`, on a table `s(a INTEGER)` with the rows 9, 2, 1 and 3, and
  three rows more in `v`, `(2, 7)`, `(2, 8)` and `(1, 9)`: `SELECT (SELECT b FROM v WHERE a IN
  (SELECT a FROM s)), (SELECT b FROM v WHERE a IN (9, 1, 2)), (SELECT b FROM v WHERE EXISTS(
  SELECT 1 FROM s WHERE s.a = v.a))` gives `2, 3, 2`: the order of `v`, not of `s`.
- In an expression: `SELECT 1 IN (1, (SELECT a FROM u)), 7 IN ((SELECT a FROM v), 2),
  (SELECT a FROM v) + (SELECT b FROM v ORDER BY 1 DESC)` gives `1, 1, 13`.
- After `DELETE FROM v WHERE b = 1 OR b = 6` and `INSERT INTO v VALUES(4, 7)`:
  `SELECT (SELECT a FROM v), (SELECT b FROM v), (SELECT a FROM v WHERE a > 3)` gives `3, 2, 9`.
  After `DELETE FROM v` and `INSERT INTO v VALUES(8, 8),(6, 9)`, `SELECT (SELECT a FROM v)`
  gives 8. So the order is the order of the inserts after a `DELETE` too.
- Only the item of the first row is computed: `SELECT (SELECT abs(a - 9223372036854775807 - 4)
  FROM v)` gives `9223372036854775804`, and the item of the second row is an integer overflow.
The engine reads the rows of a table in the order of their inserts, and it stops at the
first row that the `WHERE` keeps. So it gives the same value.

With `ORDER BY`: the first row of the sort, for each `FROM`.
- `SELECT (SELECT a FROM v ORDER BY 1), (SELECT a FROM v ORDER BY 1 ASC), (SELECT a FROM v
  ORDER BY 1 DESC), (SELECT b FROM v ORDER BY 1 DESC), (SELECT a FROM v WHERE a > 1 ORDER BY
  1), (SELECT a FROM t ORDER BY 1), (SELECT a FROM t ORDER BY 1 DESC)` gives
  `NULL, NULL, 9, 6, 3, NULL, 2`.
- `SELECT (SELECT DISTINCT a FROM v ORDER BY 1), (SELECT DISTINCT a FROM v ORDER BY 1 DESC),
  (SELECT a FROM v GROUP BY a ORDER BY 1), (SELECT a FROM v GROUP BY a ORDER BY 1 DESC)`
  gives `NULL, 9, NULL, 9`.
- Two tables: `SELECT (SELECT a FROM u GROUP BY a ORDER BY 1 DESC), (SELECT t.a FROM t, u
  ORDER BY 1 DESC), (SELECT t.a + u.a FROM t, u WHERE t.a = 2 ORDER BY 1)` gives `5, 2, 3`.
- Rows that are equal in the order: `SELECT (SELECT a FROM v WHERE a = 3 ORDER BY 1)` gives 3.
- Each item is computed: `SELECT (SELECT abs(a - 9223372036854775807 - 4) FROM v ORDER BY 1)`
  gives "integer overflow".
- The integer 1 and the real number 1.0 are equal in the order, and they are not the same
  value: `SELECT (SELECT CASE WHEN x = 1.0 AND a = 1 THEN a ELSE x END FROM mix ORDER BY 1)`
  gives the integer 1, the row of the first insert. No document says which of two rows that
  are equal in the order is first. So the first row is sure here only when each row that is
  equal to it in the order is the same value with the same type, and that query is the error
  "a subquery with more than one row is not supported". `SELECT (SELECT x FROM mix ORDER BY
  1), (SELECT a FROM mix ORDER BY 1 DESC), (SELECT x FROM mix ORDER BY 1 DESC)` gives
  `1.0, 2, 2.0`, and so it does here.

Forms where the first row is not sure. Each one stays the error "a subquery with more than
one row is not supported" when the subquery has two rows or more:
- A table with an `INTEGER PRIMARY KEY`: SQLite reads it in the order of the key, and the
  engine in the order of the inserts. `SELECT (SELECT v FROM p), (SELECT k FROM p),
  (SELECT v FROM p WHERE k > 1)` gives `10, 1, 20`, and `SELECT v FROM p` gives 10, 20, 50, 90.
- A table with an index: SQLite can read the index in place of the table. Before
  `CREATE INDEX xa ON x(a)`, `SELECT (SELECT a FROM x), (SELECT b FROM x), (SELECT a FROM x
  WHERE a > 1), (SELECT b FROM x WHERE a > 1)` gives `7, 1, 7, 1`. After it, the same gives
  `NULL, 1, 3, 2`, and `(SELECT DISTINCT a FROM x)` gives NULL. After `DROP INDEX xa` it gives
  `7, 1, 7, 1` again. The engine does not copy the choice of SQLite, so each index of the
  table makes the order not sure.
- Two tables or more in the `FROM`: `SELECT (SELECT u.c FROM u, t),
  (SELECT u.c FROM u, t WHERE u.a = t.a)` gives `100, 100`. SQLite chooses the order of its
  loops, and the engine does not copy that choice.
- `GROUP BY` with no `ORDER BY`: `SELECT (SELECT a FROM v GROUP BY a), (SELECT a FROM u GROUP
  BY a), (SELECT a FROM t GROUP BY a)` gives `NULL, 1, NULL`. SQLite gives the groups in the
  order of the terms there, and the engine in the order of the first row of each group.
With one row, and with `ORDER BY`, these forms give a value: `SELECT (SELECT v FROM p WHERE
k = 9), (SELECT v FROM p ORDER BY 1 DESC), (SELECT a FROM x ORDER BY 1), (SELECT a FROM x
ORDER BY 1 DESC)` gives `90, 90, NULL, 9` with the index `xa`.

`LIMIT`: `SELECT (SELECT a FROM v LIMIT 1), (SELECT a FROM v ORDER BY 1 LIMIT 1),
(SELECT a FROM v ORDER BY 1 DESC LIMIT 1), (SELECT a FROM v LIMIT 1 OFFSET 2),
(SELECT a FROM v LIMIT 0), (SELECT a FROM v LIMIT 2)` gives `7, NULL, 9, 9, NULL, 7`, and
`SELECT (SELECT a FROM t LIMIT 1)` gives 1. Before ticket #154 the engine had no `LIMIT`, and
each one was the error "unsupported syntax" at the `LIMIT` here. Since that ticket the
`LIMIT` cuts the rows of the subquery first, with the rules of the section `mod limit`, and
`first` then takes the first row that is left. So each one gives the value of SQLite here:
`v` and `t` are tables with no primary key and no index.
With the index `xa`, `SELECT (SELECT a FROM x LIMIT 1)` gives NULL, the first row of the
index. The order of the rows of `x` is then not sure, so it is the error of the section
`mod limit` here.

Since ticket #154 an `ORDER BY` term can be an expression that is no result column, so the
rows of a sort can be equal in the terms and have other values in the result column.
`first` asks `sure` in `src/select/order.rs`: the first row is sure when the second row
differs from it in a term, or when each row that is equal to it in each term has the same
value with the same type. For a subquery with `ORDER BY 1` that is the rule of above.

## own_aggregates

In `src/select/subquery.rs`. Measured on SQLite 3.46.1 with `yt sqlite`, on the tables of the
section `mod subquery`.

An aggregate function in a subquery whose argument names columns of the outer query.
- SQLite computes it over the rows of the outer query when the argument names no column of
  the subquery: `SELECT (SELECT MAX(t.a) FROM u) FROM t` gives the one row `2`,
  `SELECT (SELECT COUNT(t.a) FROM u) FROM t` gives the one row `2`, and
  `SELECT (SELECT MAX(a)) FROM t` gives the one row `2`. That is not built: the three are the
  error "an aggregate function over a column of the outer query is not supported" here.
- With a column of the subquery in the argument, it is an aggregate function of the subquery:
  `SELECT (SELECT MAX(t.a + u.a) FROM u) FROM t` gives `6`, `7` and `NULL`. So it is here.
- An outer column next to the aggregate function: `SELECT a, (SELECT MAX(u.a) + t.a FROM u)
  FROM t` gives `(1, 6)`, `(2, 7)` and `(NULL, NULL)`. So it is here.
- With no column in the argument, it is an aggregate function of the subquery:
  `SELECT (SELECT COUNT(*)) FROM t` gives 1 for each row, `SELECT (SELECT MAX(5)) FROM t` gives
  5 for each row, and `SELECT (SELECT COUNT(*) FROM e) FROM t` gives 0 for each row.
- `SELECT (SELECT 1 FROM t WHERE COUNT(*) > 0)` gives "misuse of aggregate function COUNT()".
  It is the error of `Rules::aggregate` for a `WHERE` here.

Since ticket #154 an aggregate function can be in the `HAVING` and in a term of the
`ORDER BY` of a subquery, so `own_aggregates` checks those expressions too. Measured on
SQLite 3.46.1 with `yt sqlite`, on the same tables:
- `SELECT (SELECT MAX(u.c) FROM u GROUP BY u.a HAVING MAX(t.a) > 0) FROM t` gives the one row
  `200`: the `MAX(t.a)` is over the rows of the outer query. It is the same error here.
- `SELECT (SELECT u.a FROM u GROUP BY u.a ORDER BY MAX(t.a) LIMIT 1) FROM t` gives "no such
  column: t.a". It is the same error as the first one here.
- An outer column next to an aggregate function of the subquery, in the `HAVING`:
  `SELECT a, (SELECT COUNT(*) FROM u GROUP BY u.a HAVING COUNT(*) > t.a) FROM t` gives `(1, 2)`,
  `(2, NULL)`, `(NULL, NULL)`. So it is here.

## Parser::comparison

In `src/select.rs`.

`sum {(< | <= | > | >=) sum}`

SQLite 3.46.1: `SELECT 1 < 2 < 3, 3 > 2 > 1, 1 = 2 < 3, 0 = 1 < 2` gives `1, 0, 1, 0`.

## Parser::call

In `src/select.rs`.

A function call. The parser is at the name, and the next token is `(`.
`COALESCE ( expr , expr {, expr} )` and `NULLIF ( expr , expr )` are from
https://www.sqlite.org/lang_corefunc.html.
`COUNT ( * )` and `(COUNT | MIN | MAX | SUM | AVG) ( [ALL | DISTINCT] expr )` are from
https://www.sqlite.org/lang_aggfunc.html.
A SELECT without FROM has one row, so each aggregate sees one value.

`AVG`, from the same document: "The result of avg() is always a floating point value
whenever there is at least one non-NULL input even if all inputs are integers. The
result of avg() is NULL if there are no non-NULL inputs."
SQLite 3.46.1 gives `real, 1.0, NULL, 3.0, -4.0, NULL, 3.5` for
`SELECT typeof(AVG(1)), CAST(AVG(1) AS TEXT), AVG(NULL), CAST(AVG(ALL 3) AS TEXT),
CAST(AVG(DISTINCT - 4) AS TEXT), AVG(DISTINCT NULL), CAST(AVG(CAST(7 AS REAL) / 2) AS TEXT)`.
It gives "misuse of aggregate function AVG()" for `SELECT SUM(AVG(1))` and
"misuse of aggregate function COUNT()" for `SELECT AVG(COUNT(*))`.

The other aggregates keep the type of a real value, and `COUNT` gives an integer:
SQLite 3.46.1 gives `integer, real, real, real` for `SELECT typeof(COUNT(CAST(1 AS REAL))),
typeof(MIN(CAST(1 AS REAL))), typeof(MAX(CAST(1 AS REAL))), typeof(SUM(CAST(1 AS REAL)))`.
`COALESCE` and `NULLIF` return an argument with its type:
`typeof(COALESCE(2, CAST(1 AS REAL)))` and `typeof(NULLIF(1, CAST(2 AS REAL)))` are
`integer`, and `typeof(NULLIF(CAST(1 AS REAL), 2))` is `real`.
`NULLIF` compares numbers: `SELECT NULLIF(CAST(1 AS REAL), 1), NULLIF(1, CAST(1 AS REAL)),
NULLIF(0 * - CAST(1 AS REAL), 0)` gives NULL three times.

`COALESCE` computes its arguments in order up to the first one that is not NULL. Measured on
SQLite 3.46.1 for ticket #199, with `E`, `t` and `R` of the section `Parser::expr`:
- `SELECT COALESCE(1, E)`, `SELECT COALESCE(NULL, 1, E)`, `SELECT COALESCE(1, (SELECT a FROM u))`,
  `SELECT COALESCE(1, (SELECT a FROM u GROUP BY a))` and
  `SELECT COALESCE(1, 9223372036854775807 + 1)` give 1, and
  `SELECT COALESCE(NULL, NULL, 2, E)` gives 2.
- `SELECT COALESCE(NULL, E, 1)` and `SELECT COALESCE(E, 1)` give "integer overflow".
- `SELECT a, COALESCE(a, R) FROM t` and `SELECT a, COALESCE(NULL, a, R) FROM t` give `(1, 1)`,
  `(2, 2)` and `(NULL, 9223372036854775807)`. `SELECT a, COALESCE(a, abs(-9223372036854775807 -
  (b = 30))) FROM t` gives "integer overflow": the row with NULL computes the second argument.
- `SELECT COALESCE(NULL, 9223372036854775807 + 1, E)` gives `9.223372036854776e+18`.
- `SELECT a, COALESCE(1, nosuch) FROM t` gives "no such column: nosuch",
  `SELECT COALESCE(1, 2, COALESCE(3))` gives "wrong number of arguments to function COALESCE()",
  and `SELECT COALESCE(1, ifnull(1, 2))` gives 1.
`NULLIF` computes both arguments: `SELECT NULLIF(1, E)` gives "integer overflow".
`Compute::start` in `src/select/compute.rs` follows this. The engine gives the result of SQLite
for each statement above, but two: `COALESCE(NULL, 9223372036854775807 + 1, E)` is "integer
overflow" here (the overflow is no value here, so `COALESCE` stops with its error), and
`ifnull` is no function here.

The error that stops `COALESCE` stays: no `IN`, `AND` or `OR` around it removes it
(`Deferred::keep` in `src/select/value.rs`). The value of SQLite for that argument can be NULL,
and then SQLite computes the next argument. Measured on SQLite 3.46.1 with `yt sqlite`, for
finding 1 of the review of ticket #199:
- `SELECT 1e308 * 10 - 1e308 * 10, typeof(1e308 * 10)` gives `(NULL, 'real')`,
  `SELECT COALESCE(1e308 * 10 - 1e308 * 10, 5)` gives 5, and
  `SELECT NULLIF(1, (9223372036854775807 + 1) / 9223372036854775807)` gives NULL.
- `SELECT 1 IN (COALESCE(1e308 * 10 - 1e308 * 10, E), 1)`, `SELECT 1 OR COALESCE(1e308 * 10 -
  1e308 * 10, E)` and `SELECT 1 IN (COALESCE(NULLIF(1, (9223372036854775807 + 1) /
  9223372036854775807), E), 1)` give "integer overflow". Before that change the third one gave 1
  here. The literal `1e308` of the first two is an error of the lexer here (the section
  `real_literal`).
- `SELECT 1 IN (COALESCE(9223372036854775807 + 1, E), 1)` and
  `SELECT 1 IN (COALESCE(NULL, 9223372036854775807 + 1, E), 1)` give 1. They are "integer
  overflow" here: the engine does not know if SQLite's value of the argument is NULL.

A comment in the body of `Rules::aggregate` in `src/select/rules.rs`, above the error for an aggregate function in a statement with a table:

"An aggregate sees one value" is the rule of a SELECT without FROM only. With the
rows of a table, the module `aggregate` computes it in the items of a SELECT (ticket #108).
In the VALUES of an INSERT, SQLite 3.46.1 gives "misuse of aggregate function
COUNT()" for `INSERT INTO t VALUES(COUNT(*), 1)`, and the same for `MAX(1)`.
In a WHERE it gives "misuse of aggregate function MAX()" for
`SELECT a FROM t WHERE MAX(a) > 0`.

A comment in the body of `Rules::aggregate`, above the error for an aggregate function inside an aggregate function:

SQLite 3.49.1 gives "misuse of aggregate function COUNT()" for `SELECT MAX(COUNT(*))`.

## abs

In `src/select/compute.rs`. `Parser::call` in `src/select.rs` reads the call.

The value of `abs ( arg )`. https://www.sqlite.org/lang_corefunc.html#abs is the document of
the function. This run had no network, so no text of it is copied here: each rule below is
from a measurement.

Measured on SQLite 3.46.1, with `yt sqlite`:
- `SELECT abs(-5), abs(5), abs(0), abs(NULL), typeof(abs(-5)), typeof(abs(-1.5)), abs(-1.5),
  abs(2.5), ABS(-3), Abs(-3), typeof(abs(NULL))` gives `5, 5, 0, NULL, integer, real, 1.5,
  2.5, 3, 3, null`. So an integer stays an integer, a real number stays a real number, and
  the name is case-insensitive. `SELECT abs (1)` gives 1.
- `SELECT abs(-9223372036854775808)` and `SELECT abs(-9223372036854775807 - 1)` give
  "integer overflow". `SELECT abs(-9223372036854775807), abs(9223372036854775807)` gives
  `9223372036854775807` two times. Here the first statement is an error of the lexer for the
  literal, and the second one is "integer overflow".
- `SELECT abs(CAST(-9223372036854775807 - 1 AS REAL))` gives the real number
  `9.223372036854776e+18`.
- `SELECT abs()`, `SELECT abs(1, 2)` and `SELECT abs(*)` give "wrong number of arguments to
  function abs()". Here the first two are "wrong number of arguments to function abs", and
  `abs(*)` is an error of the syntax.
- `SELECT abs(DISTINCT 1)` and `SELECT abs(ALL 1)` give 1, and `SELECT abs(DISTINCT -1),
  abs(ALL -1)` gives `1, 1`. So `ALL` and `DISTINCT` have no effect, and they have none here.
- The negative zero: `SELECT -0.0, abs(-0.0), abs(0 * - CAST(1 AS REAL)), abs(0.0)` gives
  `-0.0, -0.0, -0.0, 0.0`. So `abs` keeps the negative zero, and it does here.
  `SELECT abs(-0.0) = 0, abs(-0.0) = 0.0, abs(-0.0) < 0, abs(-0.0) IS NULL` gives `1, 1, 0, 0`,
  and `CAST(abs(-0.0) AS TEXT)` gives `0.0`.
- `abs` is not an aggregate function. With a table `t(a, b, c)` of the rows `(-1, 5, 7)`,
  `(2, 9, 3)`, `(NULL, NULL, 1)` and `(-4, 2, NULL)`: `SELECT abs(a) FROM t` gives the four
  rows `1`, `2`, `NULL`, `4`, `SELECT abs(b-c), abs(a) FROM t` gives `(2, 1)`, `(6, 2)`,
  `(NULL, NULL)`, `(NULL, 4)`, `SELECT a FROM t WHERE abs(a) > 1` gives `2` and `-4`, and
  `SELECT abs(MAX(a)), MAX(abs(a)), abs(COUNT(*)), SUM(abs(a)) FROM t` gives `2, 4, 4, 7`.
  `SELECT a FROM t GROUP BY a HAVING abs(a) > 1` gives `-4` and `2`.
- In each place of an expression: `SELECT abs(abs(-1)), - abs(-2), abs(-2) + 1, abs(1) IN (1),
  CASE abs(-1) WHEN 1 THEN 5 END, CAST(abs(-7) AS REAL), COALESCE(NULL, abs(-3)), NOT abs(0)`
  gives `1, -2, 3, 1, 5, 7.0, 3, 1`. `INSERT INTO t VALUES(abs(-8), abs(NULL), abs(-1.5))`
  stores `(8, NULL, 1.5)`, and `DELETE FROM t WHERE abs(a) = 8` removes that row.
- `SELECT abs(-5) AS abs` gives 5, `SELECT abs` gives "no such column: abs", and
  `SELECT abs(1 AS a)`, `SELECT abs(1`, `SELECT abs(1,)` and `SELECT main.abs(1)` are errors.
  `abs(1) FILTER (WHERE 1)` and `abs(1) OVER ()` are errors there and here.

The overflow is an error in SQLite, and not a value that this engine does not compute. So
`Deferred::stays` keeps it, and no `IN` removes it. SQLite does not compute each `abs`:
`SELECT COALESCE(1, abs(-9223372036854775807 - 1))` and
`SELECT 1 IN (1, abs(-9223372036854775807 - 1))` give 1 there, and
`SELECT abs(-9223372036854775807 - 1) IN ()` gives 0. Since ticket #199 the first two give 1
here too, because the `abs` is not computed. The third one is "integer overflow" here.
`SELECT 1 IN (abs(-9223372036854775807 - 1), 1)` gives "integer overflow" there and here.
An overflow in the argument is a real number in SQLite: `SELECT typeof(abs(9223372036854775807
+ 1))` gives `real`. It is an error here, as each integer overflow is.

The height, with the `H` and `G` of the section `Shape`: `abs(H)` is an error, `abs(G)` works
and `- abs(G)` is an error. So `abs` has the height of its argument plus 1, as each other
function call has.

## Parser::cast

In `src/select.rs`.

`CAST ( expr AS (INTEGER | REAL) )`. The parser is at `CAST`, and the next token is `(`.
The syntax is from https://www.sqlite.org/lang_expr.html#castexpr.
Section 13 of that document: "If the value of expr is NULL, then the result of the CAST
expression is also NULL."
SQLite 3.46.1 gives `1, -5, NULL` for
`SELECT CAST(1 AS INTEGER), CAST(- 5 AS INTEGER), CAST(NULL AS INTEGER)`,
so a cast of an integer to INTEGER returns its argument without change.
It gives `real, 1.0, NULL, 5.0` for `SELECT typeof(CAST(1 AS REAL)),
CAST(CAST(1 AS REAL) AS TEXT), CAST(NULL AS REAL), CAST(CAST(CAST(5 AS REAL) AS REAL) AS TEXT)`.
`Num::integer` has the rule for a cast of a real number to INTEGER.
SQLite accepts each type name, and also no type name. Only `INTEGER` and `REAL` are
supported here. `FLOAT` and `DOUBLE` give a real number in SQLite and an error here.

## Parser::case

In `src/select.rs`.

`CASE [expr] WHEN expr THEN expr {WHEN expr THEN expr} [ELSE expr] END`.
The parser is at `CASE`.
The rules are from section 7 of https://www.sqlite.org/lang_expr.html:
- Without a base, the result is the THEN of the first WHEN that is true.
  "A NULL result is considered untrue when evaluating WHEN terms."
- With a base, the base and each WHEN are the two operands of `=`,
  so a NULL base or a NULL WHEN never matches.
- With no match, the result is the ELSE, or NULL when there is no ELSE.

SQLite 3.46.1 gives `2, NULL, 3, 2, 2, NULL, 2, 2, 5` for
`SELECT CASE WHEN 1 THEN 2 END, CASE WHEN 0 THEN 2 END, CASE WHEN NULL THEN 2 ELSE 3 END,
CASE WHEN - 1 THEN 2 ELSE 3 END, CASE 1 WHEN 1 THEN 2 END, CASE 1 WHEN 2 THEN 3 END,
CASE NULL WHEN NULL THEN 1 ELSE 2 END, CASE 1 WHEN NULL THEN 1 ELSE 2 END,
CASE 1 WHEN NULL THEN 1 WHEN 1 THEN 5 END`.
It gives a syntax error for a CASE with no WHEN, for a WHEN with no THEN, for a second
ELSE, for a WHEN after the ELSE and for a missing END.

Which parts SQLite computes, measured on SQLite 3.46.1 for ticket #199 with `yt sqlite`, with
`E`, `t` and `R` of the section `Parser::expr`, and a table `u(a)` with the rows 1 and 2.
It computes the base, then the conditions in order up to the first that matches, and then the
result of that branch only, or the ELSE:
- `SELECT CASE WHEN 1 THEN 1 ELSE E END`, `... ELSE abs(-9223372036854775808) END`,
  `... ELSE 9223372036854775807 + 1 END`, `... ELSE (SELECT a FROM u) END` and
  `... ELSE (SELECT a FROM u GROUP BY a) END` give 1.
- `SELECT CASE WHEN 0 THEN E ELSE 2 END`, `CASE WHEN 0 THEN 9223372036854775807 + 1 ELSE 2 END`
  and `CASE WHEN 0 THEN (SELECT a FROM u GROUP BY a) ELSE 2 END` give 2.
- A later `WHEN` is not computed: `SELECT CASE WHEN 1 THEN 1 WHEN E THEN 2 END`,
  `CASE WHEN 1 THEN 1 WHEN 9223372036854775807 + 1 THEN 2 END`,
  `CASE WHEN 1 THEN 1 WHEN (SELECT a FROM u GROUP BY a) THEN 2 END`,
  `CASE WHEN 1 THEN 1 WHEN 1 THEN E END`, `CASE 1 WHEN 1 THEN 1 WHEN E THEN 2 END` and
  `CASE 1 WHEN 1 THEN 1 WHEN 2 THEN E ELSE E END` give 1, and
  `CASE 2 WHEN 1 THEN E WHEN 2 THEN 5 END` gives 5.
- `SELECT CASE WHEN 0 THEN 1 WHEN E THEN 2 END`, `SELECT CASE E WHEN 1 THEN 2 END` and
  `SELECT CASE NULL WHEN E THEN 1 ELSE 2 END` give "integer overflow": a NULL base does not stop
  the `WHEN` values.
- For each row: `SELECT a, CASE WHEN a = 1 THEN 1 ELSE E END FROM t` gives "integer overflow",
  `SELECT a, CASE WHEN a > 0 THEN 1 ELSE E END FROM t WHERE a IS NOT NULL` gives `(1, 1)` and
  `(2, 1)`, `SELECT a, CASE WHEN a = 1 THEN 1 WHEN R THEN 2 END FROM t` gives `(1, 1)`, `(2, 2)`
  and `(NULL, 2)`, and `SELECT a, CASE WHEN a IS NULL THEN R ELSE a END FROM t` gives `(1, 1)`,
  `(2, 2)` and `(NULL, 9223372036854775807)`. So a constant `abs` in a branch is not computed
  once before the rows.
- The argument of an aggregate function is computed for each row, in each branch:
  `SELECT CASE WHEN 1 THEN 1 ELSE SUM(R) END FROM t` and
  `SELECT CASE WHEN COUNT(*) THEN 1 ELSE SUM(R) END FROM t` give "integer overflow".
- SQLite reads each name before it computes a value: `SELECT CASE WHEN 1 THEN 1 ELSE nosuch END`,
  `... ELSE (SELECT nosuch FROM u) END`, `... ELSE (SELECT a FROM nosuch) END`,
  `... ELSE nosuch(1) END`, `... ELSE abs(1, 2) END`, `... ELSE max(count(*)) END` and
  `SELECT CASE WHEN 0 THEN nosuch ELSE 1 END` give "no such column: nosuch", "no such table:
  nosuch", "no such function: nosuch", "wrong number of arguments to function abs()" and
  "misuse of aggregate function count()". Those are errors here too.
- `SELECT CASE WHEN 9223372036854775807 + 1 THEN 1 ELSE 2 END` and
  `SELECT CASE WHEN 9223372036854775807 + 1 > 0 THEN 1 ELSE 2 END` give 1.

A condition of a `CASE` without a base is a jump for SQLite: `AND`, `OR` and `BETWEEN` compute
their right part only when the decision depends on it, and the operand of a `NOT` is a condition
with the opposite rule for NULL. Measured with `E`:
- `SELECT CASE WHEN 1 OR E THEN 1 END`, `CASE WHEN NOT NOT (1 OR E) THEN 1 ELSE 2 END`,
  `CASE WHEN (1 OR E) AND 1 THEN 1 ELSE 2 END`, `CASE WHEN NOT (1 - 1 AND E) THEN 1 ELSE 2 END`,
  `CASE WHEN 1 IN (1, E) THEN 1 ELSE 2 END` and `CASE WHEN 1 THEN 1 WHEN 1 OR E THEN 2 END`
  give 1.
- `CASE WHEN 1 - 1 AND E THEN 1 ELSE 2 END`, `CASE WHEN NULL AND E THEN 1 ELSE 2 END`,
  `CASE WHEN NOT (1 OR E) THEN 1 ELSE 2 END` and `CASE WHEN NOT (NULL OR E) THEN 1 ELSE 2 END`
  give 2.
- `CASE WHEN NOT (NULL AND E) THEN 1 ELSE 2 END`, `CASE WHEN NULL OR E THEN 1 ELSE 2 END` and
  `CASE WHEN 0 OR E THEN 1 ELSE 2 END` give "integer overflow".
- Under another operator the `OR` is an operand: `CASE WHEN (1 OR E) = 1 THEN 1 ELSE 2 END` and
  `CASE WHEN (1 OR E) IS NULL THEN 1 ELSE 2 END` give "integer overflow". So does a `WHEN` of a
  `CASE` with a base: `SELECT CASE 1 WHEN 2 THEN 1 WHEN 1 OR E THEN 2 END`.
- `BETWEEN` is `x >= low AND x <= high` with `x` computed one time:
  `CASE WHEN 1 BETWEEN 2 AND E THEN 1 ELSE 2 END`, `CASE WHEN NULL BETWEEN 2 AND E THEN 1 ELSE
  2 END` and `CASE WHEN 1 BETWEEN NULL AND E THEN 1 ELSE 2 END` give 2,
  `CASE WHEN 1 NOT BETWEEN 2 AND E THEN 1 ELSE 2 END` and `CASE WHEN NOT 1 BETWEEN 2 AND E THEN
  1 ELSE 2 END` give 1, and `CASE WHEN 3 BETWEEN 2 AND E THEN 1 ELSE 2 END`,
  `CASE WHEN 1 BETWEEN E AND 0 THEN 1 ELSE 2 END` and
  `CASE WHEN NOT (1 BETWEEN NULL AND E) THEN 1 ELSE 2 END` give "integer overflow".
- `SELECT CASE WHEN 1 OR (SELECT a FROM u GROUP BY a) THEN 1 END` gives 1, and the rows of the
  section `Parser::expr` with `CASE WHEN a = 1 OR R` and `CASE WHEN a <> 1 AND R`.
So the decision of `x AND y` is the decision of `x` and of `y`, the decision of `x OR y` is the
decision of `x` or of `y`, each with the same rule for NULL, and `y` is computed only when the
decision of `x` does not decide. The decision of `NOT x` is the opposite of the decision of `x`
with the opposite rule for NULL. A `WHEN` takes NULL as no match.

An operand whose value is a real number in SQLite does not stop a condition. Measured on SQLite
3.46.1 with `yt sqlite` for ticket #219: `SELECT CASE WHEN 9223372036854775807 + 1 > 0 AND 1 = 2
THEN 1 ELSE 2 END` gives 2, and `SELECT CASE WHEN 9223372036854775807 + 1 < 0 OR 1 = 1 THEN 1
ELSE 2 END` gives 1. Since ticket #219 `Compute::after_error` computes the right operand after a
left one with an error that `Deferred::forget` removes, and a right operand that decides with
each value of the left one gives the decision. So does `Compute::between` for `low` and `high`.
The engine gives 2 and 1 for the two statements.

`Compute::start` and `Compute::decide` in `src/select/compute.rs` follow these rules. The engine
gives the result of SQLite for each statement above, but two:
- The last point of the first list. A condition with an error that `Deferred::computed` keeps
  stops the `CASE` with that error, so `CASE WHEN 9223372036854775807 + 1 THEN 1 ELSE 2 END` is
  "integer overflow" here.
- `ELSE abs(-9223372036854775808)`: the literal is an error of the lexer here (the section
  `abs`). SQLite 3.46.1 gives 1, 2 and 1 for `SELECT CASE WHEN 1 THEN 1 ELSE
  abs(-9223372036854775808) END`, `SELECT CASE WHEN 0 THEN abs(-9223372036854775808) ELSE 2 END`
  and `SELECT CASE WHEN 1 THEN 1 WHEN abs(-9223372036854775808) THEN 2 END`, and the three are
  "unsupported number: 9223372036854775808" here.

The error that stops a `CASE` stays: no `IN`, `AND` or `OR` around the `CASE` removes it
(`Deferred::keep` in `src/select/value.rs`). SQLite's value of the part with the error picks
the branch, and that branch can be an error in SQLite. Measured on SQLite 3.46.1 with
`yt sqlite`, for finding 1 of the review of ticket #199:
- `SELECT 1 IN (CASE WHEN 9223372036854775807 + 1 THEN E END, 1)`,
  `SELECT 1 OR CASE WHEN 9223372036854775807 + 1 > 0 THEN E END`,
  `SELECT 1 IN (CASE 9223372036854775807 + 1 WHEN 1 THEN 2 ELSE E END, 1)`,
  `SELECT 1 OR CASE 1 WHEN 9223372036854775807 + 1 THEN 2 ELSE E END`,
  `SELECT 1 - 1 AND CASE WHEN 9223372036854775807 + 1 THEN E END` and
  `SELECT 1 IN (CASE WHEN 1e308 * 10 - 1e308 * 10 THEN 1 ELSE E END, 1)` give "integer overflow".
  Before that change the fifth one gave 0 here, and the first four gave 1. The literal `1e308`
  is an error of the lexer here (the section `real_literal`).
- `SELECT 1 IN (CASE WHEN 9223372036854775807 + 1 < 0 THEN E END, 1)` and
  `SELECT 1 IN (CASE WHEN 9223372036854775807 + 1 THEN 1 END, 1)` give 1. They are errors here:
  the engine does not know the branch of SQLite.
- `SELECT 1 IN (CASE WHEN 1 THEN 9223372036854775807 + 1 ELSE E END, 1)` and
  `SELECT 1 IN (CASE WHEN 1 OR 9223372036854775807 + 1 THEN 3 ELSE E END, 1)` give 1, and here
  too: the error of the branch that is taken is removed as before.

With real values, SQLite 3.46.1 gives `5, 5, 7, real, integer` for
`SELECT CASE CAST(1 AS REAL) WHEN 1 THEN 5 ELSE 6 END,
CASE 1 WHEN CAST(1 AS REAL) THEN 5 ELSE 6 END,
CASE CAST(7 AS REAL) / 2 WHEN 3 THEN 5 WHEN CAST(7 AS REAL) / 2 THEN 7 ELSE 6 END,
typeof(CASE WHEN 1 THEN CAST(1 AS REAL) ELSE 2 END),
typeof(CASE WHEN 0 THEN CAST(1 AS REAL) ELSE 2 END)`.
So the base compares as a number, and the result keeps the type of its part.

## Parser::unary

In `src/select.rs`.
The comment above this function has no measurement. Two comments in the function body have one.

A comment in the function body, above the lines for a unary `-`:

A real value stays real: SQLite 3.46.1 gives `real` for
`typeof(- CAST(1 AS REAL))` and `-3.5` for
`CAST(- (CAST(7 AS REAL) / 2) AS TEXT)`.

A comment in the function body, above the lines for a `NOT`:

`NOT` takes each operator of a higher row into its operand, and stops before
`AND` and `OR`. That is its row in the precedence table.
It is read here because SQLite accepts a `NOT` as the operand of each operator,
and the `NOT` then takes the rest of the expression in the same way.
SQLite 3.46.1: `SELECT - NOT 0 = 5, 1 + NOT 0 = 5, 1 = NOT 0 = 1, 3 - NOT 1 - 1`
gives `-1, 2, 1, 2`, so `- NOT 0 = 5` is `- (NOT (0 = 5))`.
`BETWEEN` and `IN` are in the row of `=`, so they are in the operand too:
`SELECT NOT 5 IN (1), NOT 5 BETWEEN 1 AND 1, NOT 5 NOT IN (1)` gives `1, 1, 0`,
and `(NOT 5) IN (1)` is 0.
After the operand, the next token is not an operator of a higher row,
so the callers of `unary` do not continue with one.
`NOT NULL` is NULL, `NOT 0` is 1, and `NOT` of each other value is 0.

## execute_script

In `src/select.rs`.

Runs the statements of a script in order and returns the rows of the last one.

The rules of a script are decisions of ticket #79. They are not copied from a document
of SQLite. Measured on SQLite 3.46.1 with one text for each call: `SELECT 3;` gives the
row 3, and the text `;` gives no rows and no error, so the error for a text with no
statement differs from SQLite. The interface of that measurement runs one statement
for each call, so it does not show what SQLite does with `SELECT 1;; SELECT 2`.

The text is cut at each `;`, also at a `;` inside a string literal. The statement then
ends inside the literal, so such a script is an error: "the string literal at byte <n>
has no end". Measured on SQLite 3.46.1: `INSERT INTO q VALUES('a;b')` stores the text
`a;b` (section `string_text`). This engine has no comment, and a statement with one is an
error. So a script with a `;` inside a comment is an error too.

- One `;` after the last statement is allowed. A text with no statement is an error.
- An empty statement between two `;` is an error.
- The script stops at the first statement that is an error, and the tables keep the
  changes of the statements before it. The error text starts with `statement <n>: `,
  where `<n>` counts from 1. A script with one statement gives the error of `execute`
  with no such start, so one statement has one answer with and without the script.

A byte number in an error text is the place in the whole script.

A script that stops at an error while a transaction is open (ticket #210). Measured on
SQLite 3.46.1 with `yt sqlite` on 30 Nov 2026 (UTC), and again with the file
`.yt/verify210.sql`, start 21:44 UTC, with the same results. That interface runs one statement for each
line: the line `BEGIN; INSERT INTO t VALUES(2); SELECT nosuch FROM t; INSERT INTO t VALUES(3)`
gives "You can only execute one statement at a time.", and runs none of them. So the
measurement is the statements of the script up to its error, one for each line, and then
the next statements. On `t(a INTEGER)` with the row 1:
- `BEGIN`, `INSERT INTO t VALUES(2)`, then `SELECT nosuch FROM t` gives "no such column:
  nosuch". Then `SELECT a FROM t` gives 1 and 2, `COMMIT` gives no error, and
  `SELECT a FROM t` gives 1 and 2 again. So the error ends no transaction, and the
  statements before it stay in the transaction.
- `BEGIN`, `INSERT INTO t VALUES(3)`, then `SELECT nosuch FROM t` gives the same error.
  Then `ROLLBACK` gives no error, and `SELECT a FROM t` gives 1 and 2.
The C interface `sqlite3_exec` runs a text of more than one statement, and
https://www.sqlite.org/c3ref/exec.html says: "If an error occurs while evaluating the SQL
statements passed into sqlite3_exec(), then execution of the current statement stops and
subsequent statements are skipped." The engine follows the two: the script stops at the
error, the statements before it are done, and a transaction that is open stays open.

## mod transaction

In `src/select/transaction.rs` (ticket #210). The section is also the one of `run`,
`Transaction`, `Database::in_transaction` and the example of the two pages.

The syntax and the rules are from https://www.sqlite.org/lang_transaction.html. Measured on
SQLite 3.46.1 with `yt sqlite` on 30 Nov 2026 (UTC). The file `.yt/verify210.sql`, start
21:44 UTC, ran again the errors of the state and the type error in the third row of five, with
the same results. Each line of that tool runs on one database in
memory, in order, and `BEGIN` after an `INSERT` works there, so no transaction of the tool
is open around the lines.

The forms. Each of these gives no row and no error, in this order: `BEGIN`, `COMMIT`,
`BEGIN DEFERRED`, `END`, `BEGIN IMMEDIATE TRANSACTION`, `END TRANSACTION`,
`BEGIN EXCLUSIVE`, `ROLLBACK`, `BEGIN EXCLUSIVE TRANSACTION`, `ROLLBACK TRANSACTION`,
`begin deferred transaction`, `commit transaction`.

The errors of the state:
- `COMMIT`, `END`, `COMMIT TRANSACTION` and `END TRANSACTION` with no transaction give
  "cannot commit - no transaction is active".
- `ROLLBACK` and `ROLLBACK TRANSACTION` with no transaction give "cannot rollback - no
  transaction is active".
- After `BEGIN`: `BEGIN`, `BEGIN IMMEDIATE` and `BEGIN TRANSACTION` give "cannot start a
  transaction within a transaction". The next `COMMIT` gives no error, and the `COMMIT`
  after it gives "cannot commit - no transaction is active". So the error ends no
  transaction.

The other forms:
- `BEGIN DEFERRED DEFERRED`, `BEGIN TRANSACTION TRANSACTION`, `BEGIN x`, `COMMIT x`,
  `ROLLBACK x` and `END x` give `near "<word>": syntax error`, with the word after the
  last word that the grammar takes. Here they are `unsupported syntax at Word("<word>")`.
- `BEGIN TRANSACTION x`, then `COMMIT TRANSACTION x`, and `BEGIN TRANSACTION x`, then
  `ROLLBACK TRANSACTION x`, give no error: SQLite takes a name after `TRANSACTION`. Each of
  them is an error here.
- Inside a transaction, `ROLLBACK TO s`, `ROLLBACK TRANSACTION TO s` and
  `ROLLBACK TO SAVEPOINT s` give "no such savepoint: s", `SAVEPOINT s` and `RELEASE s` give
  no error, and `RELEASE SAVEPOINT s` then gives "no such savepoint: s". Outside of one,
  `SAVEPOINT s` and `RELEASE s` give no error. Each of them is an error here (ticket #144).

What a `ROLLBACK` undoes and a `COMMIT` keeps. On `t(a INTEGER)` with the row 1:
- `BEGIN`, `INSERT INTO t VALUES(2), (3)`: `SELECT count(*) FROM t` gives 3. After
  `ROLLBACK` it gives 1. This is the example of the two pages:
  `CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); BEGIN; INSERT INTO t VALUES(2), (3);
  ROLLBACK; SELECT count(*) FROM t` gives 1.
- `BEGIN`, `INSERT INTO t VALUES(2), (3)`, `COMMIT`: `SELECT a FROM t` gives 1, 2 and 3.
- `BEGIN`, `DELETE FROM t WHERE a > 1`, `CREATE TABLE u(b INTEGER)`,
  `INSERT INTO u VALUES(7)`, `CREATE UNIQUE INDEX ia ON t(a)`, `DROP TABLE t`:
  `SELECT name FROM sqlite_master` gives `u`. After `ROLLBACK`, `SELECT a FROM t` gives 1,
  2 and 3, `SELECT b FROM u` gives "no such table: u", and `sqlite_master` has `t` only.
- `CREATE UNIQUE INDEX ib ON t(a)`, `BEGIN`, `DROP INDEX ib`, `INSERT INTO t VALUES(1)`:
  `SELECT count(*) FROM t` gives 4. After `ROLLBACK`, `INSERT INTO t VALUES(1)` gives
  "UNIQUE constraint failed: t.a", and `sqlite_master` has `t` and `ib`.
- `BEGIN`, `CREATE INDEX ir ON r(a)` on a table `r`: `sqlite_master` has `ir`. After
  `ROLLBACK` it does not.
- `BEGIN`, `CREATE TABLE v(c INTEGER)`, `INSERT INTO v VALUES(1)`, `END`:
  `SELECT c FROM v` gives 1.

The undo log (ticket #215). Measured on SQLite 3.46.1 with `yt sqlite` on 1 Dec 2026, file
`.yt/q.sql`, one database in memory:
- `PRAGMA journal_mode` gives `memory`. That is the only part of this bullet that was
  measured. What the mode does is not measured here: ticket #215 states that SQLite keeps the
  original of each page that the transaction changes and that `ROLLBACK` puts those pages
  back, so the cost follows the changed pages, not the size of the database. The documents
  for it are https://www.sqlite.org/pragma.html#pragma_journal_mode and
  https://www.sqlite.org/atomiccommit.html; the runs of ticket #215 had no network and did
  not read them. The engine keeps one undo entry for each change in place of a page.
- On `t(a INTEGER)` with the rows 5, 1, 4, 2, 3 in that order and `CREATE UNIQUE INDEX ia ON
  t(a)`: `BEGIN`, `DELETE FROM t WHERE a = 1 OR a = 2`, `INSERT INTO t VALUES(1)`,
  `DROP INDEX ia`, `ROLLBACK`. Then `SELECT a FROM t NOT INDEXED` gives 5, 1, 4, 2, 3: the
  rows come back in the order of before. `INSERT INTO t VALUES(1)` then gives "UNIQUE
  constraint failed: t.a": the index and its keys are back. The engine has no `NOT INDEXED`;
  its test reads the same rows from a table with no index, which both read in the order of
  their inserts (section `first`).

A statement that is an error inside a transaction. On
`p(pk INTEGER PRIMARY KEY, a INTEGER)`, after `BEGIN` and `INSERT INTO p VALUES(10, 10)`:
- A type error in the third row of five:
  `INSERT INTO p VALUES(1, 1), (2, 2), ('x', 3), (4, 4), (5, 5)` gives "datatype
  mismatch", and `SELECT pk, a FROM p` gives `(10, 10)` only. Here the text is "text in a
  column of the type INTEGER or FLOAT is not supported" (section `store`), and the table
  is the same.
- `INSERT INTO p VALUES(1, 1), (2, 2), (10, 3), (4, 4), (5, 5)` gives "UNIQUE constraint
  failed: p.pk", and the table is the same.
- `INSERT INTO p VALUES(1, 1), (2, 2), (3, nosuch), (4, 4), (5, 5)` gives "no such column:
  nosuch", `SELECT 1 +` gives "incomplete input", `DROP TABLE nosuch` gives "no such table:
  nosuch", and the table is the same.
- Then `BEGIN` gives "cannot start a transaction within a transaction", and `ROLLBACK`
  gives no error: `SELECT pk, a FROM p` gives no row. So none of the errors ended the
  transaction.
- `BEGIN`, `INSERT INTO p VALUES(20, 20)`, the five rows with `'x'` again, then `COMMIT`
  gives no error, and `SELECT pk, a FROM p` gives `(20, 20)`.

An error in the third row of a statement that reads a table. On `t(a INTEGER)` with no row
and `u(a INTEGER)` with the rows 1 to 5, after `BEGIN`:
- `INSERT INTO t SELECT CASE WHEN a = 3 THEN (SELECT abs(-9223372036854775807 - min(a)) FROM u)
  ELSE a END FROM u` gives "integer overflow", and `SELECT count(*) FROM t` gives 0.
- `abs(a - 9223372036854775807 - 4)` is a real number for the rows 1 and 2 and "integer
  overflow" for the row 3. `DELETE FROM u WHERE abs(a - 9223372036854775807 - 4)` gives the
  error and `u` keeps its 5 rows. `INSERT INTO t SELECT a FROM u WHERE
  abs(a - 9223372036854775807 - 4)` and `INSERT INTO t SELECT abs(a - 9223372036854775807 - 4)
  FROM u` give the error and `t` has no row. `COMMIT` then gives no error.
The engine has no real number from an integer overflow of `-` (ticket #2), so its tests use
`CASE WHEN a = 3 THEN abs(-9223372036854775807 - 1) ELSE a END` for the same row.

So a statement that is an error inside a transaction undoes its own changes and no other
change, and the transaction stays open. The engine has that rule for each statement: a
statement that is an error changes nothing, inside a transaction too.

Two cases where SQLite keeps rows of a statement and the engine does not:
- On `t(a INTEGER)`, `INSERT INTO t VALUES(1), (2), ('x'), (4), (5)` inside a transaction
  adds five rows there, with `'x'` as a text. It is an error here (section `store`).
- On `s(a INTEGER) STRICT`, inside a transaction, `INSERT INTO s VALUES(1), (2), ('x'), (4),
  (5)` gives "cannot store TEXT value in INTEGER column s.a", and then
  `SELECT count(*) FROM s` gives 2: the rows before the error stay. After
  `INSERT INTO s VALUES(9)` and `COMMIT`, `SELECT a FROM s` gives 1, 2 and 9. A `STRICT`
  table is an error here (section `create`), so the engine has no such case.

The two limits of the database are rules of this engine, and SQLite has no such limit. A
`ROLLBACK` does not set back the count of row combinations: nothing of SQLite is copied.

## Shape

In `src/select/rules.rs`. Before ticket #103 the item was `Node` in `src/select/value.rs`.

What an operator needs to know of an operand: its height in SQLite's expression tree.

The parser gives a tree, and `rules::check` computes the height of each expression from it.
The rules are measured on SQLite 3.46.1. `H` is an expression of height 1000 (999 `~` before
a literal, or a sum of 1000 terms), and `G` is one of height 999. SQLite gives
"Expression tree is too large (maximum depth 1000)" for a height above 1000.
- An integer literal, `NULL` and `COUNT(*)` have height 1: `G + 1` and 999 `~` before `NULL`
  or before `COUNT(*)` work.
- Parentheses add nothing: `(H)` works.
- Unary `-`, unary `+` and `NOT` have the height of the operand plus 1: `- H`, `+ H` and
  `NOT H` are errors, `- G` and `NOT G` work.
- A binary operator has the height of its highest operand plus 1. This holds for the
  arithmetic (`H + 1` is an error), for the comparisons (`H = 1`, `1 = H`, `H < 1` and
  `H <> 1` are errors, `G = 1` works) and for `OR` (`H OR 1`, `H OR 0` and `1 OR H` are
  errors, `G OR 1` works).
  Each comparison operator is measured on the two sides. With `H` as 999 `~` before `1` and
  `G` as 998 `~` before `1`: `H op 1` and `1 op H` are errors, and `G op 1` and `1 op G`
  work, for each `op` of `<=`, `>`, `>=`, `==` and `!=`. `1 < H` and `1 <> H` are errors,
  `1 < G` and `1 <> G` work.
- `IS NULL` and `IS NOT NULL` have the height of the operand plus 1: `H IS NULL` and
  `H IS NOT NULL` are errors, the same with `G` works.
- `AND` has the height of its highest operand plus 1: `H AND 1`, `1 AND H` and `H AND NULL`
  are errors, `G AND 1` works. There is one exception. When an operand is the integer
  literal 0, SQLite's parser replaces the `AND` with the literal 0, which has height 1:
  `H AND 0`, `0 AND H`, `H AND 00`, `H AND (0)` and `- (H AND 0)` work. The replacement is
  such a literal too: `H AND (1 AND 0)` and `(H AND 0) AND H` work. An expression that only
  has the value 0 is not the literal: `H AND - 0` and `H AND + 0` are errors.
- `CAST` has the height of its operand plus 1: `CAST(H AS INTEGER)` is an error,
  `CAST(G AS INTEGER)` works and `- CAST(G AS INTEGER)` is an error.
- `CASE` has the height of its highest part plus 1. The parts are the base, each `WHEN`,
  each `THEN` and the `ELSE`: `CASE WHEN H THEN 1 END`, `CASE WHEN 1 THEN H END`,
  `CASE WHEN 0 THEN 1 ELSE H END`, `CASE H WHEN 1 THEN 1 END`, `CASE 1 WHEN H THEN 1 END`
  and `CASE WHEN 0 THEN 1 WHEN 1 THEN H END` are errors, `CASE WHEN G THEN 1 END` and
  `CASE G WHEN 1 THEN 1 END` work.
- A function call has the height of its highest argument plus 1, with or without
  `DISTINCT`: `COALESCE(NULL, H)`, `COALESCE(H, 1)`, `NULLIF(H, 1)`, `COUNT(H)`,
  `COUNT(DISTINCT H)`, `MIN(H)`, `MAX(H)` and `SUM(H)` are errors, `COALESCE(NULL, G)`,
  `NULLIF(1, G)`, `COUNT(G)` and `SUM(G)` work.

## Num

In `src/select/value.rs`.

A value that is not NULL: an integer or a real number.

A real number comes from a real literal (section `real_literal`), from a column of a table
(section `store`), from `CAST ( ... AS REAL )`, from `AVG` and from arithmetic with a real
operand. Integer overflow is an error and not a real number (the decision of ticket #2).
Each real number is finite: `finite` is the one place that makes a real result of
arithmetic, and it gives an error for an infinity and for a NaN.
SQLite 3.46.1 keeps an infinity: the product of 17 times
`CAST ( 9223372036854775807 AS REAL )` has the type `real` there.

## Cell

In `src/select/value.rs`. The section is also the one of `text_in_expression`.

One value of a row of a table, and one value of a result row: NULL, an integer, a real
number or a text.

An expression computes with `Num`, which has no text. So a text value is a result only as
a whole item of a `SELECT` (section `select_from`), and a string literal is a value only as
a whole value of the `VALUES` of an `INSERT` (section `insert`). In each other place the
engine gives the error "text in an expression is not supported". SQLite gives a value.
Measured on SQLite 3.46.1:
- `SELECT 'a' || 'b'` gives `ab`, and `SELECT 'a'` gives `a`.
- On the table `s` of the section `store`, for the row with `i = 1` and the text `a` in `t`:
  `SELECT t + 1, t = 'a', t IS NULL, COALESCE(t, 1), CASE WHEN t THEN 1 ELSE 2 END FROM s
  WHERE i = 1` gives `1, 1, 0, a, 2`. Each of the five items is the error here.
- `SELECT i FROM s WHERE t` gives the rows for which the text is a number that is not 0.
  It is the error here when a row has a text in `t`.
- On a table `e(a INTEGER, t TEXT)` with the rows `(1, 'x')` and `(2, NULL)`:
  `SELECT a IN (1, t), a IN (), t IN (), NULL IN (t) FROM e` gives `1, 0, 0, NULL` for the
  first row, and `SELECT a IN (t, 1), t NOT IN () FROM e` gives `1, 1`.
  Each of the six is the error here for that row, and so is `2 IN (1, t)`.
  `Compute::in_list` removes an error of arithmetic when an element is equal, and an empty
  list removes one of its left operand (section `Parser::in_list`). They do not remove the
  error of a text: `Deferred::text` keeps it, so a text value is an error in each operator.
- `SELECT (t), + t, t AS z FROM e` gives the text `x` three times for the first row. The
  engine gives the text for `(t)` and `t AS z`, and the error for `+ t`.
- `SELECT t + 1, t IS NULL FROM s WHERE i IS NULL` gives `NULL, 1` there and here: a NULL
  in a column of the type TEXT is no text value.

## Num::truth

In `src/select/value.rs`.

A real value is true when it is not zero.
SQLite 3.46.1 gives `2, 1, 2` for `SELECT CASE WHEN CAST(0 AS REAL) THEN 1 ELSE 2 END,
CASE WHEN CAST(1 AS REAL) / 2 THEN 1 ELSE 2 END,
CASE WHEN 0 * - CAST(1 AS REAL) THEN 1 ELSE 2 END`. The last one is the negative zero.

## Num::real

In `src/select/value.rs`.

The value as a real number: the operand of real arithmetic, and `CAST ( ... AS REAL )`.
An integer becomes the nearest real number.
SQLite 3.46.1 gives `9007199254740992` for
`SELECT CAST(CAST(9007199254740993 AS REAL) AS INTEGER)`.

## Num::integer

In `src/select/value.rs`.

The value as an integer: `CAST ( ... AS INTEGER )`, and each operand of `%`.
Section 13 of https://www.sqlite.org/lang_expr.html: "A cast of a REAL value into an
INTEGER results in the integer between the REAL value and zero that is closest to the
REAL value", and a real above the greatest integer gives the greatest integer, and a
real below the least integer gives the least integer.
The `as` of Rust does the same: it truncates toward zero and stops at the two limits.
SQLite 3.46.1 gives `3, -3, 9223372036854775807, -9223372036854775808` for
`SELECT CAST(CAST(7 AS REAL) / 2 AS INTEGER), CAST(- CAST(7 AS REAL) / 2 AS INTEGER),
CAST(CAST(9223372036854775807 AS REAL) * 4 AS INTEGER),
CAST(- CAST(9223372036854775807 AS REAL) * 4 AS INTEGER)`.

## order

In `src/select/value.rs`.

Compares two values by their exact numbers.

Two values always have an order, and this is the one place that says why.
Only a NaN has no order, and no value is a NaN: each real number of a `Num` is finite (`Num`
has the reason, and `finite` is the gate). An integer always has an order.
So the result is an `Ordering` and not an `Option`, and the compiler holds that no caller
has a path for "no order". For two real numbers the order is `f64::total_cmp`, which the
standard library defines for each pair. The test `order_of_finite_reals_is_the_numeric_order`
holds that it is the numeric order for finite numbers.

An integer and a real number are compared without a conversion that loses digits.
SQLite 3.46.1 gives `0, 1, 0, 1, 1` for
`SELECT CAST(9223372036854775807 AS REAL) = 9223372036854775807,
CAST(9223372036854775807 AS REAL) > 9223372036854775807,
CAST(9007199254740993 AS REAL) = 9007199254740993,
CAST(9007199254740993 AS REAL) < 9007199254740993,
CAST(-9223372036854775807 AS REAL) < -9223372036854775807`.
A comparison as two real numbers gives 1 for the first one.
The negative zero is equal to 0: `SELECT 0 * - CAST(1 AS REAL) = 0` gives 1.

## apply

In `src/select/value.rs`.

Applies a binary operator with the rules of SQLite.

Section 2 of https://www.sqlite.org/lang_expr.html: "The % operator casts both of its
operands to type INTEGER and then computes the remainder after dividing the left integer by
the right integer. The other arithmetic operators perform integer arithmetic if both operands
are integers and no overflow would result, or floating point arithmetic, per IEEE Standard
754, if either operand is a real value".

The rest is measured on SQLite 3.46.1.
- A real number divided by zero is NULL, for each kind of zero:
  `SELECT CAST(1 AS REAL) / 0, CAST(1 AS REAL) / CAST(0 AS REAL), 1 / CAST(0 AS REAL),
  CAST(0 AS REAL) / 0, - CAST(1 AS REAL) / 0, CAST(1 AS REAL) / (0 * - CAST(1 AS REAL))`
  gives NULL six times.
- `%` with a real operand gives a real number: `typeof(CAST(7 AS REAL) % 2)` and
  `typeof(7 % CAST(2 AS REAL))` are `real`, and the values are `1.0`.
- `%` gives NULL when the right operand is 0 after the cast to INTEGER:
  `SELECT CAST(7 AS REAL) % 0, 7 % CAST(0 AS REAL), 7 % (CAST(1 AS REAL) / 2),
  7 % (- CAST(1 AS REAL) / 2)` gives NULL four times.
- The cast of `%` stops at the limits of an integer:
  `(CAST(9223372036854775807 AS REAL) * 4) % 10` is `7.0`, the same with a minus sign before
  the CAST is `-8.0`, and `CAST(-9223372036854775807 - 1 AS REAL) % - 1` is `0.0`.

## compare

In `src/select/value.rs`.

Applies a comparison operator to two values. The result is the integer 1 or 0, or NULL.
"The result of any binary operator is either a numeric value or NULL" and a comparison
with a NULL operand gives NULL: https://www.sqlite.org/datatype3.html section 4.
SQLite 3.46.1 gives `1, 0, 1, 0, 1, 1, 0, 0` for
`SELECT 1 = 1, 1 == 2, 1 <> 2, 1 != 1, 1 < 2, 2 <= 2, 1 > 2, 2 >= 3`,
and NULL for each of them when one operand is NULL.
With a real operand the result is an integer too: `typeof(CAST(1 AS REAL) = 1)` is
`integer`. `order` has the rules for an integer and a real number.

## mod tables

In `src/select/tables.rs`: the module comment.

The syntax is from https://www.sqlite.org/lang_createtable.html,
https://www.sqlite.org/lang_insert.html and https://www.sqlite.org/lang_select.html.
Each behaviour that a section of an item of `src/select/tables.rs` gives as "measured" is the answer of SQLite 3.46.1, on these
tables: `t(a, b)` with the rows `(1, 2)` and `(3, NULL)`, `u(a, c)` with the rows `(1, 10)`
and `(5, 50)`, and `v(d)` with the row `(8)`.

The sections of that file are `resolve`, `star`, `Key`, `Parser::column`, `Parser::table_list`, `Parser::items`, `find`, `create`, `insert`, `store`, `add_rows` and `select_from`.
The sections `drop`, `delete` and `kept` are for `src/select/remove.rs`, and the sections `mod index`, `Index`, `NewKeys::check` and `create_index` are for `src/select/index.rs`. Each of them names its own tables.

## resolve

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

The column of the row for a name in an expression, as an index.

`table` is the name in front of the `.`, when there is one. It names a table of the `FROM`
by its alias, and by its table name only when the table has no alias. Measured:
- `SELECT t.a FROM t AS x` and `SELECT t.a FROM t x` give "no such column: t.a", and
  `SELECT x.a FROM t AS x` and `SELECT a FROM t AS x` give the rows 1 and 3.
- The names are case-insensitive: `SELECT T.A, X.B FROM T, t AS X` gives four rows, and
  `SELECT t.a FROM t AS T` gives the rows 1 and 3.
- A name that matches a column of two tables is an error: `SELECT a FROM t, u` gives
  "ambiguous column name: a", and `SELECT b, c FROM t, u` gives four rows.
- The same table two times with no alias is not an error on its own:
  `SELECT 1 FROM t, t` gives four rows. A column of it is: `SELECT a FROM t, t` and
  `SELECT t.a FROM t, t` give "ambiguous column name".
- The same alias two times is the same: `SELECT 1 FROM t AS x, t AS x` gives four rows,
  and `SELECT x.a FROM t AS x, t AS x` gives "ambiguous column name: x.a". With two
  different tables, `SELECT x.b FROM t AS x, u AS x` and `SELECT x.c FROM t AS x, u AS x`
  give four rows, and `SELECT x.a FROM t AS x, u AS x` gives "ambiguous column name: x.a".
- An alias that is the name of another table of the `FROM`: `SELECT u.b FROM t AS u, u`
  and `SELECT u.c FROM t AS u, u` give four rows, `SELECT u.a FROM t AS u, u` gives
  "ambiguous column name: u.a", and `SELECT t.a FROM t AS u, u` gives
  "no such column: t.a". `SELECT t.a FROM t AS x, t` gives four rows of the second table.
- `SELECT nosuch FROM t`, `SELECT t.nosuch FROM t` and `SELECT x.a FROM t` give
  "no such column".

So the rule is one: the column must be in exactly one table of the `FROM` that has the
name `table`, or in exactly one table of the `FROM` when there is no `table`.
One table has no two columns of one name, because `create` gives an error for that.

## star

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

The columns of `*`, or of `<table>.*` when `table` is a name, as indexes of the row.

Section 2.3 of https://www.sqlite.org/lang_select.html: "If an expression is the special
expression "*" then the text of that expression is replaced by one expression for each
column of the input data. If the expression is the alias of a table or subquery in the
FROM clause followed by ".*" then all columns from the named table or subquery are
substituted for the single expression."

Each column is found by the name of its table and its own name, with the rule of
`resolve`. Measured:
- `SELECT * FROM t, u` gives the columns `a, b, a, c`, and `SELECT * FROM u, t` gives
  `a, c, a, b`: the order of the `FROM`.
- `SELECT *, t.*, u.c, 7 FROM t, u`, `SELECT 1, * FROM t`, `SELECT t.*, * FROM t` and
  `SELECT *, * FROM v` work: a `*` can stand next to other items.
- `SELECT * FROM t, t`, `SELECT t.* FROM t, t`, `SELECT * FROM t AS x, t AS x`,
  `SELECT * FROM t AS x, u AS x`, `SELECT x.* FROM t AS x, u AS x` and
  `SELECT u.* FROM t AS u, u` give "ambiguous column name".
- `SELECT * FROM t AS x, v AS x` and `SELECT x.* FROM t AS x, v AS x` give the columns
  `a, b, d`: two tables with one name and no common column name are not an error.
- `SELECT t.* FROM t AS x, t` gives the columns of the second table.
- `SELECT nosuch.* FROM t` gives "no such table: nosuch", and `SELECT t.* FROM t AS x`
  gives "no such table: t".

## Key

In `src/select/tables.rs`.

The value of a row for `DISTINCT`. Two values are the same value when their keys are equal.

Section 2.5 of https://www.sqlite.org/lang_select.html: "For the purposes of detecting
duplicate rows, two NULL values are considered to be equal."
Measured on a table `n(a, b)` with the rows `(NULL, 1)`, `(NULL, 2)`, `(1, 3)`, `(1, 4)`
and `(2, 5)`:
- `SELECT DISTINCT a FROM n` gives `NULL, 1, 2`, and `SELECT DISTINCT a, NULL FROM n`
  gives three rows.
- An integer and a real number with the same value are one value, and the row that comes
  first stays: `SELECT DISTINCT CASE WHEN b = 3 THEN a ELSE CAST(a AS REAL) END FROM n`
  gives `NULL, 1, 2.0`, and with `b = 4` it gives `NULL, 1.0, 2.0`.
- The negative zero is the value 0:
  `SELECT DISTINCT CASE WHEN b = 3 THEN 0 ELSE 0 * - CAST(1 AS REAL) END FROM n` gives
  one row.
- The values compare by their exact numbers, as `=` does. On a table `g(a, b)` with the
  rows `(9007199254740993, 1)`, `(9007199254740993, 2)` and `(9007199254740992, 3)`,
  `SELECT DISTINCT CASE WHEN b = 1 THEN a ELSE CAST(a AS REAL) END FROM g` gives
  `9007199254740993, 9007199254740992.0`, and with `b = 3` it gives one row.

So a real number that is exactly an integer has the key of that integer.

A text has a key of its own since ticket #114. Only a unique index makes it (section
`Index`). A `DISTINCT` gives the error of the section `Cell` for a row with a text value,
before it makes a key. Measured on the table `s` of the section `store`:
`SELECT DISTINCT t FROM s` gives one row for each text and one row for NULL there, and the
error here. `SELECT DISTINCT t FROM s WHERE i IS NULL` gives NULL there and here,
and `SELECT DISTINCT f - i FROM s` gives `0.0, NULL` there and here.

## Parser::column

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

`<column>` or `<table> . <column>` in an expression. The parser is at the first name.
`resolve` has the rules for the names.

A name with a schema in front, `main.t.a`, gives a value in SQLite and an error
here. So do the hidden columns `rowid`, `oid` and `_rowid_`, and the names `true` and
`false` when no column has that name: measured, `SELECT rowid FROM t` gives `1, 2`
and `SELECT true FROM t` gives `1, 1`. Here they are names that match no column.

The height in SQLite's expression tree, measured on a table `t(a)` with one row and
with a chain of `~` in front: `<999 times ~> a` works and 1000 times is an error, so a
column has height 1. `<998 times ~> t.a` works and 999 times is an error, so a column
with its table in front has height 2. The same holds in a `WHERE`.

## Parser::table_list

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

`<table> [[AS] <alias>] {(, | CROSS JOIN) <table> [[AS] <alias>]}`.
The parser is after `FROM`. Fills `sources` and returns the tables in their order.

Section 2.1 of https://www.sqlite.org/lang_select.html: for a comma and for
`CROSS JOIN` with no `ON` and no `USING`, "the result of the join is simply the
cartesian product of the left and right-hand datasets".
Measured: `SELECT * FROM t, u` and `SELECT * FROM t CROSS JOIN u` give the same four
rows, and `SELECT * FROM nosuch` gives "no such table: nosuch".
SQLite gives rows for `JOIN`, `INNER JOIN`, `LEFT JOIN` and `NATURAL JOIN`, for `ON`
and `USING` after a join, for `main.t` and for a subquery. Each of them is an error
here: the token after a table is then not one that this function reads, and the
caller gives the error.

## Parser::items

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

`<item> {, <item>}`, where an item is `*`, `<table> . *` or `<expr> [[AS] <alias>]`.
The items end at the token with the index `end`, which is the `FROM`.

This reads each expression one time and checks its tree. It finds each error that
does not depend on the values of a row: the syntax, the names and the heights.
Measured: `SELECT * x FROM t`, `SELECT t.* AS x FROM t` and `SELECT (*) FROM t` are
syntax errors, so a `*` has no alias and is no operand.
The limit on the result columns counts the columns of a `*`. The source of the limit
is at `MAX_COLUMNS`: it bounds "the number of columns in the result set".

## find

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

The table with this name. Table names are case-insensitive: measured,
`CREATE TABLE T(z INTEGER)` after `CREATE TABLE t(a INTEGER)` gives "table T already exists".

## drop

In `src/select/remove.rs` (ticket #114, part "DROP and DELETE").

Runs `DROP TABLE [IF EXISTS] <name>` and `DROP INDEX [IF EXISTS] <name>`.

The syntax is from https://www.sqlite.org/lang_droptable.html and
https://www.sqlite.org/lang_dropindex.html.
Measured on SQLite 3.46.1, on a table `t(pk INTEGER PRIMARY KEY, a INTEGER, c TEXT)` with
the index `it` on `a`, the unique index `ut` on `a`, and the rows `(1, 10, 'x')`,
`(2, 20, 'y')` and `(3, NULL, 'z')`:
- `DROP TABLE nosuch` gives "no such table: nosuch", and `DROP TABLE IF EXISTS nosuch` gives
  no error.
- `DROP INDEX nosuch` gives "no such index: nosuch", and `DROP INDEX IF EXISTS nosuch` gives
  no error.
- The name of an index is no table, and the name of a table is no index: `DROP TABLE it`
  gives "no such table: it", `DROP INDEX t` gives "no such index: t", and `DROP TABLE IF
  EXISTS iw` and `DROP INDEX IF EXISTS w` for an index `iw` and a table `w` give no error and
  remove nothing.
- `INSERT INTO t VALUES(4, 10, 'w')` gives "UNIQUE constraint failed: t.a". After
  `DROP INDEX ut` the same statement adds the row, so the unique check is gone.
- The names are case-insensitive: `DROP index if exists IT` removes the index `it`, and
  `DROP TABLE T` removes the table `t`. `DROP INDEX UT` after `DROP INDEX ut` gives
  "no such index: UT".
- After `DROP TABLE t`, `SELECT * FROM t` gives "no such table: t", `DROP INDEX ut` gives
  "no such index: ut", and `CREATE TABLE t(z INTEGER)`, `CREATE INDEX it ON t(z)` and
  `CREATE UNIQUE INDEX ut ON t(z)` work. So the table goes with its rows and its indexes.
- `DROP TABLE IF EXISTS d` two times for a table `d`, and `DROP INDEX IF EXISTS ie` two
  times for an index `ie`, give no error.
- `DROP TABLE`, `DROP TABLE a b`, `DROP TABLE IF EXISTS`, `DROP INDEX IF nosuch`,
  `DROP TABLE IF NOT EXISTS t`, `DROP`, `DROP TABLE w junk`, `DROP TABLE w, w`,
  `DROP INDEX ie junk` and `DROP INDEX ie, ie` are syntax errors.

SQLite gives a result and the engine an error for these:
- `DROP TABLE main.t` removes the table, and `DROP INDEX main.iw` removes the index. For a
  table that is not there, `DROP TABLE main.t` gives "no such table: main.t".
- `DROP VIEW v` gives "no such view: v" and `DROP TRIGGER g` gives "no such trigger: g".
  The engine has no view and no trigger, and each `DROP VIEW` and `DROP TRIGGER` is an
  error here, also with `IF EXISTS`. The test file `index/view/10000/slt_good_0.test`
  expects no error for `DROP VIEW IF EXISTS view_1_tab0_1`.
- `DROP TABLE sqlite_master` gives "table sqlite_master may not be dropped". Here it is
  "no such table: sqlite_master".
- `UPDATE t SET a = 1` for a table that is not there gives "no such table: t". Before
  ticket #158 each `UPDATE` was an error here. Since then the engine runs `UPDATE` and gives
  this text: section `mod update`.

## delete

In `src/select/remove.rs` (ticket #114, part "DROP and DELETE").

Runs `DELETE FROM <table> [WHERE <expr>]`.

The syntax is from https://www.sqlite.org/lang_delete.html. With no `WHERE`, each row
goes. With a `WHERE`, a row goes when the expression is true: not 0 and not NULL.
Measured on SQLite 3.46.1, on a table `t(pk INTEGER PRIMARY KEY, a INTEGER, c TEXT)` with
the unique index `ut` on `a` and the rows `(1, 10, 'x')`, `(2, 20, 'y')`, `(3, NULL, 'z')`
and `(4, 0, 'w')`. The statements run in this order:
- `DELETE FROM t WHERE a = 10` leaves the rows with the primary keys 2, 3 and 4.
- `INSERT INTO t VALUES(1, 10, 'x')` then adds a row: the primary key value 1 and the
  unique index value 10 of the row that is gone are free.
- `DELETE FROM t WHERE a` removes the rows with 20 and 10 in `a`, and leaves `(3, NULL, 'z')`
  and `(4, 0, 'w')`. `DELETE FROM t WHERE NOT a` then removes the row with 0.
- After `INSERT INTO t VALUES(1, 20, 'q'), (7, 0, 'r')`, `DELETE FROM t WHERE t.a IS NULL`
  leaves these two rows, and `delete from T where PK > 1 and A < 5` leaves `(1, 20, 'q')`.
- `DELETE FROM t WHERE 0` and `DELETE FROM t WHERE NULL` remove no row.
- After `INSERT INTO t VALUES(2, 1, 'b'), (3, 2, 'c')`, `DELETE FROM t WHERE a > 1.5` leaves
  `(2, 1, 'b')`. Then `SELECT pk FROM t WHERE a > 1.5` gives no row and
  `SELECT pk FROM t WHERE NOT (a > 1.5)` gives 2: the two queries of the test file
  `index/delete/1/slt_good_0.test` after each `DELETE`.
- `DELETE FROM t` removes each row, and a second `DELETE FROM t` gives no error.
- `DELETE FROM t`, `DROP TABLE t` and `DROP INDEX ut` give no rows.

SQLite gives no error and the engine an error for these other forms:
`DELETE FROM main.t WHERE 0`, `DELETE FROM t INDEXED BY it WHERE a = 1`,
`DELETE FROM t NOT INDEXED WHERE a = 1` and `DELETE FROM t WHERE a = 1 RETURNING a`.
Since ticket #158 the engine runs an alias, `ORDER BY` with `LIMIT`, and `LIMIT`: section
`mod target`. `DELETE FROM t LIMIT 1` on this table, which has an index, is an error here:
SQLite can read the rows in the order of the index.
SQLite gives an error too for `DELETE FROM t x`, `DELETE t`, `DELETE FROM t WHERE`,
`DELETE FROM t, t` and `DELETE FROM t WHERE 1 junk` (syntax errors), and for
`DELETE FROM t WHERE a = 1 ORDER BY a` ("ORDER BY without LIMIT on DELETE").

The engine does not count the rows that a `DELETE` reads for the limit on the row
combinations. That limit is for the `SELECT`s of a database (`README.md`, "The limits").
Since ticket #218 the work limit counts each row that a `DELETE` reads for its `WHERE`.

## kept

In `src/select/remove.rs` (ticket #114, part "DROP and DELETE").

The table of a `DELETE`, and for each of its rows whether the row stays.

The `WHERE` follows the rules of the `WHERE` of a `SELECT` on that one table (section
`select_from`). Measured on SQLite 3.46.1, on the table `t` of the section `delete` with
the rows `(1, 1, 'a')` and `(2, NULL, NULL)`:
- `DELETE FROM t WHERE nosuch = 1` gives "no such column: nosuch", and
  `DELETE FROM t WHERE x.a = 1` gives "no such column: x.a". `t.a` is the column `a`.
- `DELETE FROM nosuch` and `DELETE FROM nosuch WHERE a = 1` give "no such table: nosuch".
  `DELETE FROM nosuch WHERE +` gives "incomplete input" there: SQLite reads the whole
  statement first. Here it is "no such table: nosuch".
- `DELETE FROM t WHERE COUNT(*) > 0` gives "misuse of aggregate function COUNT()". Here it
  is the error of an aggregate function in a statement with a table (section `Parser::call`).
- SQLite gives no error and removes no row for `DELETE FROM t WHERE c IS NULL AND pk = 9`,
  `DELETE FROM t WHERE c AND pk = 9`, `DELETE FROM t WHERE c = 'zz'` and
  `DELETE FROM t WHERE 'a'`. Each one is the error of a text in an expression here
  (section `Cell`), because the first row has a text in `c`, or the `WHERE` has a string
  literal.
- SQLite gives no error for `DELETE FROM t WHERE pk = 9 AND 9223372036854775807 + pk < 0`.
  It is "integer overflow" here (section `Deferred::computed`).
- `DELETE FROM t WHERE pk = 2 AND c IS NULL` removes the second row there. Here it is the
  error of a text, because the `WHERE` is computed for the first row too.

When the `WHERE` is an error for one row, the statement removes no row: this is the
decision of ticket #114. It is not measured, because SQLite gives no such error.

Since ticket #219 the `WHERE` of a `DELETE` on a table with no index and no `INTEGER PRIMARY
KEY` computes its terms in the order of SQLite: the section `where_terms`. A `DELETE` puts no
constant in place of a column there, as a `SELECT` does. Since ticket #251 a `DELETE` and an
`UPDATE` on each other table compute the terms with no column one time before the rows: the
section `constant_term`.

## create

In `src/select/tables.rs`. The section is also the one of `Parser::column_type`.

Runs `CREATE TABLE <name> ( <column> <type> [PRIMARY KEY] {, <column> <type> [PRIMARY KEY]} )`.
A type is `INTEGER`, `FLOAT`, `TEXT` or `VARCHAR ( <n> )`, and `PRIMARY KEY` is for one
column of the type `INTEGER` at most (ticket #114, part "Typed tables").

Each other form of https://www.sqlite.org/lang_createtable.html is an error here, also
where SQLite makes a table: another type or no type, each other constraint, `IF NOT EXISTS`,
`TEMP`, `AS SELECT`, a schema name, `WITHOUT ROWID` and `STRICT`. A name that is a keyword of
SQLite is an error for the table and for a column. Since ticket #158 a column can have
`DEFAULT`: section `mod defaults`.
Measured on SQLite 3.46.1:
- `CREATE TABLE t(a INTEGER)` for a table that exists gives "table t already exists".
- `CREATE TABLE d(a INTEGER, A INTEGER)` gives "duplicate column name: A".
- `CREATE TABLE sqlite_x(a INTEGER)` and `CREATE TABLE SQLITE_y(a INTEGER)` give "object
  name reserved for internal use", and `CREATE TABLE sqlitex(a INTEGER)` and a column with
  the name `sqlite_a` work.
- `CREATE TABLE e()` and `CREATE TABLE k(a INTEGER,)` are syntax errors.

Measured on SQLite 3.46.1 for ticket #114:
- `CREATE TABLE c6(a VARCHAR(10), b varchar ( 3 ), c float, d text)` and
  `CREATE TABLE c11(a INTEGER primary key, b TEXT)` work: the type names and `PRIMARY KEY`
  are case-insensitive.
- `CREATE TABLE VARCHAR(FLOAT INTEGER, TEXT TEXT, INTEGER FLOAT)` works, and after
  `INSERT INTO VARCHAR VALUES(1, 'a', 2)`, `SELECT FLOAT, TEXT, INTEGER FROM VARCHAR` gives
  `1, a, 2.0`. So a type name is no keyword, and it can be the name of a table or a column.
- `CREATE TABLE c1(a INTEGER PRIMARY KEY, b INTEGER PRIMARY KEY)` gives
  `table "c1" has more than one primary key`. The engine gives this text.
- `CREATE TABLE c15(a VARCHAR(x))`, `CREATE TABLE c16(a VARCHAR())` and
  `CREATE TABLE c1(a INTEGER PRIMARY)` are syntax errors.
- `CREATE TABLE c6(a VARCHAR(3) PRIMARY KEY, b INTEGER, PRIMARY KEY(a, b))` gives
  `table "c6" has more than one primary key`.
- `CREATE TABLE i3(z INTEGER)` for an index `i3` gives "there is already an index named i3".
  The engine gives this text.

SQLite makes a table and the engine gives an error for each of these:
`CREATE TABLE c2(a TEXT PRIMARY KEY)`, `CREATE TABLE c9(a FLOAT PRIMARY KEY)`,
`CREATE TABLE c3(a INTEGER, PRIMARY KEY(a))`,
`CREATE TABLE c7(a INTEGER, b INTEGER, PRIMARY KEY(a, b))`,
`CREATE TABLE c4(a INTEGER PRIMARY KEY AUTOINCREMENT)`,
`CREATE TABLE c10(a INTEGER PRIMARY KEY DESC)`,
`CREATE TABLE c5(a INTEGER PRIMARY KEY NOT NULL)`, `CREATE TABLE c5(a VARCHAR)`,
`CREATE TABLE c7(a VARCHAR(10,2))`, `CREATE TABLE c14(a VARCHAR(0), b VARCHAR(-1))` (the
engine takes `VARCHAR(0)` and not `VARCHAR(-1)`), `CREATE TABLE c8(a INTEGER UNIQUE)`,
`CREATE TABLE c12(a INTEGER NOT NULL, b INTEGER DEFAULT 1, c INTEGER CHECK (c > 0))`,
`CREATE TABLE c13(a INT, b REAL, c BLOB)`, `CREATE TABLE c4(a DOUBLE, b CHAR(3))`,
`CREATE TABLE c2(a INTEGER KEY)` and `CREATE TABLE c3(a PRIMARY KEY)`.
A primary key of another type than `INTEGER` is the error "PRIMARY KEY on a column that is
not INTEGER is not supported" here: the rules of SQLite for the values of such a column
are not built.

## mod index

In `src/select/index.rs`: the module comment (ticket #114, part "Indexes and INSERT forms").

The syntax is from https://www.sqlite.org/lang_createindex.html.
The engine keeps the name, the table and the columns of an index. It does not use an index
to find rows, so an index changes the result of no `SELECT`. It does not keep `ASC` and
`DESC`: with no `ORDER BY` in the engine, the order of an index changes no result.
Each behaviour that the sections `Index`, `NewKeys::check` and `create_index` give as
"measured" is the answer of SQLite 3.46.1.

## Index

In `src/select/index.rs`. The section is also the one of `Index::entry`.

One index of a table, and for a unique index the key of each row.

Measured, for the rows of a unique index:
- A NULL in a column of the index: a row with a NULL is equal to no row. On a table
  `r(a INTEGER, f FLOAT)` with `CREATE UNIQUE INDEX ur ON r(a)`, `INSERT INTO r VALUES(NULL, 5)`
  and `INSERT INTO r VALUES(NULL, 6)` add two rows. On a table `m(a INTEGER, b INTEGER)`
  with `CREATE UNIQUE INDEX um ON m(a, b)`, `INSERT INTO m VALUES(1, NULL), (1, NULL), (1, 2)`
  adds three rows, and `INSERT INTO m VALUES(1, 2)` then gives
  "UNIQUE constraint failed: m.a, m.b".
- The integer 1 and the real number 1.0 in the same column are one value: on `r`,
  `INSERT INTO r VALUES(1, 1)` and then `INSERT INTO r VALUES(1.0, 2)` gives
  "UNIQUE constraint failed: r.a". `INSERT INTO r VALUES(1.5, 3)` adds a row, and
  `INSERT INTO r VALUES(1.5, 4)` gives the error.
- With `CREATE UNIQUE INDEX uf ON r(f)` and the row `(NULL, 5)`: `INSERT INTO r VALUES(7, 5)`
  and `INSERT INTO r VALUES(8, 5.0)` give "UNIQUE constraint failed: r.f".
  `INSERT INTO r VALUES(9, 9007199254740993)` adds a row, and
  `INSERT INTO r VALUES(10, 9007199254740992)` gives the error: the column of the type
  FLOAT stores the nearest real number for the two (section `store`).
- The lowest integer, -2 to the power 63, as `L`: a column of the type INTEGER stores
  `CAST(L AS REAL)` as a real number (section `store`), and it is one value with the integer.
  On `w(a INTEGER)` with a unique index on `a`: after `INSERT INTO w VALUES(CAST(L AS REAL))`,
  `INSERT INTO w VALUES(L)` and `INSERT INTO w VALUES(CAST(L AS REAL))` give
  "UNIQUE constraint failed: w.a". With the integer first, the real number is the error
  too, and `L + 1` adds a row. The engine follows this: `key` gives one key for the two.
- A text: on a table `x(c TEXT)` with `CREATE UNIQUE INDEX ux ON x(c)`,
  `INSERT INTO x VALUES('a'), ('A'), ('a '), ('')` adds four rows, `INSERT INTO x VALUES('a')`
  and `INSERT INTO x VALUES('')` give "UNIQUE constraint failed: x.c", and
  `INSERT INTO x VALUES(NULL), (NULL)` adds two rows. So a text is equal to a text with the
  same bytes only. The engine follows this: the key of a text is the text.

So the key of a row is `Key` (section `Key`) for each column of the index, and a row with a
NULL in one of them has no key.

## NewKeys::check

In `src/select/index.rs`.

Checks one new row against each unique index of the table.

Measured:
- The text of the error names each column of the index with the name of the table, in the
  order of the index: "UNIQUE constraint failed: t.a, t.b".
- When one row of a statement is an error, the statement adds no row. On a table
  `t(a INTEGER, b INTEGER, c TEXT)` with a unique index on `(a, b)` and the row `(5, 5, 'x')`:
  `INSERT INTO t VALUES(5, 5, 'w'), (5, 5, 'v')` and
  `INSERT INTO t VALUES(6, 6, 'w'), (1, 2, 'v')` (the table has a row with 1 and 2) give
  the error, and `SELECT * FROM t` gives the rows of before.
- A row is checked against the rows of its own statement that are before it: on a table
  `k(pk INTEGER PRIMARY KEY, a INTEGER, b INTEGER)` with unique indexes on `a` and on `b`,
  `INSERT INTO k VALUES(5, 5, 5), (6, 5, 6)` gives "UNIQUE constraint failed: k.a".
- The primary key is checked first: with the row `(1, 1, 1)`, `INSERT INTO k VALUES(1, 1, 1)`
  gives "UNIQUE constraint failed: k.pk".
- Then the newest unique index is checked first. The index on `b` is newer than the one on
  `a`: `INSERT INTO k VALUES(2, 1, 1)` gives "UNIQUE constraint failed: k.b".
  On a table `k(a INTEGER, b INTEGER, c INTEGER)` with `CREATE UNIQUE INDEX k1 ON k(a)`,
  `CREATE INDEX n1 ON k(b)`, `CREATE UNIQUE INDEX k2 ON k(b)` and
  `CREATE UNIQUE INDEX k3 ON k(c)`, in this order, and the row `(1, 1, 1)`:
  `(1, 1, 1)` gives "k.c", `(1, 1, 2)` gives "k.b" and `(1, 2, 2)` gives "k.a".
  `INSERT INTO k VALUES(2, 2, 2), (2, 1, 1)`, `... (2, 2, 2), (2, 2, 1)` and
  `... (2, 2, 2), (3, 2, 2)` give "k.c", and `... (2, 2, 2), (2, 3, 3)` gives "k.a".
- An `INSERT` with a `SELECT` has the same check: on a table `uq(a INTEGER, b INTEGER)` with
  a unique index on `a` and the row `(1, 1)`, `INSERT INTO uq SELECT a, b FROM uq` gives
  "UNIQUE constraint failed: uq.a".

## create_index

In `src/select/index.rs`. The section is also the one of `find` in that file.

Runs `CREATE [UNIQUE] INDEX <index> ON <table> ( <column> [ASC | DESC] {, <column> [ASC | DESC]} )`.

Measured, on a table `t(a INTEGER, b INTEGER, c TEXT)` with the rows `(1, 2, 'x')`,
`(1, 3, 'y')`, `(NULL, 4, 'x')` and `(NULL, 4, 'X')`:
- `CREATE INDEX i1 ON t(a)`, `CREATE INDEX i3 on t (a ASC, b DESC)`,
  `create index i4 on T ( B desc , A )` and `CREATE INDEX i5 ON t(a, a)` give no rows and
  no error. The keywords and the names are case-insensitive.
- A table that does not exist: `CREATE INDEX i2 ON nosuch(a)` and
  `CREATE UNIQUE INDEX u9 ON nosuch(a)` give "no such table: main.nosuch".
- A column that does not exist: `CREATE INDEX i2 ON t(nosuch)` and
  `CREATE INDEX i2 ON t(a, nosuch)` give "no such column: nosuch".
- An index name that an index has: `CREATE INDEX i1 ON t(b)` gives "index i1 already
  exists", and `CREATE INDEX I1 ON t(b)` gives "index I1 already exists".
- An index name that a table has: `CREATE INDEX t ON t(b)` gives "there is already a table
  named t".
- The order of the errors: `CREATE INDEX i1 ON nosuch(a)` gives the error of the table, and
  `CREATE INDEX i1 ON t(nosuch)` gives "index i1 already exists".
- `CREATE INDEX sqlite_i ON t(a)` gives "object name reserved for internal use: sqlite_i".
- A unique index on a table with two rows that are equal in each column of the index:
  `CREATE UNIQUE INDEX u1 ON t(a)` gives "UNIQUE constraint failed: t.a",
  `CREATE UNIQUE INDEX u2 ON t(b)` gives "UNIQUE constraint failed: t.b" and
  `CREATE UNIQUE INDEX u3 ON t(c)` gives "UNIQUE constraint failed: t.c".
  `CREATE UNIQUE INDEX u1 ON t(a, b)` and `CREATE UNIQUE INDEX u4 ON t(b, c)` work: the two
  rows with NULL in `a` are equal to no row, and `x` is not equal to `X`.
  On a table `d(a INTEGER, b INTEGER)` with the rows `(1, 2)`, `(1, 2)`, `(NULL, 3)` and
  `(NULL, 3)`: `CREATE UNIQUE INDEX ud ON d(a, b)` gives "UNIQUE constraint failed: d.a, d.b",
  `CREATE UNIQUE INDEX ud ON d(b, a)` gives "UNIQUE constraint failed: d.b, d.a", and
  `CREATE INDEX nd ON d(a)` works.
- A unique index on the primary key column, and an index with it, work:
  `CREATE UNIQUE INDEX uk3 ON k(pk)` and `CREATE INDEX nk ON k(pk, a)`.
- After a statement that is an error, its index name is free.

SQLite makes an index and the engine gives an error for each of these other forms:
`CREATE INDEX IF NOT EXISTS i6 ON t(a)`, `CREATE INDEX i7 ON t(a + 1)`,
`CREATE INDEX i8 ON t(a COLLATE NOCASE)`, `CREATE INDEX i9 ON t(a) WHERE a > 0`,
`CREATE INDEX main.i10 ON t(a)`, `CREATE INDEX i21 ON t('a')` and `CREATE INDEX i22 ON t(1)`.
SQLite gives an error too for `CREATE INDEX i11 ON main.t(a)`, `CREATE INDEX i12 ON t()`,
`CREATE INDEX i13 ON t`, `CREATE INDEX i14 ON t(a) junk`, `CREATE INDEX ON t(a)`,
`CREATE UNIQUE i16 ON t(a)`, `CREATE INDEX i16 ON t(a,)`,
`CREATE UNIQUE INDEX i17 ON t(a) junk`, `CREATE UNIQUE UNIQUE INDEX i18 ON t(a)`,
`CREATE INDEX i19 ON t(a ASC DESC)` and `CREATE INDEX i20 ON t(a DESC ASC)` (syntax errors),
and for `CREATE INDEX i15 ON t(t.a)` ("the "." operator prohibited in index expressions").

## insert

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

Runs `INSERT INTO <name> [( <column> {, <column>} )] (VALUES <lists> | <select>)`.
`<lists>` is `( <value> {, <value>} ) {, ( <value> {, <value>} )}`, a value is an expression
or a string literal, and `<select>` is each `SELECT` that the engine runs.

Each other form of https://www.sqlite.org/lang_insert.html is an error here, also where
SQLite adds a row: a schema name, `RETURNING`, an upsert, a compound `SELECT` and a `WITH`.
Since ticket #158 the engine runs `DEFAULT VALUES` and a default for a column that the list
does not name (section `mod defaults`), `INSERT OR <rule>` and `REPLACE INTO` (section
`mod conflict`), and an alias, which has no effect there with no upsert.
The section `store` has the rule for a value and the type of its column, and the section
`add_rows` has the rules for the primary key and for a statement with a row that is an error.
Measured on SQLite 3.46.1, for `t(a, b)`:
- `INSERT INTO t VALUES(1)` gives "table t has 2 columns but 1 values were supplied", and
  so do three values.
- `INSERT INTO t VALUES(7,8),(9)` and `INSERT INTO t VALUES(7,8),(9,nosuch)` are errors,
  and the table has no new row after them.
- `INSERT INTO t VALUES(1 + 2, - NULL)` adds the row `(3, NULL)`.
- `INSERT INTO t VALUES(a, 1)` and `INSERT INTO t VALUES(t.a, 1)` give "no such column".
- `INSERT INTO nosuch VALUES(1)` gives "no such table: nosuch", and
  `INSERT INTO t VALUES()` is a syntax error.

The section `Parser::call` has the measured rule for an aggregate function in a value.

A string literal as a value (ticket #114, part "Typed tables"). Measured on a table
`s(i INTEGER, f FLOAT, t TEXT, v VARCHAR(3))`: `INSERT INTO s VALUES(('p'), + 'q', 'r' || 's', 't')`
adds the row `('p', 'q', 'rs', 't')`. Here a string literal is a value only when it is the
whole value, so `'t'` is one, and `('p')`, `+ 'q'` and `'r' || 's'` are the error of the
section `Cell`.

The order of the errors of one statement is a decision of this engine: an error of the
syntax or of the names, then a value that the engine did not compute (an integer overflow),
then the rules of `store` and `add_rows`, row by row.

`INSERT INTO <table> SELECT ...` (ticket #114, part "Indexes and INSERT forms"). Measured on
SQLite 3.46.1, on `t(a INTEGER, b INTEGER)` with the rows `(1, 2)` and `(3, 4)`, and
`u(x INTEGER, y INTEGER, z INTEGER)` with the row `(7, 8, 9)`:
- `INSERT INTO t SELECT x, y FROM u` adds the row `(7, 8)`.
- A `SELECT` with a wrong number of columns: `INSERT INTO t SELECT * FROM u` gives "table t
  has 2 columns but 3 values were supplied", and `INSERT INTO t SELECT x FROM u` and
  `INSERT INTO t SELECT 1` give "table t has 2 columns but 1 values were supplied".
  It is an error for a `SELECT` with no row too: `INSERT INTO t SELECT * FROM u WHERE 0`
  gives the error with 3.
- The order of the errors of the `SELECT`: an error of the names, then the number of
  columns, then an error of a value. `INSERT INTO t SELECT nosuch FROM u` and
  `INSERT INTO t SELECT x FROM u WHERE nosuch` give "no such column: nosuch".
  With `E` as `abs(-9223372036854775807 - 1)`, which is "integer overflow" in SQLite:
  `INSERT INTO t SELECT E FROM u`, `INSERT INTO t SELECT E` and
  `INSERT INTO t SELECT x FROM u WHERE E` give "table t has 2 columns but 1 values were
  supplied", `INSERT INTO t(a) SELECT E, x FROM u` gives "2 values for 1 columns", and
  `INSERT INTO t SELECT x, E FROM u` gives "integer overflow". The engine follows this:
  it checks the number of columns before it computes a value, reads a row or counts a limit.
- A `SELECT` that reads the table of the `INSERT`: `INSERT INTO t SELECT * FROM t` adds one
  row for each row that the table has before the statement. `SELECT * FROM t` then gives
  `(1, 2)`, `(3, 4)`, `(7, 8)`, `(1, 2)`, `(3, 4)`, `(7, 8)`.
- `INSERT INTO t SELECT 5, 6`, `INSERT INTO t SELECT a + 100, b FROM t WHERE a = 1` and
  `INSERT INTO t SELECT DISTINCT a, a FROM t` add rows, and `INSERT INTO t SELECT 1, 2 junk`
  adds a row: `junk` is an alias.
- `INSERT INTO t SELECT * FROM nosuch` and `INSERT INTO nosuch SELECT * FROM t` give
  "no such table: nosuch", and `INSERT INTO t (SELECT 1, 2)` is a syntax error.
- The values follow the rules of the types: on `q(i INTEGER, f FLOAT, s TEXT)` with the row
  `(1, 1.5, 'a')`, `INSERT INTO q SELECT f, i, s FROM q` adds `(1.5, 1.0, 'a')` with the
  types `real` and `real`.
- The primary key: on `p(pk INTEGER PRIMARY KEY, a INTEGER)` with the rows `(1, 1)` and
  `(2, 2)`, `INSERT INTO p SELECT * FROM p` gives "UNIQUE constraint failed: p.pk",
  `INSERT INTO p SELECT pk + 2, a FROM p` adds two rows, and
  `INSERT INTO p SELECT pk + 3, a FROM p` then gives the error and adds no row.
- SQLite adds a row and the engine gives an error for `INSERT INTO q SELECT s, f, s FROM q`
  and `INSERT INTO q(s) SELECT i FROM q` (the rules of `store`), and for
  `INSERT INTO t SELECT 1, 2 RETURNING a`.

The `SELECT` of an `INSERT` counts for the two limits of the database, as each `SELECT` does.
That is a decision of this engine.

`INSERT INTO <table> ( <column> {, <column>} )` (the same part). Measured, on the same `t`
and `u`:
- `INSERT INTO t(b, a) VALUES(10, 20)` adds `(20, 10)`. A column that the list does not name
  gets NULL: `INSERT INTO t(b) VALUES(30)` adds `(NULL, 30)`, and
  `INSERT INTO t(a) VALUES(40), (41)` adds `(40, NULL)` and `(41, NULL)`.
  `INSERT INTO t(A, B) VALUES(50, 51)` adds `(50, 51)`: the names are case-insensitive.
- A column that does not exist: `INSERT INTO t(nosuch) VALUES(1)`,
  `INSERT INTO t(a, nosuch) VALUES(1, 2)` and `INSERT INTO t(a, nosuch) VALUES(1)` give
  "table t has no column named nosuch".
- A column two times is no error, and the first value is the value of the column:
  `INSERT INTO t(a, a) VALUES(1, 2)` adds `(1, NULL)`. On a table `k(a, b, c)`,
  `INSERT INTO k(a, a, b, c) VALUES(7, 8, 9, 10)` adds `(7, 9, 10)` and
  `INSERT INTO k(a, b, c, a) VALUES(11, 12, 13, 14)` adds `(11, 12, 13)`. The engine
  follows this.
- A wrong number of values: `INSERT INTO t(a, b) VALUES(1)` gives "1 values for 2 columns",
  `INSERT INTO t(a) VALUES(1, 2)` gives "2 values for 1 columns" and
  `INSERT INTO t(a, b) VALUES(1, 2, 3)` gives "3 values for 2 columns".
  `INSERT INTO t(a, b) VALUES(1, 2), (3)` and `INSERT INTO t(a) VALUES(1, 2), (3)` give
  "all VALUES must have the same number of terms".
- With a `SELECT`: `INSERT INTO t(b, a) SELECT x, y FROM u` adds `(8, 7)`,
  `INSERT INTO t(b) SELECT x FROM u` adds `(NULL, 7)`, `INSERT INTO t(b) SELECT x, y FROM u`
  and `INSERT INTO t(a) SELECT x, y FROM u` give "2 values for 1 columns", and
  `INSERT INTO t(b, a) SELECT x FROM u` gives "1 values for 2 columns".
- `INSERT INTO t() VALUES()`, `INSERT INTO t(a,) VALUES(1)` and
  `INSERT INTO t(t.a) VALUES(1)` are syntax errors.
- A list that does not name the `INTEGER PRIMARY KEY` column: on `p` with the rows of the
  primary keys 1 to 4, `INSERT INTO p(a) VALUES(9)` adds the row `(5, 9)`: SQLite gives a
  new number. That is an error here. `INSERT INTO p(a, pk) VALUES(10, 20)` adds `(20, 10)`.
- SQLite adds a row and the engine gives an error for `INSERT INTO main.t VALUES(1, 2)`,
  `INSERT INTO t VALUES(1, 2) RETURNING a` and `INSERT INTO t(rowid, a) VALUES(100, 1)`.
  `INSERT INTO t DEFAULT VALUES`, `INSERT OR REPLACE INTO t VALUES(1, 2)` and
  `REPLACE INTO t VALUES(1, 2)` were errors here before ticket #158 and add the row of SQLite
  since then.

One text of an error differs from SQLite for a form of before this ticket:
`INSERT INTO t VALUES(1, 2), (3)` and `INSERT INTO t VALUES(1), (2, 3)` give "all VALUES
must have the same number of terms" there, and "table t has 2 columns but 1 values were
supplied" here.

A compound `SELECT` and a `WITH` in an `INSERT` (ticket #239). Measured on SQLite 3.46.1 with
`yt sqlite`, 1 Dec 2026, on `t(a INTEGER PRIMARY KEY, b INTEGER, c INTEGER)`:
`INSERT INTO t SELECT 2, 20, 0 UNION ALL SELECT 3, 30, 0` adds two rows and
`INSERT INTO t WITH c(x) AS (SELECT 5) SELECT x, x, x FROM c` adds `(5, 5, 5)`. The engine runs
no compound `SELECT` and no `WITH` in a statement of its own either, so both are errors here,
with the error of the same `SELECT` as a statement: "unsupported syntax at Word("UNION")" and
"unsupported syntax at Word("WITH")".

## insert_order_known

In `src/select/tables.rs`, `Plan::rows_for_insert` and `order_counts` (ticket #239). The
sources are https://www.sqlite.org/autoinc.html: a new row with no rowid gets one more than the
largest rowid of the table, so the order of the rows of the `SELECT` gives the rowids of a table
with no `INTEGER PRIMARY KEY`, and https://www.sqlite.org/lang_conflict.html: with
`FAIL`, `IGNORE` and `REPLACE` the rows before a clash decide which rows stay. Measured on
SQLite 3.46.1 with `yt sqlite`, 1 Dec 2026.

The script of the ticket: `CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER, c INTEGER)`,
`CREATE UNIQUE INDEX ubc ON t(b, c)`, `REPLACE INTO t VALUES(-1, 10, NULL)`,
`INSERT OR ROLLBACK INTO t VALUES(1, NULL, 3)`, `INSERT OR REPLACE INTO t VALUES(4, 3, 2)`,
`REPLACE INTO t VALUES(0, 3, 3)`:
- `EXPLAIN QUERY PLAN SELECT a + 10, b, c FROM t` gives `SCAN t`.
- `INSERT OR FAIL INTO t SELECT a + 10, b, c FROM t` gives "UNIQUE constraint failed: t.b,
  t.c", `changes()` gives 1, and the table has the rows -1, 0, 1, 4 and `(9, 10, NULL)`: the
  rows come in the order of the key -1, 0, 1, 4, and the row of 0 clashes with `(3, 3)`.
- `INSERT INTO t SELECT a + 10, b, c FROM t` gives "UNIQUE constraint failed: t.b, t.c" and
  `changes()` gives 0.
- `INSERT OR FAIL INTO t SELECT a + 10, b, a FROM t` adds 4 rows: no row clashes.

The same rows in `s(a INTEGER PRIMARY KEY, b INTEGER, c INTEGER)` with no index, added in the
order -1, 1, 4, 0, and `t` as above:
- `INSERT OR FAIL INTO t SELECT a + 10, b, c FROM s` gives the error and adds `(9, 10, NULL)`
  only; `changes()` gives 1.
- `INSERT OR IGNORE INTO t SELECT a + 20, b, 5 FROM s` adds 19, 20 and 21, and `changes()`
  gives 3: the row 24 has `(3, 5)` as the row 20 before it.
- `INSERT OR REPLACE INTO t SELECT a + 30, 7, 7 FROM s` leaves the row 34 only of the four, and
  `changes()` gives 4. With `ORDER BY a DESC` the row 29 stays.
- `INSERT OR FAIL INTO t SELECT a + 40, b, c FROM s WHERE a > 0` adds `(41, NULL, 3)` and gives
  the error at the row of 4; `changes()` gives 1.
- On `n(a INTEGER, b INTEGER)`, `INSERT INTO n SELECT a, b FROM s` and then
  `SELECT a FROM n LIMIT 1` gives -1, and `SELECT a, b FROM n` gives the rows in the order
  -1, 0, 1, 4.

An index can change the order in which SQLite reads a table: on
`w(x INTEGER UNIQUE, y INTEGER)`, `EXPLAIN QUERY PLAN SELECT x FROM w` gives `SCAN w USING
COVERING INDEX sqlite_autoindex_w_1`, and `SELECT * FROM w` gives `SCAN w`. On
`w1(x INTEGER UNIQUE)`, `SELECT * FROM w1` gives `SCAN w1`. The section `same_order` has more.

### GROUP BY and ORDER BY

Measured on SQLite 3.46.1 with `yt sqlite`, 2 Dec 2026, on `s(a INTEGER PRIMARY KEY,
g INTEGER)` with the rows `(1, 1), (2, 1), (3, 2), (4, 3)`, and `t(a INTEGER PRIMARY KEY,
b INTEGER)` with `CREATE UNIQUE INDEX ub ON t(b)`, empty before each statement:
- `INSERT OR IGNORE INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY g DESC`: `changes()`
  gives 2, and `t` has `(1, 2), (3, 1)`. The group 3 comes first and keeps `b = 1`.
- The same with `ORDER BY g`: `changes()` gives 2, and `t` has `(1, 2), (2, 1)`.
- `INSERT OR REPLACE` with `ORDER BY g DESC`: `changes()` gives 3, and `t` has `(1, 2), (2, 1)`.
  The group 2 comes last and stays.
- With the row `(9, 2)` in `t`, `INSERT OR FAIL` with `ORDER BY g DESC` gives "UNIQUE
  constraint failed: t.b", `changes()` gives 1, and `t` has `(3, 1), (9, 2)`.
- `INSERT OR IGNORE ... ORDER BY count(*)`, where the groups 2 and 3 tie: `t` has `(1, 2),
  (2, 1)`. The order of the tie is not in the documentation.

So the rows of the groups go in in the order of the `ORDER BY`, as
https://www.sqlite.org/lang_select.html (section "The ORDER BY clause") says of each `SELECT`.

The engine reads the `SELECT` of an `INSERT` with each table with an `INTEGER PRIMARY KEY` in
the order of the key, and knows the order of its rows where `same_order` knows it with that
order, also with a `DISTINCT` (part "DISTINCT with no ORDER BY" there), for a `SELECT` without
`FROM`, for one row, and after an `ORDER BY` where each two rows next to each other differ in a
term or are the same, also after a `GROUP BY`. A `GROUP BY` or an aggregate with no `ORDER BY`,
and an `ORDER BY` with a tie of two rows that are not the same, give an order that it does not
know. With
an order that it does not know and two rows or more, the `INSERT` is an error where the order
can change the rows that stay: with `FAIL` when a row clashes with a row of the table or of the
statement, and with `IGNORE` and `REPLACE` when two rows of the statement clash and differ in a
value (part "Rows with the same values"). With `ABORT`
and `ROLLBACK` all rows go in, or none. Into a table with no `INTEGER PRIMARY KEY` the order
also gives the rowids; an `INSERT` with no rule there takes the rows in the order of the engine,
as before this ticket, because the tests of the undo log (ticket #215) need
`INSERT INTO u SELECT a FROM t` from a table with indexes to work.

### Rows with the same values

Review of ticket #239. Measured on SQLite 3.46.1 with `yt sqlite`, 2 Dec 2026, on
`s(a INTEGER PRIMARY KEY, b INTEGER)` with `CREATE INDEX sb ON s(b)` and the rows
`(1, 7), (2, 5), (3, 7), (4, 6)`, and `u(a INTEGER PRIMARY KEY, b INTEGER)` with
`CREATE UNIQUE INDEX ub ON u(b)`, in this order:
- `INSERT OR IGNORE INTO u SELECT 9, b FROM s WHERE b = 7`: two rows `(9, 7)`. `changes()` gives
  1 and `u` has `(9, 7)`.
- `INSERT OR REPLACE INTO u SELECT 8, b FROM s WHERE b = 7`: `changes()` gives 2 and `u` has
  `(8, 7)`.
- `INSERT OR IGNORE INTO u SELECT b, b FROM s`: `changes()` gives 2 and `u` has `(5, 5), (6, 6),
  (8, 7)`.
- `INSERT OR REPLACE INTO u SELECT b + 10, b FROM s`: `changes()` gives 4 and `u` has
  `(15, 5), (16, 6), (17, 7)`.
- `INSERT OR FAIL INTO u SELECT b + 20, b + 20 FROM s` gives "UNIQUE constraint failed: u.a",
  `changes()` gives 2, and the rows 25 and 27 went in: with `FAIL` the rows before the second
  `(27, 27)` stay, so the order counts.
- On `w(a INTEGER, b INTEGER)` with `CREATE UNIQUE INDEX wb ON w(b)`,
  `INSERT OR IGNORE INTO w SELECT 1, b FROM s` gives 3 and the rows `(1, 7), (1, 5), (1, 6)`,
  and then `INSERT OR REPLACE INTO w SELECT 2, b FROM s` gives 4 and the rows `(2, 5), (2, 7),
  (2, 6)` in the order of the rowids.

Two rows with the same value in each column are one row for `IGNORE` and `REPLACE`: the first
one goes in and the second one is skipped, or replaces it with the same values. So the rows of
the table are the same in each order, and `order_counts` gives no error for them. With `FAIL`
it still does. The rowids of a table with no `INTEGER PRIMARY KEY` can differ with the order,
as for each `INSERT` into it with no rule; such a table with a unique index has an index, so
the engine never gives its rows in the order of its rowids (`insert_order`).

### A probe of ORDER BY

Review of ticket #239. Measured on SQLite 3.46.1 with `yt sqlite`, 2 Dec 2026, on
`s(a INTEGER PRIMARY KEY, g INTEGER, h INTEGER)` with `CREATE INDEX sg ON s(g)` and the rows
`(1, 2, 30), (2, 1, 10), (3, 2, 20), (4, 3, 10), (5, 1, 40), (6, 4, 20), (7, 3, 50),
(8, 2, 10)`, and `t(a INTEGER PRIMARY KEY, b INTEGER)` with `CREATE UNIQUE INDEX ub ON t(b)`,
empty before each statement. The statement, then `changes()`, then the rows of `t`:
- `INSERT OR IGNORE INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY g DESC`: 3,
  `(2, 3), (3, 2), (4, 1)`.
- `INSERT OR REPLACE INTO t SELECT g, sum(h) FROM s GROUP BY g ORDER BY sum(h), g`: 4,
  `(1, 50), (3, 60), (4, 20)`.
- With the row `(100, 50)`, `INSERT OR FAIL INTO t SELECT g + 10, max(h) FROM s GROUP BY g
  ORDER BY max(h)`: "UNIQUE constraint failed: t.b", 3, `(11, 40), (12, 30), (14, 20),
  (100, 50)`.
- `INSERT OR IGNORE INTO t SELECT a, h FROM s ORDER BY h, a`: 5, `(1, 30), (2, 10), (3, 20),
  (5, 40), (7, 50)`.
- `INSERT OR REPLACE INTO t SELECT a, h FROM s ORDER BY h DESC, a DESC`: 8, the same rows.
- With the row `(100, 20)`, `INSERT OR FAIL INTO t SELECT a + 50, h FROM s ORDER BY a DESC`:
  "UNIQUE constraint failed: t.b", 2, `(57, 50), (58, 10), (100, 20)`.
- `INSERT OR IGNORE INTO t SELECT 1, min(a) FROM s GROUP BY g HAVING count(*) > 1
  ORDER BY 2 DESC`: 1, `(1, 4)`.
- `INSERT OR REPLACE INTO t SELECT DISTINCT h, g FROM s ORDER BY h, g`: 8, `(20, 4), (30, 2),
  (40, 1), (50, 3)`.
- `INSERT OR IGNORE INTO t SELECT g * 10, count(*) FROM s GROUP BY g ORDER BY count(*) DESC, g`:
  3, `(10, 2), (20, 3), (40, 1)`.
- `INSERT OR IGNORE INTO t SELECT a, h FROM s ORDER BY h`, with ties of `h`: 5, `(1, 30),
  (2, 10), (3, 20), (5, 40), (7, 50)`.
- `INSERT OR IGNORE INTO t SELECT 1, h FROM s ORDER BY h DESC, a LIMIT 4`: 1, `(1, 50)`.
- `INSERT OR REPLACE INTO t SELECT g % 2, max(a) FROM s WHERE h > 10 GROUP BY g ORDER BY g`: 4,
  `(0, 6), (1, 7)`.
- `INSERT OR REPLACE INTO t SELECT 1, g FROM s GROUP BY g ORDER BY count(*)`, with ties of
  `count(*)`: 4, `(1, 2)`.
- `INSERT OR FAIL INTO t SELECT h, a FROM s ORDER BY a % 3, a`: "UNIQUE constraint failed: t.a",
  1, `(20, 3)`.
- `INSERT OR FAIL INTO t SELECT -g, count(*) FROM s GROUP BY g ORDER BY -g`: "UNIQUE constraint
  failed: t.b", 3, `(-4, 1), (-3, 2), (-2, 3)`.

Each one follows the order of its `ORDER BY`. The engine gives these rows for each statement
whose `ORDER BY` has no tie, and the error of an order that it does not know, with no change,
for the two with a tie. The probe is a list of statements that cover the parts of the
`SELECT`, not random statements.

## store

In `src/select/tables.rs` (ticket #114, part "Typed tables"). The section is also the one
of `Type`.

The value that a column of one type stores for a value.

Measured on SQLite 3.46.1 with `typeof`, on a table
`s(i INTEGER, f FLOAT, t TEXT, v VARCHAR(3))`. Each cell is the type that
`SELECT typeof(<column>)` gives, and the value when it changes:

| Value | `INTEGER` | `FLOAT` | `TEXT` | `VARCHAR(3)` |
|---|---|---|---|---|
| the integer `1` | integer | real `1.0` | text `1` | text `1` |
| the real number `2.0` | integer `2` | real | text `2.0` | text `2.0` |
| the real number `2.5` | real | real | text `2.5` | text `2.5` |
| the text `'x'` | text | text | text | text |
| the text `'abcdef'` | text | text | text | text `abcdef` |
| NULL | null | null | null | null |

The measured statements are `INSERT INTO s VALUES(1, 1, 1, 1)`, `(2.0, 2.0, 2.0, 2.0)`,
`(2.5, 2.5, 2.5, 2.5)`, `('x', 'x', 'x', 'x')`, `('abcdef', 'abcdef', 'abcdef', 'abcdef')`
and `(NULL, NULL, NULL, NULL)`, and then
`SELECT i, typeof(i), f, typeof(f), t, typeof(t), v, typeof(v) FROM s`.
So `VARCHAR(3)` stores a text that is longer than 3: the `<n>` has no effect.
A text that is a number is a number in a column of the type `INTEGER` or `FLOAT`: with
`INSERT INTO s VALUES('12', '1.5', 1.0, 2.5)`, `i` is the integer 12 and `f` is the real
number 1.5.

The engine stores what SQLite stores for an integer or a real number in a column of the
type `INTEGER` or `FLOAT`, for a text in a column of the type `TEXT` or `VARCHAR`, and for
NULL. A text in a column of the type `INTEGER` or `FLOAT`, and a number in a column of the
type `TEXT` or `VARCHAR`, are errors here.

A real number in a column of the type `INTEGER` is an integer when it has no fraction and
is between the two limits of an integer. Measured on `b(i INTEGER, f FLOAT)`, with
`typeof(i)`:
- `CAST(9223372036854775807 AS REAL)` (2 to the power 63) stays `real`, and so does
  `CAST(-9223372036854775807 - 1 AS REAL)`.
- `CAST(9223372036854774784 AS REAL)` is the integer 9223372036854774784, and
  `CAST(-9223372036854774784 AS REAL)` is the integer -9223372036854774784.
- `0 * - CAST(1 AS REAL)`, the negative zero, is the integer 0.
- `CAST(9007199254740993 AS REAL)` is the integer 9007199254740992.
- `- CAST(7 AS REAL) / 2` stays the real number -3.5.

An integer in a column of the type `FLOAT` is the nearest real number. Measured on `b`:
- 9007199254740993 in `f`: `f = 9007199254740992` gives 1, `f = 9007199254740993` gives 0,
  and `CAST(f AS INTEGER)` gives 9007199254740992.
- 9223372036854775807 in `f`: `f = 9223372036854775807` gives 0. So the stored number
  compares by its exact value, as each real number does (section `order`).
- -9007199254740993 in `f`: `f = -9007199254740992` gives 1.

In a `SELECT`, a column with a real value is a real number. Measured on `s`:
`SELECT f + 1, typeof(f + 1), f / 2, i + f, typeof(f * 2) FROM s WHERE i = 1` gives
`2.0, real, 0.5, 2.0, real`, `SELECT i, i * 2, - i FROM s WHERE f = 2.5` gives
`2.5, 5.0, -2.5`, `SELECT i FROM s WHERE f > 1.5` gives `2` and `2.5`, and
`SELECT CAST(f AS INTEGER), COALESCE(f, 9) FROM s` gives `(1, 1.0)`, `(2, 2.0)`, `(2, 2.5)`
and `(NULL, 9)`.

The `INTEGER PRIMARY KEY` column. Measured on `p(pk INTEGER PRIMARY KEY, a INTEGER)`:
- `INSERT INTO p VALUES(NULL, 50)` adds a row with a new number, 2 after the row 1.
- `INSERT INTO p VALUES(5.0, 60)` adds the row with the integer 5.
- `INSERT INTO p VALUES(6.5, 70)` and `INSERT INTO p VALUES('x', 80)` give "datatype
  mismatch".

A NULL, a real number and a text are errors here for that column (ticket #114).

## add_rows

In `src/select/tables.rs` (ticket #114, part "Typed tables"). The section is also the one
of `unique_failed`.

Adds rows to a table: all of them, or none when one row is an error.

Measured on SQLite 3.46.1, on `p(pk INTEGER PRIMARY KEY, a INTEGER)` with the row `(1, 10)`:
- A row with a primary key value that another row has: `INSERT INTO p VALUES(1, 20)` gives
  "UNIQUE constraint failed: p.pk".
- Two such rows in one statement: `INSERT INTO p VALUES(2, 20), (2, 30)` gives the same
  text, and so does `INSERT INTO p VALUES(3, 30), (1, 40)`. `SELECT * FROM p` then gives the
  row `(1, 10)` only, so a statement with a row that is an error adds no row.
- The text has the names of the `CREATE TABLE`: on `P2(Pk INTEGER PRIMARY KEY)`,
  `INSERT INTO p2 VALUES(4), (4)` gives "UNIQUE constraint failed: P2.Pk".

The check is one lookup in the set of the primary key values of the table. It does not read
the rows: the test `primary_key_check_on_a_table_of_10000_rows` adds 10,000 rows.
The check of the unique indexes is after it: section `NewKeys::check`.

## select_from

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

Runs `SELECT [ALL | DISTINCT] <items> FROM <tables> [WHERE <expr>]`.
`Parser::items` and `Parser::table_list` have the syntax of the two lists.
Since ticket #119 the work is in two parts: `Plan::prepare` reads the statement to its end
and gives each error that does not depend on a row, and `Plan::run` reads the rows. A
subquery is a `Plan` that can run more than one time. The measurements below hold for both.

The result has one row for each combination of one row of each table, in this order: the
rows of one table in the order of their inserts, and the first table of the `FROM` as the
outer loop. SQLite makes no promise about the order of the rows of a `SELECT` with no
`ORDER BY`. Measured, SQLite 3.46.1 gives this order for `SELECT * FROM t, u` and for
`SELECT * FROM u, t`.

Section 2.2 of https://www.sqlite.org/lang_select.html: "If a WHERE clause is specified,
the WHERE expression is evaluated for each row in the input data as a boolean expression.
Only rows for which the WHERE clause expression evaluates to true are included".
A value is true when it is not 0 and not NULL. Measured: `SELECT * FROM t WHERE b` gives
the row `(1, 2)`, `WHERE NOT b`, `WHERE 0` and `WHERE NULL` give no row, `WHERE - 3` gives
two rows, `WHERE b IS NULL` gives the row `(3, NULL)`, `WHERE CAST(a AS REAL) / 4` gives
two rows and `WHERE CAST(a AS REAL) * 0` gives no row.
A name in the `WHERE` is a column of a table. SQLite also takes the alias of a result
column there: `SELECT a AS z FROM t WHERE z = 1` gives the row 1. That is an error here.

The items of a row are computed only when the `WHERE` keeps the row, so a table with no
row gives no row and no error of arithmetic. Measured on a table `emp(a)` with no row:
`SELECT 9223372036854775807 + 1 FROM emp` and `SELECT * FROM t, emp` give no row, and
`SELECT nosuch FROM emp` and `SELECT * FROM emp WHERE nosuch` give "no such column".

An aggregate function in an item makes the result one row: section `mod aggregate`. In the
`WHERE` it is an error, as in SQLite. `GROUP BY` and `HAVING` are in the section `mod group`,
`ORDER BY` is in the section `mod order`, and `LIMIT` is in the section `mod limit`.

A column with a text value (ticket #114, part "Typed tables"). `select_cells` does the work
of `select_from` and gives the rows as cells, also to the `SELECT` of an `INSERT`.
An item that is only a column, `x` or `t.x`, and a `*` give the value of the column as it
is, so they give a text. Parentheses are not in the tree, so `(x)` is such an item too.
Measured on the table `s` of the section `store`, with the rows `(1, 1.0, 'a', 'b')`,
`(2, 2.0, 'abc', 'abcdef')`, `(2.5, 2.5, '', 'it''s')` and four NULLs:
- `SELECT t, s.t, v FROM s` gives `(a, a, b)`, `(abc, abc, abcdef)`, the empty text two
  times with `it's`, and three NULLs.
- `SELECT s.*, (t), t AS z FROM s WHERE i = 1` gives `1, 1.0, a, b, a, a`.
- `SELECT x.v FROM s AS x WHERE x.f = 2.5` gives `it's`, and
  `SELECT a.t, b.t FROM s a, s b WHERE a.i = 2 AND b.i = 1` gives `abc, a`.

In each other place a text value is the error of the section `Cell`: in an operator, in a
function, in a `CASE`, in the `WHERE` and in a row of a `DISTINCT` (section `Key`). SQLite
gives a value there. The error is for a row that has a text in the column: a row with NULL
there, and a table with no row, give no such error.

`limits` has the two limits of the database. They are limits of this engine and not of
SQLite. The number of row combinations is the product of the row counts of the tables of
the `FROM`, also when a `WHERE` keeps few of them: the engine reads each one. The
statement is an error before it reads the first one when that number takes the count of
the database above the limit. Each error of the syntax and of the names comes first.

Three rules of ticket #201 for these limits. No measurement of SQLite is behind them.
- A statement that is an error adds nothing to the count of row combinations: `run` in
  `src/select.rs` sets the count back to the number of before the statement. Before the
  ticket, a statement kept the count of its outer query and of the runs of its subqueries
  that were before the error: `Limits::count` added each run before its rows were read, and
  nothing took it back. That is from a read of the code of before the ticket, and the test
  `statement_that_fails_adds_nothing_to_the_count_of_row_combinations` holds the new rule.
- A `SELECT` without `FROM` reads no row combination of its own, and it adds the row
  combinations of each run of its subqueries. That was so before the ticket too.
- The limit of result rows counts the rows of the result of a statement, and not the rows
  of a subquery: the section `Compute::subquery`.

## mod group

In `src/select/group.rs`: the module comment. Ticket #108, part "GROUP BY and HAVING".
Measured on SQLite 3.46.1 with `yt sqlite`, on the tables of the section `mod aggregate`.

- `SELECT a FROM t GROUP BY a` gives `1`, `3`. `SELECT a, b FROM t GROUP BY a, b` gives
  `(1, 2)`, `(3, NULL)`, `(3, 4)`. `SELECT a + 1, 5 FROM t GROUP BY a` gives `(2, 5)`, `(4, 5)`.
- `SELECT * FROM t GROUP BY a, b` gives the three rows of `t`.
- With no row after the `WHERE` the result has no row: `SELECT a FROM emp GROUP BY a`,
  `SELECT a FROM t WHERE 0 GROUP BY a` and `SELECT 5 FROM emp GROUP BY a` give no row.
- `SELECT 5 FROM t GROUP BY a` gives two rows `5`.
- `DISTINCT` is after the groups: `SELECT DISTINCT 5 FROM t GROUP BY a` gives one row `5`,
  and `SELECT DISTINCT a / 3 FROM t GROUP BY a` gives `0`, `1`.
- `HAVING`: `SELECT a FROM t GROUP BY a HAVING a > 1` gives `3`. `HAVING NULL`, `HAVING 0`
  and `HAVING NOT NULL IS NULL` give no row.
- A `HAVING` with no `GROUP BY`: `SELECT a FROM t HAVING a > 1`, `SELECT 1 FROM t HAVING 1`
  and `SELECT 1 HAVING 1` give "HAVING clause on a non-aggregate query". An error here too.

SQLite makes no promise about the order of the groups. Measured, it gives them in the order
of the terms, NULL first: `SELECT b FROM t GROUP BY b` gives `NULL`, `2`, `4`. Here the
order is the order of the first row combination of each group: `2`, `NULL`, `4`.

Aggregate functions with `GROUP BY`, ticket #154. Measured on SQLite 3.46.1 with `yt sqlite`,
on `CREATE TABLE g(a INTEGER, b INTEGER, c INTEGER)` with the rows `(1,5,10)`, `(1,5,20)`,
`(2,7,30)`, `(2,3,40)`, `(2,3,50)`, `(NULL,1,60)`, `(NULL,NULL,70)`, `(4,NULL,80)`,
`(4,NULL,90)`, and on the tables of the section `mod aggregate`:
- `SELECT a, COUNT(*), COUNT(b), SUM(b), MIN(b), MAX(b), AVG(b) FROM g GROUP BY a` gives
  `(NULL, 2, 1, 1, 1, 1, 1.0)`, `(1, 2, 2, 10, 5, 5, 5.0)`,
  `(2, 3, 3, 13, 3, 7, 4.333333333333333)`, `(4, 2, 0, NULL, NULL, NULL, NULL)`.
- `SELECT a, COUNT(DISTINCT b), SUM(DISTINCT b), AVG(DISTINCT b), MIN(DISTINCT b),
  MAX(DISTINCT b) FROM g GROUP BY a` gives `(NULL, 1, 1, 1.0, 1, 1)`, `(1, 1, 5, 5.0, 5, 5)`,
  `(2, 2, 10, 5.0, 3, 7)`, `(4, 0, NULL, NULL, NULL, NULL)`.
- `SELECT COUNT(*) FROM g GROUP BY a` gives `2`, `2`, `3`, `2`, and
  `SELECT a + 1, COUNT(*) * 2 + MAX(c) FROM g GROUP BY a` gives `(NULL, 74)`, `(2, 24)`,
  `(3, 56)`, `(5, 94)`.
- In the `HAVING`: `SELECT a FROM g GROUP BY a HAVING COUNT(*) > 2` gives `2`,
  `SELECT a, SUM(c) FROM g GROUP BY a HAVING SUM(b) > 9 AND MIN(c) < 20` gives `(1, 30)`, and
  `SELECT a, COUNT(*) FROM t GROUP BY a HAVING SUM(b) IS NULL` gives no row.
- In a term of the `ORDER BY`: `SELECT a FROM g GROUP BY a ORDER BY SUM(c) DESC` gives `4`,
  `NULL`, `2`, `1`, and `SELECT a, COUNT(*) FROM g GROUP BY a ORDER BY COUNT(DISTINCT b) DESC,
  a` gives `(2, 3)`, `(NULL, 2)`, `(1, 2)`, `(4, 2)`.
- No row: `SELECT a, COUNT(*) FROM emp GROUP BY a` and
  `SELECT COUNT(*) FROM g WHERE a > 100 GROUP BY a` give no row.
- Two tables: `SELECT x.a, COUNT(*) FROM t x, t y GROUP BY x.a ORDER BY 1` gives `(1, 3)`,
  `(3, 6)`, and `SELECT x.a + y.a, COUNT(*), SUM(y.b) FROM t x, t y GROUP BY x.a + y.a ORDER BY
  1` gives `(2, 1, 2)`, `(4, 4, 8)`, `(6, 4, 8)`.
- In a subquery, on the tables `t` and `u` of the section `mod subquery`:
  `SELECT a, (SELECT COUNT(*) FROM u GROUP BY u.a HAVING COUNT(*) > t.a) FROM t` gives
  `(1, 2)`, `(2, NULL)`, `(NULL, NULL)`, `SELECT a, (SELECT SUM(c) FROM u WHERE u.a = t.a GROUP
  BY u.a ORDER BY SUM(c) LIMIT 1) FROM t` gives `(1, 300)`, `(2, NULL)`, `(NULL, NULL)`, and
  `SELECT a FROM t GROUP BY a HAVING (SELECT COUNT(*) FROM u WHERE u.a = t.a) > 0` gives `1`.

A `HAVING` with no `GROUP BY`, ticket #154, on the tables of the section `mod aggregate`:
- With an aggregate function in an item it works: `SELECT COUNT(*) FROM t HAVING COUNT(*) > 1`
  gives 3, the same with `> 5` gives no row, `SELECT COUNT(*) FROM emp HAVING COUNT(*) = 0`
  gives 0, `SELECT COUNT(*) FROM emp HAVING 0` gives no row, `SELECT MAX(a) FROM t HAVING 1`
  gives 3, and `SELECT COUNT(*) FROM t HAVING SUM(b) = 6 ORDER BY 1` gives 3.
- With no `FROM`: `SELECT COUNT(*) HAVING 1` gives 1, `SELECT COUNT(*) HAVING 0` gives no row,
  and `SELECT MAX(5) HAVING MAX(5) > 4` gives 5.
- With no aggregate function in an item it is "HAVING clause on a non-aggregate query", also
  with one in the `HAVING`: `SELECT 1 FROM t HAVING COUNT(*) > 1`,
  `SELECT 7 FROM t HAVING MAX(a) < 0`, `SELECT 1 HAVING COUNT(*) > 0`, and
  `SELECT EXISTS(SELECT 1 HAVING 0)`. Here each one is the error "unsupported syntax" at the
  `HAVING`: `Parser::having` gives it before it reads the expression.
- `SELECT COUNT(*) FROM t HAVING a > 1` gives no row. Here `a` is a bare column with no `MIN`
  or `MAX`: the error of the section `Bare`.

What an expression of a `SELECT` with groups can name. `Grouping::resolve` has the rule: an
aggregate function, a column that is a term, and an expression that is the same as a term
(`Tree::same`, section `terms`). Each other column is a bare column: section `Bare`.
- `SELECT a + 1 FROM t GROUP BY a + 1` gives `2`, `4`, and
  `SELECT (a + 1) * 2 FROM t GROUP BY a + 1` gives `4`, `8`. So does
  `SELECT (A + 1) * 2 FROM t GROUP BY t.a + 1`.
- `SELECT a FROM t GROUP BY a + 1` gives `1`, `3`, and `SELECT a FROM t GROUP BY - a` gives
  `3`, `1`. Here `a` is not the term, so both are "a column that is not in the GROUP BY is
  not supported". The engine does not know that `a` has one value in each group.

Where SQLite gives a value and the engine gives an error:
- A column that is no term, with no single `MIN` or `MAX`: `SELECT b FROM t GROUP BY a` gives
  `2`, `NULL`, `SELECT * FROM t GROUP BY a` gives `(1, 2)`, `(3, NULL)`,
  `SELECT a FROM t GROUP BY a HAVING b > 1` gives `1`, `SELECT b, COUNT(*) FROM t GROUP BY a`
  gives `(2, 1)`, `(NULL, 2)`, `SELECT MAX(b), MIN(b), b FROM t GROUP BY a` gives `(2, 2, 2)`,
  `(4, 4, 4)`, and `SELECT a FROM t GROUP BY a HAVING COUNT(*) > b` gives no row. Here: "a
  column that is not in the GROUP BY is not supported".
- No `FROM`: `SELECT 1 GROUP BY 1` gives 1.
- A text value in a term: on `CREATE TABLE ot(s TEXT, a INTEGER)` with `('b', 1)`,
  `('a', 2)`, `SELECT s FROM ot GROUP BY s` gives `a`, `b`. Here it is the error of the
  section `Cell`.

## Parser::group_by

In `src/select/group.rs`. Measured on SQLite 3.46.1, on the tables of `mod aggregate`.

A term is a column, with the rules of the section `resolve`:
- `SELECT t.a FROM t GROUP BY t.a`, `SELECT a FROM t AS z GROUP BY z.a` and
  `SELECT a FROM t GROUP BY t.a` give `1`, `3`. So does `SELECT a FROM t GROUP BY a, a`.
- `SELECT a FROM t GROUP BY nosuch` gives "no such column: nosuch", and
  `SELECT a FROM t, t AS u GROUP BY a` gives "ambiguous column name: a".

Each other term, ticket #154. Before it, each of them was an error here. Measured on SQLite
3.46.1 with `yt sqlite`, on the same tables. `Parser::group_term` reads one term, and
`Parser::having` reads the `HAVING`: the section `mod group` has the measurements of a
`HAVING` with no `GROUP BY`, which is "HAVING clause on a non-aggregate query" in SQLite when
no item has an aggregate function.

The number of a result column:
- `SELECT a FROM t GROUP BY 1` gives `1`, `3`, and `SELECT a, b FROM t GROUP BY 2, 1` gives
  the three rows of `t`. `SELECT *, COUNT(*) FROM t GROUP BY 1, 2` gives `(1, 2, 1)`,
  `(3, NULL, 1)`, `(3, 4, 1)`.
- With a sign and in parentheses: `GROUP BY +1`, `GROUP BY (1)` and `GROUP BY - -1` give `1`,
  `3`. `integer` in `src/select/order.rs` reads such a number: section `terms`.
- Out of range: `SELECT a FROM t GROUP BY 0`, `GROUP BY 2`, `GROUP BY -1` and
  `SELECT COUNT(*) FROM t GROUP BY 2147483647` give "1st GROUP BY term out of range - should
  be between 1 and 1", and `SELECT a, b FROM t GROUP BY 1, 3` gives "2nd GROUP BY term out of
  range - should be between 1 and 2". The text here has the number of the term: "GROUP BY
  term 2 out of range - should be between 1 and 2".

A constant makes all rows one group, and no group with no row:
- `SELECT COUNT(*) FROM t GROUP BY 1 + 1`, `GROUP BY 1.0`, `GROUP BY NULL`, `GROUP BY 5 - 4`,
  `GROUP BY 2147483648` and `GROUP BY 9223372036854775807` give 3. An integer that does not
  fit 32 bits is a constant, and not the number of a result column.
- `SELECT COUNT(*) FROM emp GROUP BY 1 + 1` gives no row.

An alias, and a name that is an alias and a column:
- `SELECT a AS x FROM t GROUP BY x` and `GROUP BY (X)` give `1`, `3`, and
  `SELECT a + 1 AS x FROM t GROUP BY x` gives `2`, `4`.
- Of two result columns with the alias, the first one:
  `SELECT a x, a + 1 x, COUNT(*) FROM t GROUP BY x` gives `(1, 2, 1)`, `(3, 4, 2)`.
- A name that is a column of the `FROM` is the column, also when a result column has it as
  an alias: `SELECT a AS b, COUNT(*) FROM t GROUP BY b` gives `(3, 1)`, `(1, 1)`, `(3, 1)`,
  three groups of the column `b`, `SELECT b AS a FROM t GROUP BY a` gives `2`, `NULL`, and
  `SELECT MAX(b) AS a, a FROM t GROUP BY a` gives `(2, 1)`, `(4, 3)`. The first two are the
  error of a bare column here.
- An alias in a larger term: `SELECT a AS z FROM t GROUP BY z + 1` gives `1`, `3`. Here it is
  "no such column: z": the engine looks for an alias only when the term is one name.

An aggregate function in a term is "aggregate functions are not allowed in the GROUP BY
clause", also by the number or the alias of a result column: `SELECT a FROM t GROUP BY
COUNT(*)`, `GROUP BY MAX(a)`, `GROUP BY a + COUNT(*)`, `SELECT COUNT(*) FROM t GROUP BY 1`,
`SELECT a, COUNT(*) FROM t GROUP BY 2` and `SELECT COUNT(*) AS c FROM t GROUP BY c`. The same
text here. In other places: `SELECT a FROM t WHERE COUNT(*) > 0 GROUP BY a` gives "misuse of
aggregate: COUNT()", `SELECT SUM(MAX(a)) FROM t GROUP BY a` gives "misuse of aggregate
function MAX()", and `SELECT a FROM t GROUP BY a ORDER BY MAX(COUNT(*))` and
`SELECT a FROM t GROUP BY a HAVING MAX(COUNT(*))` give "misuse of aggregate function
COUNT()". Each one is an error here: section `Parser::call`.

Errors of the syntax in SQLite, and errors here: `SELECT a FROM t GROUP BY`,
`SELECT a FROM t GROUP a`, `SELECT a FROM t GROUP BY a,`, `SELECT a FROM t GROUP BY a HAVING`,
`SELECT a FROM t GROUP BY a WHERE a > 1` and `SELECT a FROM t HAVING 1 GROUP BY a`.

## Groups

In `src/select/group.rs`. Measured on SQLite 3.46.1.

How NULL, and an integer and a real number with the same value, count for a group:
- `SELECT a FROM n GROUP BY a` gives one row `NULL`, and `SELECT b FROM t GROUP BY b` has
  one row `NULL`: NULL is one group.
- `SELECT x FROM f GROUP BY x` gives `NULL`, `1.5`, `2.5`.
- On `CREATE TABLE g(a INTEGER, b INTEGER)` with the rows `(1, 1)`, `(1, 2)`, `(2, 3)`,
  `(NULL, 4)`, `(NULL, 5)`:
  `SELECT CASE WHEN b = 1 THEN a ELSE CAST(a AS REAL) END AS z FROM g GROUP BY z` gives
  `NULL`, `1`, `2.0`, and the same with `b = 2` gives `NULL`, `1.0`, `2.0`.
  So the integer 1 and the real number 1.0 are one group, and its value is the value of the
  first row of the group.
The rule here is the key of the section `Key`, and the entry of a group has its first row
combination: each expression of the group is computed on that one, with the values of the
aggregate functions of the group. A column of a table holds no integer and real number with
the same value (section `store`), so only a term that is an expression has such a group.

Ticket #154, on `CREATE TABLE gm(a INTEGER, b INTEGER)` with the rows of `g` above, and on
the table `n` of the section `mod aggregate`, which has two rows:
- `SELECT CASE WHEN b = 1 THEN a ELSE CAST(a AS REAL) END FROM gm GROUP BY CASE WHEN b = 1
  THEN a ELSE CAST(a AS REAL) END` gives `NULL`, `1`, `2.0`, as with the alias `z`.
- With two tables: `SELECT CASE WHEN x.b = 1 THEN x.a ELSE CAST(x.a AS REAL) END AS z FROM gm
  x, n GROUP BY z` gives `NULL`, `1`, `2.0`.
"The first row combination" is the first one that SQLite reads. The engine reads the rows of
one table with no primary key and no index in the same order: `insert_order` in
`src/select/tables.rs`, section `first`. For each other `FROM` the order of SQLite is not
copied, so a group with an integer and a real number of the same value in a term is an error
there: "a group with an integer and a real number of the same value in a GROUP BY term is
not supported". The query with two tables above is that error.

Ticket #205, measured on 30 Nov 2026 with `yt sqlite`. `Z` is `CASE WHEN f = 1 THEN k ELSE
CAST(k AS REAL) END` and `Z0` is the same with `f = 0`. On `CREATE TABLE e(k INTEGER, f
INTEGER)` with the inserts `(1, 1)`, `(1, 0)`, `(2, 0)`, `(2, 1)`, `(3, 0)`, `(3, 0)`,
`(3, 1)`, `(3, 0)`, `(4, 1)`, `(4, 1)`, `(4, 0)`, `(4, 1)`:
- `SELECT Z AS z, count(*) FROM e GROUP BY z` gives `(1, 2)`, `(2.0, 2)`, `(3.0, 4)`, `(4, 4)`,
  and with `Z0` it gives `(1.0, 2)`, `(2, 2)`, `(3, 4)`, `(4.0, 4)`: the first row of each
  group, also in a group of four rows.
- `SELECT Z AS z, count(*) FROM e GROUP BY z LIMIT 2 OFFSET 1` gives `(2.0, 2)`, `(3.0, 4)`,
  `SELECT Z AS z FROM e GROUP BY z ORDER BY count(*) DESC` gives `4, 3.0, 2.0, 1`, with
  `LIMIT 3` it gives `4, 3.0, 2.0`, and `SELECT Z AS z FROM e WHERE k <> 3 OR f = 1 GROUP BY z`
  gives `1, 2.0, 3, 4`.
- Each aggregate function that is no `MIN` and no `MAX` changes nothing:
  `SELECT Z AS z, sum(f), avg(f), count(f) FROM e GROUP BY z` gives `(1, 1, 0.5, 2)`,
  `(2.0, 1, 0.5, 2)`, `(3.0, 1, 0.25, 4)`, `(4, 3, 0.75, 4)`, and `SELECT Z AS z,
  count(DISTINCT f) FROM e GROUP BY z` gives `(1, 2)`, `(2.0, 2)`, `(3.0, 2)`, `(4, 2)`.
- A `MIN` or a `MAX` changes the row: `SELECT Z AS z, max(f) FROM e GROUP BY z` gives `(1, 1)`,
  `(2, 1)`, `(3, 1)`, `(4, 1)`, and with `min(f)` it gives `(1.0, 0)`, `(2.0, 0)`, `(3.0, 0)`,
  `(4.0, 0)`: the value of the row of the maximum or minimum. With `max(f), min(f)` it gives
  `1.0, 2.0, 3.0, 4.0`, with `max(f), count(*)` it gives `1, 2, 3, 4`, and with
  `max(DISTINCT f)` it gives `1, 2, 3.0, 4`. `SELECT Z AS z, sum(f) FROM e GROUP BY z HAVING
  max(f) > 0` gives `1, 2, 3, 4` in `z`, and `SELECT Z AS z FROM e GROUP BY z ORDER BY min(f),
  1` gives `1.0, 2.0, 3.0, 4.0`. The engine keeps the first row combination for a term, and
  it gave the value of that row next to a `MIN` or `MAX` before this ticket. Now a group
  with an integer and a real number of the same value is the error of this section in each
  `SELECT` with a `MIN` or a `MAX`.
- A primary key: on `CREATE TABLE e2(id INTEGER PRIMARY KEY, k INTEGER, f INTEGER)` with the
  inserts `(9, 1, 1)`, `(2, 1, 0)`, `(5, 2, 1)`, `(7, 2, 0)`, `(1, 3, 0)`, `(8, 3, 1)`,
  `SELECT Z AS z FROM e2 GROUP BY z` gives `1.0, 2, 3.0`, with `LIMIT 2` it gives `1.0, 2`, and
  `SELECT Z0 AS z FROM e2 GROUP BY z LIMIT 3` gives `1, 2.0, 3`: the first row in the order of
  the key.
- Two tables with no `WHERE`: on `CREATE TABLE one(x INTEGER)` with the inserts `(0)`, `(1)`,
  and `W` as `CASE WHEN e.f = 1 THEN e.k + one.x ELSE CAST(e.k + one.x AS REAL) END`,
  `SELECT W AS z FROM e, one GROUP BY z` gives `1, 2, 3.0, 4.0, 5`, and
  `SELECT W AS z FROM one, e GROUP BY z` gives `1, 2.0, 3.0, 4, 5`: the first row combination
  with the first table of the `FROM` as the outer loop. With `LIMIT 3` the two give `1, 2, 3.0`
  and `1, 2.0, 3.0`. The same on `e2` and `one` gives `1.0, 2.0, 3.0, 4.0` and
  `1.0, 2, 3.0, 4.0`.
So "the first row combination" is the first one in the order of the section `same_order`,
and `Grouping::groups` gets `same_order` as `ordered`. The engine reads a table with a
primary key in the order of the key only in a `SELECT` with a `LIMIT`. With no `LIMIT`, such
a group on a table with a primary key stays the error, and SQLite gives a value. The query
with two tables of ticket #154 above gives the rows of SQLite now, in the order of the
engine: `1`, `2.0`, `NULL`.

The review of the pull request of ticket #205 found that the error is there also when no
expression shows the value of the key. Measured with `yt sqlite` on 30 Nov 2026, file
`.yt/f5.sql`, start 17:48:36 UTC, before the code, on `e` and `e2` above:
- `SELECT max(f) FROM e GROUP BY Z` gives `1, 1, 1, 1`, `SELECT count(*), max(f) FROM e GROUP
  BY Z` gives `(2, 1)`, `(2, 1)`, `(4, 1)`, `(4, 1)`, and `SELECT min(f), sum(k) FROM e GROUP BY
  Z0` gives `(0, 2)`, `(0, 4)`, `(0, 12)`, `(0, 16)`.
- `SELECT max(f) FROM e GROUP BY Z HAVING count(*) > 2` gives `1, 1`, `SELECT max(f), count(*)
  FROM e GROUP BY Z ORDER BY count(*) DESC` gives `(1, 4)`, `(1, 4)`, `(1, 2)`, `(1, 2)`, and
  with `LIMIT 2 OFFSET 1` and no `ORDER BY` it gives `(1, 2)`, `(1, 4)`.
- `SELECT max(Z) FROM e GROUP BY Z` gives `1, 2.0, 3.0, 4`: the function reads the rows, and
  its value is the rule of the section `mod aggregate`.
- `SELECT max(f) FROM e GROUP BY Z ORDER BY Z` gives `1, 1, 1, 1`, and `SELECT Z AS z, max(f)
  FROM e GROUP BY z` gives `(1, 1)`, `(2, 1)`, `(3, 1)`, `(4, 1)`.
- `SELECT count(*), sum(f) FROM e2 GROUP BY Z` gives `(2, 1)` three times, `SELECT max(id) FROM
  e2 GROUP BY Z` gives `9, 7, 8`, and `SELECT Z AS z FROM e2 GROUP BY z` gives `1.0, 2, 3.0`.
So the value of a key is in a result only through an item, the `HAVING` or an `ORDER BY` term
that reads the term outside an aggregate function. Here: `Grouping::resolve` sets
`reads_terms`, and `Groups::add` gives the error of this section only when it is true. The
statements with `ORDER BY Z`, with `Z AS z, max(f)` and with `Z AS z FROM e2` read the key
and stay the error. The test
`group_key_of_an_integer_and_a_real_number_that_no_expression_reads_gives_rows` holds them.
The code is in the commit of the branch `limit-part-2-the-205` whose parent is commit
1a0a862: its hash is made when the runner commits it, after this text.

The measurements of ticket #205 before this paragraph have the date and no time: the files of
that run were not kept, and the code of their rules is commit 1a0a862.

The engine keeps one entry for each group, with one row combination: the test
`groups_are_made_in_one_pass` makes 10 groups of 100,000 row combinations.

## Bare

In `src/select/aggregate.rs`, with `Grouping::resolve` and `Groups::rows` in
`src/select/group.rs`. Ticket #154. A bare column is a column that is no term of the
`GROUP BY` and in no aggregate function, in a `SELECT` with groups.
This run had no network. The ticket gives the rule of the section "Bare columns in an
aggregate query" of https://www.sqlite.org/lang_select.html: in a query with exactly one
`min` or one `max`, a bare column takes its value from the row of the minimum or maximum.
Measured on SQLite 3.46.1 with `yt sqlite`, on the tables of the section `mod aggregate`, and
on `CREATE TABLE m(k INTEGER, v INTEGER, w INTEGER)` with the rows `(1,5,10)`, `(1,3,20)`,
`(1,3,30)`, `(1,5,40)`, `(2,NULL,50)`, `(2,NULL,60)`, `(3,NULL,70)`, `(3,8,80)`, `(3,8,90)`,
`(3,1,100)`, `(3,1,110)`.

The row of the one `MIN` or `MAX`:
- `SELECT MAX(a), b FROM t` gives `(3, NULL)`, and `SELECT MIN(a), b FROM t` gives `(1, 2)`.
- `SELECT w + 1, MIN(v) + 1 FROM m` gives `(101, 2)`, `SELECT m.*, MAX(v) FROM m` gives
  `(3, 8, 80, 8)`, and `SELECT *, MIN(v) FROM m WHERE k = 1 GROUP BY k` gives `(1, 3, 20, 3)`.
- With `GROUP BY`: `SELECT k, MIN(v), w FROM m WHERE k <> 2 GROUP BY k` gives `(1, 3, 20)`,
  `(3, 1, 100)`, and the same with `MAX(v)` gives `(1, 5, 10)`, `(3, 8, 80)`.
- The function in the `HAVING`: `SELECT k, w FROM m GROUP BY k HAVING MIN(v) > 0` gives
  `(1, 20)`, `(3, 100)`.
- A subquery that names a column of the outer query reads that row too, on the tables of the
  section `mod subquery`: `SELECT (SELECT COUNT(*) FROM u WHERE u.a = t.a), MAX(b) FROM t`
  gives `(0, 30)`, the same with `MIN(b)` gives `(2, 10)`, and `SELECT MIN(b), (SELECT c FROM u
  WHERE u.a = t.a ORDER BY 1 DESC LIMIT 1) FROM t` gives `(10, 200)`.
- An `ORDER BY` term that is the result column with the function is that column, and no
  second function: `SELECT MIN(v), w FROM m WHERE k = 1 OR k = 3 ORDER BY MIN(v)` gives
  `(1, 100)`.

Two rows have the minimum, or the maximum. SQLite takes the first one that it reads:
- `SELECT MIN(v), w FROM m` gives `(1, 100)`, `SELECT MAX(v), w FROM m` gives `(8, 80)`, and
  `SELECT w, MIN(v) FROM m` gives `(100, 1)`.
- On `CREATE TABLE q(k INTEGER, v INTEGER, w INTEGER)` with the rows `(1,5,40)`, `(1,3,30)`,
  `(1,3,20)`, `(1,5,10)`: `SELECT MIN(v), w FROM q` gives `(3, 30)`, `SELECT MAX(v), w FROM q`
  gives `(5, 40)`, and with `GROUP BY k` the two give `(1, 3, 30)` and `(1, 5, 40)`.
- The first one of an integer and a real number with the same value, as in the section
  `mod aggregate`: on `CREATE TABLE r(x FLOAT, y INTEGER)` with `(1.0, 1)`, `(2.5, 2)`,
  `SELECT MIN(CASE WHEN y = 1 THEN 1 ELSE CAST(1 AS REAL) END), y FROM r` gives `(1, 1)`.
The engine does the same when it reads the row combinations in the order of SQLite: one
table with no primary key and no index, `insert_order` in `src/select/tables.rs`.
- With `DISTINCT` in the function SQLite takes another row: `SELECT MIN(DISTINCT v), w FROM m`
  gives `(1, 110)`, `SELECT MAX(DISTINCT v), w FROM m` gives `(8, 90)`, and
  `SELECT MAX(DISTINCT a), b FROM t` gives `(3, 4)`. No document has that rule, so two such
  rows with other values in the bare columns are an error here with `DISTINCT`.
  `SELECT MIN(DISTINCT a), b FROM t` has one row with the minimum, and gives `(1, 2)`.
- With two tables: `SELECT MIN(t.a), u.b FROM t, t AS u` gives `(1, 2)`. The engine does not
  copy the order in which SQLite reads two tables, so it is an error here: "a column outside
  the MIN or MAX, with two rows that have the minimum or the maximum, is not supported".
  `SELECT MIN(t.a), t.b FROM t, t AS u` gives `(1, 2)`: the rows with the minimum have the
  same value in the bare column, so each of them is right, and it is `(1, 2)` here.

The function has no value:
- No row: `SELECT MAX(a), a FROM emp` gives `(NULL, NULL)`. So it is here.
- One row: `SELECT MIN(v), w FROM m WHERE w = 50` gives `(NULL, 50)`, and
  `SELECT COALESCE(MAX(v), w) FROM m WHERE w = 50` gives 50. So it is here.
- Two rows or more, each with NULL: `SELECT MIN(v), w FROM m WHERE k = 2` and the same with
  `MAX(v)` give `(NULL, 60)`, the last row, and `SELECT k, MIN(v), w FROM m GROUP BY k` gives
  `(2, NULL, 60)` for that group. No row has the minimum, and the document does not say
  which row SQLite takes. Here: "a column outside a MIN or MAX with no value is not
  supported". The error is for a group that the `HAVING` keeps, or whose `HAVING` has a bare
  column: `SELECT k, w FROM m GROUP BY k HAVING MIN(v) > 0` has no such group.
  `SELECT k, w FROM m GROUP BY k ORDER BY MAX(v)` gives `(2, 60)`, `(1, 10)`, `(3, 80)` there,
  and it is the error here.

Ticket #205, each value of the function is NULL. Measured on 30 Nov 2026 with `yt sqlite`,
on `CREATE TABLE n(k INTEGER, v INTEGER, w INTEGER)` with the inserts `(1, NULL, 10)`,
`(2, NULL, 30)`, `(1, NULL, 20)`, `(2, 5, 40)`, `(1, NULL, 15)`, `(3, NULL, 7)`,
`(2, NULL, 50)`, `(3, NULL, 9)`, `(3, NULL, 8)`, and on `n2` with the same columns and the
inserts `(1, NULL, 3)`, `(1, NULL, 1)`, `(1, NULL, 2)`, `(2, NULL, 9)`, `(1, NULL, 0)`,
`(2, NULL, 4)`. This table `n` is not the one of the section `mod aggregate`.
- `SELECT min(v), w FROM n WHERE k = 1` and the same with `max(v)` give `(NULL, 15)`,
  `SELECT min(v), w FROM n WHERE k = 3` gives `(NULL, 8)`, and `SELECT max(v), w, k FROM n
  WHERE k <> 2` gives `(NULL, 8, 3)`: the last row that SQLite reads.
- `SELECT k, min(v), w FROM n GROUP BY k` and the same with `max(v)` give `(1, NULL, 15)`,
  `(2, 5, 40)`, `(3, NULL, 8)`, and `SELECT k, min(v), w FROM n WHERE v IS NULL GROUP BY k`
  gives `(1, NULL, 15)`, `(2, NULL, 50)`, `(3, NULL, 8)`: the last row of each group.
- `SELECT k, w FROM n GROUP BY k HAVING max(v) IS NULL` gives `(1, 15)`, `(3, 8)`, and
  `SELECT k, w FROM n GROUP BY k ORDER BY max(v)` gives `(1, 15)`, `(3, 8)`, `(2, 40)`.
- A NULL before the first value changes nothing: `SELECT min(v), w FROM n WHERE k = 2` and the
  same with `max(v)` give `(5, 40)`.
- No row and one row, as before: `SELECT min(v), w FROM n WHERE k = 9` gives `(NULL, NULL)`,
  and `SELECT min(v), w FROM n WHERE w = 50` gives `(NULL, 50)`.
- `SELECT min(v), w FROM n2` gives `(NULL, 4)`, `SELECT min(v), w FROM n2 WHERE w > 0` gives
  `(NULL, 4)`, `SELECT min(v), w FROM n2 WHERE w < 4` gives `(NULL, 0)`, `SELECT w, max(v) FROM
  n2 WHERE k = 1` gives `(0, NULL)`, `SELECT k, max(v), w FROM n2 GROUP BY k` gives
  `(1, NULL, 0)`, `(2, NULL, 4)`, and `SELECT k, min(v), w FROM n2 GROUP BY k LIMIT 1 OFFSET 1`
  gives `(2, NULL, 4)`.
- With `DISTINCT` in the function and only NULL: `SELECT min(DISTINCT v), w FROM n WHERE k =
  1` gives `(NULL, 15)`, and `SELECT max(DISTINCT v), w FROM n WHERE k = 3` gives `(NULL, 8)`.
- A primary key and two tables: on `CREATE TABLE n3(id INTEGER PRIMARY KEY, k INTEGER, v
  INTEGER)` with the inserts `(5, 1, NULL)`, `(2, 1, NULL)`, `(9, 2, NULL)`, `(1, 2, NULL)`,
  `(7, 1, NULL)`, `SELECT min(v), id FROM n3` gives `(NULL, 9)`, `SELECT k, min(v), id FROM n3
  GROUP BY k` gives `(1, NULL, 7)`, `(2, NULL, 9)`, and `SELECT min(n3.v), n3.id, n2.w FROM n3,
  n2` gives `(NULL, 9, 4)`: the last row in the order of the key, and the last row combination.
Here: `Bare::null_row` keeps the last row combination with NULL while the function has no
value, for one table with no primary key and no index, `insert_order` in
`src/select/tables.rs`. `SELECT MIN(v), w FROM m WHERE k = 2` above gives `(NULL, 60)` here
now, and `SELECT k, w FROM m GROUP BY k ORDER BY MAX(v)` gives the rows of SQLite. For a
primary key, an index and two tables the error stays, as for two rows with the minimum.
- With `DISTINCT` in the function and a value, SQLite takes another row than the row of the
  value: `SELECT k, min(DISTINCT v), w FROM n GROUP BY k` and the same with `max(DISTINCT v)`
  give `(1, NULL, 15)`, `(2, 5, 50)`, `(3, NULL, 8)`. The group of 2 has the row `(2, NULL,
  50)`, a second NULL after the value 5.
- More of `DISTINCT`, on tables `d` to `d5` with the columns `(v INTEGER, w INTEGER)`, and
  `k` in front for `d5`. `d` has `(3, 10)`, `(1, 20)`, `(3, 30)`: `SELECT min(DISTINCT v), w
  FROM d` gives `(1, 30)`, `max(DISTINCT v)` gives `(3, 10)`, and `min(v)` gives `(1, 20)`.
  `d2` has `(5, 1)`, `(5, 2)`, `(2, 3)`, `(5, 4)`, `(2, 5)`, `(7, 6)`, `(5, 7)`: the two give
  `(2, 5)` and `(7, 7)`. `d3` has `(NULL, 1)`, `(4, 2)`, `(NULL, 3)`, `(6, 4)`, `(NULL, 5)`:
  `(4, 3)` and `(6, 5)`. `d4` has `(4, 1)`, `(NULL, 2)`, `(NULL, 3)`: `(4, 1)` for both.
  `d5` has `(1, 3, 10)`, `(2, 8, 11)`, `(1, 1, 20)`, `(2, 8, 21)`, `(1, 3, 30)`, `(2, 9, 31)`,
  `(2, 8, 41)`: `SELECT k, min(DISTINCT v), w FROM d5 GROUP BY k` gives `(1, 1, 30)`,
  `(2, 8, 21)`, and with `max(DISTINCT v)` it gives `(1, 3, 10)`, `(2, 9, 41)`.
  Each of these, and each measurement with `DISTINCT` above, fits one rule: for a value that
  the function saw before, also a second NULL, SQLite does what it did for the row before
  it. It takes the row when it took the row before, and it does not when it did not.
  Before this ticket the engine kept the row of the value in each case, and so it gave
  another row than SQLite for `d`, `d2`, `d3`, `d5` and the group of 2 of `n`.
  Now `Bare::step` and `Bare::step_null` follow the rule to find such a row: when SQLite
  takes a row with a value that the function saw before, and that row has other values in
  the bare columns than the row that the engine keeps, the group is the error "a column
  outside the MIN or MAX, with two rows that have the minimum or the maximum, is not
  supported". The engine does not give the row of SQLite there: the rule is from the
  statements of this section and not from generated tables.
  The review of the pull request found that the first code of `Bare::step` for a value that
  the function saw before came before the measurement that showed the rule. The code of
  commit 1a0a862 has the rule of these measurements. Measured again with `yt sqlite` on
  30 Nov 2026, file `.yt/f4.sql`, start 17:48:52 UTC: `d`, `d2`, `d3` and `d5` give the rows
  above, each one.

Each other bare column stays an error here, and SQLite gives a value of a row that its
document does not name:
- `SELECT a, COUNT(*) FROM t` gives `(1, 3)`, `SELECT SUM(a), b FROM t` gives `(7, 2)`,
  `SELECT MAX(v), MIN(v), w FROM m` gives `(8, 1, 100)`, `SELECT MAX(v), COUNT(*), w FROM m`
  gives `(8, 11, 80)`, and `SELECT MAX(v), MAX(v), w FROM m` gives `(8, 8, 80)`.
- A second function in the `HAVING` or in an `ORDER BY` term: `SELECT MAX(v), w FROM m HAVING
  MAX(v) > 1` gives `(8, 80)`, and `SELECT MIN(v), w FROM m ORDER BY MIN(v) + 0` gives
  `(1, 100)`.
- `SELECT a FROM t GROUP BY a ORDER BY b` gives `3`, `1`, and
  `SELECT COUNT(*) FROM o ORDER BY a` gives 7, on the table `o` of the section `mod order`.
The text is "a column that is not in the GROUP BY is not supported" with a `GROUP BY`, and "a
column outside an aggregate function is not supported in a SELECT with an aggregate
function" with none.

## mod aggregate

In `src/select/aggregate.rs`: the module comment. Ticket #108, part "Aggregates".
Measured on SQLite 3.46.1 with `yt sqlite`, on these tables:
`CREATE TABLE t(a INTEGER, b INTEGER)` with the rows `(1,2)`, `(3,NULL)`, `(3,4)`,
`CREATE TABLE f(x FLOAT, y INTEGER)` with the rows `(1.5,1)`, `(2.5,2)`, `(NULL,3)`,
`CREATE TABLE emp(a INTEGER)` with no row, and `CREATE TABLE n(a INTEGER)` with two NULLs.

One row over the row combinations that the `WHERE` keeps:
- `SELECT COUNT(*), COUNT(a), COUNT(b), SUM(a), MIN(a), MAX(a), AVG(a) FROM t` gives
  `3, 3, 2, 7, 1, 3, 2.3333333333333335`.
- `SELECT typeof(SUM(a)), typeof(AVG(a)), typeof(MIN(a)), typeof(COUNT(*)) FROM t` gives
  `integer, real, integer, integer`.
- `SELECT SUM(x), AVG(x), MIN(x), MAX(x), typeof(SUM(x)), typeof(AVG(x)) FROM f` gives
  `4.0, 2.0, 1.5, 2.5, real, real`.
- `SELECT COUNT(*) FROM t, t AS u` gives 9, and
  `SELECT SUM(t.a + u.a) FROM t, t AS u WHERE t.a < u.a` gives 8.

No row, and only NULL values:
- `SELECT COUNT(*), COUNT(a), SUM(a), MIN(a), MAX(a), AVG(a) FROM emp` gives
  `0, 0, NULL, NULL, NULL, NULL`, and so does the same list `FROM t WHERE 0`.
- The same list `FROM n` gives `2, 0, NULL, NULL, NULL, NULL`, and `typeof(SUM(a))` is `null`.
- `SELECT SUM(CAST(a AS REAL)), AVG(CAST(a AS REAL)) FROM emp` gives `NULL, NULL`.
- `SELECT 5, COUNT(*) FROM emp` gives `5, 0`, `SELECT 5 + COUNT(*) FROM emp` gives 5, and
  `SELECT 5 FROM emp` gives no row.

`DISTINCT` and `ALL`:
- `SELECT COUNT(DISTINCT a), SUM(DISTINCT a), AVG(DISTINCT a), MIN(DISTINCT a),
  MAX(DISTINCT a), COUNT(ALL a), SUM(ALL a) FROM t` gives `2, 4, 2.0, 1, 3, 3, 7`.
- `SELECT COUNT(DISTINCT b), SUM(DISTINCT b), COUNT(DISTINCT a) FROM t` gives `2, 6, 2`: a
  NULL is no value of a `DISTINCT`.
- `SELECT COUNT(DISTINCT a), SUM(DISTINCT a), AVG(DISTINCT a) FROM n` gives `0, NULL, NULL`.

An expression around aggregate functions: `SELECT - COUNT(*) * 2 + MAX(a) FROM t` gives -3.

An item that mixes an aggregate function and a column with no aggregate function. SQLite
gives a value of one row:
- `SELECT a, COUNT(*) FROM t` gives `1, 3`, `SELECT a + COUNT(*) FROM t` gives 4,
  `SELECT MAX(a), b FROM t` gives `3, NULL`, `SELECT *, COUNT(*) FROM t` gives `1, 2, 3`, and
  `SELECT a, COUNT(*) FROM emp` gives `NULL, 0`.
Since ticket #154 the one with `MAX` gives `3, NULL` here: the section `Bare` has the rule of
a column next to one `MIN` or `MAX`. Each other one is an error here.

Since ticket #154 the module `group` gives each row combination to the aggregate functions,
also with no `GROUP BY`: all rows are then one group, and the group is there with no row.
Each measurement of this section holds as before, and the sections `mod group` and `Bare`
have the measurements with `GROUP BY`.

An aggregate function in the `WHERE`, and inside an aggregate function, is an error there:
- `SELECT a FROM t WHERE MAX(a) > 0` gives "misuse of aggregate function MAX()", and
  `SELECT COUNT(*) FROM t WHERE COUNT(*) > 0` gives "misuse of aggregate: COUNT()".
- `SELECT MAX(COUNT(*)) FROM t` gives "misuse of aggregate function COUNT()", and
  `SELECT SUM(MAX(a)) FROM t` gives "misuse of aggregate function MAX()".
Here the text of the first two is "the aggregate function MAX is not supported in a statement
with a table": section `Parser::call`.

The first one of two equal values stays, for `MIN`, `MAX` and a `DISTINCT`. Measured on
`CREATE TABLE m(a FLOAT, k INTEGER)` with the rows `(1.0, 1)`, `(9223372036854775807, 2)`,
`(-9223372036854775807, 3)`, with `E1` as `CASE WHEN k = 1 THEN 1 ELSE CAST(1 AS REAL) END`
and `E3` as the same with `k = 3`:
- `SELECT typeof(MIN(E1)), typeof(MIN(E3)), typeof(MAX(E1)), typeof(MAX(E3)) FROM m` gives
  `integer, real, integer, real`.
- `SELECT typeof(SUM(DISTINCT E1)), typeof(SUM(DISTINCT E3)), COUNT(DISTINCT E1) FROM m`
  gives `integer, real, 1`.
- On `CREATE TABLE mix4(a INTEGER)` with `1`, `1.5`, `2`:
  `SELECT SUM(a), typeof(SUM(a)), MIN(a), MAX(a) FROM mix4` gives `4.5, real, 1, 2`.
"The first one" is the first row combination in the order of this engine. SQLite reads the
rows of one table in the order of their inserts, and makes no promise for more tables.

Where SQLite gives a value and the engine gives an error:
- A column outside an aggregate function, but for the rule of the section `Bare`: the
  queries above.
- `SELECT 9223372036854775807 + 1, MAX(a) FROM t` gives `9.223372036854776e+18, 3`, and
  `SELECT MAX(a) + 9223372036854775807 FROM t` gives `9.223372036854776e+18`. Here both are
  "integer overflow": section `Num`.
- `SELECT COUNT() FROM t` gives 3, and `SELECT MAX(a, b) FROM t` gives three rows.
- `SELECT COUNT(*) FROM t HAVING a > 1` gives no row. Here the column `a` of the `HAVING` is
  outside an aggregate function, so it is that error. Before ticket #154 each `HAVING` with
  no `GROUP BY` was an error here: the section `mod group` has the forms that work now.
- A text value in the argument: section `Cell`.
- `SELECT total(a) FROM t` gives 7.0. The engine has no `total` and no `group_concat`.
- Two errors in one statement. On `CREATE TABLE s(x TEXT, n INTEGER)` with the row
  `('a', 9223372036854775807)`, `SELECT SUM(x) + SUM(n + 1) FROM s` and
  `SELECT SUM(n + 1) + SUM(x) FROM s` give `9.223372036854776e+18`, and
  `SELECT COALESCE(MAX(x), MIN(n + 1), 0) FROM s` gives `a`. Here the error is the one of
  the left aggregate function: the text for the first and the third, "integer overflow" for
  the second. The test `error_of_the_left_aggregate_function_comes_first` has them.
SQLite gives an error too for `SELECT SUM() FROM t` and `SELECT SUM(a, b) FROM t` ("wrong
number of arguments to function SUM()"), for `SELECT COUNT(*, 1) FROM t`, for
`SELECT COUNT(DISTINCT *) FROM t` and for `SELECT SUM(a) FROM t WHERE nosuch`.

## Sum

In `src/select/aggregate.rs`. The sum of `SUM` and of `AVG`.
The steps are those of `sumStep`, `sumFinalize`, `avgFinalize` and the three functions
`kahanBabuskaNeumaier...` of `src/func.c` of SQLite 3.46.1. The measurements below, on
SQLite 3.46.1, hold them, and the test `sum_and_avg_follow_the_types_of_sqlite` has each one.

- `CREATE TABLE big(a INTEGER)` with `9223372036854775807` and `1`:
  `SELECT SUM(a) FROM big` and `SELECT SUM(DISTINCT a) FROM big` give the error "integer
  overflow". `SELECT AVG(a) FROM big` gives `4.611686018427388e+18`, and its type is `real`.
  `SELECT SUM(a) FROM big WHERE a > 1` gives `9223372036854775807`, and
  `SELECT SUM(a - 9223372036854775806) FROM big` gives `-9223372036854775804`.
- The table `m` of the section `mod aggregate`: `SELECT SUM(a), SUM(a) = 1.0, SUM(a) = 0.0
  FROM m` gives `1.0, 1, 0`, and `SELECT AVG(a) * 3 = 1.0, AVG(a) FROM m` gives
  `1, 0.3333333333333333`. A sum with no correction term gives 0.0.
- `CREATE TABLE mix(a INTEGER)` with `9007199254740993` and `0.5`:
  `SELECT typeof(SUM(a)), CAST(SUM(a) AS INTEGER), CAST(AVG(a) * 2 AS INTEGER) FROM mix`
  gives `real, 9007199254740994, 9007199254740994`. With the two rows in the other order
  (`mix2`), `SELECT typeof(SUM(a)), CAST(SUM(a) AS INTEGER)` gives `real, 9007199254740994`.
  A sum of the two nearest real numbers gives 9007199254740992.
- `CREATE TABLE mix3(a INTEGER)` with `9223372036854775807` two times and then `0.5`:
  `SELECT SUM(a) FROM mix3` gives `1.8446744073709552e+19`, and `SELECT AVG(a) FROM mix3`
  gives `6.148914691236517e+18`. A real value after the overflow removes the error.

A real sum depends on the order of its values. The order here is the order of the row
combinations of the section `select_from`. A sum that is not a finite number is the error of
the section `Num`. SQLite keeps an infinity.

## lex_from

In `src/lexer.rs`.
The comment above this function has no measurement. Two comments in the function body have one.

A comment in the function body, above the lines for `=`:

The spellings of the comparison operators are from section 2 of
https://www.sqlite.org/lang_expr.html.
The two characters of an operator have no white space between them:
SQLite 3.46.1 gives a syntax error for `1 < > 2`, `1 < = 2` and `1 = = 1`.

A comment in the function body, above the lines for `.`:

A `.` that touches a number is a part of a real literal, such as `1.` and
`.5`. Only the form `<digits>.<digits>` is a real literal, and the arm for a
digit reads it. So this is an error and not three tokens.
SQLite 3.46.1 gives the column for `SELECT t . a FROM t`, so white space can
be on the two sides of the `.` of a name.
The text of the error is the one from before the `.` was a token: a test of
`server/src/lib.rs` and a test of `site/wasm/src/lib.rs` compare it.

The measurements for the arm for a digit, which reads a real literal (ticket #114):

SQLite 3.46.1: `SELECT 1.5 + 2, typeof(1.5), typeof(1.0), 1.0, 0.5, 00.50, 007.250`
gives `3.5, real, real, 1.0, 0.5, 0.5, 7.25`.
`SELECT typeof(1.), typeof(.5), typeof(1e5), typeof(1.5e3)` gives `real` four times, and
`SELECT 1., .5, 1e5, 1.5e3` gives `1.0, 0.5, 100000.0, 1500.0`. Each of these four forms
is an error here.
`SELECT 1.5.2` gives a syntax error there, and `SELECT 1.5x` and `SELECT 1.a` give
"unrecognized token". They are errors here too.

## real_literal

In `src/lexer.rs`. The section is also the one of the constant `MAX_REAL_DIGITS`.

The value of a real literal of the form `<digits>.<digits>`.

The engine gives the nearest real number of the text of the literal: `str::parse` of Rust.
SQLite does not, for a literal with many digits. Measured on SQLite 3.46.1:
- `SELECT 1.000000000000000111022302462515654042363166809082031251 > 1.0` gives 0. The text
  is above the half between 1.0 and the next real number, so the nearest real number is that
  next one, and the answer of the nearest number is 1.
- `SELECT 1.0000000000000001110223024625157 > 1.0, 1.00000000000000011102231 > 1.0,
  1.000000000000000111023 > 1.0` gives `0, 0, 0`. Each of the three texts is above the half too.
- `SELECT 9007199254740993.00000000000000000001 = 9007199254740992` gives 1, and the same
  with `= 9007199254740994` gives 0. The nearest real number of the text is 9007199254740994.
- `SELECT 9007199254740993.0 = 9007199254740992, 9007199254740993.0 = 9007199254740994`
  gives `1, 0`: a literal of 17 digits that is exactly a half goes to the even number.
- `SELECT 12345678901234567.5 = 12345678901234568, 12345678901234567.5 = 12345678901234566`
  gives `1, 0`.
- `SELECT 123456789012345678901234567890.0 = 123456789012345678901234567890.5,
  typeof(123456789012345678901234567890.0)` gives `1, real`.
- `SELECT 9223372036854775807.0 = 9223372036854775807,
  9223372036854775808.0 > 9223372036854775807, typeof(9223372036854775808.0)` gives
  `0, 1, real`.

So a long literal gives another number there than here. The engine takes a literal with 15
digits at most, and a longer one is an error: "Where the engine cannot give the same number,
it gives an error" (ticket #114). The count has the digits before the point with no zero in
front, and each digit after the point.
The limit of 15 is a decision of this engine. No document of SQLite is its source: it is
the largest count for which each measured literal below gives the same number.

For a literal of 15 digits or fewer, the two give the same number in each measured case.
Each line is `SELECT CAST(<literal> * <power of 2> AS INTEGER)` on SQLite 3.46.1. The
product with a power of 2 is exact, so the integer shows each bit of the number. The test
`real_literal_gives_the_number_of_sqlite` computes the same product from the token.

| Literal | Power of 2 | SQLite gives |
|---|---|---|
| `562.42` | 43 | 4947098637550223 |
| `1087.50` | 42 | 4782875580825600 |
| `0.1` | 56 | 7205759403792794 |
| `2.27` | 51 | 5111585577065513 |
| `49.74` | 47 | 7000282670794015 |
| `0.3` | 54 | 5404319552844595 |
| `123456789.012345` | 26 | 8285044863706155 |
| `0.000123456789012` | 65 | 4554751582132643 |
| `999999999999.999` | 13 | 8191999999999992 |
| `0.999999999999999` | 53 | 9007199254740983 |
| `5.90` | 50 | 6642809450371482 |
| `3.14159265358979` | 51 | 7074237752028433 |
| `0.07` | 56 | 5044031582654956 |
| `99999.99999` | 36 | 6871947672912805 |
| `1.00000000000001` | 52 | 4503599627370541 |
| `0.000000000000001` | 100 | 1267650600228229 |
| `8.5` | 49 | 4785074604081152 |
| `67.60` | 46 | 4756927106410086 |
| `0.01` | 59 | 5764607523034235 |
| `72057594037927.9` | 7 | 9223372036854772 |
| `4.35` | 50 | 4897664594765414 |
| `0.615` | 53 | 5539427541665710 |
| `1.005` | 52 | 4526117625507348 |

A power above 62 is two factors in the measured query: `* 4294967296 * 8589934592` for 65,
and `* 1125899906842624 * 1125899906842624` for 100.
Measured and not tested, because the literals have 16 and 17 digits and are errors here:
`900719925474099.2` with the power 3 gives 7205759403792794, `0.1234567890123456` with the
power 56 gives 8895999183877721, and `0.12345678901234567` gives 8895999183877726.

Not measured: the height of a real literal in SQLite's expression tree. `rules` takes it
as a leaf, as an integer literal is. It does not take `0.0` as the literal 0 of an `AND`
(section `Shape`), so `H AND 0.0` is an error here. That is an error and never a value.

## string_text

In `src/lexer.rs`. The section is also the one of the arm for `'` in `lex_from`.

The text of a string literal from the text between its two outer `'`: each `''` is one `'`.

Measured on SQLite 3.46.1:
- `SELECT 'a', 'it''s', '', typeof('a'), 'a;b'` gives `a`, `it's`, the empty text, `text`
  and `a;b`.
- `SELECT 'abc` gives "unrecognized token". It is the error "the string literal at byte
  <n> has no end" here.
- `SELECT "name"` gives the text `name` there: a name in double quotes that is no column is
  a string. It is an error here.
- `CREATE TABLE q(a INTEGER)`, `INSERT INTO q VALUES('a;b')` and `SELECT a FROM q` give
  `a;b`. `Database::execute` does the same for a column of the type TEXT.
  `Database::execute_script` cuts the text at the `;`, so the same statement is an error in
  a script (section `execute_script`).

## real_text

In `src/lib.rs`.

The text of a real value, as `CAST ( <real> AS TEXT )` of SQLite gives it.
Returns `None` for a value that is not a finite number. The engine returns no such value.

The server and the page print a real value with this function.
The rules are measured on SQLite 3.46.1. The tests of this function have the measured texts.
- The text has the first 15 digits of the number. A 16th digit of 5 or more rounds the
  15th digit up, also when the rest is exactly a half:
  `CAST(CAST(1000000000000025 AS REAL) AS TEXT)` is `1.00000000000003e+15`.
- Zeros at the end are removed, and one digit stays after the point: `1.0`, `3.5`.
- With `E` as the power of ten of the first digit, the text has an exponent when `E` is
  below -4 or above 14: `0.0001` and `1.0e-05`, `999999999999999.0` and `1.0e+15`.
  The exponent has a sign and two digits or more: `1.0e+100`.
- Each zero is `0.0`, also the negative zero: `CAST(0 * - CAST(1 AS REAL) AS TEXT)`.

## mod order

In `src/select/order.rs`: the module comment. Ticket #108, part "ORDER BY".
Measured on SQLite 3.46.1 with `yt sqlite`, on `CREATE TABLE o(a INTEGER, b INTEGER)` with
the rows `(2, 1)`, `(NULL, 2)`, `(1.5, 3)`, `(1, 4)`, `(3, 5)`, `(NULL, 6)`, `(2, 7)`, and on
`CREATE TABLE emp(a INTEGER)` with no row.

`Parser::order_by` reads `ORDER BY <n> [ASC | DESC] {, <n> [ASC | DESC]}` at the end of a
`SELECT` with `FROM` and of a `SELECT` without `FROM`:
- `SELECT 1 ORDER BY 1` gives 1, and `SELECT 3, 2 ORDER BY 2 DESC, 1` gives `3, 2`.
- `SELECT a, b FROM o ORDER BY 1 ASC` gives the rows of `ORDER BY 1`: section `sort`.

Before ticket #154 each other form was an error here. SQLite gives a result for these:
- A column name and an alias: `SELECT a FROM o ORDER BY a` and
  `SELECT a AS z FROM o ORDER BY z` give `NULL, NULL, 1, 1.5, 2, 2, 3`.
- Another expression. `ORDER BY +1` and `ORDER BY (1)` sort by the first column there.
  `ORDER BY 1 + 1`, `ORDER BY 1.0`, `ORDER BY 9223372036854775807` and
  `ORDER BY 9223372036854775808` give the rows in the order of the table: SQLite takes them
  as a constant and not as the number of a column.
- `SELECT a FROM o ORDER BY 1 COLLATE BINARY` gives the rows of `ORDER BY 1`, and
  `SELECT a FROM o ORDER BY 1 NULLS LAST` gives `1, 1.5, 2, 2, 3, NULL, NULL`.
- `SELECT a FROM o ORDER BY 1 LIMIT 1` gives `NULL`.

Ticket #154: a term is `<expr> [ASC | DESC] [NULLS FIRST | NULLS LAST]`. Measured on SQLite
3.46.1 with `yt sqlite`, on the same tables. The section `terms` has the numbers and the
expressions that are a result column, and the section `sort` has `NULLS`.

A column and each other expression, also one that is no result column:
- `SELECT b FROM o ORDER BY a, b` gives `2, 6, 4, 3, 1, 7, 5`, and
  `SELECT b FROM o ORDER BY a DESC, b DESC` gives `5, 7, 1, 3, 4, 6, 2`.
- `SELECT a FROM o ORDER BY b` gives `2, NULL, 1.5, 1, 3, NULL, 2`,
  `SELECT b FROM o ORDER BY a + b, b` gives `2, 6, 1, 3, 4, 5, 7`, and
  `SELECT b FROM o ORDER BY - b` and `ORDER BY o.b DESC` give `7, 6, 5, 4, 3, 2, 1`.
- `SELECT b FROM o ORDER BY a IS NULL, a, b` gives `4, 3, 1, 7, 5, 2, 6`,
  `SELECT a FROM o ORDER BY (SELECT 1), b` gives the rows of `ORDER BY b`, and
  `SELECT * FROM o ORDER BY b DESC` gives `(2, 7)`, `(NULL, 6)`, `(3, 5)`, `(1, 4)`, `(1.5, 3)`,
  `(NULL, 2)`, `(2, 1)`.
- `SELECT b FROM o ORDER BY nosuch` gives "no such column: nosuch".

An alias, and a name that is an alias and a column. `Output::named` in
`src/select/tables.rs` finds the result column of a name:
- `SELECT a AS x, b FROM o ORDER BY x, b` gives `(NULL, 2)`, `(NULL, 6)`, `(1, 4)`, `(1.5, 3)`,
  `(2, 1)`, `(2, 7)`, `(3, 5)`. Names are case-insensitive:
  `SELECT a AS x, b FROM o WHERE b < 4 ORDER BY X` gives `(NULL, 2)`, `(1.5, 3)`, `(2, 1)`.
- A name that is an alias and a column of the `FROM` is the alias, also in parentheses:
  `SELECT b AS a FROM o ORDER BY a` and `ORDER BY (a)` give `1, 2, 3, 4, 5, 6, 7`, and
  `ORDER BY a DESC` gives `7, 6, 5, 4, 3, 2, 1`.
- In a larger expression, and with its table, the name is the column:
  `SELECT b AS a FROM o ORDER BY o.a, b`, `ORDER BY a + 0, b` and `ORDER BY + a, b` give
  `2, 6, 4, 3, 1, 7, 5`.
- Of two result columns with the alias, the first one: `SELECT b AS x, - b AS x FROM o ORDER
  BY x` gives `(1, -1)` to `(7, -7)`, and `SELECT - b AS x, b AS x FROM o ORDER BY x` gives
  `(-7, 7)` to `(-1, 1)`.
- A column of a `*` has its name as an alias: `SELECT *, a AS b FROM o ORDER BY b DESC` gives
  `(2, 7, 2)`, `(NULL, 6, NULL)`, `(3, 5, 3)`, `(1, 4, 1)`, `(1.5, 3, 1.5)`, `(NULL, 2, NULL)`,
  `(2, 1, 2)`, the order of the column `b`, and `SELECT a AS b, * FROM o ORDER BY b DESC` gives
  the order of `a`, with `(3, 3, 5)` first.
- An alias in a larger expression: `SELECT a AS x FROM o ORDER BY x + 1, b` and
  `SELECT a AS z FROM o ORDER BY z + 1` give the rows in the order of `a`. Here it is "no such
  column": the engine looks for an alias only when the term is one name.

With `GROUP BY`, with an aggregate function, with `DISTINCT` and in `INSERT ... SELECT`:
- `SELECT a, COUNT(*) FROM o GROUP BY a ORDER BY a DESC` gives `(3, 1)`, `(2, 2)`, `(1.5, 1)`,
  `(1, 1)`, `(NULL, 2)`, `ORDER BY 2 DESC, a` gives `(NULL, 2)`, `(2, 2)`, `(1, 1)`, `(1.5, 1)`,
  `(3, 1)`, and `SELECT a, COUNT(*) AS c FROM o GROUP BY a ORDER BY c DESC, a DESC` gives
  `(2, 2)`, `(NULL, 2)`, `(3, 1)`, `(1.5, 1)`, `(1, 1)`.
- `SELECT a FROM o GROUP BY a ORDER BY a + 1 DESC` gives `3, 2, 1.5, 1, NULL`,
  `SELECT a + 1 FROM o GROUP BY a + 1 ORDER BY a + 1 DESC` gives `4, 3, 2.5, 2, NULL`, and
  `SELECT a FROM o GROUP BY a ORDER BY SUM(b), a` gives `1.5, 1, 3, NULL, 2`.
- On the table `t` of the section `mod aggregate`, `SELECT a FROM t GROUP BY a ORDER BY b`
  gives `3, 1`. Here `b` is a bare column: the error of the section `Bare`.
- `SELECT COUNT(*), MAX(a) FROM o ORDER BY MAX(a)` gives `(7, 3)`,
  `SELECT COUNT(*) FROM o ORDER BY MIN(b), 1` gives 7, `SELECT COUNT(*) AS c FROM o ORDER BY c`
  gives 7, and `SELECT COUNT(*) FROM o ORDER BY 5` gives the error of the section `terms`.
- An aggregate function in a term of a `SELECT` with `FROM` that has none in an item:
  `SELECT b FROM o ORDER BY MAX(a)` gives "misuse of aggregate: MAX()", and
  `SELECT 1 FROM o ORDER BY COUNT(*)` gives "misuse of aggregate: COUNT()". `no_aggregates`
  in `src/select/order.rs` gives the same text.
- `SELECT DISTINCT a FROM o ORDER BY a DESC` and `SELECT DISTINCT a AS x FROM o ORDER BY x
  DESC` give `3, 2, 1.5, 1, NULL`. The section `terms` has a term that is no result column.
- After `CREATE TABLE c(a INTEGER)` and `INSERT INTO c SELECT b FROM o ORDER BY a DESC, b`,
  `SELECT a FROM c` gives `5, 1, 7, 3, 4, 2, 6`.

Which terms SQLite computes:
- With no `FROM`, none: `SELECT 1 ORDER BY abs(-9223372036854775807 - 1)` gives 1, and so do
  `SELECT 1 AS x ORDER BY x`, `SELECT 1 ORDER BY 2 + 3`, `SELECT 1 ORDER BY COUNT(*)` and
  `SELECT COUNT(*) ORDER BY MAX(1) DESC`. `SELECT 1 AS x, 2 AS y ORDER BY y DESC, x` gives
  `(1, 2)`. `SELECT 1 ORDER BY nosuch` gives "no such column: nosuch", and it is the error
  "unsupported syntax" at the name here.
- With `FROM`, each term for each row: `SELECT 1 FROM o ORDER BY abs(-9223372036854775807 - 1)`
  and the same with `WHERE b = 1`, which has one row, give "integer overflow". The same
  `FROM emp` gives no row.
The engine does the same.

`COLLATE` in a term stays an error here, and ticket #148 builds it:
`SELECT a FROM o ORDER BY a COLLATE BINARY` gives the rows of `ORDER BY a`, and
`SELECT a FROM o ORDER BY a COLLATE NOCASE DESC NULLS FIRST` gives `NULL, NULL, 3, 2, 2, 1.5,
1`. Here both are "unsupported syntax" at the `COLLATE`.
Errors of the syntax in SQLite, and errors here: `SELECT a FROM o ORDER BY`,
`SELECT a FROM o ORDER 1`, `SELECT a FROM o ORDER BY 1,`, `SELECT a FROM o ORDER BY 1 ASC DESC`,
`SELECT a FROM o ORDER BY 1 WHERE a > 1`, `SELECT a FROM o ORDER BY 1 GROUP BY a` and
`SELECT 1 FROM t ORDER BY 1 OFFSET 1`.

## terms

In `src/select/order.rs`. Measured on SQLite 3.46.1, on the tables of the section `mod order`.

A number that is 0, negative or higher than the number of result columns is an error, also
when the result has no row:
- `SELECT a FROM o ORDER BY 0`, `SELECT a FROM o ORDER BY 2`, `SELECT a FROM o ORDER BY -1`,
  `SELECT a FROM emp ORDER BY 2`, `SELECT a FROM emp ORDER BY 0`, `SELECT 1 ORDER BY 2`,
  `SELECT 1 ORDER BY 0` and `SELECT COUNT(*) FROM o ORDER BY 2` give
  "1st ORDER BY term out of range - should be between 1 and 1".
- `SELECT a, b FROM o ORDER BY 1, 3` gives
  "2nd ORDER BY term out of range - should be between 1 and 2".
The text here has the number of the term and not `1st` or `2nd`: "ORDER BY term 2 out of
range - should be between 1 and 2". Before ticket #154 the parser read no `-` in a term, and
`ORDER BY -1` was the error "an ORDER BY term that is not the number of a result column is
not supported". A negative number has that text still.

Ticket #154. Measured on SQLite 3.46.1 with `yt sqlite`, on the same tables.

Which expression is the number of a result column. `integer` reads it, for an `ORDER BY`
and for a `GROUP BY`:
- An integer literal with a sign or in parentheses: `SELECT b FROM o ORDER BY +1 DESC`,
  `ORDER BY (1) DESC` and `ORDER BY - -1 DESC` give `7, 6, 5, 4, 3, 2, 1`.
- `SELECT b FROM o ORDER BY -1` and `ORDER BY - 0` give "1st ORDER BY term out of range -
  should be between 1 and 1", and so does `ORDER BY 2147483647`.
- Each other constant is no number, and sorts no row: `SELECT b FROM o ORDER BY 1 + 0 DESC`,
  `ORDER BY 1.0 DESC`, `ORDER BY NULL DESC`, `ORDER BY 2147483648` and
  `ORDER BY 9223372036854775807` give `1, 2, 3, 4, 5, 6, 7`. So an integer that does not fit
  32 bits is a constant.
- The signs, on a table `o` with the three rows `(2, 1)`, `(NULL, 2)`, `(1.5, 3)`:
  `SELECT b FROM o ORDER BY + + 1 DESC` and `ORDER BY - + - 1 DESC` give `3, 2, 1`, and
  `ORDER BY -(1)` and `ORDER BY -2147483647` give the error of a number out of range.
  `ORDER BY -2147483648` gives `1, 2, 3`: the literal 2147483648 does not fit 32 bits, so the
  term is a constant. `SELECT COUNT(*) FROM o GROUP BY -2147483648` gives 3, and
  `GROUP BY -2147483647` gives "1st GROUP BY term out of range - should be between 1 and 1".
  `integer` reads the literal first and the signs after it, so it gives the same.
- Ticket #219, measured on SQLite 3.46.1 with `yt sqlite`, on a table `t(a INTEGER, b INTEGER)`
  with the rows `(2, 10)`, `(1, 20)` and `(3, 30)`. An `AND` with the literal 0 is the literal 0
  for SQLite's parser (the section `Parser::and`), so it is the number 0:
  `SELECT a FROM t ORDER BY 0 AND a`, `ORDER BY a AND 0`, `ORDER BY -(0 AND a)`,
  `ORDER BY +(0 AND nosuch)` and `SELECT 1 ORDER BY 0 AND nosuch` give "1st ORDER BY term out of
  range - should be between 1 and 1", and `SELECT a FROM t GROUP BY 0 AND nosuch` and
  `GROUP BY 0 AND a` give "1st GROUP BY term out of range - should be between 1 and 1".
  `IN ()` and `NOT IN ()` are no number: `SELECT a FROM t ORDER BY a IN ()`,
  `ORDER BY nosuch IN ()`, `ORDER BY a NOT IN ()`, `ORDER BY 1 IN ()` and `ORDER BY 1 NOT IN ()`
  give `2, 1, 3`, `SELECT a, b FROM t ORDER BY 2 NOT IN ()` gives the rows in the same order,
  and `SELECT a FROM t GROUP BY a NOT IN ()` gives `2`. `SELECT a, b FROM t ORDER BY (1 AND 0)
  + 2` gives the rows in the same order: a sum is no number.
  `integer` takes an `AND` that `zero` in `src/select/compute.rs` finds as the number 0, and
  the engine gives the error of a number out of range for the statements of the first point.
  Before ticket #219 such a term was a constant, and `ORDER BY 0 AND a` sorted no row here.

A term that is equal to the expression of a result column. `Tree::same` in
`src/select/tree.rs` says when two expressions are the same, and such a term sorts by the
values of that result column:
- `SELECT a + 1, b FROM o ORDER BY a + 1 DESC, 2` gives `(4, 5)`, `(3, 1)`, `(3, 7)`,
  `(2.5, 3)`, `(2, 4)`, `(NULL, 2)`, `(NULL, 6)`, and `SELECT b, - b FROM o ORDER BY -b DESC`
  gives `(1, -1)` to `(7, -7)`.
- In a `SELECT DISTINCT`: `SELECT DISTINCT a + 1 FROM o ORDER BY a + 1 DESC` gives
  `4, 3, 2.5, 2, NULL`, and so do `ORDER BY A + 1 DESC` and `ORDER BY o.a + 1 DESC`. A column
  is the same with another case and with its table.
In a `SELECT` with no `DISTINCT` the result is the same when the engine computes the term
again, so the rule shows only in the next one.

A term that is no result column in a `SELECT DISTINCT`. SQLite sorts by the term of a row
that it does not name:
- `SELECT DISTINCT a FROM o ORDER BY b` gives `2, NULL, 1.5, 1, 3`: for the two rows with
  `a = 2` and for the two with NULL, the `b` of the first one.
- `SELECT DISTINCT a FROM o ORDER BY a + 1` gives `NULL, 1, 1.5, 2, 3`,
  `SELECT DISTINCT a FROM o ORDER BY - a` gives `NULL, 3, 2, 1.5, 1`,
  `SELECT DISTINCT a + 1 FROM o ORDER BY 1 + a DESC` gives `4, 3, 2.5, 2, NULL`,
  `SELECT DISTINCT a, b FROM o ORDER BY a + b, 2` gives seven rows, and
  `SELECT DISTINCT a FROM o ORDER BY 1 + 1` gives `2, NULL, 1.5, 1, 3`.
Here each one is the error "an ORDER BY term that is not a result column is not supported in
a SELECT DISTINCT": the engine keeps the first row of two equal rows, and no document says
that SQLite sorts by that one. `1 + a` is not the same expression as `a + 1` for `Tree::same`.

A term that is no result column in a `SELECT` with `GROUP BY` follows the rules of an item:
the section `mod order` has the queries, and the section `Bare` the columns.

## sort

In `src/select/order.rs`. Measured on SQLite 3.46.1, on the tables of the section `mod order`.

The order of NULL, of an integer and of a real number in one column. NULL is below each
number, and `DESC` turns the order of its term:
- `SELECT a, b FROM o ORDER BY 1` gives `(NULL, 2)`, `(NULL, 6)`, `(1, 4)`, `(1.5, 3)`,
  `(2, 1)`, `(2, 7)`, `(3, 5)`.
- `SELECT a, b FROM o ORDER BY 1 DESC` gives `(3, 5)`, `(2, 1)`, `(2, 7)`, `(1.5, 3)`,
  `(1, 4)`, `(NULL, 2)`, `(NULL, 6)`.
A later term decides for rows that are equal in each term before it:
- `SELECT a, b FROM o ORDER BY 1, 2 DESC` gives `(NULL, 6)`, `(NULL, 2)`, `(1, 4)`,
  `(1.5, 3)`, `(2, 7)`, `(2, 1)`, `(3, 5)`.
- `SELECT a, b FROM o ORDER BY 1 DESC, 2 DESC` gives `(3, 5)`, `(2, 7)`, `(2, 1)`, `(1.5, 3)`,
  `(1, 4)`, `(NULL, 6)`, `(NULL, 2)`.
- `SELECT b, a FROM o ORDER BY 2, 1` gives `(2, NULL)`, `(6, NULL)`, `(4, 1)`, `(3, 1.5)`,
  `(1, 2)`, `(7, 2)`, `(5, 3)`.
- `SELECT a, b FROM o ORDER BY 1, 1 DESC` gives the rows of `ORDER BY 1`.

An integer and a real number compare by their exact numbers. Measured on
`CREATE TABLE ob(a INTEGER, b INTEGER)` with the rows `(9007199254740993, 1)`,
`(9007199254740992.5, 2)`, `(9007199254740992, 3)`. The second row stores the integer
9007199254740992, and the test of this engine inserts that integer:
- `SELECT CASE WHEN b = 3 THEN CAST(a AS REAL) + 1 ELSE a END, b FROM ob ORDER BY 1` gives
  `(9007199254740992, 2)`, `(9007199254740992.0, 3)`, `(9007199254740993, 1)`, and with
  `ORDER BY 1 DESC` it gives `(9007199254740993, 1)`, `(9007199254740992, 2)`,
  `(9007199254740992.0, 3)`.

SQLite makes no promise about the order of two rows that are equal in each term. In the
measurements above such rows have the order of the table, also with `DESC`. Here they keep
the order that they had before the sort.

The sort is after `DISTINCT`, `GROUP BY` and `HAVING`:
- `SELECT DISTINCT a FROM o ORDER BY 1 DESC` and `SELECT a FROM o GROUP BY a ORDER BY 1 DESC`
  give `3, 2, 1.5, 1, NULL`.
- `SELECT a FROM o GROUP BY a HAVING a > 1 ORDER BY 1` gives `1.5, 2, 3`.
- `SELECT COUNT(*), MAX(a) FROM o ORDER BY 1` gives `7, 3`.

A text value in the column of a term is an error here. Measured on
`CREATE TABLE ot(s TEXT, a INTEGER)` with the rows `('b', 1)`, `('a', 2)`:
`SELECT s, a FROM ot ORDER BY 1` gives `(a, 2)`, `(b, 1)` there. A text value in a column
that is no term is no error: `SELECT s, a FROM ot ORDER BY 2 DESC` gives `(a, 2)`, `(b, 1)`.
`SELECT s, a FROM ot ORDER BY s` gives `(a, 2)`, `(b, 1)`, and `SELECT a FROM ot ORDER BY s`
gives `2, 1`. Both are that error here.

`NULLS FIRST` and `NULLS LAST`, ticket #154. Measured on SQLite 3.46.1 with `yt sqlite`:
- `SELECT a, b FROM o ORDER BY 1 NULLS LAST, 2` gives `(1, 4)`, `(1.5, 3)`, `(2, 1)`, `(2, 7)`,
  `(3, 5)`, `(NULL, 2)`, `(NULL, 6)`, and `ORDER BY 1 NULLS FIRST, 2` gives the rows of
  `ORDER BY 1, 2`, with the two NULL rows first.
- `SELECT a, b FROM o ORDER BY 1 DESC NULLS FIRST, 2` gives `(NULL, 2)`, `(NULL, 6)`, `(3, 5)`,
  `(2, 1)`, `(2, 7)`, `(1.5, 3)`, `(1, 4)`, and `ORDER BY 1 DESC NULLS LAST, 2 DESC` gives
  `(3, 5)`, `(2, 7)`, `(2, 1)`, `(1.5, 3)`, `(1, 4)`, `(NULL, 6)`, `(NULL, 2)`.
- `SELECT a, b FROM o ORDER BY a ASC NULLS LAST, b DESC NULLS FIRST` gives `(1, 4)`,
  `(1.5, 3)`, `(2, 7)`, `(2, 1)`, `(3, 5)`, `(NULL, 6)`, `(NULL, 2)`, and so does
  `select a, b from o order by a nulls last, b desc`.
- `SELECT a, b FROM o ORDER BY a + 0 DESC NULLS FIRST, b` gives the rows of
  `ORDER BY 1 DESC NULLS FIRST, 2`.
So `NULLS FIRST` puts NULL before each number and `NULLS LAST` after each one, in `ASC` and
in `DESC`, and `DESC` turns only the order of the numbers. Without `NULLS`, NULL is first in
`ASC` and last in `DESC`: the measurements at the top of this section.
Errors of the syntax in SQLite, and errors here: `SELECT a FROM o ORDER BY 1 NULLS`,
`SELECT a FROM o ORDER BY 1 NULLS LAST DESC` and `SELECT a FROM o ORDER BY 1 NULLS FIRST LAST`.

`sure`, ticket #154, says when it is sure which rows are before a place of the sorted rows.
The sections `first` and `mod limit` have its two callers and their measurements.

## mod limit

In `src/select/limit.rs`: the module comment, with `Limit::cut` and `Cut::apply`. Ticket #154,
part "LIMIT and OFFSET". Measured on SQLite 3.46.1 with `yt sqlite`, on the tables `o` and
`emp` of the section `mod order`, and on `CREATE TABLE c(a INTEGER)`.
This run had no network. The ticket names the section "The LIMIT clause" of
https://www.sqlite.org/lang_select.html, and each rule below is from a measurement.

The rows of a `LIMIT`:
- `SELECT b FROM o LIMIT 2` gives `1, 2`, `SELECT b FROM o LIMIT 2 OFFSET 3` and
  `SELECT b FROM o LIMIT 3, 2` give `4, 5`, and so does `select b from o limit 2 offset 3`.
- After the sort: `SELECT b FROM o ORDER BY b DESC LIMIT 2` gives `7, 6`, and
  `ORDER BY b DESC LIMIT 2 OFFSET 1` and `ORDER BY b DESC LIMIT 1, 2` give `6, 5`.
  `SELECT a FROM o ORDER BY 1 NULLS LAST LIMIT 2 OFFSET 1` gives `1.5, 2`, and
  `SELECT b FROM o ORDER BY a NULLS LAST, b DESC LIMIT 3` gives `4, 3, 7`.
- `SELECT b FROM o LIMIT 100` gives the seven rows, `SELECT b FROM o LIMIT 2 OFFSET 100` gives
  no row, and `SELECT b FROM o LIMIT 2 OFFSET 6` gives `7`.
- A limit of 0: `SELECT b FROM o LIMIT 0` and `SELECT b FROM o LIMIT 0 OFFSET 0` give no row.
- A negative limit is no limit: `SELECT b FROM o LIMIT -1` and `LIMIT -5` give the seven rows,
  and `SELECT b FROM o LIMIT -1 OFFSET 5` and `LIMIT 5, -1` give `6, 7`.
- A negative offset is 0: `SELECT b FROM o LIMIT 2 OFFSET -1`, `OFFSET -100` and
  `LIMIT -3, 2` give `1, 2`.
- The largest numbers: `SELECT b FROM o LIMIT 2147483648` and `LIMIT 9223372036854775807` give
  the seven rows, and `LIMIT 9223372036854775807 OFFSET 9223372036854775807`,
  `LIMIT 2 OFFSET 9223372036854775807` and `LIMIT 9223372036854775807, 2` give no row.

The value of the two expressions:
- An expression: `SELECT b FROM o LIMIT 1 + 1`, `LIMIT (2)`, `LIMIT - -2`,
  `LIMIT CASE WHEN 1 THEN 2 END` and `LIMIT (SELECT 2)` give `1, 2`, `LIMIT NULL IS NULL` gives
  `1`, and `LIMIT 1 + 1 OFFSET 2 * 2` gives `5, 6`.
- A real number that is an integer: `SELECT b FROM o LIMIT 2.0`, `LIMIT CAST(2 AS REAL)` and
  `LIMIT 4 / 2.0` give `1, 2`, and `LIMIT 2 OFFSET 1.0` gives `2, 3`.
- Each other real number: `SELECT b FROM o LIMIT 1.5` and `LIMIT 2 OFFSET 1.5` give "datatype
  mismatch".
- NULL: `SELECT b FROM o LIMIT NULL`, `LIMIT 2 OFFSET NULL`, `LIMIT NULL OFFSET 1` and
  `LIMIT 1 / 0` give "datatype mismatch". So do `SELECT a FROM emp LIMIT NULL`,
  `SELECT b FROM o WHERE 0 LIMIT NULL`, `SELECT 1 LIMIT NULL` and
  `SELECT (SELECT b FROM o LIMIT NULL)`: the value is computed when the `SELECT` reads no row.
- `SELECT b FROM o LIMIT 9223372036854775807 + 1` and `LIMIT 1 OFFSET 1 + 9223372036854775807`
  give "datatype mismatch": the sum is a real number there. Here it is "integer overflow",
  the rule of the section `Num`. `LIMIT abs(-9223372036854775807 - 1)` gives "integer
  overflow" there and here.
- A text value: `SELECT b FROM o LIMIT '2'` and `LIMIT '2.0'` give `1, 2`,
  `LIMIT 2 OFFSET '1'` gives `2, 3`, and `LIMIT 'x'` gives "datatype mismatch". Here each one
  is the error of the section `Cell`: a text is no value of an expression.

In each `SELECT`:
- With no `FROM`: `SELECT 1 LIMIT 1`, `SELECT 1 LIMIT 5 OFFSET 0`, `SELECT 1 LIMIT -1` and
  `SELECT 1 ORDER BY 1 LIMIT 1` give 1, and `SELECT 1 LIMIT 0`, `SELECT 1 LIMIT 1 OFFSET 1` and
  `SELECT COUNT(*) LIMIT 0` give no row.
- With an aggregate function: `SELECT COUNT(*) FROM o LIMIT 1` gives 7,
  `SELECT COUNT(*) FROM o LIMIT 0` and `LIMIT 1 OFFSET 1` give no row, and
  `SELECT MAX(a) FROM o ORDER BY 1 LIMIT 1` gives 3.
- With `GROUP BY`: `SELECT a, COUNT(*) FROM o GROUP BY a ORDER BY a LIMIT 2` gives `(NULL, 2)`,
  `(1, 1)`, with `LIMIT 2 OFFSET 3` it gives `(2, 2)`, `(3, 1)`,
  `SELECT a, COUNT(*) FROM o GROUP BY a HAVING COUNT(*) > 1 ORDER BY a DESC NULLS FIRST LIMIT 1`
  gives `(NULL, 2)`, and `SELECT a, SUM(b) FROM o GROUP BY a HAVING a IS NOT NULL ORDER BY
  SUM(b) DESC, 1 LIMIT 2 OFFSET 1` gives `(3, 5)`, `(1, 4)`.
- With `DISTINCT`: `SELECT DISTINCT a FROM o LIMIT 3` gives `2, NULL, 1.5`, and
  `SELECT DISTINCT a FROM o ORDER BY a DESC LIMIT 3 OFFSET 1` gives `2, 1.5, 1`.
- In an `INSERT`: after `INSERT INTO c SELECT b FROM o ORDER BY b DESC LIMIT 2 OFFSET 1`,
  `SELECT a FROM c` gives `6, 5`, and after `INSERT INTO c SELECT b FROM o LIMIT 1` it gives
  `6, 5, 1`.
- In a subquery: `SELECT (SELECT b FROM o LIMIT 1 OFFSET 2), (SELECT b FROM o ORDER BY 1 DESC
  LIMIT 1), (SELECT b FROM o LIMIT 0)` gives `3, 7, NULL`, and
  `SELECT b FROM o WHERE b IN (SELECT b FROM o ORDER BY b LIMIT 2)` gives `1, 2`. The section
  `Plan::run` has the `EXISTS`.

Ticket #205 changed the next part. The engine now follows the order of SQLite 3.46.1 for a
table with no index, for two or more tables with no `WHERE`, for the groups of a
`GROUP BY`, and for rows that are equal in each term of an `ORDER BY`: the sections
`same_order`, `Grouping::directions` and `Top` have the rules and their measurements. Each
statement below that was "the error here" gives the rows of SQLite now, but the one on a
table with an index. `SELECT a FROM o GROUP BY a LIMIT 5` gives `NULL, 1, 1.5, 2, 3` there
and here. The error stays for a table with an index and for two or more tables with a
`WHERE`, with the rule of `sure` below. The text of ticket #154:

A cut between two rows whose order is not sure. SQLite gives the rows of an order that it
does not promise, and `Cut::apply` gives an error: "a LIMIT or an OFFSET between two rows
with no sure order is not supported". The rule is the rule of the section `first` for the
first row of a subquery, at each of the two places of the cut. `sure` in
`src/select/order.rs` has it: a place is sure when the two rows there differ in a term of the
`ORDER BY`, or when each row that is equal to them in the terms has the same values with the
same types. With no `ORDER BY` the order is sure for one table with no primary key and no
index, with no `GROUP BY`. Ticket #209 adds each read that the section `mod scan` knows: one
table with an `INTEGER PRIMARY KEY`, with or without one index of one number column, in the
forms there. A place at the start or at the end of the rows is always sure.
- Rows that are equal in the terms and have the same values: `SELECT a FROM o ORDER BY a LIMIT
  3` gives `NULL, NULL, 1`, `SELECT a FROM o ORDER BY a LIMIT 1` gives `NULL`, and
  `SELECT a, b FROM o ORDER BY a LIMIT 4` gives `(NULL, 2)`, `(NULL, 6)`, `(1, 4)`, `(1.5, 3)`.
  So it is here.
- Rows that are equal in the terms and have other values: `SELECT a, b FROM o ORDER BY a LIMIT
  1` gives `(NULL, 2)`, `SELECT a, b FROM o ORDER BY a DESC LIMIT 2` gives `(3, 5)`, `(2, 1)`,
  `SELECT a, b FROM o ORDER BY a DESC LIMIT 1 OFFSET 1` gives `(2, 1)`,
  `SELECT a, b FROM o ORDER BY a LIMIT 5` gives five rows with `(2, 1)` last, and
  `SELECT b FROM o ORDER BY a LIMIT 1` gives `2`. In each one SQLite takes the row of the
  first insert, and no document promises it. Each one is the error here.
- The groups of a `GROUP BY` with no `ORDER BY`: `SELECT a FROM o GROUP BY a LIMIT 2` gives
  `NULL, 1`, the order of the terms. The engine has the groups in another order (section
  `mod group`), so it is the error here. `SELECT a FROM o GROUP BY a LIMIT 5` gives the five
  groups and `LIMIT 0` gives no row: these cuts are at the end and at the start, and the
  engine gives the five groups in its order.
- Two tables: `SELECT o.b FROM o, o AS p LIMIT 1` gives `1`. It is the error here.
  `SELECT 5 FROM o, o AS p LIMIT 3` gives `5, 5, 5`: each row has the same value, so it is
  `5, 5, 5` here.
- A table with an index: the section `first` has `SELECT (SELECT a FROM x LIMIT 1)`.

A count of 0, measured for the review of ticket #154. SQLite then computes no part of the
`SELECT`, and `Plan::run` returns no row before it reads one. `L` is
`abs(-9223372036854775807 - 1)` and `M` is `abs(b - 9223372036854775807 - 2)`: `SELECT L`
and `SELECT M FROM o LIMIT 1` give "integer overflow", for the row with `b = 1`.
- Each of these gives no row: `SELECT L LIMIT 0`, `SELECT COUNT(L) LIMIT 0`,
  `SELECT COUNT(*) HAVING L LIMIT 0`, `SELECT M FROM o LIMIT 0`,
  `SELECT M FROM o ORDER BY b LIMIT 0`, `SELECT b FROM o ORDER BY M LIMIT 0`,
  `SELECT b FROM o WHERE M > 0 LIMIT 0`, `SELECT DISTINCT M FROM o LIMIT 0`,
  `SELECT COUNT(M) FROM o LIMIT 0`, `SELECT a, COUNT(M) FROM o GROUP BY a LIMIT 0` and
  `SELECT abs(o.b - 9223372036854775807 - 2) FROM o, o AS p LIMIT 0`.
- `SELECT (SELECT M FROM o LIMIT 0)` gives NULL, and `SELECT EXISTS(SELECT COUNT(L) LIMIT 0)`
  and `SELECT EXISTS(SELECT 1 FROM o WHERE M LIMIT 0)` give 0. After
  `INSERT INTO c SELECT M FROM o LIMIT 0`, `c` has no row.
- The offset is not computed: `SELECT b FROM o LIMIT 0 OFFSET NULL`, `LIMIT 0 OFFSET 1.5`,
  `LIMIT NULL, 0`, `LIMIT 1.5, 0`, `LIMIT 0.0 OFFSET NULL`, `LIMIT 1 - 1 OFFSET NULL`,
  `LIMIT 0 OFFSET L` and `SELECT 1 LIMIT 0 OFFSET NULL` give no row. The count is computed:
  `SELECT b FROM o LIMIT 0, NULL` gives "datatype mismatch". So `Limit::cut` computes the
  count first.
- With rows that are equal in the term: `SELECT a, b FROM o ORDER BY a LIMIT 0 OFFSET 1`,
  `ORDER BY a LIMIT 0` and `ORDER BY a LIMIT 1, 0` give no row.
- An error that SQLite finds before it runs is still an error: `SELECT nosuch FROM o LIMIT
  0` gives "no such column", `SELECT abs(1, 2) FROM o LIMIT 0` gives "wrong number of
  arguments", `SELECT (SELECT 1, 2) FROM o LIMIT 0` gives "sub-select returns 2 columns", and
  `SELECT a FROM o ORDER BY 5 LIMIT 0` gives "1st ORDER BY term out of range".

The rows that an offset removes, measured for the review of ticket #154:
- With no sort, SQLite does not compute their items: `SELECT M FROM o LIMIT 2 OFFSET 1` and
  `LIMIT 1, 2` give `9223372036854775807, 9223372036854775806`, `LIMIT -1 OFFSET 5` gives
  `9223372036854775803, 9223372036854775802`, and `LIMIT 2 OFFSET 7` gives no row.
  `SELECT (SELECT M FROM o LIMIT 1 OFFSET 1)` gives `9223372036854775807`, and after
  `INSERT INTO c SELECT M FROM o LIMIT 1 OFFSET 1`, `c` has that one row.
- These parts are computed for each row, and each one gives "integer overflow":
  `SELECT M FROM o ORDER BY b LIMIT 2 OFFSET 1`, `SELECT DISTINCT M FROM o LIMIT 2 OFFSET 1`,
  `SELECT b FROM o WHERE M > 0 LIMIT 2 OFFSET 1` and `SELECT COUNT(M) FROM o LIMIT 1 OFFSET 1`.
- With no `FROM`: `SELECT L LIMIT 1 OFFSET 1` and `SELECT L, COUNT(*) LIMIT 1 OFFSET 1` give
  no row, and `SELECT EXISTS(SELECT L LIMIT 1 OFFSET 1)` gives 0.
  `SELECT COUNT(L) LIMIT 1 OFFSET 1` and `SELECT COUNT(*) HAVING L LIMIT 1 OFFSET 1` give
  "integer overflow". So the items are not computed, and the argument of an aggregate
  function and the `HAVING` are.
`Plan::run` follows it for one table in a sure order with no sort, no group and no
`DISTINCT`, and `Plan::without_from` for a `SELECT` with no `FROM`. In each other `SELECT`
the engine computes the items of each row. No measurement above shows that SQLite does not,
except for the groups, which are not measured: an error there is an error, never a guess.
Ticket #205 measured a primary key, two tables and the groups: the section `same_order`,
part "The rows that an offset removes", has the measurements and the rule of today.

A real number at the end of the integers, measured for the review of ticket #154:
- `SELECT b FROM o LIMIT -9223372036854775808.0`, `LIMIT 1 OFFSET -9223372036854775808.0`,
  `LIMIT 9223372036854775808.0`, `LIMIT -1e19` and `LIMIT 1e19` give "datatype mismatch".
  So do `LIMIT CAST(-9223372036854775807 - 1 AS REAL)`, `LIMIT CAST(9223372036854775807 AS
  REAL)`, and the two as an offset after `LIMIT 1`: the two values are the negative of 2 to
  the power 63, and 2 to the power 63.
- The next real numbers are integers: `LIMIT -9223372036854774784.0`,
  `LIMIT 9223372036854774784.0`, `LIMIT CAST(-9223372036854774784 AS REAL)` and
  `LIMIT CAST(9223372036854774784 AS REAL)` give the seven rows. As an offset after
  `LIMIT 1`, the negative ones give `1` and the positive ones give no row.
- A real literal with more than 15 digits is an error of the lexer here (section
  `real_literal`), so the tests have the forms with `CAST`.
- The integer itself works: `LIMIT -9223372036854775807 - 1` gives the seven rows, and
  `LIMIT 1 OFFSET -9223372036854775807 - 1` gives `1`.

Measured again for ticket #205, on 30 Nov 2026, because the review of pull request 204 read
the error at the smallest integer as a fault of the engine. It is the answer of SQLite:
- `SELECT b FROM o LIMIT -9223372036854775808.0`, `LIMIT CAST(-9223372036854775807 - 1 AS
  REAL)`, `LIMIT 9223372036854775807.0` and `LIMIT CAST(9223372036854775807 AS REAL)` give
  "datatype mismatch", and so does each of the four as an offset after `LIMIT 1`.
- `SELECT typeof(CAST(-9223372036854775807 - 1 AS REAL)), CAST(-9223372036854775807 - 1 AS
  REAL) = -9223372036854775807 - 1, CAST(CAST(-9223372036854775807 - 1 AS REAL) AS INTEGER)`
  gives `('real', 1, -9223372036854775808)`: the real number is equal to the smallest
  integer, and a `LIMIT` still does not take it.
- `LIMIT -9223372036854775807 - 1` and `LIMIT 9223372036854775807` give the seven rows,
  `LIMIT 1 OFFSET -9223372036854775807 - 1` gives `1`, and `LIMIT 1 OFFSET
  9223372036854775807` gives no row.
- `LIMIT CAST(-9223372036854774784 AS REAL)` and `LIMIT CAST(9223372036854774784 AS REAL)`
  give the seven rows. As an offset after `LIMIT 1`, the first gives `1` and the second no row.
- `LIMIT -1.0` gives the seven rows, `LIMIT 2 OFFSET -1.0` gives `1, 2`, and
  `LIMIT 0 OFFSET CAST(-9223372036854775807 - 1 AS REAL)` gives no row.
So `Limit::cut` did not change.

The next part is the text of ticket #154. Ticket #205 changed the rule: the section
`same_order`, part "The limit of result rows", has it.

The limit of result rows of `Database::set_result_row_limit` is a limit of this engine, and
no measurement of SQLite is behind it. Since ticket #154 it counts the rows after the cut:
`Plan::run` checks it after `Cut::apply`. With a `LIMIT`, `emit` does not stop at the first
row above that limit, so the rows before the cut are bound by the limit of row combinations.
With no `ORDER BY` and a sure order, `Plan::run` stops at the last row of the cut. The test
`result_row_limit_counts_the_rows_after_limit_and_offset` holds the rule.

## Parser::limit

In `src/select/limit.rs`. Ticket #154. Measured on SQLite 3.46.1 with `yt sqlite`, on the
tables of the section `mod limit`.

`LIMIT <expr> [(OFFSET | ,) <expr>]` is the last part of a `SELECT`. With a `,` the first
expression is the offset: the section `mod limit` has `LIMIT 3, 2`.

A name in the two expressions is no column:
- `SELECT b FROM o LIMIT a`, `SELECT b FROM o LIMIT 2 OFFSET b`, `SELECT b FROM o LIMIT o.a`
  and `SELECT b AS x FROM o LIMIT x` give "no such column", with the name.
- In a subquery, a column of the outer query too: `SELECT b, (SELECT a FROM emp LIMIT o.b)
  FROM o` and `SELECT b, (SELECT x.b FROM o AS x ORDER BY 1 LIMIT 1 OFFSET o.b) FROM o` give
  "no such column: o.b".
The parser reads the two expressions with no table of the `FROM` and of the outer query, so
each of these is the error "unsupported syntax" at the name here, as a name in a `SELECT`
without `FROM` is. After the `LIMIT` a name is a column again:
`SELECT b, (SELECT 5 LIMIT 1) + a FROM o WHERE b = 1` gives `(1, 7)`.
- `SELECT b FROM o LIMIT COUNT(*)` gives "misuse of aggregate function COUNT()". Here it is
  the error of `Rules::aggregate` for a place with no aggregate function.
- A subquery works: `SELECT b FROM o LIMIT (SELECT 2)` gives `1, 2`.

Errors of the syntax in SQLite, and errors here: `SELECT b FROM o LIMIT`,
`SELECT b FROM o LIMIT 1 OFFSET`, `SELECT b FROM o LIMIT 1,`,
`SELECT b FROM o LIMIT 1, 2 OFFSET 3`, `SELECT b FROM o LIMIT 1 OFFSET 2, 3`,
`SELECT b FROM o OFFSET 1`, `SELECT b FROM o LIMIT 1 LIMIT 1`,
`SELECT b FROM o LIMIT 1 ORDER BY 1` and `SELECT b FROM o LIMIT 1 2`.

## same_order

In `src/select/tables.rs`, with `key_order`, `Rows` and `Plan::run`, and `Cut::apply` in
`src/select/limit.rs`. Ticket #205. Measured on SQLite 3.46.1 with `yt sqlite`, on
30 Nov 2026. This run had no network, and no document of SQLite promises one of these
orders: each rule below is from the measurements and is true for SQLite 3.46.1 only.

The question: which rows does a `LIMIT` with an `OFFSET` give, in the forms where SQL does
not promise the order of the rows? `same_order` is true when the engine reads the row
combinations in the order of SQLite. Then the rows before the cut are the rows of SQLite.

### The generated tables

One file made 256 rounds in one database. `yt sqlite` runs one statement for each line and
has no loop, so each round is the same 12 lines, and views make the tables and the checks
from a seed `s` that goes from 1 to 256:

- `CREATE TABLE cnt(x INTEGER)` with the rows 1 to 12, and `CREATE TABLE seed(s INTEGER)`
  with one row.
- `CREATE VIEW k AS SELECT s, 1 + s % 5 AS l, (s / 5) % 4 AS o, (s * 7) % 13 AS n FROM seed`:
  the count `l` of the `LIMIT` (1 to 5), its offset `o` (0 to 3), and the number of rows `n`
  of each table (0 to 12).
- `gt`, the rows of the table `t(a INTEGER, b INTEGER, c INTEGER)` with no primary key:
  `SELECT CASE WHEN (x * s + x) % 7 = 0 THEN NULL WHEN (x + s) % 9 = 0 THEN 1.5 ELSE (x * x +
  s * x + s) % 4 END AS a, (x * 5 + s * 3 + x * s) % 3 AS b, (x * 11 + s) % 5 AS c FROM cnt, k
  WHERE x <= n ORDER BY x`. The values are few, so many rows are equal in a column.
- `gp`, the rows of `p(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)`:
  `SELECT (x * 37 + s * 13) % 23 - 5 AS id, CASE WHEN (x + s) % 8 = 0 THEN NULL ELSE (x * x +
  s) % 4 END AS v, (x * 3 + s * x) % 5 AS w FROM cnt, k WHERE x <= n ORDER BY x`. The keys
  are not in the order of the inserts.
- `gx`, the rows of `x(a INTEGER, b INTEGER, c INTEGER)`, which gets an index:
  `SELECT CASE WHEN (x * s + 2 * x) % 7 = 0 THEN NULL ELSE (x * x + s * x + 2 * s) % 4 END AS
  a, (x * 4 + s + x * s) % 3 AS b, (x * 9 + s) % 5 AS c FROM cnt, k WHERE x <= n ORDER BY x`.
- One round: `DROP TABLE t`, `CREATE TABLE t(a INTEGER, b INTEGER, c INTEGER)`,
  `INSERT INTO t SELECT a, b, c FROM gt`, the same three lines for `p` and for `x`,
  `CREATE INDEX xi ON x(...)`, `INSERT INTO r SELECT * FROM m`, and
  `UPDATE seed SET s = s + 1`. The index is on `(a, b)`, `(c)`, `(b, a)` and `(a)` for `s % 4`
  of 1, 2, 3 and 0, so each index is on 64 tables.
- The view `m` has one row for each shape below, and `r(s, shape, got, want, alt)` keeps
  them. `got` is the rows of the statement of the shape as one text:
  `(SELECT group_concat(quote(c1) || ',' || quote(c2), ' ') FROM (<statement> LIMIT (SELECT l
  FROM k) OFFSET (SELECT o FROM k)))`, with `c1`, `c2` as aliases of its result columns.
  `want` is the same text for the statement with an `ORDER BY` that states the rule, and
  `alt` for one with another order. A table with no primary key has the hidden column
  `rowid` in SQLite, which grows with each insert: `ORDER BY rowid` is the order of the
  inserts. The engine has no `rowid`.
- The last lines count: `SELECT shape, count(*), sum(got IS want), sum(got IS alt),
  sum(got IS NULL) FROM r GROUP BY shape`.

The statement of a shape is inside a subquery in `got`. Its `LIMIT` stops SQLite from
merging it into the query around it, and the literal tables below give the same rows with no
subquery. The file ran with no error line: 3,096 lines, 16,896 rows in `r`, 256 values of
`s`. A second file with the same tables `t` and `p` ran 23 more shapes on 256 tables.

In the tables below, "rule" is the number of the 256 tables where `got` is `want`, "other" is
the number where it is `alt`, and "no row" is the number where the cut gives no row, which is
equal to each order.

### One table with an INTEGER PRIMARY KEY and no ORDER BY

The rule: the rows come in the order of the key. `want` has `ORDER BY id`, and `alt` is the
order of the inserts, which is the order of `gp`.

| Statement | rule | other | no row |
|---|---|---|---|
| `SELECT id, v FROM p` | 256 | 64 | 49 |
| `SELECT id, w FROM p WHERE v > 1` | 256 | | 130 |
| `SELECT id, v FROM p WHERE id > 3` | 256 | | 73 |
| `SELECT id, v FROM p WHERE id IN (SELECT id + 0 FROM p WHERE w > 1)` | 256 | | 105 |
| `SELECT id, v FROM p WHERE id = (SELECT max(id) FROM p) OR id = (SELECT min(id) FROM p) OR id = 5` | 256 | | 126 |
| `SELECT v, w FROM p` | 256 | 75 | 49 |
| `SELECT id, w FROM p WHERE id BETWEEN 0 AND 12` | 256 | | 80 |
| `SELECT id, v FROM p WHERE id < 10 AND w <> 2` | 256 | | 87 |
| `SELECT id, v FROM p WHERE id IN (9, 2, 14, -3, 6, 0, 11)` | 256 | | 138 |

On `CREATE TABLE q(id INTEGER PRIMARY KEY, v INTEGER)` with the inserts `(5, 1)`, `(2, 2)`,
`(9, 1)`, `(-3, NULL)`, `(7, 2)`, `(0, 3)`, with no subquery around the statement:
- `SELECT * FROM q LIMIT 2` gives `(-3, NULL)`, `(0, 3)`, `SELECT id FROM q LIMIT 3 OFFSET 2`
  gives `2, 5, 7`, and `SELECT id FROM q LIMIT -1 OFFSET 4` gives `7, 9`.
- `SELECT v FROM q WHERE v > 1 LIMIT 2` gives `3, 2`, `SELECT id, v FROM q WHERE id > 0 LIMIT 2
  OFFSET 1` gives `(5, 1)`, `(7, 2)`, `SELECT id FROM q WHERE id IN (9, 2, 7) LIMIT 2` gives
  `2, 7`, and `SELECT id FROM q WHERE id = 9 OR id = 2 OR id = 5 LIMIT 2` gives `2, 5`.
- `SELECT id FROM q WHERE id IN (SELECT id + 0 FROM q WHERE v > 1) LIMIT 2` gives `0, 2`,
  `SELECT id FROM q WHERE v IN (SELECT v FROM q) LIMIT 3` gives `0, 2, 5`, and
  `SELECT (SELECT id FROM q LIMIT 1), (SELECT v FROM q LIMIT 1 OFFSET 3)` gives `(-3, 1)`.
- The tables of the ticket, `t(a INTEGER, b INTEGER)` with `(1, 10)`, `(1, 20)`, `(2, 5)`,
  `(3, NULL)` and `p(id INTEGER PRIMARY KEY, v INTEGER)` with `(1, 7)`, `(2, 8)`, `(3, 9)`:
  `SELECT * FROM p LIMIT 2` gives `(1, 7)`, `(2, 8)`.

Here: with a `LIMIT`, `Plan::run` reads such a table in the order of `key_order`. With no
`LIMIT` it reads it in the order of the inserts, as before the ticket, and the rule of the
section `first` for a subquery with no `LIMIT` did not change. Ticket #209 changed this: a
statement with no `LIMIT` and no group gives its rows in the order of the key too, section
`mod scan`.

The second review of the pull request found that a correlated subquery runs its plan once for
each row of the query around it, and that `Plan::run` sorted each table with a key again in
each run. Measured with `yt sqlite` on SQLite 3.46.1, file `.yt/cs.sql`, its first line
`strftime` at 2026-11-30 18:15:56 UTC, before the code, on
`p(id INTEGER PRIMARY KEY, v INTEGER)` with the inserts `(3, 9)`, `(1, 7)`, `(2, 8)`,
`(-4, 5)`:
- `SELECT (SELECT i.v + o.v FROM p AS i LIMIT 1) FROM p AS o` gives `10, 12, 13, 14`.
- `SELECT (SELECT i.id FROM p AS i WHERE i.id > o.id LIMIT 1 OFFSET 1) FROM p AS o` gives
  `2, 3, NULL, NULL`.
- `SELECT o.id, (SELECT i.v * 10 + o.v FROM p AS i LIMIT 1 OFFSET 2) FROM p AS o` gives
  `(-4, 85)`, `(1, 87)`, `(2, 88)`, `(3, 89)`.
- `SELECT o.id FROM p AS o WHERE EXISTS (SELECT 1 FROM p AS i WHERE i.id < o.id LIMIT 1
  OFFSET 1)` gives `2, 3`.

The outer query has no `LIMIT`, so the engine reads `o` in the order of the inserts, the rule
above, and gives these rows in another order. File `.yt/cs2.sql`, its first line at
2026-11-30 18:20:39 UTC, has the four statements with `ORDER BY o.id` at the end of the outer
query, and SQLite gives the same rows in the same order.

Each run of the subquery reads the inner table in the order of the key, the rule above. The
tables do not change while a statement runs, so `Plan::key_orders` makes the order of the key
in the first run with a `LIMIT` and keeps it in the plan, and each other run reads it. The
test `plan_makes_the_order_of_the_key_one_time_for_each_run_of_a_subquery` holds the rows
above and that the second call gives the same list. The code is in the commit of the branch
`limit-part-2-the-205` whose parent is commit 1a0a862.

### GROUP BY with no ORDER BY

The rule: the groups come in the order of the terms, each term ascending with NULL first.
`want` has an `ORDER BY` with the terms of the `GROUP BY`. `alt` is the order of the first
row of each group, which was the order of the engine.

| Statement | rule | other | no row |
|---|---|---|---|
| `SELECT a, count(*) FROM t GROUP BY a` | 256 | 123 | 96 |
| `SELECT a, b, sum(c) FROM t GROUP BY a, b` | 256 | 86 | 65 |
| `SELECT a, b FROM t GROUP BY b, a`, with `ORDER BY b, a` (`alt`: `a, b`) | 256 | 160 | 65 |
| `SELECT a + b, count(*) FROM t GROUP BY a + b` | 256 | 104 | 83 |
| `SELECT a, max(b) FROM t WHERE c > 0 GROUP BY a HAVING count(*) > 1` | 256 | | 182 |
| `SELECT v, count(*) FROM p GROUP BY v` | 256 | 128 | 102 |
| `SELECT id, max(v) FROM p GROUP BY id` | 256 | | 49 |
| `SELECT t.a, p.v, count(*) FROM t, p GROUP BY t.a, p.v` | 256 | | 45 |
| `SELECT count(*), sum(b) FROM t GROUP BY a` | 256 | 135 | 96 |
| `SELECT DISTINCT count(*) FROM t GROUP BY a`: the first one of two equal rows, in the order of `a` | 256 | 216 | 133 |

On `CREATE TABLE g(a INTEGER, b INTEGER, c INTEGER)` with the inserts `(2, 1, 5)`,
`(NULL, 2, 1)`, `(1, 1, 7)`, `(2, 2, 2)`, `(1.5, 1, 3)`, `(1, 2, 4)`, `(NULL, 1, 6)`,
`(3, 1, 8)`, and on `q` and the table `t` of the ticket:
- `SELECT a FROM t GROUP BY a LIMIT 1` gives `1`, `SELECT a FROM g GROUP BY a LIMIT 2` gives
  `NULL, 1`, and `SELECT a, count(*) FROM g GROUP BY a LIMIT 2 OFFSET 2` gives `(1.5, 1)`,
  `(2, 2)`.
- `SELECT a, b, sum(c) FROM g GROUP BY a, b LIMIT 3 OFFSET 1` gives `(NULL, 2, 1)`,
  `(1, 1, 7)`, `(1, 2, 4)`, and `SELECT b, a FROM g GROUP BY b, a LIMIT 4` gives `(1, NULL)`,
  `(1, 1)`, `(1, 1.5)`, `(1, 2)`.
- `SELECT a + b, count(*) FROM g GROUP BY a + b LIMIT 2` gives `(NULL, 2)`, `(2, 1)`, and
  `SELECT a, max(c) FROM g WHERE c > 1 GROUP BY a HAVING count(*) > 1 LIMIT 1` gives `(1, 7)`.
- `SELECT v, count(*) FROM q GROUP BY v LIMIT 2` gives `(NULL, 1)`, `(1, 2)`, and
  `SELECT g.b, q.v, count(*) FROM g, q GROUP BY g.b, q.v LIMIT 3` gives `(1, NULL, 5)`,
  `(1, 1, 10)`, `(1, 2, 10)`.
- `SELECT DISTINCT count(*) FROM g GROUP BY a LIMIT 2` gives `2, 1`, and
  `SELECT count(*) FROM g GROUP BY a LIMIT 3 OFFSET 1` gives `2, 1, 2`.
- With `DISTINCT` in an aggregate function: `SELECT a, count(DISTINCT b) FROM g GROUP BY a
  LIMIT 3` gives `(NULL, 2)`, `(1, 2)`, `(1.5, 1)`.
- On the table `o` of the section `mod limit`: `SELECT a FROM o GROUP BY a LIMIT 2` gives
  `NULL, 1` and `LIMIT 5` gives `NULL, 1, 1.5, 2, 3`.

Here: with a `LIMIT`, `Groups::rows` sorts the groups by `Grouping::directions` when
`same_order` is true. With no `LIMIT` the groups stay in the order of the engine.

### ORDER BY with equal sort keys at the cut

The rule: two rows that are equal in each term keep the order in which SQLite read them. So
the sort is the sort by the terms and then by the order of the rows before it. `want` adds
that order to the `ORDER BY`, and `alt` adds it the other way round.

| Statement | Added to the `ORDER BY` in `want` | rule | other | no row |
|---|---|---|---|---|
| `SELECT a, b FROM t ORDER BY a` | `rowid` | 256 | 143 | 49 |
| `SELECT a, b FROM t ORDER BY a DESC` | `rowid` | 256 | 142 | 49 |
| `SELECT b, c FROM t ORDER BY a, b DESC` | `rowid` | 256 | 133 | 49 |
| `SELECT b, c FROM t WHERE c > 0 ORDER BY a NULLS LAST` | `rowid` | 256 | 99 | 59 |
| `SELECT id, v FROM p ORDER BY v` | `id` | 256 | 83 | 49 |
| `SELECT id, v FROM p ORDER BY v DESC, w` | `id` | 256 | 203 | 49 |
| `SELECT a, b FROM t ORDER BY a + b` | `rowid` | 256 | 198 | 49 |
| `SELECT DISTINCT a, b FROM t ORDER BY a` | `min(rowid)` of the equal rows | 256 | 157 | 65 |
| `SELECT DISTINCT a, b FROM t ORDER BY b DESC` | `min(rowid)` | 256 | 136 | 65 |
| `SELECT DISTINCT v, w FROM p ORDER BY w` | `min(id)` | 256 | 152 | 60 |
| `SELECT t.a, p.id FROM t, p ORDER BY t.a` | `t.rowid, p.id` | 256 | 171 | 34 |
| `SELECT t.a, p.id FROM t, p ORDER BY p.id` | `t.rowid` | 256 | 105 | 34 |
| `SELECT t.a, p.id FROM t, p ORDER BY p.id DESC` | `t.rowid` | 256 | 105 | 34 |
| `SELECT t.a, t.c, p.id FROM p, t ORDER BY t.b, p.v` | `p.id, t.rowid` | 256 | 165 | 34 |
| `SELECT p.id, u.id FROM p, p AS u ORDER BY u.id` | `p.id` | 256 | 42 | 34 |
| `SELECT p.id, u.id FROM p, p AS u ORDER BY u.v` | `p.id, u.id` | 256 | 196 | 34 |
| `SELECT t.a, t.b, u.c FROM t, t AS u ORDER BY u.a` | `t.rowid, u.rowid` | 256 | 171 | 34 |

With a `GROUP BY`, the groups before the sort are in the order of the section
`Grouping::directions`, which has those shapes.

On `g`, `q` and `t`:
- `SELECT a, b FROM t ORDER BY a LIMIT 1` gives `(1, 10)`, `SELECT a, b FROM g ORDER BY a
  LIMIT 1` gives `(NULL, 2)`, and `SELECT a, c FROM g ORDER BY a DESC LIMIT 2 OFFSET 1` gives
  `(2, 5)`, `(2, 2)`.
- `SELECT c FROM g ORDER BY b LIMIT 3` gives `5, 7, 3`, `SELECT c FROM g ORDER BY b DESC, a
  LIMIT 2 OFFSET 1` gives `4, 2`, and `SELECT c FROM g WHERE c > 1 ORDER BY a NULLS LAST LIMIT
  3` gives `7, 4, 3`.
- `SELECT id, v FROM q ORDER BY v LIMIT 2 OFFSET 1` gives `(5, 1)`, `(9, 1)`.
- `SELECT DISTINCT a, b FROM g ORDER BY b LIMIT 3` gives `(2, 1)`, `(1, 1)`, `(1.5, 1)`.
- `SELECT g.c, q.id FROM g, q ORDER BY g.b LIMIT 3` gives `(5, -3)`, `(5, 0)`, `(5, 2)`, and
  `SELECT g.c, q.id FROM g, q ORDER BY q.v DESC LIMIT 3 OFFSET 1` gives `(1, 0)`, `(7, 0)`,
  `(2, 0)`.
- On `o`: `SELECT a, b FROM o ORDER BY a LIMIT 1` gives `(NULL, 2)`, `ORDER BY a DESC LIMIT 2`
  gives `(3, 5)`, `(2, 1)`, `ORDER BY a LIMIT 5` gives `(NULL, 2)`, `(NULL, 6)`, `(1, 4)`,
  `(1.5, 3)`, `(2, 1)`, and `SELECT b FROM o ORDER BY a LIMIT 1` gives `2`.
- An integer and a real number that are equal in the term: on the table `e` of the section
  `Groups`, `SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z FROM e ORDER BY z
  LIMIT 3` gives `1, 1.0, 2.0`, the order of the rows.

Here: `Cut::apply` cuts with no check when `ordered` is true, and `Top` and `sort` in
`src/select/order.rs` keep the order of equal rows. Each measurement has a `LIMIT`. The rule
of the section `first` for a subquery with no `LIMIT` did not change.

### Two tables with no ORDER BY

The rule with no `WHERE`: the first table of the `FROM` is the outer loop, and each table is
in its own order, the inserts or the key. `want` has that order, and `alt` has the tables
the other way round.

| Statement | Order of `want` | rule | other | no row |
|---|---|---|---|---|
| `SELECT t.a, t.b, u.c FROM t, t AS u` | `t.rowid, u.rowid` | 256 | 55 | 34 |
| `SELECT t.a, t.b, p.id FROM t, p` | `t.rowid, p.id` | 256 | 55 | 34 |
| `SELECT t.a, t.b, p.id FROM p, t` | `p.id, t.rowid` | 256 | 55 | 34 |
| `SELECT p.id, u.id FROM p, p AS u` | `p.id, u.id` | 256 | 55 | 34 |
| `SELECT t.a, t.b, p.id FROM t CROSS JOIN p` | `t.rowid, p.id` | 256 | 55 | 34 |
| `SELECT t.a, t.b FROM t, p` | `t.rowid, p.id` | 256 | 77 | 34 |
| `SELECT t.a, p.id, u.b FROM t, p, t AS u` | `t.rowid, p.id, u.rowid` | 256 | 75 | 34 |
| `SELECT DISTINCT t.a, p.v FROM t, p`: the first one of two equal rows | `t.rowid, p.id` | 256 | 61 | 45 |

With a `WHERE` there is no one rule: SQLite picks the outer loop by the `WHERE`.

| Statement | Order of `want` | rule | other | no row |
|---|---|---|---|---|
| `SELECT t.a, t.b, p.id FROM t, p WHERE t.a > 1` | `t.rowid, p.id` | 256 | 130 | 91 |
| `SELECT t.a, t.b, p.id FROM t, p WHERE p.v > 1` | `t.rowid, p.id` | 118 | 256 | 102 |
| `SELECT t.a, t.b, p.id FROM t, p WHERE t.a = p.v` | `t.rowid, p.id` | 256 | 115 | 95 |
| `SELECT t.a, t.b, p.id FROM p, t WHERE t.a = p.v` | `p.id, t.rowid` | 182 | 110 | 95 |
| `SELECT p.id, u.id FROM p, p AS u WHERE u.id > p.id` | `p.id, u.id` | 256 | 106 | 59 |
| `SELECT p.id, u.id FROM p, p AS u WHERE p.id > u.id` | `p.id, u.id` | 256 | 106 | 59 |
| `SELECT t.a, t.b, p.id FROM t, p WHERE p.id = t.c` | `t.rowid, p.id` | 256 | 173 | 136 |
| `SELECT t.a, t.b, p.id FROM p, t WHERE p.id = t.c` | `p.id, t.rowid` | 173 | 256 | 136 |

In the second and the last line the second table of the `FROM` is the outer loop, and the
fourth line is neither of the two orders. On `g` and `q`:
`SELECT g.c, q.id FROM g, q WHERE q.v > 1 LIMIT 3` gives `(5, 0)`, `(1, 0)`, `(7, 0)`, and
`SELECT g.c, q.id FROM g, q WHERE g.b = 1 LIMIT 3` gives `(3, -3)`, `(5, -3)`, `(6, -3)`,
which is not the order of the inserts of `g`. So two or more tables with a `WHERE` stay the
error of the section `mod limit`.

With no `WHERE`, on `g`, `q`, `t` and `p`:
- `SELECT t.a FROM t, p LIMIT 1` gives `1`, `SELECT g.c, q.id FROM g, q LIMIT 3` gives
  `(5, -3)`, `(5, 0)`, `(5, 2)`, and `SELECT g.c, q.id FROM q, g LIMIT 3 OFFSET 7` gives
  `(8, -3)`, `(5, 0)`, `(1, 0)`.
- `SELECT g.c, h.c FROM g, g AS h LIMIT 2 OFFSET 8` gives `(1, 5)`, `(1, 1)`, and
  `SELECT q.id, r.id FROM q, q AS r LIMIT 3 OFFSET 5` gives `(-3, 9)`, `(0, -3)`, `(0, 0)`.
- `SELECT g.c FROM g CROSS JOIN q LIMIT 2 OFFSET 5` gives `5, 1`, `SELECT g.c, q.id, h.c FROM
  g, q, g AS h LIMIT 3 OFFSET 47` gives `(5, 9, 8)`, `(1, -3, 5)`, `(1, -3, 1)`, and
  `SELECT g.c FROM g, q LIMIT 1` gives `5`.
- On `o`: `SELECT o.b FROM o, o AS p LIMIT 1` gives `1`.

### DISTINCT with no ORDER BY

The rule: the first one of two equal rows stays, in the order in which SQLite reads the
rows. `want` is `GROUP BY` on the result columns with `ORDER BY min(rowid)`, or `min(id)`
for `p`, and `alt` is the order of the values.

| Statement | rule | other | no row |
|---|---|---|---|
| `SELECT DISTINCT a FROM t` | 256 | 123 | 96 |
| `SELECT DISTINCT a, b FROM t` | 256 | 86 | 65 |
| `SELECT DISTINCT b, c FROM t WHERE c > 0` | 256 | 101 | 59 |
| `SELECT DISTINCT v FROM p` | 256 | 128 | 102 |
| `SELECT DISTINCT a + b FROM t` | 256 | 104 | 83 |
| `SELECT DISTINCT t.a, p.v FROM t, p` | 256 | 61 | 45 |
| `SELECT DISTINCT id, v FROM p`, with `ORDER BY id` | 256 | | 49 |

On `g` and `q`:
- `SELECT DISTINCT a FROM g LIMIT 3` gives `2, NULL, 1`, `SELECT DISTINCT a, b FROM g LIMIT 2
  OFFSET 2` gives `(1, 1)`, `(2, 2)`, and `SELECT DISTINCT b FROM g WHERE c > 1 LIMIT 1 OFFSET
  1` gives `2`.
- `SELECT DISTINCT v FROM q LIMIT 2` gives `NULL, 3`, `SELECT DISTINCT a + b FROM g LIMIT 3`
  gives `3, NULL, 2`, `SELECT DISTINCT g.b, q.v FROM g, q LIMIT 4` gives `(1, NULL)`,
  `(1, 3)`, `(1, 2)`, `(1, 1)`, and `SELECT DISTINCT id FROM q LIMIT 2` gives `-3, 0`.
- An integer and a real number that are equal: on `e`, `SELECT DISTINCT CASE WHEN f = 1 THEN k
  ELSE CAST(k AS REAL) END AS z FROM e LIMIT 4` gives `1, 2.0, 3.0, 4`, the first rows.

### One table with an index and no ORDER BY

There is no one rule: SQLite reads the index in place of the table for some statements.
These tables have no `INTEGER PRIMARY KEY`, and their forms stay the error. Ticket #209
measured the rule for a table with such a key and one index of one number column: section
`mod scan`. `want` is the order of the inserts, `ORDER BY rowid`, and `alt` is the order of the index:
its columns and then `rowid`. Each cell is "rule / other" of the 64 tables with that index.

| Statement | index `(a)` | `(a, b)` | `(c)` | `(b, a)` |
|---|---|---|---|---|
| `SELECT a FROM x` | 21 / 64 | 38 / 64 | 64 / 36 | 28 / 64 |
| `SELECT a, b FROM x` | 64 / 20 | 28 / 64 | 64 / 27 | 23 / 64 |
| `SELECT c FROM x` | 64 / 20 | 64 / 26 | 20 / 64 | 64 / 22 |
| `SELECT a, b, c FROM x WHERE a > 1` | no row | 53 / 64 | 64 / 38 | 64 / 54 |
| `SELECT b, c FROM x WHERE a = 2` | no row | 53 / 64 | no row | 64 / 54 |
| `SELECT a, c FROM x WHERE b = 1` | 64 / 48 | 64 / 50 | 64 / 52 | 57 / 64 |
| `SELECT b FROM x WHERE c > 2` | 64 / 47 | 64 / 44 | 44 / 64 | 64 / 48 |
| `SELECT DISTINCT a FROM x` (`want`: the first of two equal rows, `alt`: `ORDER BY a`) | 30 / 64 | 44 / 64 | 64 / 34 | 45 / 53 |
| `SELECT a, b, count(*) FROM x GROUP BY a, b` (`want`: `a, b`, `alt`: `b, a`) | 64 / 35 | 64 / 38 | 64 / 36 | 39 / 64 |
| `SELECT a, count(*) FROM x GROUP BY a` (`want`: `a`) | 64 / 30 | 64 / 44 | 64 / 34 | 64 / 41 |
| `SELECT a, b FROM x ORDER BY a` (`want`: `a, rowid`, `alt`: `a, b, rowid`) | 64 / 37 | 40 / 64 | 64 / 38 | 39 / 64 |

"no row": the cut gave no row on each of the 64 tables of that cell, because the generated
column `a` has no such value in those rounds.
In these measurements the order is the order of the index when the index has each column
that the statement reads, or when its first column is in the `WHERE`, and the order of the
table if not: the planner of SQLite picks it. One table shows both: on `CREATE TABLE xx(a INTEGER, b INTEGER)` with
`CREATE INDEX xxa ON xx(a)` and the inserts `(3, 1)`, `(1, 2)`, `(2, 3)`, `(1, 4)`,
`SELECT a FROM xx LIMIT 2` gives `1, 1` and `SELECT a, b FROM xx LIMIT 2` gives `(3, 1)`,
`(1, 2)`. `SELECT a, b FROM xx WHERE a > 1 LIMIT 1` gives `(2, 3)`, `SELECT a, b FROM xx
WHERE b > 1 LIMIT 1` gives `(1, 2)`, `SELECT b FROM xx ORDER BY a LIMIT 1` gives `2`, and
`SELECT a, count(*) FROM xx GROUP BY a LIMIT 1` gives `(1, 2)`.
The engine does not copy the planner, so a table with an index stays the error of the
section `mod limit` in each form, also in the forms that follow one order above.

### The rows that an offset removes

Measured on `CREATE TABLE m(id INTEGER PRIMARY KEY, b INTEGER)` with the inserts `(3, 3)`,
`(1, 1)`, `(2, 2)`, and on `o`. `M` is `abs(b - 9223372036854775807 - 2)`, which is "integer
overflow" for the row with `b = 1`, the first row that SQLite reads: `SELECT M FROM m LIMIT 1`
gives that error.
- A primary key: `SELECT M FROM m LIMIT 2 OFFSET 1` and `SELECT M FROM m WHERE id > 0 LIMIT 2
  OFFSET 1` give `9223372036854775807, 9223372036854775806`.
- Two tables: `SELECT abs(m.b - 9223372036854775807 - 2) FROM m, m AS n LIMIT 2 OFFSET 3` gives
  `9223372036854775807` two times, with `OFFSET 2` it gives "integer overflow", and
  `SELECT abs(n.b - 9223372036854775807 - 2) FROM m, m AS n LIMIT 2 OFFSET 1` gives
  `9223372036854775807, 9223372036854775806`.
- The groups of a `GROUP BY`: `SELECT M FROM m GROUP BY b LIMIT 2 OFFSET 1`,
  `SELECT M, count(*) FROM m GROUP BY b LIMIT 2 OFFSET 1` and `SELECT M FROM o GROUP BY b LIMIT
  2 OFFSET 1` give the two rows, and `SELECT M FROM o GROUP BY b LIMIT 1` gives the error.
- Computed for each row or group, and "integer overflow": `SELECT b FROM m GROUP BY b HAVING
  M > 0 LIMIT 2 OFFSET 1`, `SELECT sum(M) FROM o GROUP BY b LIMIT 2 OFFSET 1`,
  `SELECT M FROM m GROUP BY b ORDER BY count(*), b LIMIT 2 OFFSET 1`,
  `SELECT DISTINCT M FROM m LIMIT 2 OFFSET 1`, `SELECT M FROM m ORDER BY b LIMIT 2 OFFSET 1` and
  `SELECT DISTINCT abs(m.b - 9223372036854775807 - 2) FROM m, m AS n LIMIT 2 OFFSET 1`.
- Not computed, with an `ORDER BY` that SQLite follows with no sort:
  `SELECT M FROM m ORDER BY id LIMIT 2 OFFSET 1` and `SELECT M FROM m GROUP BY b ORDER BY b
  LIMIT 2 OFFSET 1` give the two rows.
Here: `Rows::skip_one` counts the rows of an offset with no item computed when the rows are
in the order of SQLite, with no sort, no `DISTINCT` and no aggregate function without
`GROUP BY`. In each other `SELECT` the engine computes the items of each row. So the two
statements of the last point are "integer overflow" here, and SQLite gives rows: an error,
never a guess.

### The limit of result rows

`Database::set_result_row_limit` is a limit of this engine, and no measurement of SQLite is
behind it. Since ticket #205, `Rows::emit` checks it for each row of a statement with a
`LIMIT`, on the rows after the offset, when `same_order` is true or the count of the `LIMIT`
is above the limit. With `same_order` and an `ORDER BY`, `Top` holds the rows of the cut
only. The tests `result_row_limit_holds_before_the_cut_of_a_limit` and
`top_holds_the_first_rows_of_the_sort_and_no_other_row` hold it. Outside this bound: one
entry for each group, the set of a `DISTINCT`, and each row before the cut in the forms
where the order is not sure, where the limit of row combinations is the bound.

## Grouping::directions

In `src/select/group.rs`, with `compare_keys` in `src/select/order.rs`. Ticket #205.
Measured on SQLite 3.46.1 with `yt sqlite`, on the 256 generated tables `t` and `p` of the
section `same_order`, and on its tables `g` and `q`. No document of SQLite has this rule.

The groups of a `GROUP BY` come in the order of its terms. With an `ORDER BY`, they are
sorted again, and groups that are equal in each term of the `ORDER BY` keep that order. The
first measurement showed that the order of the terms is not always ascending:
`SELECT a, count(*) FROM t GROUP BY a ORDER BY count(*) DESC` gave groups with the same count
in the order `a DESC` on each of the 256 tables, and in the order `a` on 162 of them.

The rule that each shape below follows: when the `ORDER BY` has as many terms as the
`GROUP BY`, term `n` of the `GROUP BY` is descending when term `n` of the `ORDER BY` has
`DESC`, also when the two terms are other expressions. A descending term has NULL last.
`NULLS FIRST` and `NULLS LAST` of the `ORDER BY` change nothing in it. With another number
of terms, each term of the `GROUP BY` is ascending, with NULL first.

| Statement | Added to the `ORDER BY` in `want` | rule | other | no row |
|---|---|---|---|---|
| `SELECT a, count(*) FROM t GROUP BY a ORDER BY count(*) DESC` | `a DESC` | 256 | 162 | 96 |
| `SELECT a, count(*) FROM t GROUP BY a ORDER BY 2 DESC` | `a DESC` | 256 | 162 | 96 |
| `SELECT a, count(*) FROM t GROUP BY a ORDER BY 2` | `a` | 256 | 174 | 96 |
| `SELECT a, count(*) FROM t GROUP BY a ORDER BY count(*) DESC NULLS FIRST` | `a DESC` | 256 | 190 | 96 |
| `SELECT a, count(*) FROM t GROUP BY a ORDER BY count(*) NULLS LAST` | `a` | 256 | 216 | 96 |
| `SELECT a + b, count(*) FROM t GROUP BY a + b ORDER BY count(*) DESC` | `a + b DESC` | 256 | 119 | 83 |
| `SELECT v, count(*) FROM p GROUP BY v ORDER BY count(*) DESC` | `v DESC` | 256 | 209 | 102 |
| `SELECT a, max(b) FROM t GROUP BY a HAVING count(*) > 0 ORDER BY max(b) DESC` | `a DESC` | 256 | 146 | 96 |
| `SELECT t.a, count(*) FROM t, p GROUP BY t.a ORDER BY count(*) DESC` | `t.a DESC` | 256 | 162 | 96 |
| `SELECT a, b, count(*) FROM t GROUP BY a, b ORDER BY count(*), max(c) DESC` | `a, b DESC` | 256 | 238 | 65 |
| `SELECT a, b, count(*) FROM t GROUP BY a, b ORDER BY count(*) DESC, max(c) DESC` | `a DESC, b DESC` | 256 | 189 | 65 |
| `SELECT a, b, count(*) FROM t GROUP BY a, b ORDER BY b DESC, count(*)` | `a DESC` | 256 | 142 | 65 |
| `SELECT a, b, count(*) FROM t GROUP BY a, b ORDER BY a DESC` | `b` | 256 | 145 | 65 |
| `SELECT a, b, count(*) FROM t GROUP BY a, b ORDER BY 3` | `a, b` | 256 | 116 | 65 |
| `SELECT a, b, count(*) FROM t GROUP BY a, b ORDER BY 3 DESC` | `a, b` | 256 | 111 | 65 |
| `SELECT a, b FROM t GROUP BY a, b ORDER BY b` | `a` | 256 | 117 | 65 |
| `SELECT a, b FROM t GROUP BY a, b ORDER BY b DESC` | `a` | 256 | 118 | 65 |
| `SELECT a, b, count(*) FROM t GROUP BY a, b ORDER BY count(*) DESC, max(c) DESC, min(c) DESC` | `a, b` | 256 | 203 | 65 |
| `SELECT DISTINCT count(*), max(b) FROM t GROUP BY a ORDER BY 1`: the first of two equal rows, in the order `a` | | 256 | 231 | 121 |
| `SELECT DISTINCT count(*), max(b) FROM t GROUP BY a ORDER BY 1 DESC`: the first of two equal rows, in the order `a DESC` | | 256 | 218 | 121 |

"other" is the number of tables that also follow the second order that the file tried: for
most shapes the added terms the other way, `a` for `a DESC` and `a DESC` for `a`.

On `g`, with no subquery around the statement:
- `SELECT a, b, count(*) FROM g GROUP BY a, b ORDER BY a DESC LIMIT 3` gives `(3, 1, 1)`,
  `(2, 1, 1)`, `(2, 2, 1)`, and `SELECT a, count(*) FROM g GROUP BY a ORDER BY 2 LIMIT 2` gives
  `(1.5, 1)`, `(3, 1)`.
- `SELECT a, count(*) FROM g GROUP BY a ORDER BY count(*) DESC LIMIT 3` gives `(2, 2)`,
  `(1, 2)`, `(NULL, 2)`, and with `DESC NULLS FIRST LIMIT 4` it gives `(2, 2)`, `(1, 2)`,
  `(NULL, 2)`, `(3, 1)`.
- `SELECT a, b, count(*) FROM g GROUP BY a, b ORDER BY b DESC, count(*) LIMIT 4` gives
  `(2, 2, 1)`, `(1, 2, 1)`, `(NULL, 2, 1)`, `(3, 1, 1)`.
- `SELECT a, count(DISTINCT c), sum(DISTINCT b) FROM g GROUP BY a ORDER BY count(*) DESC LIMIT
  3` gives `(2, 2, 3)`, `(1, 2, 3)`, `(NULL, 2, 3)`.
- One term two times: `SELECT a, count(*) FROM g GROUP BY a ORDER BY count(*) DESC, count(*)
  DESC LIMIT 3` gives `(NULL, 2)`, `(1, 2)`, `(2, 2)`: two terms and one term, so ascending.
  `SELECT a, b FROM g GROUP BY a, a, b ORDER BY b DESC, b DESC, b DESC LIMIT 3` gives `(2, 2)`,
  `(1, 2)`, `(NULL, 2)`.

Here: `Grouping::directions` gives the rule. With a `DESC`, the same number of terms and one
term two times in one of the two lists, it gives `None`: one statement is not a rule. Then
`Cut::apply` cuts only at a place that is sure, the rule of the section `mod limit`.
The engine sorts the groups so only for a `SELECT` with a `LIMIT` and `same_order`.

### A term that is an INTEGER PRIMARY KEY

The review of the pull request of ticket #205 found that the rule above is not the rule of
SQLite when a term of the `GROUP BY` is the `INTEGER PRIMARY KEY` of a table: on
`p(id INTEGER PRIMARY KEY, v INTEGER)` with `(1, 7)`, `(2, 8)`, `(3, 9)`,
`SELECT id, count(*) FROM p GROUP BY id ORDER BY count(*) DESC LIMIT 1` gives `(1, 1)` in
SQLite, and the code of commit 1a0a862 gave `(3, 1)`. `EXPLAIN QUERY PLAN` of it is
`SCAN p` and `USE TEMP B-TREE FOR ORDER BY`, with no temporary B-tree for the `GROUP BY`:
SQLite reads the table in the order of the key and makes no sort for the groups.

Measured with `yt sqlite` on SQLite 3.46.1, on 30 Nov 2026, files `.yt/pk.sql` (start
17:46:00 UTC), `.yt/pk2.sql` (17:46:22) and `.yt/pk3.sql` (17:46:59), each with
`strftime('%Y-%m-%d %H:%M:%S', 'now')` as its first line, before the code of this section.
`yt sqlite` has no loop, so a trigger `AFTER INSERT ON seed` makes each round: it empties
`p(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)` and `q(k INTEGER PRIMARY KEY, z INTEGER)`,
fills them from the seed `s` with the formulas of the table `gp` of the section
`same_order` (`q`: `k = (x * 5 + s) % 7`, `z = x % 2`, `x` from 1 to `1 + s % 4`), and adds
one row for each shape to `r(s, shape, got, want, alt)`, with the text of `got`, `want` and
`alt` of the section `same_order`, `LIMIT 1 + s % 5 OFFSET (s / 5) % 4`. `INSERT INTO seed`
of the numbers 1 to 256 runs 256 rounds. `want` is the order of the key, and `alt` is the
other order that the file tried.

| Statement | Order of `want` | `alt` | rule | other | no row |
|---|---|---|---|---|---|
| `SELECT id, count(*) FROM p GROUP BY id ORDER BY count(*) DESC` | `id` | `id DESC` | 256 | 57 | 49 |
| `SELECT id, v FROM p GROUP BY id ORDER BY v DESC` | `v DESC, id` | `v DESC, id DESC` | 256 | 80 | 49 |
| `SELECT id, v FROM p GROUP BY id, v ORDER BY count(*) DESC, max(w) DESC` | `w DESC, id` | `w DESC, id DESC` | 256 | 114 | 49 |
| `SELECT id, w FROM p WHERE w > 0 GROUP BY id ORDER BY sum(v) DESC` | `v DESC, id` | `v DESC, id DESC` | 256 | 119 | 90 |
| `SELECT id, max(v) FROM p GROUP BY 1 HAVING count(*) > 0 ORDER BY count(*) DESC` | `id` | `id DESC` | 256 | 57 | 49 |
| `SELECT v, id FROM p GROUP BY v, id ORDER BY count(*) DESC, max(w) DESC` | `w DESC, id` | `w DESC, v DESC, id DESC` | 256 | 149 | 49 |
| `SELECT v, id FROM p GROUP BY v, id` | `id` | `v, id` | 256 | 74 | 49 |
| `SELECT v, id FROM p GROUP BY v, id ORDER BY count(*), max(w)` | `w, id` | `w, v, id` | 256 | 141 | 49 |
| `SELECT w, id FROM p WHERE v IS NOT NULL GROUP BY w, v, id ORDER BY count(*)` | `id` | `w, v, id` | 256 | 78 | 55 |
| `SELECT q.k, count(*) FROM p, q GROUP BY q.k ORDER BY count(*) DESC` | `k` | `k DESC` | 256 | 113 | 89 |
| `SELECT p.id, count(*) FROM q, p GROUP BY p.id ORDER BY count(*) DESC` | `id` | `id DESC` | 256 | 57 | 49 |
| `SELECT q.z, p.id FROM p, q GROUP BY q.z, p.id` | `z, id` | `id, z` | 256 | 98 | 33 |
| `SELECT p.v, q.k FROM p, q GROUP BY p.v, q.k` | `v, k` | `k, v` | 256 | 97 | 40 |

With `want` as `w DESC, v DESC, id DESC`, the rule of the `DESC` above, the sixth shape was
`want` on 149 tables and not on 107: the first file. So with one table, the groups come in
the order of the key, ascending, whatever the `DESC` of the `ORDER BY` and wherever the key
is in the terms. With two tables, a `GROUP BY` of one term that is a key comes in the order
of that key, and with more terms the terms are ascending, the rule above.

On `p` and the tables `q` and `g` of the section `same_order`, file `.yt/t3.sql` (17:49:18):
- `SELECT id, count(*) FROM q GROUP BY id ORDER BY count(*) DESC LIMIT 2 OFFSET 1` gives
  `(0, 1)`, `(2, 1)`, and `SELECT v, id FROM q GROUP BY v, id LIMIT 3` gives `(NULL, -3)`,
  `(3, 0)`, `(2, 2)`. The code of commit 1a0a862 gave `(NULL, -3)`, `(1, 5)`, `(1, 9)` for the
  second one, the order of the terms: a wrong value with no `ORDER BY` too.
- `SELECT id, v FROM q GROUP BY id, v ORDER BY count(*) DESC, max(v) DESC LIMIT 3` gives
  `(0, 3)`, `(2, 2)`, `(7, 2)`, `SELECT id FROM q WHERE v > 0 GROUP BY id ORDER BY sum(v) DESC
  LIMIT 2` gives `0, 2`, and `SELECT v, id FROM q GROUP BY v, id ORDER BY count(*), max(v) DESC
  LIMIT 2` gives `(3, 0)`, `(2, 2)`.
- `SELECT q.id, count(*) FROM g, q GROUP BY q.id ORDER BY count(*) DESC LIMIT 2` gives
  `(-3, 8)`, `(0, 8)`.
- An expression of the key is no key: `SELECT id + 0, count(*) FROM q GROUP BY id + 0 ORDER BY
  count(*) DESC LIMIT 2` gives `(9, 1)`, `(7, 1)`, the rule of the `DESC`.
- `SELECT g.a, q.id, count(*) FROM g, q GROUP BY g.a, q.id ORDER BY count(*) DESC, max(g.c)
  DESC LIMIT 1` gives `(1, 9, 2)`. No generated table measured a key next to other terms of
  two tables with a `DESC`.

Here: `Grouping::key_order` finds the term, and `Grouping::directions` gives
`GroupOrder::Key` for it: `Groups::rows` sorts the groups by that term, ascending. A key next
to other terms of two or more tables with a `DESC` is `None`, the error of a cut that is not
sure. The test `limit_on_groups_of_a_primary_key_reads_the_groups_in_the_order_of_the_key`
holds the rows above. The code is in the commit of the branch `limit-part-2-the-205` whose
parent is commit 1a0a862.

## Top

In `src/select/order.rs`. Ticket #205. `Top` is the sort of a `SELECT` with a `LIMIT` when
the rows come in the order of SQLite. It keeps the first rows of the sort, as many as the
offset and the count of the `LIMIT` together, and two rows that are equal in each term keep
the order in which they came. The measurements of that order are in the section
`same_order`, part "ORDER BY with equal sort keys at the cut", and in the section
`Grouping::directions`. The values of the terms compare as in the section `sort`.

## mod scan

In `src/select/scan.rs`: `reads`, `classify`, `mixed`, `term_of` and `index_order`, with
`Plan::run` and `Plan::key_orders` in `src/select/tables.rs`, the field `descending` of `Table`
and its undo in `src/select/transaction.rs`. Ticket #209. Measured with `yt sqlite` on SQLite
3.46.1, on 2 Dec 2026, before the code of this section. Each file has
`strftime('%Y-%m-%d %H:%M:%S', 'now')` as its first line: `.yt/eqp.sql` (06:20:24 UTC),
`.yt/gen.sql` (06:26:28), `.yt/gen2.sql` (06:29:46) and `.yt/cases.sql` (06:36:09). This run had
no network, and no document of SQLite promises one of these orders: each rule is from the
measurements and is true for SQLite 3.46.1 only.

The question: in which order does a `SELECT` with no `ORDER BY` give the rows of one table with
an `INTEGER PRIMARY KEY`, with no index and with one index on one column, with no `WHERE`, with
a `WHERE` on the key, with a `WHERE` on the column of the index, and with `LIMIT` and `OFFSET`?

### Which index each form reads

`EXPLAIN QUERY PLAN`, file `.yt/eqp.sql`, on `t(id INTEGER PRIMARY KEY, v INTEGER)` and
`p(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)` with `CREATE INDEX tv ON t(v)` and
`CREATE INDEX pv ON p(v)`, and the rows `(86,15),(2,48),(56,7),(4,26),(54,32)` (with `w` 1 to 5
in `p`):

| Statement | Plan |
|---|---|
| `SELECT id, v FROM t`, `SELECT * FROM t`, `SELECT id FROM t`, `SELECT v FROM t`, `SELECT v, id FROM t LIMIT 3 OFFSET 1` | `SCAN t` |
| `SELECT id, v FROM t WHERE v > 23`, also with `LIMIT 3`, `WHERE 23 < v`, `WHERE v > (SELECT 23)` | `SEARCH t USING COVERING INDEX tv (v>?)` |
| `WHERE v = 26`, `v = +26`, `v IN (7, 48)`, `v IS NULL` | `SEARCH t USING COVERING INDEX tv (v=?)` |
| `WHERE v BETWEEN 7 AND 30`, `v > 3 AND v < 30`, `v IS NOT NULL AND v < 30` | `SEARCH t USING COVERING INDEX tv (v>? AND v<?)` |
| `WHERE v IS NOT NULL` | `SEARCH t USING COVERING INDEX tv (v>?)` |
| `WHERE v <> 26`, `WHERE v + 0 > 23` | `SCAN t` |
| `WHERE id > 3`, `id = 4`, `id IN (2, 54)`, `id BETWEEN 2 AND 60` | `SEARCH t USING INTEGER PRIMARY KEY (rowid>?)`, `(rowid=?)`, `(rowid=?)`, `(rowid>? AND rowid<?)` |
| `WHERE id > 3 AND v > 20` | `SEARCH t USING INTEGER PRIMARY KEY (rowid>?)` |
| `WHERE id > 3 AND v = 20` | `SEARCH t USING COVERING INDEX tv (v=? AND rowid>?)` |
| `WHERE id = 3 AND v > 20` | `SEARCH t USING INTEGER PRIMARY KEY (rowid=?)` |
| `WHERE v > 3 OR id < 2` | `MULTI-INDEX OR`, with `tv (v>?)` and `(rowid<?)` |
| `SELECT * FROM p`, `SELECT w FROM p`, `SELECT * FROM p WHERE w > 2`, `SELECT id, v FROM p WHERE w > 2` | `SCAN p` |
| `SELECT id, v FROM p`, `SELECT v FROM p`, `SELECT id FROM p` | `SCAN p USING COVERING INDEX pv` |
| `SELECT * FROM p WHERE v > 23`, `WHERE v = 23` | `SEARCH p USING INDEX pv (v>?)`, `(v=?)` |
| `SELECT * FROM p WHERE id > 3` | `SEARCH p USING INTEGER PRIMARY KEY (rowid>?)` |

File `.yt/gen2.sql`: `SELECT id, v FROM h` on `h(id INTEGER PRIMARY KEY, v FLOAT, w INTEGER)` with
an index on `v`, and `SELECT id, v FROM f` on `f(id INTEGER PRIMARY KEY, v INTEGER, t TEXT)` with
an index on `v`, are `SCAN ... USING COVERING INDEX`, and `SELECT * FROM f` is `SCAN f`.
`SELECT * FROM c WHERE v IS NOT NULL AND v < 3` is `SEARCH c USING INDEX cv (v>? AND v<?)`, and
`SELECT * FROM d WHERE v IS NOT NULL` on a `DESC` index is `SCAN d`.
`WHERE id BETWEEN 1 AND 9 AND v > 2`, `WHERE id IN (1, 2, 3) AND v > 2` and `WHERE id < 9 AND v
IS NOT NULL` read the key, and `WHERE v BETWEEN 1 AND 3 AND id >= 2` and `WHERE id > 1 AND v IN
(1, 2)` read the index. File `.yt/cases.sql`: `SELECT id, v FROM p WHERE id > 5 AND v > 10` is
`SEARCH p USING COVERING INDEX pv (v>?)`, and `SELECT * FROM p WHERE v IS NOT NULL` is `SCAN p`.

So SQLite reads the table in the order of the key, or the index: by its values and then by the
key, as its rows are kept. An index scan of the whole table happens only when the index has
each column that the statement reads and the table is wider than the index.

### The generated tables

`yt sqlite` runs one statement for each line and has no loop. So a trigger `AFTER INSERT ON
seed` makes each round, and `INSERT INTO seed` of the numbers 1 to 400, from a recursive `WITH`,
runs 400 rounds. Each round empties the tables and fills them from the seed `s`, with `x` from 1
to `n = 3 + (s * 7) % 12`, in the order of `x`:
- `id = (x * 37 + s * 13) % 41 - 8`: the keys are not in the order of the inserts.
- `v = CASE WHEN (x + s) % 9 = 0 THEN NULL ELSE (x * x + s * x) % 7 END`: few values, so many
  rows are equal in `v`, and some are NULL. `w = (x * 3 + s * x) % 5`.
- `a(id, v)` with no index, `b(id, v)` with `CREATE INDEX bv ON b(v)`, `c(id, v, w)` with
  `CREATE INDEX cv ON c(v)`, `d(id, v, w)` with `CREATE INDEX dv ON d(v DESC)`, `e(id, v, w)`
  with `CREATE UNIQUE INDEX ew ON e(w)` and `w = (x * 7 + s) % 53` (no two rows equal),
  `h(id, v FLOAT, w)` with `v + 0.5 * (x % 2)` and an index on `v`, and `f(id, v, t TEXT)` with
  `t = 'r' || x` and an index on `v`. `id` is the `INTEGER PRIMARY KEY`, and each other column
  is `INTEGER` but where named.
- The constants: `c1 = s % 7 - 1`, `c2 = s % 7 + 1`, `k1 = (s * 3) % 41 - 8`,
  `k2 = (s * 3) % 41 + 7`, `c3 = (s * 5) % 53`, and `LIMIT 1 + s % 5 OFFSET (s / 5) % 4`.

For each shape the trigger runs `INSERT INTO g SELECT new.s, <shape>, quote(...) || ',' || ...
FROM <table> ...`: the statement itself, with the same columns, so the rows of `g` get its
order. It adds `want` and `alt` to `wt`: the rows as one text in the order of an `ORDER BY`, the
rule (`want`) and the other order (`alt`), with the `LIMIT` after it. The last lines compare
`got`, the rows of `g` of the shape in the order of their insert, with the two. At the end, on
the tables of round 400, `SELECT * FROM b` and `SELECT id, v FROM b WHERE v > 1` gave the rows of
`got` of that round in the same order, also for `SELECT id, v FROM c`: the statement in the
`INSERT` reads as the statement alone does.

In the table, "rule" is the number of the 400 rounds where `got` is `want`, "other" where it is
`alt`, "differ" where `want` and `alt` are not the same text (so the round tells the two orders
apart), and "no row" where the statement gives no row. A shape with `L` has the `LIMIT`.

| Shape | Statement | `want` | rule | other | differ | no row |
|---|---|---|---|---|---|---|
| 1 | `SELECT id, v FROM a` | `id` | 400 | 15 | 385 | 0 |
| 2 | `SELECT id, v FROM a WHERE v > c1` | `id` | 400 | 164 | 236 | 4 |
| 3 L | `SELECT id, v FROM a WHERE id > k1` | `id` | 400 | 169 | 231 | 124 |
| 4 | `SELECT id, v FROM a ORDER BY v` | `v, id` | 400 | 38 | 362 | 0 |
| 5 | `SELECT id, v FROM b` | `id` | 400 | 15 | 385 | 0 |
| 6 | `SELECT v FROM b` | `id` | 400 | 15 | 385 | 0 |
| 7 | `SELECT id, v FROM b WHERE v > c1` | `v, id` | 400 | 164 | 236 | 4 |
| 8 | `... FROM b WHERE v = c1` | `id` | 400 | 291 | 109 | 207 |
| 9 | `... FROM b WHERE v IN (c1, c2, c1 + 4)` | `v, id` | 400 | 282 | 118 | 11 |
| 10 | `... FROM b WHERE v BETWEEN c1 AND c2` | `v, id` | 400 | 149 | 251 | 6 |
| 11 | `... FROM b WHERE v IS NULL` | `id` | 400 | 345 | 55 | 78 |
| 12 | `... FROM b WHERE v IS NOT NULL` | `v, id` | 400 | 18 | 382 | 0 |
| 13 | `... FROM b WHERE v IS NOT NULL AND v < c2` | `v, id` | 400 | 180 | 220 | 42 |
| 14 | `... FROM b WHERE v <> c1` | `id` | 400 | 29 | 371 | 0 |
| 15 | `... FROM b WHERE v + 0 > c1` | `id` | 400 | 164 | 236 | 4 |
| 16 | `... FROM b WHERE id > k1` | `id` | 400 | 134 | 266 | 58 |
| 17 | `... FROM b WHERE id > k1 AND v > c1` | `id` | 400 | 267 | 133 | 98 |
| 18 | `... FROM b WHERE id < k2 AND v < c2` | `id` | 400 | 209 | 191 | 66 |
| 19 | `... FROM b WHERE v = +c1` | `id` | 400 | 291 | 109 | 207 |
| 20 | `... FROM b WHERE +v > c1` | `id` | 400 | 164 | 236 | 4 |
| 21 | `... FROM b WHERE c1 < v` | `v, id` | 400 | 164 | 236 | 4 |
| 22 | `... FROM b WHERE v NOT BETWEEN c1 AND c2` | `id` | 400 | 133 | 267 | 16 |
| 23 | `... FROM b WHERE v NOT IN (c1, c2)` | `id` | 400 | 75 | 325 | 10 |
| 24 | `... FROM b WHERE id IN (k1, k1 + 3, k1 + 7, k1 + 12, k1 + 20) AND v > c1` | `id` | 400 | 382 | 18 | 286 |
| 25 L | `... FROM b WHERE v > c1` | `v, id` | 400 | 187 | 213 | 90 |
| 26 L | `SELECT id, v FROM b` | `id` | 400 | 43 | 357 | 7 |
| 27 | `SELECT * FROM c` | `id` | 400 | 15 | 385 | 0 |
| 28 | `SELECT id, v FROM c` | `v, id` | 400 | 15 | 385 | 0 |
| 29 | `SELECT v FROM c` | `v, id` | 400 | 15 | 385 | 0 |
| 30 | `SELECT id FROM c` | `v, id` | 400 | 15 | 385 | 0 |
| 31 | `SELECT w FROM c` | `id` | 400 | 91 | 309 | 0 |
| 32 | `SELECT * FROM c WHERE v > c1` | `v, id` | 400 | 164 | 236 | 4 |
| 33 | `SELECT id, v FROM c WHERE w > 1` | `id` | 400 | 118 | 282 | 80 |
| 34 | `SELECT * FROM c WHERE v IS NOT NULL` | `id` | 400 | 18 | 382 | 0 |
| 35 | `SELECT id, v FROM c WHERE v IS NOT NULL` | `v, id` | 400 | 18 | 382 | 0 |
| 36 | `SELECT id, w FROM c WHERE v < c2` | `v, id` | 400 | 180 | 220 | 42 |
| 37 | `SELECT id, v FROM c WHERE id > k1` | `id` | 400 | 134 | 266 | 58 |
| 38 | `SELECT id, v FROM c WHERE v <> c1` | `v, id` | 400 | 29 | 371 | 0 |
| 39 L | `SELECT id, v FROM c` | `v, id` | 400 | 43 | 357 | 7 |
| 40 L | `SELECT * FROM c WHERE v > c1` | `v, id` | 400 | 187 | 213 | 90 |
| 41 | `SELECT id, v FROM d` | `v DESC, id` | 400 | 4 | 396 | 0 |
| 42 | `SELECT * FROM d WHERE v > c1` | `v DESC, id` | 400 | 140 | 260 | 4 |
| 43 L | `SELECT id, v FROM d WHERE v BETWEEN c1 AND c2` | `v DESC, id` | 400 | 141 | 259 | 100 |
| 44 | `SELECT * FROM d` | `id` | 400 | 4 | 396 | 0 |
| 45 | `SELECT id, w FROM e WHERE w > c3` | `w, id` | 400 | 110 | 290 | 38 |
| 46 | `SELECT id, w FROM e` | `w, id` | 400 | 0 | 400 | 0 |
| 47 L | `SELECT * FROM e WHERE w < c3` | `w, id` | 400 | 159 | 241 | 122 |
| 48 | `... FROM b WHERE v > c1 AND v < c2 + 2` | `v, id` | 400 | 260 | 140 | 4 |
| 49 | `... FROM b WHERE v >= c1 AND id <> k1` | `v, id` | 400 | 94 | 306 | 5 |
| 50 | `... FROM b WHERE v > c1 OR id < k1` | `v, id` | 113 | 38 | 339 | 1 |
| 51 | `... FROM b WHERE id BETWEEN k1 AND k2` | `id` | 400 | 171 | 229 | 63 |
| 52 | `... FROM b WHERE id IN (k1, k1 + 3, k1 + 7, k1 + 12, k1 + 20)` | `id` | 400 | 339 | 61 | 227 |
| 53 | `SELECT id, v FROM d WHERE v IS NOT NULL` | `v DESC, id` | 400 | 14 | 386 | 0 |
| 54 | `... FROM b WHERE id > k1 AND v IN (c1, c2)` | `v, id` | 400 | 345 | 55 | 128 |
| 55 | `... FROM b WHERE id >= k1 AND v BETWEEN c1 AND c2` | `v, id` | 400 | 274 | 126 | 97 |
| 56 | `SELECT DISTINCT v FROM a` (`want`: `GROUP BY v ORDER BY min(id)`, `alt`: `ORDER BY v`) | | 400 | 15 | 385 | 0 |
| 61 | `SELECT * FROM c WHERE v IS NOT NULL AND v < c2` | `v, id` | 400 | 180 | 220 | 42 |
| 62 | `SELECT * FROM c WHERE v IN (c1, c2, c1 + 4)` | `v, id` | 400 | 282 | 118 | 11 |
| 63 | `SELECT * FROM c WHERE v BETWEEN c1 AND c2` | `v, id` | 400 | 149 | 251 | 6 |
| 64 | `SELECT * FROM d WHERE v IS NOT NULL` | `id` | 400 | 14 | 386 | 0 |
| 65 | `... FROM b WHERE id BETWEEN k1 AND k2 AND v > c1` | `id` | 400 | 307 | 93 | 120 |
| 66 | `... FROM b WHERE v > c1 AND v < c2 + 2 AND id > k1` | `v, id` | 400 | 327 | 73 | 109 |
| 67 | `SELECT id, v FROM h` | `v, id` | 400 | 11 | 389 | 0 |
| 68 | `SELECT id, v FROM h WHERE v > c1 + 0.5` | `v, id` | 400 | 116 | 284 | 4 |
| 69 L | `SELECT * FROM h WHERE id > k1` | `id` | 400 | 161 | 239 | 124 |
| 70 | `SELECT id, v FROM f` | `v, id` | 400 | 15 | 385 | 0 |
| 71 | `SELECT * FROM f` | `id` | 400 | 15 | 385 | 0 |
| 72 L | `SELECT id, v FROM f WHERE v < c2` | `v, id` | 400 | 200 | 200 | 121 |
| 73 | `... FROM b WHERE id < k2 AND v IS NOT NULL` | `id` | 400 | 54 | 346 | 10 |
| 74 | `SELECT id, v FROM c WHERE id > k1 AND v > c1` | `v, id` | 400 | 267 | 133 | 98 |
| 75 | `SELECT * FROM c WHERE id > k1 AND v BETWEEN c1 AND c2` | `v, id` | 400 | 278 | 122 | 110 |
| 76 L | `... FROM b WHERE id > k1 AND v > c1` | `id` | 400 | 287 | 113 | 211 |
| 77 | `... FROM b WHERE v > c1 AND id IN (k1, k1 + 3, k1 + 7, k1 + 12, k1 + 20)` | `id` | 400 | 382 | 18 | 286 |
| 78 | `... FROM b WHERE v BETWEEN c1 AND c2 AND id >= k1` | `v, id` | 400 | 274 | 126 | 97 |
| 79 | `... FROM b WHERE v IN (c1, c2) AND id > k1` | `v, id` | 400 | 345 | 55 | 128 |
| 80 | `... FROM b WHERE v > c1 AND id > k1` | `id` | 400 | 267 | 133 | 98 |
| 81 | `... FROM b WHERE v = c1 AND id > k1` | `id` | 400 | 360 | 40 | 283 |
| 82 | `SELECT id, v FROM c WHERE v > c1 AND w = 2` | `v, id` | 400 | 368 | 32 | 181 |
| 83 L | `SELECT id FROM b WHERE v > c1` | `v, id` | 400 | 187 | 213 | 90 |
| 84 L | `SELECT v FROM a WHERE v > c1` | `id` | 400 | 205 | 195 | 90 |

`...` is `SELECT id, v`. For shape 55 and 74 the script had the order of the key as `want` and
the order of the index as `alt`. Each of the 400 rounds gave the order of the index, and 274
(shape 55) and 267 (shape 74) gave the order of the key, which was the same text in those rounds.
The table gives the two shapes with the order of the index as `want`, the rule that the engine
follows and that `generated_rounds_give_the_order_of_sqlite` holds, so its numbers are the
measured numbers of the script with `rule` and `other` swapped. `want` of shape 50 gave 113,
`alt` 38: an `OR` has no one rule. Each other shape gave its `want` on each of the 400 rounds,
so 24,000 + 9,600 statements, 79 shapes with a rule on 400 rounds each, gave the rule.

### The rule

For one table with an `INTEGER PRIMARY KEY` `k` and no `ORDER BY`, `GROUP BY`, aggregate
function or `DISTINCT`:
- With no index, the order of the key, with each `WHERE` (shapes 1, 2, 3, 84, and the section
  `same_order`). An `ORDER BY` with equal sort keys keeps that order (shape 4), and a `DISTINCT`
  keeps the first row of each value in it (shape 56), also with no `LIMIT`.
- With one index on one column `c`, ascending, descending or unique:
  - `c = <constant>`, `c IS NULL` or `k = <constant>`: the rows have one value of `c` or one key,
    so the order of the key is the order of the index (shapes 8, 11, 19, 81).
  - A term on `c` (`<`, `<=`, `>`, `>=`, `BETWEEN`, `IN`, also as `<constant> < c`) and none on
    `k`: the order of the index, with each set of columns (shapes 7, 9, 10, 13, 21, 25, 32, 36,
    40, 42, 43, 45, 47, 48, 61, 62, 63, 68, 72, 82, 83). `IS NOT NULL` alone: the order of the
    index when the index has each column that the statement reads (shapes 12, 35, 53), and the
    order of the key if not (shapes 34, 64).
  - A term on `k` and none on `c`: the order of the key (shapes 16, 37, 51, 52, 69).
  - No term on `k` or `c` (also `c <> x`, `c + 0 > x`, `+c > x`, `c NOT BETWEEN`, `c NOT IN`,
    `k <> x`, and terms on other columns): the order of the index when the index has each column
    that the statement reads and the table has 3 columns or more (shapes 28, 29, 30, 38, 39, 41,
    46, 67, 70), and the order of the key if not (shapes 5, 6, 14, 15, 20, 22, 23, 26, 27, 31,
    33, 44, 71). The type of a third column does not change it (shape 70 has a `TEXT` column).
  - Terms on `k` and `c` together: one end of a range on `k` with both ends on `c`, or with an
    `IN` on `c` when the index has each column: the order of the index (shapes 54, 55, 66, 75,
    78, 79). One end on each, when the index has each column of a table of 3 columns: the index
    (shape 74). On a table of 2 columns, a range or an `IN` on `k` with one end on `c`, or one
    end on `k` with `c IS NOT NULL`: the order of the key (shapes 17, 18, 24, 65, 73, 76, 77,
    80). Each other combination is not measured.
  - An `OR` on `k` or `c`: no rule (shape 50).
- The order of the index is the order of its values, NULL first, the numbers by their value,
  and two equal values in the order of the key; a `DESC` index has the values the other way,
  with NULL last, and the key still ascending (shapes 41, 42, 43, 53).

The width of a table in SQLite comes from the declared types of its columns, and an index on a
`TEXT` or `VARCHAR(<n>)` column has the width of that type. The engine keeps no `<n>`, so an
index on a text column has no rule here.

### The rows of each form

File `.yt/cases.sql`, on `n`, `t`, `p`, `d` and `f`, each with the rows `(86,15)`, `(2,48)`,
`(56,7)`, `(4,26)`, `(54,32)`, `(9,NULL)`, `(30,26)`, `(71,7)` in this order (`w` 1 to 8 in `p`,
`d` and `f`, and in `f` the values `15.5, 48.0, 7.25, 26.0, 32.5, NULL, 26.0, 7.25`). `n` has no
index, `t` (2 columns) and `p` (3 columns) an index on `v`, `d` one on `v DESC` and `f` one on
its `FLOAT` column `v`. The tests of `src/select/scan/tests.rs` hold each statement and its rows.
- No index: `SELECT * FROM n` gives `(2,48), (4,26), (9,NULL), (30,26), (54,32), (56,7), (71,7),
  (86,15)`, `SELECT v FROM n WHERE id > 5` gives `NULL, 26, 32, 7, 7, 15`, `SELECT id, v FROM n
  ORDER BY v` gives `(9,NULL), (56,7), (71,7), (86,15), (4,26), (30,26), (54,32), (2,48)`, and
  `SELECT DISTINCT v FROM n` gives `48, 26, NULL, 32, 7, 15`.
- No term: `SELECT * FROM t` and `SELECT id, v FROM t` give the order of the key; `SELECT id, v
  FROM p` gives `(9,NULL), (56,7), (71,7), (86,15), (4,26), (30,26), (54,32), (2,48)`; `SELECT *
  FROM p` gives the order of the key; `SELECT id, v FROM d` gives `(2,48), (54,32), (4,26),
  (30,26), (86,15), (56,7), (71,7), (9,NULL)`.
- The key: `SELECT * FROM t WHERE id > 5` gives `(9,NULL), (30,26), (54,32), (56,7), (71,7),
  (86,15)`, and `SELECT v FROM t WHERE id IN (86, 4, 30)` gives `26, 26, 15`.
- The index: `SELECT id, v FROM t WHERE v > 23` gives `(4,26), (30,26), (54,32), (2,48)`,
  `v = +26` gives `(4,26), (30,26)`, `v IN (48, 7, 26)` gives `(56,7), (71,7), (4,26), (30,26),
  (2,48)`, `v IS NOT NULL AND v < 30` gives `(56,7), (71,7), (86,15), (4,26), (30,26)`, `v <> 26`
  gives `(2,48), (54,32), (56,7), (71,7), (86,15)`, and `SELECT * FROM p WHERE v IS NOT NULL`
  gives the order of the key.
- Both: `SELECT id, v FROM t WHERE id > 5 AND v > 10` gives `(30,26), (54,32), (86,15)`, `id >= 5
  AND v BETWEEN 7 AND 30` gives `(56,7), (71,7), (86,15), (30,26)`, and `SELECT id, v FROM p WHERE
  id > 5 AND v > 10` gives `(86,15), (30,26), (54,32)`.
- `LIMIT`: `SELECT id, v FROM t WHERE v > 23 LIMIT 3` gives `(4,26), (30,26), (54,32)`, the
  example of the ticket on more rows, `SELECT id, v FROM p LIMIT 3 OFFSET 1` gives `(56,7),
  (71,7), (86,15)`, and `SELECT id, v FROM d WHERE v BETWEEN 7 AND 30 LIMIT 3` gives `(4,26),
  (30,26), (86,15)`. `SELECT id, v FROM t WHERE v > 10 OR id < 5 LIMIT 2` gives `(86,15), (4,26)`.
- `INSERT INTO r SELECT id, v FROM t WHERE v > 10`, then `... FROM p` and `... FROM n`, on `r(a
  INTEGER, b INTEGER)`, give `r` its rows in the three orders above, one after the other.
- The direction of an index and a transaction: on `d`, after `BEGIN` and `DROP INDEX dv`,
  `SELECT id, v FROM d` gives the order of the key; after `CREATE INDEX dv ON d(v)` it gives the
  ascending order of the index; after `ROLLBACK` it gives the `DESC` order again. After `BEGIN`,
  `DROP INDEX dv` and `ROLLBACK`, `SELECT id, v FROM d WHERE v > 10` gives `(2,48), (54,32),
  (4,26), (30,26), (86,15)`, and after `DROP INDEX dv` with no transaction, the order of the key.

### Here

`scan::reads` gives the order of each table, `Read`. `classify` has the rule above for one table
with an `INTEGER PRIMARY KEY` and one index on one `INTEGER` or `FLOAT` column, and `Read::Unknown`
for each form that the rule does not cover: an index of more columns, two indexes, an index on
the key or on a text column, a term that names `k` or `c` in a form that is not in the list
(an `OR`, `IS`, a subquery, `IN ( <select> )`, a column on both sides), and each combination of
terms that is not measured. A table with an index in a `SELECT` with `GROUP BY`, an aggregate
function, `DISTINCT` or `ORDER BY` is `Read::Unknown` too: SQLite can read an index for them,
and that is not measured here. Two or more tables with a `WHERE` have no rule, as before.

`Plan::run` reads the rows in the order of `reads` when the order is seen: with a `LIMIT`, in an
`INSERT` (ticket #250: `rows_for_insert` tells the `INSERT` that the order is the one of SQLite
when each read is known), and in the result of a statement with no `GROUP BY` and no aggregate
function when each read is known. A statement with a group, a subquery of an `IN` or an `EXISTS`
with no `LIMIT`, and a read with no rule and no `LIMIT` make no sort: their order is not seen,
or not known. `Plan::key_orders` makes the order of each table one time for a plan, with
`key_order` or `index_order`, and the run that makes it charges one unit of the work limit for
each row of a table with an `INTEGER PRIMARY KEY`, the rule of ticket #218. With a `LIMIT` and a
read with no rule, a cut between two rows is the error of the section `mod limit`, as before.

The engine keeps the direction of an index of one column in `Table::descending`. A `DROP INDEX`
moves it to `Transaction::directions` in an open transaction, and the undo of that `DROP INDEX`
puts it back with the index, so a `ROLLBACK` gives the index its direction again. `BEGIN` and
`COMMIT` empty that list and read no table.

An `INSERT ... SELECT` from a table with an index keeps the rule of ticket #250 for a clash:
the `SELECT` gives its rows in the order of `reads`, but `rows_for_insert` calls that order not
known, so `FAIL`, and `IGNORE` or `REPLACE` with two rows that clash and differ, stay the error
of an order that is not known. SQLite gives a value there: part "Rows with the same values" of
the section `insert_order_known` measured `INSERT OR FAIL INTO u SELECT b + 20, b + 20 FROM s`,
"UNIQUE constraint failed: u.a" with the rows 25 and 27 in `u`. The test of that part is not
one that ticket #209 may change, so the error stays.

## lookup

In `src/select/scan.rs`: `lookup`, `lookup_term`, `equal_or_in` and `in_order`, with
`Table::firsts`, `key_order_of` and `Plan::run` in `src/select/tables.rs`, and
`Compute::probe`. Ticket #266, the first part of #169. Measured with `yt sqlite` on SQLite
3.46.1, on 2 Dec 2026, before the code of this section. Each file has
`strftime('%Y-%m-%d %H:%M:%S', 'now')` as its first line: `.yt/eqp.sql` (12:56:54 UTC),
`.yt/cases.sql` (13:02:26), `.yt/cases2.sql` (13:03:21) and `.yt/upkeep.sql` (13:07:24).

The question: when does SQLite read only the rows of `<column> = <constant>` or
`<column> IN ( <constants> )`, and does it then give an error that a row outside them would
give? A lookup here reads fewer rows than a scan, so it must not leave out a row that SQLite
reads.

### Which term SQLite reads with

`EXPLAIN QUERY PLAN`, file `.yt/eqp.sql`, on `t(a INTEGER PRIMARY KEY, b INTEGER, c INTEGER,
d INTEGER)` with `CREATE INDEX tb ON t(b)` and `CREATE UNIQUE INDEX tc ON t(c)`:

| `SELECT d FROM t WHERE ...` | Plan |
|---|---|
| `a = 2`, `2 = a`, `a == 2`, `a = -2`, `a = 1 + 1`, `a = 2.0`, `a = 2.5`, `a = NULL` | `SEARCH t USING INTEGER PRIMARY KEY (rowid=?)` |
| `a = 2 AND b = 7`, `b = 7 AND a = 2`, `a = 2 AND c = 7`, `c = 7 AND a = 2`, `a = 2 AND b IN (1, 2)`, `a = 2 AND b = 7 AND c = 8`, `a = 2 AND b > 7`, `a = 2 AND (b = 7 OR c = 8)` | `SEARCH t USING INTEGER PRIMARY KEY (rowid=?)` |
| `a IN (1, 2, 3)`, `a IN (1, 2, 3) AND b = 7`, `b = 7 AND a IN (1, 2)` | `SEARCH t USING INTEGER PRIMARY KEY (rowid=?)` |
| `a IN (1, 2, ..., 20) AND b = 7` | `SEARCH t USING INDEX tb (b=? AND rowid=?)` |
| `b = 7`, `b = NULL`, `b = 2.5`, `b IN (1, 2)`, `b = 7 AND d > 0`, `b = 7 AND c > 8` | `SEARCH t USING INDEX tb (b=?)` |
| `b = 7 AND a > 1` | `SEARCH t USING INDEX tb (b=? AND rowid>?)` |
| `b = 7 AND c = 8`, `c = 7` | `SEARCH t USING INDEX tc (c=?)` |

`UPDATE t SET d = 5 WHERE a = 2` and `WHERE a IN (1, 2)`, and `DELETE FROM t WHERE a = 2`,
read `(rowid=?)`; `UPDATE t SET d = 5 WHERE b = 2`, `DELETE FROM t WHERE b = 2` and
`DELETE FROM t WHERE b IN (1, 2) AND d > 0` read `INDEX tb (b=?)`.

So an `=` on the key wins over each other term, also an `=` on a unique index. An `=` or `IN`
on the column of an index is read when no other term names a column of an index or the key:
with `b = 7 AND c = 8` SQLite reads the rows of `c`, and with `b = 7 AND a IN (1, 2)` those
of the key.

### Errors on rows that SQLite does not read

The same table with the rows `(1, 1, 1, 1), (2, 2, 2, 2), (3, 1, 3, -9223372036854775808)`.
`abs(-9223372036854775808)` is the error `integer overflow`, so a statement gives it when
SQLite computes `abs(d)` on the third row. File `.yt/eqp.sql`, and the same statements on a
table `r` of the same form in `.yt/cases.sql`:

| `SELECT a FROM t WHERE abs(d) > 0 AND ...` | SQLite |
|---|---|
| `a = 1`, also with `abs(d) > 0` after it | `1` |
| `a = 3` | `integer overflow` |
| `a = NULL`, `a = 1.5` | no row |
| `a = 1.0` | `1` |
| `a IN (1, 2)`, `a IN (1, NULL, 2.5, 2.0)` | `1`, `2` |
| `b = 2`, `b = 2.0`, `b IN (2, 5)` | `2` |
| `b = 1` | `integer overflow` |
| `b = NULL`, `b = 2.5` | no row |
| `a = 1 AND b = 2`, `a = 2 AND b = 1`, `a = 2 AND c = 3` | no row |
| `a IN (1, 2) AND b = 1` | `1` |
| `b = 2 AND c = 3` | `integer overflow` |

`UPDATE t SET b = 9 WHERE abs(d) > 0 AND a = 2` and `UPDATE t SET b = 8 WHERE abs(d) > 0 AND
b = 9` change the second row with no error, `DELETE FROM t WHERE abs(d) > 0 AND a = 2` and
`... AND b = 5` work, and `DELETE FROM t WHERE abs(d) > 0 AND b = 1` and `UPDATE r SET d = d + 1
WHERE abs(d) > 0 AND b = 1` are `integer overflow`.

So SQLite computes the other terms on the rows of the term that it reads with, and on no other
row: the error of the third row comes only when the plan reads that row. `b = 2 AND c = 3`
reads the row of `c = 3`, the third one, so a lookup by `b` there would miss its error.

### The rows of each type

File `.yt/cases.sql`, `k(a INTEGER PRIMARY KEY, b INTEGER, d INTEGER)` with `CREATE INDEX kb ON
k(b)` and the rows `(5, 1, 10), (2, 1, 20), (9, NULL, 30), (7, 3, 40), (1, 1, 50), (4, 2, 60)`
in this order:
- `SELECT d FROM k WHERE a = 7`, `7 = a`, `a == 7`, `a = 7.0`, `a = 3 + 4`, `a = -(-7)` give
  `40`, also with `AND d < 45`; `a = 7.5`, `a = NULL`, `a = 100`, `a = 9223372036854775807`,
  `a = 9223372036854775808.0` and `a = 7 AND d > 45` give no row.
- `SELECT a, d FROM k WHERE a IN (9, 1, 5, 9, NULL, 2.5, 4.0)` gives `(1,50), (4,60), (5,10),
  (9,30)`: the order of the key.
- `SELECT d FROM k WHERE b = 1`, `1 = b` and `b = 1.0` give `50, 20, 10`: the order of the key.
  `b = 1.5` and `b = NULL` give no row.
- `SELECT a FROM k WHERE b IN (3, 1, NULL)` gives `1, 2, 5, 7`: the order of the index.
  `SELECT a, d FROM k WHERE b IN (2, 3) AND d > 45` gives `(4,60)`.
- `SELECT a FROM k WHERE b = 1 LIMIT 2` gives `1, 2`, with `OFFSET 1` `2, 5`, and with
  `ORDER BY d` and no `LIMIT` `5, 2, 1`. `SELECT count(*), sum(d) FROM k WHERE b = 1` gives
  `3, 80`, `SELECT count(*) FROM k WHERE a = 100` gives `0`, `SELECT b, count(*) FROM k WHERE b
  IN (1, 2) GROUP BY b` gives `(1,3), (2,1)`, and `SELECT DISTINCT b FROM k WHERE a IN (1, 2,
  4)` gives `1, 2`.
- `a = 1 AND b = 3`, `a = 1 AND a = 2` and `a = 2 AND 1 = 0` give no row, `a = 2 AND 1 = 1`
  gives `2`, `SELECT (SELECT d FROM k WHERE a = 4), (SELECT count(*) FROM k WHERE b = 1)` gives
  `60, 3`, and `SELECT a FROM k AS x WHERE x.a = 4` gives `4`.
- An index on a `FLOAT` column, `f(a INTEGER PRIMARY KEY, v FLOAT, w INTEGER)` with the rows
  `(3, 2.0, 1), (1, 2.5, 2), (2, 2, 3), (4, NULL, 4)`: `SELECT a, v FROM f WHERE v = 2` gives
  `(2,2.0), (3,2.0)`, `v = 2.5` gives `(1,2.5)`, `v IN (2.5, 2)` gives `(2,2.0), (3,2.0),
  (1,2.5)`, and `v = NULL` gives no row.

File `.yt/cases2.sql`:
- `u(a INTEGER PRIMARY KEY, b INTEGER)` with `CREATE INDEX ub ON u(b)` and the rows `(4, 1), (2,
  1), (3, 2), (1, 1)`: `UPDATE u SET a = a + 100 WHERE a IN (2, 3)` leaves `(1,1), (4,1),
  (102,1), (103,2)`, `UPDATE u SET b = b + 10 WHERE b = 1` then changes three rows, `DELETE FROM
  u WHERE a = 103` removes one, and `DELETE FROM u WHERE b IN (11, 7)` the other three.
- `x(a INTEGER PRIMARY KEY, t TEXT)` with `(1, 'p'), (2, NULL), (3, 'q')`: `SELECT a FROM x
  WHERE t IS NULL AND a = 2` gives `2`, and `SELECT t FROM x WHERE a = 3` gives `'q'`.
- `n(b INTEGER, c INTEGER)` with no key, `CREATE INDEX nb ON n(b)` and the rows `(3, 1), (1, 2),
  (3, 3), (NULL, 4), (2, 5)`: `SELECT c FROM n WHERE b = 3` gives `1, 3`, `SELECT c FROM n WHERE
  b IN (2, 3) ORDER BY c DESC` gives `5, 3, 1`, and after `DELETE FROM n WHERE b = 3`, `SELECT c
  FROM n ORDER BY c` gives `2, 4, 5`.

File `.yt/upkeep.sql`: the rows that `SELECT ... WHERE <column> = <constant>` finds after each
change of the rows and of the indexes, on `u(a INTEGER PRIMARY KEY, b INTEGER, c INTEGER)` with
an index on `b` and a unique index on `c`, on `n` above, and on `q(b INTEGER, c INTEGER)` with an
index on `b` and a unique index on `c`: `UPDATE` of `b` and of the key, `REPLACE`, `INSERT OR
REPLACE` that removes another row, `DELETE`, `ROLLBACK` of a `DELETE`, of an `UPDATE`, of an
`INSERT` and of a `DROP INDEX`, `DROP INDEX` and `CREATE INDEX ... DESC`, a `DELETE` that moves
the rows of `n`, and `UPDATE OR REPLACE`. `lookup_finds_the_rows_of_now_after_each_change` in
`src/select/scan/tests.rs` has each statement and its rows.

### The real value -2^63

Measured after finding 4 of the local review, with `yt sqlite` on SQLite 3.46.1, on 2 Dec 2026:
`.yt/min.sql` (13:28:14 UTC), `.yt/min2.sql` (13:28:42), `.yt/min3.sql` (13:29:20) and
`.yt/min4.sql` (13:32:02). `m(a INTEGER PRIMARY KEY, b INTEGER)` with `CREATE INDEX mb ON m(b)`
and the rows `(-9223372036854775807 - 1, -9223372036854775807 - 1), (2251799813685248, 2), (7,
3)`, in `.yt/min3.sql` with the literal and in `.yt/min4.sql` with arithmetic, which the engine
takes (it takes no real literal of more than 15 digits):

| `SELECT b FROM m WHERE ...` | SQLite |
|---|---|
| `a = -9223372036854775808.0`, `-9223372036854775808.0 = a`, `a = -9223372036854775807 - 1.0`, `-4611686018427387904 * 2.0 = a` | no row |
| `a = -9223372036854775807 - 1` | `-9223372036854775808` |
| `a IN (-9223372036854775808.0, 7)`, `a IN (-9223372036854775807 - 1.0, 7)` | `3` |
| `+a = -9223372036854775808.0`, `+a = -9223372036854775807 - 1.0` | `-9223372036854775808` |
| `a = 2251799813685248.0`, `a = 2251799813685248 * 1.0` | `2` |
| `a = 9223372036854775807.0`, `a = 9223372036854775807 * 1.0` | no row |

`SELECT count(*) FROM m WHERE a = -9223372036854775808.0` and `... a = -9223372036854775807 -
1.0` give `0`, and `SELECT a FROM m WHERE b = -9223372036854775808.0` and `... b =
-9223372036854775807 - 1.0` give `-9223372036854775808`. In `.yt/min2.sql` the whole reals
2^51 - 1, 2^51, -2^51, -2^51 - 1, 2^52, 2^53, `0.0`, `-0.0` and `7.0` each find their row by the
key, also with `a == ...`, `... = a`, arithmetic and `IN`, and in `.yt/min.sql` an index on an
`INTEGER` or a `FLOAT` column finds the integer -2^63 and the real -2^63 with each of the two.
`EXPLAIN QUERY PLAN` of `a = -9223372036854775808.0` is `SEARCH m USING INTEGER PRIMARY KEY
(rowid=?)`.

So a read by the key finds no row for the real -2^63, where `=` on a scan (`+a`) is 1 for the
row of the integer -2^63. Each other value finds by the key the rows that `=` finds.

### Here

`scan::lookup_term` takes a term of the `AND`s at the top of the `WHERE` of a `SELECT` with one
table in its `FROM`, also a subquery and the `SELECT` of an `INSERT`. The constants are numbers,
NULL, `+`, `-` and arithmetic, as in the section `mod scan`. It takes:
- the one term that names the key, when it is `<key> = <constant>`: SQLite reads `rowid=?` with
  each other term above;
- else the one term that names a column of an index or the key, when it is `=` or `IN` on the
  key, or on the first column of an index of an `INTEGER` or `FLOAT` column. A term with a
  subquery that names such a column, or with `IN ( <select> )`, names it here.

Each other form reads each row as before: two terms on such columns with no `=` on the key
(`b = 7 AND c = 8` reads the index on `c` in SQLite, `b = 7 AND a IN (1, 2)` the key, and
`a IN (1, ..., 20) AND b = 7` the index on `b`), an index on a `TEXT` column (SQLite compares
its values as text), an index whose first column is not the column of the term, and a constant
whose value is an error here (`Compute::probe`), for example an integer overflow (the section
`Deferred::computed`). `a IN (1, 2) AND b = 1` above is then the error of the third row here,
where SQLite gives `1`.

A value finds its rows by its `Key` (the section `Key`): one lookup in `Table::keys` for the key
and in `Table::firsts` for an index. Two values have the same `Key` exactly when `=` gives 1 for
them, so the rows are the rows where the term is true: a NULL finds none, `7.0` finds the key
`7`, and `7.5` none. On the key the real -2^63 finds none, as in SQLite above, and on an index it
finds the rows of -2^63. The debug build checks each lookup against a read of each row. The
statement then computes its whole `WHERE` on those rows as before, so the rows that it keeps
are the rows that a scan keeps, and the rows that it leaves out are rows that SQLite does not
read either. A row comes in the order in which the engine reads it with no lookup: where the
order is seen (the section `mod scan`) the order of `reads`, of the index for `Read::Index` and
if not of the key, and with no such order the order of the places. So each order rule of ticket
#209 holds as before.

An `UPDATE` and a `DELETE` read each row as before. SQLite reads them by the key and by an index
too (the plans and the errors above), and the engine would give its answers there. Two tests
that the ticket does not let change hold the work of before: `DELETE FROM k WHERE a = 3` is 15
units in `work_limit_counts_rows_operators_keys_and_undo_entries` in `src/lib.rs`, with the 3
rows of the table read and compared, and `DELETE FROM t WHERE c IS NULL AND pk = 9` is the
error of the text of a row that is not `pk = 9` in `delete_with_an_error_removes_no_row` in
`src/select/remove/tests.rs`.

The limits count the rows that a lookup reads: each row is one row combination of a `SELECT`
and one unit of the work limit, and the sort of the rows in the order of the key or the index is
one unit for each of them, in place of one for each row of the table. 200 lookups by key on a
table of 20,000 rows read 200 rows, and their work is 600 units:
`two_hundred_lookups_by_key_read_two_hundred_rows` in `src/select/scan/tests.rs`. The keys of
`Table::firsts` are kept by `Table::place_row`, `Table::unplace_row` and
`Table::replace_places`, with the keys of the primary key and of the unique indexes. Their
upkeep is not counted as a unit of the work limit.

The tests of this section, each in `src/select/scan/tests.rs`:
- `lookup_by_the_key_gives_the_rows_of_sqlite_for_each_type`: the rows of `=` and `IN` on the
  key, with each type of constant.
- `lookup_by_an_index_gives_the_rows_of_sqlite_in_its_order`: the rows of `=` and `IN` on an
  index of an `INTEGER` and of a `FLOAT` column and of a table with no key, in their order.
- `lookup_reads_no_row_that_sqlite_does_not_read`: the errors of the rows that SQLite reads, and
  no error of a row that it does not read.
- `lookup_finds_the_rows_of_now_after_each_change`: `Table::firsts` after each change.
- `two_hundred_lookups_by_key_read_two_hundred_rows`: 200 rows, not 4,000,000, by the work
  counter.
- `limits_count_the_rows_that_a_lookup_reads`: the work limit and the limit of row combinations.
- `lookup_by_the_key_finds_no_row_for_the_real_minus_two_to_the_63`: the section "The real value
  -2^63".

## mod changes

In `src/select/changes.rs` (ticket #158). The source is
https://www.sqlite.org/lang_corefunc.html#changes. Measured on SQLite 3.46.1 with `yt sqlite`,
1 Dec 2026, each list on one new database:
- On `t(a INTEGER PRIMARY KEY, b INTEGER)`: `INSERT INTO t VALUES (1, 1), (2, 2), (3, 3)`, then
  `SELECT changes()` gives 3. `CREATE TABLE z(a INTEGER)`, `DROP TABLE z`, `BEGIN` and a
  `SELECT` that is an error (`SELECT * FROM nosuch`) leave it at 3, and so do
  `INSERT INTO nosuch VALUES (1)` (an error of the names) and `SELECT abs(-9223372036854775807
  - 1)` (an error of a value).
- `INSERT INTO t VALUES (4, 4)` and `COMMIT` give 1. `DELETE FROM t WHERE a > 100` gives 0, and
  `DELETE FROM t` on 6 rows gives 6. `DELETE FROM t LIMIT 0` gives 0.
- A statement reads the count of before it: after `DELETE FROM t` of 4 rows,
  `INSERT INTO t VALUES (changes() + 10, changes())` adds `(14, 4)` there, and on a table with
  the row `(14, 4)`, `UPDATE t SET b = changes() + 1` after that `INSERT` gives the row
  `(14, 2)` and `changes()` 1.
- `SELECT changes(1)` gives "wrong number of arguments to function changes()". Here the text
  is "wrong number of arguments to function changes", the text of the engine for each
  function.
- A write statement that is an error: `INSERT OR FAIL INTO t VALUES (2, 2, 'y'), (1, 1, 'z'),
  (3, 3, 'w')` on a table with the key 1 keeps the row 2 and gives 1. `INSERT OR FAIL INTO t
  VALUES (6, 2, 'y'), (7, abs(-9223372036854775807 - 1), 'w'), (1, 1, 'z')` gives "integer
  overflow", keeps no row and gives 0. A constraint error of `OR ABORT` and of `OR ROLLBACK`
  gives 0.
- `INSERT OR IGNORE` counts only the rows that went in: `INSERT OR IGNORE INTO t VALUES (1, 9,
  'q'), (8, 8, 'q'), (8, 9, 'r')` gives 1. `INSERT OR REPLACE` counts each new row and no row
  that it removed: `INSERT OR REPLACE INTO t VALUES (1, 10, 'q'), (9, 9, 'q'), (9, 11, 'r')`
  gives 3.

Before ticket #239 a write statement that is an error set the count of SQLite only for a
constraint error, which the engine knows to be an error of SQLite too: 0, or the rows before
the row that failed with `OR FAIL`.

Ticket #239. Measured on SQLite 3.46.1 with `yt sqlite`, 1 Dec 2026, on
`t(a INTEGER PRIMARY KEY, b INTEGER)` with the rows `(1, 1)` and `(2, 2)`. Before each error
statement, `UPDATE t SET b = 6 WHERE a = 1` sets the count to 1. Then `SELECT changes()` gives:
- 1 after an error that SQLite finds before the statement runs. Of the syntax:
  `INSERT INTO t VALUES(` ("incomplete input") and `INSERT INTO t VALUES (1, 2) garbage`
  ("near "garbage": syntax error"). Of a name: `INSERT INTO nosuch VALUES(1)`,
  `INSERT INTO t(nosuch) VALUES (1)` ("table t has no column named nosuch"),
  `INSERT INTO t SELECT nosuch FROM t`, `UPDATE nosuch SET b = 1`, `UPDATE t SET nosuch = 1`,
  `UPDATE u SET b = 1 WHERE nosuch = 1`, `DELETE FROM nosuch` and
  `DELETE FROM t WHERE nosuch = 1`. Of the number of values:
  `INSERT INTO t VALUES (1, 2, 3)`, `INSERT INTO t(a) VALUES (1, 2)`,
  `INSERT INTO t(a, b) VALUES (5, 5), (6)` ("all VALUES must have the same number of terms"),
  `INSERT INTO t(a) DEFAULT VALUES` ("0 values for 1 columns") and
  `UPDATE t SET (a, b) = (1, 2, 3)` ("2 columns assigned 3 values").
- 0 after a constraint error with no `OR`: `INSERT INTO t VALUES (3, 3), (1, 1)` ("UNIQUE
  constraint failed: t.a") and `UPDATE t SET a = 2 WHERE a = 1`.
- 0 after an error of a value while the statement runs, with `E` as
  `abs(-9223372036854775807 - 1)`: `INSERT INTO t VALUES (3, 3), (4, E)`, and the same with
  `OR FAIL` and with `OR IGNORE`, after the row `(3, 3)` that the statement had added,
  `UPDATE t SET b = E` and `DELETE FROM t WHERE E`. Each one gives "integer overflow".
- `UPDATE u SET rowid = 5` on a table `u(a INTEGER PRIMARY KEY, b INTEGER)` with one row works,
  and then gives 1.

Review of ticket #239. Measured on SQLite 3.46.1 with `yt sqlite`, 2 Dec 2026, on
`v(a INTEGER PRIMARY KEY, b INTEGER)` with the rows `(1, 1)` and `(2, 2)`:
`UPDATE v SET b = 9223372036854775807 + 1` works, `changes()` gives 2, and each `b` is the real
number 9.223372036854776e+18. `INSERT INTO v VALUES (3, 9223372036854775807 + 1)` works and
`changes()` gives 1. After `UPDATE v SET b = 5 WHERE a = 1`,
`DELETE FROM v WHERE a = 9223372036854775807 + 1` works and `changes()` gives 0. The engine gives
"integer overflow" for each of them, the text that SQLite gives for
`abs(-9223372036854775807 - 1)`. So "integer overflow" does not tell the engine whether SQLite
ran the statement, and the count after it is not known here.

The engine follows this where it knows that SQLite gives the same error (`Failed::before_run`,
`Failed::of_name` and `From<Error> for Failed`): a statement that ends before its last token,
a table or a column of the write statement that is not there, and a wrong number of values.
A name that SQLite knows and the engine does not is no such error: the
hidden column `rowid`, `oid` and `_rowid_`, `true` and `false`, a schema name `main` or `temp`,
a table `sqlite_*` or `pragma_*`, and `json_each`, `json_tree` and `generate_series`. The error
of a name in the `SELECT` of an `INSERT` is no such error either, because SQLite also finds an
alias of a result column in its `WHERE`, which the engine does not. After each other error,
also a syntax error of a form that the engine does not read and an error of a value, the count
is not known, and
`changes()` is the error "changes() after a write statement that is an error is not supported"
until the next write statement.

## mod conflict

In `src/select/conflict.rs` (ticket #158). The sources are
https://www.sqlite.org/lang_conflict.html, https://www.sqlite.org/lang_insert.html and
https://www.sqlite.org/lang_replace.html. Measured on SQLite 3.46.1 with `yt sqlite`, 1 Dec
2026.

On `k(a INTEGER PRIMARY KEY, b INTEGER)` with `CREATE UNIQUE INDEX kb ON k(b)` and the rows
`(1, 1)`, `(2, 2)`, `(3, 3)`:
- `INSERT OR FAIL INTO k VALUES (6, 6), (7, abs(-9223372036854775807 - 1)), (1, 1)` gives
  "integer overflow" and adds no row, and so do `OR IGNORE`, `OR REPLACE` and, in a
  transaction, `OR ROLLBACK`; the transaction stays open after the `OR ROLLBACK` there, so an
  error of a value is no constraint error. An error of a value stops a statement with each rule.
- `INSERT OR IGNORE INTO k VALUES (1, 9), (5, 5), (5, 6), (7, 5)` adds `(5, 5)` only: a row that
  clashes with a row of the table, or with a row of the same statement, is skipped.
- `INSERT OR REPLACE INTO k VALUES (1, 2), (8, 8), (9, 8)` then gives the rows `(1, 2)`,
  `(3, 3)`, `(5, 5)`, `(9, 8)`: the row `(1, 2)` removes `(1, 1)` (the key) and `(2, 2)` (the
  index), and `(9, 8)` removes `(8, 8)` of the same statement.
- `REPLACE INTO k VALUES (3, 30)` gives `(1, 2)`, `(3, 30)`, `(5, 5)`, `(9, 8)`.
- `INSERT OR FAIL INTO k VALUES (10, NULL), (11, NULL)` adds two rows: a NULL clashes with no
  row.
- `INSERT OR NOTHING INTO k ...`, `INSERT OR INTO k ...` and `REPLACE OR IGNORE INTO k ...` are
  syntax errors there.

On `t(a INTEGER PRIMARY KEY, b INTEGER DEFAULT 5, c TEXT DEFAULT 'x')` with the row
`(1, 5, 'x')`:
- `INSERT OR FAIL INTO t VALUES (2, 2, 'y'), (1, 1, 'z'), (3, 3, 'w')` gives "UNIQUE constraint
  failed: t.a" and keeps `(2, 2, 'y')`.
- `INSERT OR FAIL INTO t VALUES (4, 2, 'y'), (1, 1, 'z'), (5, abs(-9223372036854775807 - 1),
  'w')` gives the same error and keeps `(4, 2, 'y')`: the third row is not computed, so SQLite
  computes the rows of a `VALUES` one at a time. The engine does the same for a statement with
  a rule.

`OR ROLLBACK`, on `t(a INTEGER PRIMARY KEY, b INTEGER)` with the rows 1 to 3:
`BEGIN; INSERT INTO t VALUES (4, 4); INSERT OR ROLLBACK INTO t VALUES (5, 5), (1, 1)` gives
"UNIQUE constraint failed: t.a", the table has the rows 1 to 3, and `COMMIT` then gives "cannot
commit - no transaction is active". With no transaction, `INSERT OR ROLLBACK INTO t VALUES
(6, 6), (1, 1)` gives the error and adds no row, as `ABORT`. `UPDATE OR ROLLBACK t SET a = 2
WHERE a = 1` gives the error too.

The constraints of the engine are the `INTEGER PRIMARY KEY` and the unique indexes: `NOT NULL`,
`CHECK` and `UNIQUE` in a column are not built (section `create`). The check order is the one of
the section `NewKeys::check`: the primary key, and then the newest unique index first.

The work of the check (ticket #239). A `Draft` reads no key of the table when it starts. For a
row it looks up each key of the row in the keys that the statement changed, and then in
`Table::keys` and `Table::places`, which hold the place of the row of each key of the primary
key and of each unique index. A `REPLACE` whose new row has the key of a row of the table puts
the new row at the place of that row, so no row moves. SQLite deletes that row and adds the new
one with the same rowid, so the table holds the same rows; the engine reads a table with an
`INTEGER PRIMARY KEY` in the order of the key where the order counts (section `same_order`).
A `DELETE` and the undo of a `DELETE` move rows, and then the places are made again from the
rows: that work follows the rows of the table, as the move of the rows does.

### Upserts that remove rows

Review of ticket #239. Before the review, a `REPLACE` that removed another row made the places of
each row of the table again. Now `Done::apply` does this:
- In a table with an `INTEGER PRIMARY KEY` (`fill`), a new row of the statement takes the place
  of a removed row, and a removed row that no new row replaces gets the last row of the table.
  Only those rows get new places. The place of a row of such a table is not an order that the
  engine gives as the order of SQLite, as above.
- In a table with no `INTEGER PRIMARY KEY` (`shift`), the rows keep their order, as the rowids
  of SQLite do, so the rows after the first removed row move up, and only their places are made
  again. That work still follows the rows after that row.

Measured on SQLite 3.46.1 with `yt sqlite`, 2 Dec 2026, on `t(a INTEGER PRIMARY KEY, b INTEGER)`
with `CREATE UNIQUE INDEX tb ON t(b)` and the rows `(1, 1)` to `(6, 6)`, in this order:
- `REPLACE INTO t VALUES (20, 2)`, `REPLACE INTO t VALUES (3, 4)` and
  `UPDATE OR REPLACE t SET b = 5 WHERE a = 1` each give `changes()` 1, and
  `INSERT OR REPLACE INTO t VALUES (2, 6), (21, 20)` gives 2. The rows are then `(1, 5), (2, 6),
  (3, 4), (20, 2), (21, 20)`.
- `BEGIN; REPLACE INTO t VALUES (1, 4); REPLACE INTO t VALUES (30, 20)` gives `(1, 4), (2, 6),
  (20, 2), (30, 20)`, and `ROLLBACK` gives back the rows of before. `SELECT a FROM t WHERE b = 5`
  gives 1, `INSERT OR IGNORE INTO t VALUES (99, 5)` gives `changes()` 0, and
  `INSERT OR FAIL INTO t VALUES (1, 77)` gives "UNIQUE constraint failed: t.a".
- `INSERT OR REPLACE INTO t VALUES (40, 4), (41, 6)` gives 2 and the rows `(1, 5), (20, 2),
  (21, 20), (40, 4), (41, 6)`.

On `u(x INTEGER, y INTEGER)` with `CREATE UNIQUE INDEX uy ON u(y)` and the rows `(1, 1)` to
`(4, 4)`: `REPLACE INTO u VALUES (9, 2)` gives 1 and the rows `(1, 1), (3, 3), (4, 4), (9, 2)`.
`BEGIN; REPLACE INTO u VALUES (8, 1); UPDATE OR REPLACE u SET y = 4 WHERE x = 3` gives `(3, 4),
(8, 1), (9, 2)`, and `ROLLBACK` gives back the four rows. `INSERT OR IGNORE INTO u VALUES (7, 3)`
then gives 0, and `UPDATE OR REPLACE u SET y = 9 WHERE x = 1` gives `(1, 9), (3, 3), (4, 4),
(9, 2)`.

The undo log: a statement changes the table after its last row, or at the row that failed with
`OR FAIL`. Its entries are the removed rows, then the old values of the changed rows, then the
new rows. The order of the undo puts back a row that `REPLACE` removed after the changed row
gave back its key: on `r(a INTEGER, b INTEGER)` with `CREATE UNIQUE INDEX ra ON r(a)` and the
rows 1 to 3, `BEGIN; UPDATE OR REPLACE r SET a = a + 1 WHERE b < 3` gives `(2, 1)`, `(3, 3)`, and
after `UPDATE r SET b = 0 WHERE a = 2; ROLLBACK` the table has `(1, 1)`, `(2, 2)`, `(3, 3)` and
`INSERT INTO r VALUES (2, 9)` gives "UNIQUE constraint failed: r.a" there and here.

## mod defaults

In `src/select/defaults.rs` (ticket #158). The source is
https://www.sqlite.org/lang_createtable.html, section "The DEFAULT clause". Measured on SQLite
3.46.1 with `yt sqlite`, 1 Dec 2026:
- `CREATE TABLE t(a INTEGER DEFAULT 1, b INTEGER DEFAULT -2, c FLOAT DEFAULT +1.5, d TEXT
  DEFAULT 'it''s', e INTEGER DEFAULT NULL, f INTEGER DEFAULT (2 + 3), g INTEGER)`, then
  `INSERT INTO t DEFAULT VALUES` adds `(1, -2, 1.5, 'it''s', NULL, 5, NULL)`, and
  `INSERT INTO t(g) VALUES (9)` adds the same row with 9 in `g`.
- `CREATE TABLE t2(a INTEGER DEFAULT (b + 1), b INTEGER)` gives "default value of column [a] is
  not constant", and `DEFAULT ((SELECT 1))` and `DEFAULT (?)` give the same error. Here a name
  is no column there, and a subquery is an error: both are errors with other texts.
- `CREATE TABLE t3(a INTEGER DEFAULT abs(1))` and `DEFAULT - - 1` are syntax errors.
  `DEFAULT - 1` works and gives -1.
- `CREATE TABLE t4(a INTEGER DEFAULT (abs(-9223372036854775807 - 1)), b INTEGER)` works, and
  then `INSERT INTO t4(b) VALUES (1)` and `INSERT INTO t4(b) SELECT 1 WHERE 0` give "integer
  overflow": the default is computed one time for the statement, also when it adds no row.
  `INSERT INTO t4 VALUES (1, 1)` works: a value for each column needs no default.
- `CREATE TABLE t5(a INTEGER PRIMARY KEY DEFAULT 5, b INTEGER)`, then `INSERT INTO t5(b) VALUES
  (1)` adds `(1, 1)` and `INSERT INTO t5 DEFAULT VALUES` adds `(2, NULL)`: the `INTEGER PRIMARY
  KEY` gets a new number, not its default. Here both are errors (section `insert`).
- `CREATE TABLE t6(a INTEGER DEFAULT 1 PRIMARY KEY, b INTEGER DEFAULT 2 DEFAULT 3)` works, and
  `INSERT INTO t6(a) VALUES (1)` adds `(1, 3)`: the last `DEFAULT` counts.
- `DEFAULT CURRENT_DATE`, `DEFAULT CURRENT_TIME` and `DEFAULT CURRENT_TIMESTAMP` on `TEXT`
  columns give texts of 10, 8 and 19 characters, with a space at the 11th character of the
  third and a `-` at the 5th of the first.
- `CREATE TABLE t8(a INTEGER DEFAULT 'x', b INTEGER DEFAULT 1e3, c INTEGER DEFAULT (1),
  d INTEGER DEFAULT ((1) + 2))` and `DEFAULT VALUES` give `('x', 1000, 1, 3)` with the types
  `text` and `integer`: the column stores the default as each other value. Here a text in an
  `INTEGER` column is the error of the section `store`, and `1e3` is an error of the lexer.
- SQLite accepts `DEFAULT TRUE`, `DEFAULT x'41'`, `DEFAULT +'a'`, `DEFAULT -'a'`,
  `DEFAULT a` and `DEFAULT "x"` (a name), `DEFAULT (CURRENT_TIME)`, `DEFAULT (max(1, 2))` and
  `DEFAULT (count(*))`. The last one gives "unknown function: count()" at the `INSERT`. Each
  one is an error here at the `CREATE TABLE`.
- `DEFAULT (changes())` works there. Here its value is the error of the section `mod changes`
  at the `INSERT`: the count changes from one statement to the next, and the engine computes
  the default one time at the `CREATE TABLE`.
- `INSERT INTO r(a) DEFAULT VALUES` gives "0 values for 1 columns". The engine gives this text.

More than one `DEFAULT` for a column (ticket #239). Measured on SQLite 3.46.1 with
`yt sqlite`, 1 Dec 2026:
- `CREATE TABLE v(a INTEGER DEFAULT 1 PRIMARY KEY, b INTEGER DEFAULT 2 DEFAULT 3)`, then
  `INSERT INTO v(a) VALUES (1)` adds `(1, 3)`.
- `CREATE TABLE v2(a INTEGER DEFAULT 2 DEFAULT (1 + 1) DEFAULT 'x', b INTEGER)`, then
  `INSERT INTO v2(b) VALUES (1)` adds `'x'` with the type `text` in `a`.
- `CREATE TABLE v3(a INTEGER DEFAULT (abs(-9223372036854775807 - 1)) DEFAULT 5, b INTEGER)`,
  then `INSERT INTO v3(b) VALUES (1)` adds 5: the first default is never computed.
- `CREATE TABLE v4(a INTEGER DEFAULT 5 DEFAULT (abs(-9223372036854775807 - 1)), b INTEGER)`,
  then `INSERT INTO v4(b) VALUES (1)` gives "integer overflow" and adds no row.
- `CREATE TABLE v5(a INTEGER DEFAULT x DEFAULT 1)` works there. Here `DEFAULT x` is an error.
- `CREATE TABLE v6(a INTEGER PRIMARY KEY PRIMARY KEY)` gives "table "v6" has more than one
  primary key".

So the last `DEFAULT` of a column counts, and only its value is computed. The engine follows
this: `create` keeps the last one, and an error of an earlier one is not kept.

The order of the errors of an `INSERT` with a default that is an error (ticket #239). Measured
on SQLite 3.46.1 with `yt sqlite`, 1 Dec 2026, on
`t(a INTEGER DEFAULT (abs(-9223372036854775807 - 1)), b INTEGER, c INTEGER)` with no row:
- `INSERT INTO t(b) SELECT nosuch FROM t` gives "no such column: nosuch".
- `INSERT INTO t(b) SELECT 1, 2` and `INSERT INTO t(b) VALUES (1, 2)` give "2 values for 1
  columns".
- `INSERT INTO t(b, nosuch) VALUES (1, 2)` gives "table t has no column named nosuch".
- `INSERT INTO t(b) SELECT 1 FROM nosuch` gives "no such table: nosuch".
- `INSERT INTO t(b) SELECT 1 FROM t`, `INSERT INTO t(b) SELECT 1 WHERE 0` and
  `INSERT INTO t(b) VALUES (abs(-9223372036854775807 - 1))` give "integer overflow".
- `INSERT INTO t(b) VALUES (1) garbage` gives "near "garbage": syntax error".

So SQLite finds the errors of the syntax, of the names and of the number of values before the
statement runs, and then computes the default, also for no row, before a value of a row. Since
this ticket the engine reads and checks the `SELECT` of an `INSERT` before it computes a
default (`insert`).

The texts of the clock: `SELECT datetime(0, 'unixepoch')` gives `1970-01-01 00:00:00`,
`86399` gives `1970-01-01 23:59:59`, `951782400` gives `2000-02-29 00:00:00`, `951868799` gives
`2000-02-29 23:59:59`, `1709251199` gives `2024-02-29 23:59:59`, `1764547200` gives
`2025-12-01 00:00:00`, `4102444800` gives `2100-01-01 00:00:00` and `253402300799` gives
`9999-12-31 23:59:59`. `SELECT date(1764547200, 'unixepoch'), time(1764547200 + 3723,
'unixepoch')` gives `2025-12-01` and `01:02:03`. The comparison with SQLite leaves out the
three `CURRENT_*`: their values depend on the time of the run.

## mod target

In `src/select/target.rs` (ticket #158). The sources are https://www.sqlite.org/lang_update.html
and https://www.sqlite.org/lang_delete.html. The oracle has the compile option
`SQLITE_ENABLE_UPDATE_DELETE_LIMIT`. Measured on SQLite 3.46.1 with `yt sqlite`, 1 Dec 2026.

On `t(a INTEGER, b INTEGER)` with the rows `(3, 1)`, `(1, 2)`, `(2, 3)`, `(1, 4)`, in this order:
- `DELETE FROM t ORDER BY a LIMIT 1` removes `(1, 2)`: of two rows with equal terms, the one with
  the lower rowid comes first.
- `UPDATE t SET b = b + 10 ORDER BY a DESC LIMIT 2` gives `(3, 11)`, `(2, 13)`, `(1, 4)`, and
  `UPDATE t SET b = 0 WHERE b < 12 LIMIT 5` gives `(3, 0)`, `(2, 13)`, `(1, 0)`.
- `DELETE FROM t ORDER BY max(a) LIMIT 1` gives "misuse of aggregate: max()", `DELETE FROM t
  LIMIT 'a'` gives "datatype mismatch" (here the error of a text in an expression), `DELETE
  FROM t LIMIT a` gives "no such column: a" (here a syntax error), and `DELETE FROM t x` is a
  syntax error. `DELETE FROM t RETURNING a` gives the rows there; it is an error here.

On `w(a INTEGER, b INTEGER)`:
- `DELETE FROM w AS x WHERE x.a = 107` works, `UPDATE w AS x SET a = w.a WHERE 1` gives "no such
  column: w.a": the alias is the only name of the table.
- `DELETE FROM w ORDER BY a` gives "ORDER BY without LIMIT on DELETE", `UPDATE w SET a = 1 ORDER
  BY a` gives "ORDER BY without LIMIT on UPDATE", and `UPDATE w SET a = 1 LIMIT 1 ORDER BY a` is
  a syntax error.
- `DELETE FROM w LIMIT 1 OFFSET 1` removes the second row.
- On `d(a, b)` with `(3, 1)`, `(1, 2)`, `(2, 3)`: `DELETE FROM d ORDER BY 1 LIMIT 1` removes
  `(3, 1)`, the row with the lowest rowid, and `DELETE FROM d ORDER BY 2 LIMIT 1` gives "1st
  ORDER BY term out of range - should be between 1 and 1". So the number 1 is the rowid. Each
  number is an error here.

The plan: `EXPLAIN QUERY PLAN DELETE FROM u ORDER BY a DESC LIMIT 2` on a table `u` with the
unique index `ua` on `a` gives `SEARCH u USING INTEGER PRIMARY KEY (rowid=?)`, `LIST SUBQUERY 1`
and `SCAN u USING COVERING INDEX ua`: SQLite picks the rowids with a `SELECT` that can read an
index, and then changes the rows of that list. `EXPLAIN QUERY PLAN UPDATE u SET a = 5 ORDER BY b
LIMIT 2` with an index `ub` on `b` gives the same with `SCAN u USING COVERING INDEX ub`. So a
cut between two rows with no sure order is an error on a table with an index here, as in the
section `mod limit`.

## mod update

In `src/select/update.rs` (ticket #158). The source is https://www.sqlite.org/lang_update.html.
Measured on SQLite 3.46.1 with `yt sqlite`, 1 Dec 2026.

The forms, on `w(a INTEGER, b INTEGER, c TEXT)` with `(1, 1, 'x')`, `(2, 2, 'y')`, `(3, 3, NULL)`:
- `UPDATE w SET b = b + 10 WHERE a > 1`, then `UPDATE w SET a = b, b = a` gives `(1, 1)`,
  `(12, 2)`, `(13, 3)`: each value comes from the row before its change.
- `UPDATE w SET a = 3, a = 4, a = 5` gives 5 in each row: the last assignment counts.
- `UPDATE w SET (a, b) = (b + 10, a + 20) WHERE b = 1` gives `(11, 25)`, and `UPDATE w SET
  a = 1, (a, b) = (7, 8) WHERE b = 2` gives `(7, 8)`.
- `UPDATE w SET c = 'it''s' WHERE a = 7` and `UPDATE w SET c = c WHERE a = 5` give the texts
  `x`, `it's` and NULL.
- `UPDATE w AS x SET a = x.a + 100 WHERE x.b = 3` gives 105 in the third row.
- `UPDATE w SET (a, b) = (1, 2, 3)` gives "2 columns assigned 3 values", and `UPDATE w SET
  (a, b) = 5` gives "2 columns assigned 1 values". `UPDATE w SET nosuch = 1` and `UPDATE w SET
  a = 1 WHERE nosuch = 1` give "no such column: nosuch". `UPDATE w SET a = max(a)` gives
  "misuse of aggregate function max()" (here the error of an aggregate function in a statement
  with a table). `UPDATE w a = 1` is a syntax error. SQLite runs `UPDATE w SET a = (SELECT 1)`
  and `UPDATE w SET a = 1 RETURNING a`; both are errors here.

The order of the rows. On `u(a INTEGER, b INTEGER)` with `CREATE UNIQUE INDEX ua ON u(a)` and the
rows `(1, 1)`, `(2, 2)`, `(3, 3)`:
- `UPDATE u SET a = a + 1` gives "UNIQUE constraint failed: u.a" and changes no row: SQLite
  checks each row when it changes it, in the order of the rowids, and the first row clashes
  with the second one. `UPDATE u SET a = a + 10` works and `changes()` is 3.
- `UPDATE OR FAIL u SET a = 5` keeps `(5, 1)` and gives the error at the second row;
  `changes()` is 1. `UPDATE OR IGNORE u SET a = 13` changes the first row only.
  `UPDATE OR REPLACE u SET a = 100` leaves the one row `(100, 3)`; `changes()` is 3.
- `EXPLAIN QUERY PLAN UPDATE u SET a = 5` gives `SCAN u`, with no `WHERE`, also with the index
  `ub` on `b`. With `WHERE b > 0` it gives `SEARCH u USING INDEX ub (b>?)`, and with
  `WHERE a + 0 > 0` it gives `SCAN u`.
- With the index `ub` on `b` and the rows `(1, 30)`, `(2, 20)`, `(3, 10)`: `UPDATE OR FAIL u SET
  a = 7 WHERE b > 0` changes `(3, 10)` and fails at `(2, 20)`, and `UPDATE OR IGNORE v SET a = 100
  WHERE b > 0` changes `(3, 10)`: SQLite reads the rows in the order of `ub`. The engine does
  not follow an index, so such an `UPDATE` is an error here when two rows or more change and
  can clash in a unique index (the check `independent`).
- In the same table, `UPDATE OR FAIL v SET a = 7, b = b + 1 WHERE b > 0` changes the row of rowid
  1 first, `UPDATE OR FAIL v SET a = 8 WHERE a > 0` too, and `UPDATE OR REPLACE u SET a = 100
  WHERE b > 0` leaves `(100, 10)`: when the statement changes a column of the index that it
  reads, or has the rule `REPLACE`, SQLite first makes the list of the rowids and then changes
  the rows in the order of the rowids.
- `UPDATE OR FAIL u SET a = 8 ORDER BY b DESC LIMIT 3` and `... ORDER BY b ASC LIMIT 3` both
  change the row of rowid 1 first: with a `LIMIT` the rows change in the order of the rowids.

The primary key. On `p(a INTEGER PRIMARY KEY, b INTEGER)` with `(1, 1)`, `(2, 2)`, `(3, 3)`:
- `UPDATE p SET a = a + 1` gives "UNIQUE constraint failed: p.a".
- `UPDATE OR REPLACE p SET a = a + 1` leaves `(4, 1)`, and `changes()` is 3: the row of rowid 1
  goes to 2 and removes the row 2, then the row of rowid 2 is that row and goes to 3, and so on.
  SQLite finds each rowid of its list in the table of now.
- On `p` with `(4, 1)`, `(1, 10)`, `(3, 30)`: `UPDATE OR IGNORE p SET a = a + 2` gives `(1, 10)`,
  `(5, 30)`, `(6, 1)`.
- With `CREATE INDEX pb ON p(b)`: `UPDATE OR FAIL p SET a = 50 WHERE b > 0` gives the error and
  keeps `(50, 10)`, the row of the lowest rowid. On `p2` with `(1, 30)`, `(2, 20)`, `(3, 10)`
  and an index on `b`, `UPDATE OR FAIL p2 SET a = 5 WHERE b > 0` keeps `(5, 30)`.

`FROM`:
- On `n(a, b)` with `(1, 0)`, `(2, 0)`, `(3, 0)` and `m(k, v)` with `(1, 100)`, `(1, 200)`,
  `(2, 300)`, `(2, 300)`: `UPDATE n SET b = m.v FROM m WHERE m.k = n.a` gives `(1, 200)`,
  `(2, 300)`, `(3, 0)` and `changes()` 2. Each row changes one time. The row 1 matches two rows
  with other values, and lang_update.html says that "only one of those output rows is used" and
  that the one "is arbitrary": that is an error here. The same values are one change.
- `UPDATE n SET b = x.b + 1 FROM n AS x WHERE x.a = n.a + 1` on `(1, 200)`, `(2, 300)`, `(3, 0)`
  gives `(1, 301)`, `(2, 1)`, `(3, 0)`.
- `UPDATE n SET b = 5 FROM n` gives "target object/alias may not appear in FROM clause: n".
- `UPDATE n SET b = n.b FROM m, m AS m2 WHERE m.k = n.a AND m2.k = n.a` and
  `UPDATE n AS q SET b = 1 FROM m WHERE m.k = q.a` give `changes()` 2.
- On `ts(a, b)` with a unique index on `a` and `(1, 30)`, `(2, 20)`, `(3, 10)`, and `s(k, v)`
  with `(30, 7)`, `(20, 7)`, `(10, 8)`: `UPDATE ts SET a = s.v + ts.a * 100 FROM s WHERE s.k =
  ts.b` gives `(107, 30)`, `(207, 20)`, `(308, 10)`. `UPDATE OR FAIL t SET a = s.v FROM s WHERE
  s.k = t.b` on the same rows keeps `(7, 30)`: the order of a join is not known here, so a
  statement whose rows can clash is an error here.
- SQLite runs `UPDATE ts SET b = s.v FROM s JOIN s AS s2` and `UPDATE ts SET a = s.v FROM s
  LIMIT 1`. A `JOIN` and a `LIMIT` with `FROM` are errors here, and so is an `UPDATE` with `FROM`
  of the `INTEGER PRIMARY KEY`.
