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

Each function argument is computed, so an error in an argument is an error for the statement.
SQLite 3.49.1 does not compute the arguments of `COALESCE` after the first one that is not NULL:
`SELECT COALESCE(1, abs(-9223372036854775807 - 1))` gives 1 there and an error here.

Each part of a `CASE` is computed too, by the same decision as for `COALESCE`.
SQLite 3.46.1 does not compute the parts after the first match:
`SELECT CASE WHEN 1 THEN 2 ELSE abs(-9223372036854775807 - 1) END` gives 2 there and an error here.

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
when SQLite's result does not depend on it. Only an `IN` removes such an error.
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
The right operand is computed in each case, so an error in it is an error for the statement.

## Parser::and

In `src/select.rs`.

`equality {AND equality}`

SQLite 3.46.1: `SELECT NULL AND 0, 0 AND NULL, NULL AND 1, 1 AND NULL, NULL AND NULL` gives
`0, 0, NULL, NULL, NULL`, and `SELECT 2 AND - 3` gives 1.
There is no level for `NOT` between this one and `equality`.
A `NOT` is read in `unary`, and the comment there says why.

An `AND` with the integer literal 0 as an operand is the literal 0 for SQLite's parser,
with height 1. The section `Shape` has the queries.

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

Only a list in parentheses is supported. A subquery and a table name on the right
side give a value in SQLite and an error here, and so does a row value on a side.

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
This is not the rule for an element that is an error in SQLite too. No such element can
be written here. For `abs(-9223372036854775807 - 1)` as `E`, SQLite 3.46.1 gives 1 for
`1 IN (1, E)` and "integer overflow" for `1 IN (E, 1)`, `1 IN (2, 1, E)` and
`NULL IN (1, E)`.
A list has no limit on its length here. SQLite 3.46.1 gives 1 for a list of 2001
elements, so the limit of the result columns is not a limit of the list.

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

A comment in the body of `Rules::aggregate` in `src/select/rules.rs`, above the error for an aggregate function in a statement with a table:

"An aggregate sees one value" is the rule of a SELECT without FROM only. With the
rows of a table an aggregate function needs all rows, and that is not built.
In the VALUES of an INSERT, SQLite 3.46.1 gives "misuse of aggregate function
COUNT()" for `INSERT INTO t VALUES(COUNT(*), 1)`, and the same for `MAX(1)`.
In a WHERE it gives "misuse of aggregate function MAX()" for
`SELECT a FROM t WHERE MAX(a) > 0`.

A comment in the body of `Rules::aggregate`, above the error for an aggregate function inside an aggregate function:

SQLite 3.49.1 gives "misuse of aggregate function COUNT()" for `SELECT MAX(COUNT(*))`.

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

Each part is computed, so an error in a part that SQLite does not compute is an error here.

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

The text is cut at each `;`. This engine has no string literal and no comment, and a
statement with one of them is an error. So a script with a `;` inside one of them is
an error too, with another text.

- One `;` after the last statement is allowed. A text with no statement is an error.
- An empty statement between two `;` is an error.
- The script stops at the first statement that is an error, and the tables keep the
  changes of the statements before it. The error text starts with `statement <n>: `,
  where `<n>` counts from 1. A script with one statement gives the error of `execute`
  with no such start, so one statement has one answer with and without the script.

A byte number in an error text is the place in the whole script.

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

A real number comes only from `CAST ( ... AS REAL )`, from `AVG` and from arithmetic with a
real operand. There is no real literal, and integer overflow is an error and not a real
number (the decision of ticket #2).
Each real number is finite: `finite` is the one place that makes a real result of
arithmetic, and it gives an error for an infinity and for a NaN.
SQLite 3.46.1 keeps an infinity: the product of 17 times
`CAST ( 9223372036854775807 AS REAL )` has the type `real` there.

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

The sections of that file are `resolve`, `star`, `Key`, `Parser::column`, `Parser::table_list`, `Parser::items`, `find`, `create`, `insert` and `select_from`.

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

## create

In `src/select/tables.rs`.

Runs `CREATE TABLE <name> ( <column> INTEGER {, <column> INTEGER} )`.

Each other form of https://www.sqlite.org/lang_createtable.html is an error here, also
where SQLite makes a table: another type or no type, a constraint, `IF NOT EXISTS`, `TEMP`,
`AS SELECT`, a schema name, `WITHOUT ROWID` and `STRICT`. A name that is a keyword of
SQLite is an error for the table and for a column.
Measured on SQLite 3.46.1:
- `CREATE TABLE t(a INTEGER)` for a table that exists gives "table t already exists".
- `CREATE TABLE d(a INTEGER, A INTEGER)` gives "duplicate column name: A".
- `CREATE TABLE sqlite_x(a INTEGER)` and `CREATE TABLE SQLITE_y(a INTEGER)` give "object
  name reserved for internal use", and `CREATE TABLE sqlitex(a INTEGER)` and a column with
  the name `sqlite_a` work.
- `CREATE TABLE e()` and `CREATE TABLE k(a INTEGER,)` are syntax errors.

## insert

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

Runs `INSERT INTO <name> VALUES ( <expr> {, <expr>} ) {, ( <expr> {, <expr>} )}`.

Each other form of https://www.sqlite.org/lang_insert.html is an error here, also where
SQLite adds a row: a column list after the table name, `DEFAULT VALUES`, a `SELECT`,
`INSERT OR REPLACE`, `REPLACE INTO`, a schema name, an alias and `RETURNING`.
A value is an integer or NULL. A real value is an error: SQLite stores it in a column of
the type INTEGER as an integer when that loses nothing, and that rule is not built.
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

## select_from

In `src/select/tables.rs`. The section `mod tables` has the tables of the measurements.

Runs `SELECT [ALL | DISTINCT] <items> FROM <tables> [WHERE <expr>]`.
`from_at` is the index of the `FROM`. `Parser::items` and `Parser::table_list` have the
syntax of the two lists.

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

An aggregate function is an error. SQLite gives one row for `SELECT COUNT(*) FROM t`, and
`Parser::call` has the reason for the error.

`limits` has the two limits of the database. They are limits of this engine and not of
SQLite. The number of row combinations is the product of the row counts of the tables of
the `FROM`, also when a `WHERE` keeps few of them: the engine reads each one. The
statement is an error before it reads the first one when that number takes the count of
the database above the limit. Each error of the syntax and of the names comes first.

## lex_from

In `src/lexer.rs`.
The comment above this function has no measurement. Two comments in the function body have one.

A comment in the function body, above the lines for `=`:

The spellings of the comparison operators are from section 2 of
https://www.sqlite.org/lang_expr.html.
The two characters of an operator have no white space between them:
SQLite 3.46.1 gives a syntax error for `1 < > 2`, `1 < = 2` and `1 = = 1`.

A comment in the function body, above the lines for `.`:

A `.` that touches a number is a part of a real literal, such as `1.5`, `1.`
and `.5`. There is no real literal, so that is an error and not three tokens.
SQLite 3.46.1 gives the column for `SELECT t . a FROM t`, so white space can
be on the two sides of the `.` of a name.
The text of the error is the one from before the `.` was a token: a test of
`server/src/lib.rs` and a test of `site/wasm/src/lib.rs` compare it.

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
