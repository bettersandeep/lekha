# The comparison with SQLite

`ci/compare/` runs generated SQL on lekha and on real SQLite, and counts each difference.
It is a second measure, next to the score of the sqllogictest files.
Those files test a small part of SQL: they test no text function, no date function, few writes and no schema change.
The generator writes SQL for these parts too.

## The oracle

The oracle is SQLite 3.46.1, the `sqlite3` module of Python in the Docker image `python:3.13-slim`.
CI pins that image by its digest, `python:3.13-slim@sha256:7249d5587b78209a006dc4a3b5340678f84ea729239193aa559962cd8c1fce50`, because a new image under the same tag can have another SQLite.
A change of the digest is a change of the oracle.
It is the same SQLite as `yt sqlite` and as each measurement in `docs/sqlite-measurements.md`.
`compare.py` stops with exit code 3 and a message when `sqlite3.sqlite_version` is not `3.46.1`.
The oracle changes only in a pull request that changes the line `ORACLE` in `ci/compare/compare.py` and `tests/compare/baseline.txt` together.

## The protocol

`compare.py` runs lekha as `<binary> run`, with the protocol of the section "The command line" of `README.md`.
It writes all cases of a run to one `lekha run` process: one statement per line, and an empty line between two cases.
It runs the same statements on a new in-memory `sqlite3` database for each case, with `isolation_level=None`.
The time limit for the whole run of lekha is 120 seconds.
Each line of the output of lekha must have the exact form of the protocol, and must be UTF-8.
A value is `null`, `int <decimal>`, `real <text>` or `text <hex>`, with one space after the kind, and a real is the text of Rust's `{:?}`.
A line after the last `end` breaks the protocol too, and the last statement of the run gets the crash.

## The command

```
python3 ci/compare/compare.py --lekha <binary> [--group <name>]... [--seed <n>] [--cases <n>] [--show <n>] [--check <baseline file>]
```

Without `--group`, it runs each group.
Without `--seed` and `--cases`, it runs the gate set.
`--cases <n>` is the number of cases of each group for each seed.
The exit code is 0, 1 when `--check` fails, 2 for wrong arguments, and 3 when the SQLite is not the oracle.

## The classes

Each statement gets one class.

- `same`: both sides ran and gave the same rows.
- `both-error`: both sides gave an error. The error texts can differ.
- `lekha-error`: SQLite ran it and lekha gave an error. This is the backlog, and it is allowed.
- `wrong`: both ran and the rows differ, or lekha ran it and SQLite gave an error. A wrong statement is a guessed value.
- `crash`: lekha wrote `error panic`, `error skipped after a panic`, an output that does not follow the protocol, no `end` for the case, or no output within the time limit.
- `skipped`: an earlier statement of the case was not `same` and not `both-error`.

After such a statement, the two databases can hold different rows, so each later statement of the case is `skipped` on both sides.
`skipped` is never `wrong`.
A panic or a broken answer after such a statement is `skipped` too, so it does not count as a crash.
The report counts these on their own `compare info:` line, so they are not hidden.
When the output of lekha breaks the protocol, the reading goes on after the next line `end`.

Two results are the same when they have the same number of rows and each row has the same values.
A value is the same when the kind is the same and the value is equal.
An `int` is never the same as a `real`.
A `real` is equal when `float()` of the lekha text is equal to the Python float of SQLite.
A `text` is equal byte for byte: the UTF-8 bytes of lekha against the bytes of SQLite.
A blob of SQLite is never the same as a value of lekha, because lekha has no blob.
A statement that SQLite runs with no result columns is `ok 0` on the lekha side.

The rows are compared as a multiset, unless the generator marks the query as ordered.
The generator marks a query as ordered only when its `ORDER BY` names each result column with the collation `BINARY`, so that two orders of the rows cannot both be right.

## The groups

Each group has its own grammar in `ci/compare/gen.py`.

- `expr`: a `SELECT` without `FROM`, with literals, the operators of section 2 of https://www.sqlite.org/lang_expr.html, `CASE`, `CAST`, `BETWEEN`, `IN`, `LIKE`, `GLOB`, `IS`, `||`, and the scalar functions of https://www.sqlite.org/lang_corefunc.html that give the same result each time.
- `select`: one to three tables with `INTEGER`, `REAL`, `TEXT` and untyped columns, 0 to 20 rows with NULLs, `WHERE`, `DISTINCT` and each join.
- `aggregate`: `count`, `sum`, `total`, `min`, `max`, `avg`, `group_concat` with `ORDER BY` inside, `GROUP BY`, `HAVING` and `DISTINCT` arguments.
- `order`: `ORDER BY` with terms, numbers, `ASC`, `DESC`, `NULLS FIRST`, `NULLS LAST`, `COLLATE`, `LIMIT` and `OFFSET`.
- `subquery`: `IN (SELECT ...)`, `EXISTS`, scalar and correlated subqueries, a subquery in `FROM`, `WITH` and `WITH RECURSIVE`.
- `compound`: `UNION`, `UNION ALL`, `EXCEPT`, `INTERSECT` and `VALUES`.
- `write`: `CREATE TABLE` with the column types and constraints that lekha supports (`INTEGER`, `INTEGER PRIMARY KEY`, `DEFAULT`, unique indexes), then `INSERT` in each form (`VALUES`, `DEFAULT VALUES`, `SELECT`), `INSERT OR <conflict>`, `REPLACE`, `UPDATE`, `UPDATE OR <conflict>` and `UPDATE ... FROM`, `DELETE`, `BEGIN`, `COMMIT` and `ROLLBACK`, with `SELECT * FROM` a table after the writes. Since #254 it makes no upsert (`ON CONFLICT`) and no `RETURNING`: lekha does not support them, so a case with them would compare nothing.
- `schema`: `CREATE INDEX`, `CREATE VIEW`, `CREATE TRIGGER`, `DROP` and `ALTER TABLE`, then queries on the result.

A case is the statements of one new database: first the statements that make and fill the tables, then the queries.
So a feature that lekha lacks in a query does not skip the other queries of the case.
A case of `expr` has one statement, because it has no table.
A case of each other group has 10 statements.
Half of the cases with tables have only `INTEGER` columns with integers and NULL.

The cases of a group depend only on the group name, the seed and the case number, through `random.Random("<group>:<seed>:<case>")`.
They are the same on each machine and in each Python run.
No grammar uses a function whose result changes from run to run: `random`, `randomblob`, `changes`, `total_changes`, `last_insert_rowid` and the date functions.
Each grammar makes SQL that SQLite runs in most cases, and some statements that SQLite rejects.

The generator does not write a query that has two right answers:

- `sum`, `total` and `avg` read a column, or a column with `+`, `-` or `*` and a column or a small table literal. A large literal could overflow in one order of the rows and not in the other.
- A real in a table is an exact binary fraction that is not a whole number. So a sum does not depend on the order of the rows, and an integer and a real in a column are never equal.
- `group_concat` orders by its own column.
- A scalar subquery has an aggregate, or `ORDER BY 1 LIMIT 1`.
- A `LIMIT` comes only after an `ORDER BY` that gives one right order.
- `INSERT ... SELECT` orders by a unique column, because the order gives the rowids.
- An `UPDATE` sets no unique column and has no `OR FAIL`, because SQLite checks those after each row.

A unit test runs the gate set on a fake lekha that reads the rows of each scan in reverse order, and gets no `wrong` statement.

## The gate set

The gate set is fixed: seeds 1 to 4, and the cases that give 500 statements for each seed.
That is 2,000 statements for each group, and 16,000 in all.
`tests/compare/baseline.txt` has one line for each group: `<group> <agree> <wrong>`, the numbers of the gate set on the engine of `main`.
`--check <baseline file>` exits with code 1 when, for a group, `agree` or `wrong` is not equal to the baseline, or `crash` is not 0.
It prints which number differs and the number to write.
It also exits with code 1 when the baseline and the run do not have the same groups.

CI runs the gate set after the cargo tests.
That step is a fast signal only, because `.github/workflows/ci.yml` and `ci/compare/` come from the pull request.
The gate that counts is the check of the runner, which takes `ci/compare/` from `origin/main`.

## How to read the report

```
compare: <group> agree <a> wrong <w> lekha-error <e> crash <c> of <n>
compare total: agree <a> wrong <w> lekha-error <e> crash <c> skipped <s> of <n>
compare info: <t> of <b> both-error statements have the same error text on both sides
compare info: <k> panics or broken answers of lekha come after a difference, so they are skipped
```

There is one `compare:` line for each group, and `agree` is `same` plus `both-error`.
`of <n>` counts each statement of the group, also the skipped ones.
The line `compare total:` has the totals, with the skipped statements.
The two lines `compare info:` are for information only.
The comparison does not need the same error text.
The second line counts each case where the first panic or broken answer of lekha came after a difference.

`--show <n>` prints the first `<n>` statements of the classes `wrong` and `crash` of each group, then of `lekha-error`.
Each one has the statements of its case up to it, with `>` in front of it, the class, the SQLite answer and the lekha answer.
An answer shows the first 10 rows: `NULL`, an integer, a real with a decimal point or an exponent, a text in quotes, or a blob as `x'...'`.
For a `wrong` statement with rows on both sides, the line `first difference:` shows the first row that differs, with its number from 1.
The rows of a multiset are sorted first, so the number counts the sorted rows.

## Write the baseline

Build lekha for Linux in the Rust container, then write the `compare:` lines of the gate set as the baseline.
A build on a Mac does not run in the Python container.

```
mkdir -p target/release
docker run --rm --network none -v "$PWD":/src:ro -v "$PWD/target/release":/out yantra-rust:1.96.1 sh -c 'cp -r /src /tmp/w && cd /tmp/w && cargo build --release --locked --offline && cp target/release/lekha /out/lekha'
docker run --rm --network none -v "$PWD":/src:ro python:3.13-slim@sha256:7249d5587b78209a006dc4a3b5340678f84ea729239193aa559962cd8c1fce50 python3 /src/ci/compare/compare.py --lekha /src/target/release/lekha | sed -n 's/^compare: \([a-z]*\) agree \([0-9]*\) wrong \([0-9]*\) .*/\1 \2 \3/p' > tests/compare/baseline.txt
```

An engine pull request that raises `agree` writes the new number with the same command.

## A new group

A new group enters with a measure pull request that a person makes by hand.
It adds the grammar to `ci/compare/gen.py` and its name to `GROUPS`, and the line of the group to `tests/compare/baseline.txt`.
The line is the number that the gate set measures on the engine of `main`, with `agree` at 0 or more.
The unit tests of `ci/compare/test_compare.py` must pass, so at least 80% of 1,000 statements of the new grammar run on SQLite.
The pull request changes no file of the engine: `ci/guard.sh` stops a pull request that changes the engine and `ci/compare/` together.

## A long run outside CI

A run with other seeds finds differences that the gate set does not have.
It is not in CI and not in the baseline.
Run one seed at a time, because the time limit of 120 seconds is for the whole run:

```
for seed in 5 6 7 8; do docker run --rm --network none -v "$PWD":/src:ro python:3.13-slim python3 /src/ci/compare/compare.py --lekha /src/target/release/lekha --seed $seed --cases 2000 --show 20; done
```

A `wrong` or `crash` statement that such a run finds becomes a ticket for the engine.
