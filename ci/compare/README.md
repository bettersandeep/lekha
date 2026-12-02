# ci/compare

`compare.py` runs the SQL of `gen.py` on lekha and on SQLite 3.46.1, and counts each difference.
`docs/compare.md` has the classes, the gate set, the other groups and how to read the report.
`gen_main.py` is a frozen copy of `gen.py` of main before #254. `test_compare.py` checks with it that each group but `write` still makes the same cases, byte for byte.
A ticket that changes another group on purpose copies its new `gen.py` to `gen_main.py` in the same pull request.

## The group `write`

Since #254, a `write` case makes tables with the parts of `CREATE TABLE` that lekha supports, so its writes reach the comparison.
Before, each case started with a `CREATE TABLE` with `TEXT`, `REAL`, `UNIQUE`, `NOT NULL` or `CHECK`, which lekha rejects, and the rest of the case was skipped.

A case has 10 statements:

- `CREATE TABLE t1` with the columns `a`, `b` and `c`, each `INTEGER`, some with `DEFAULT` and an integer or `NULL`. In 60% of the cases the first column is `id INTEGER PRIMARY KEY`.
- In half of the cases, `CREATE UNIQUE INDEX u1 ON t1` on `b`, on `c`, or on `b, c`. The column `a` is never in it.
- `CREATE TABLE t2 (id INTEGER PRIMARY KEY, a INTEGER, b INTEGER)` and one `INSERT` of 1 to 6 rows with the keys 1, 2, 3 and so on.
- Then writes to `t1`, each one followed by `SELECT * FROM t1`. The first write is an `INSERT`.
  - `INSERT`, `INSERT OR ROLLBACK`, `OR ABORT`, `OR FAIL`, `OR IGNORE`, `OR REPLACE` and `REPLACE`, with a column list and `VALUES`, with `VALUES` for each column, with only the key, or with `SELECT ... FROM t2 ... ORDER BY t2.id`.
  - `INSERT INTO t1 DEFAULT VALUES`, only when `t1` has no `INTEGER PRIMARY KEY`.
  - `UPDATE` and `UPDATE OR ROLLBACK`, `OR ABORT`, `OR IGNORE`, `OR REPLACE` of one or two columns, with or without `WHERE`.
  - `UPDATE t1 SET ... FROM t2 WHERE t1.<column> = t2.id`.
  - `DELETE FROM t1`, with or without `WHERE`.
- Between the writes, `BEGIN`, then `COMMIT` or `ROLLBACK`. A `ROLLBACK` is followed by `SELECT * FROM t1` when the case has room for it.

The values are the integers -2, -1, 0, 1, 2, 3, 5 and 7 and `NULL`, and the key takes the values 1 to 8, so an `INSERT` has conflicts.
An expression has columns, those values, `+ - * / %`, the comparisons, `AND`, `OR`, `NOT`, `IS NULL`, `BETWEEN`, `IN` with a list, `CASE`, `abs`, `coalesce` and `nullif`.
Each operand that is not a name or a value has parentheses, and the right operand of `*` is a value, so no value grows to an integer overflow.

These rules keep one right answer for each statement:

- An `UPDATE` sets no column of the unique index and no key, and has no `OR FAIL`: SQLite checks a unique column after each row, so the order of the rows would decide the result.
- `INSERT ... SELECT` orders by `t2.id`, so the order of its rows, and so which row clashes with which, is the one right order.
- `UPDATE ... FROM` joins on `t2.id`, which is unique, so each row of `t1` matches one row of `t2` at most.

The `write` cases have no text, no real number, no upsert (`ON CONFLICT`), no `RETURNING`, no `NOT NULL` and no `CHECK`: lekha rejects them, and the first one would skip the rest of the case.
