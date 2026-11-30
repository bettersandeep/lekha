# How complete is lekha, against SQLite's whole test suite

Measured on 30 Nov 2026, on the engine at commit `bfd266d`.

SQLite's sqllogictest suite has 622 test files in 14 parts, 1.1 GB in total.
This file is the measure for 618 of them, with the harness that makes the score.
The other four are the files that no agent sees: `random/expr/slt_good_1.test`, `random/expr/slt_good_2.test`, `random/select/slt_good_1.test` and `random/select/slt_good_2.test`.
They are not in this run, because the run gives its files to the code of the agents.
`tests/slt/fullsuite.txt` holds the count of each file, and the runner checks it on each ticket.

## The result

| Part of the suite | Files | Files that pass in full | Records that pass | Of | Percent |
|---|---|---|---|---|---|
| `random/expr` | 118 | 118 | 1,180,342 | 1,180,342 | 100.00 |
| `random/select` | 125 | 114 | 1,224,287 | 1,224,299 | 99.99 |
| `random/aggregates` | 130 | 0 | 1,288,413 | 1,292,350 | 99.70 |
| `random/groupby` | 14 | 0 | 129,552 | 133,338 | 97.16 |
| `select1` to `select5` | 5 | 3 | 7,534 | 10,706 | 70.37 |
| `evidence` | 12 | 1 | 196 | 489 | 40.08 |
| `index/between` | 13 | 13 | 124,618 | 124,618 | 100.00 |
| `index/commute` | 52 | 52 | 514,321 | 514,321 | 100.00 |
| `index/delete` | 14 | 14 | 160,942 | 160,942 | 100.00 |
| `index/in` | 13 | 13 | 132,907 | 132,907 | 100.00 |
| `index/orderby` | 31 | 31 | 312,955 | 312,955 | 100.00 |
| `index/orderby_nosort` | 49 | 49 | 495,167 | 495,167 | 100.00 |
| `index/random` | 26 | 4 | 199,498 | 208,168 | 95.84 |
| `index/view` | 16 | 1 | 26,609 | 109,229 | 24.36 |
| **All 14 parts** | 618 | 413 | **5,797,341** | **5,899,831** | **98.26** |

Each file parses.
1 file has no record that applies to SQLite: `index/view/10/slt_good_0.test`.

### After ticket #154

Ticket #154 built aggregate functions with `GROUP BY`, each form of an `ORDER BY` term, and `LIMIT`.
Measured on 30 Nov 2026 with `yt fullsuite`, on the work of that ticket: 5,799,855 of 5,899,831 records pass, 98.31%, and that is 2,514 more.
The count of five files changed, each one in `random/groupby`, and no count went down:

| File | Before | After |
|---|---|---|
| `random/groupby/slt_good_8.test` | 9,875 | 9,948 |
| `random/groupby/slt_good_9.test` | 9,661 | 9,940 |
| `random/groupby/slt_good_10.test` | 9,568 | 9,943 |
| `random/groupby/slt_good_11.test` | 9,598 | 9,852 |
| `random/groupby/slt_good_12.test` | 8,299 | 9,832 |

So `random/groupby` has 132,066 of 133,338 records, 99.05%, and 413 files still pass in full.
The table above and the table of the errors below are the measure of before that ticket. The errors were not counted again: the engine has no text `an aggregate function in a SELECT with GROUP BY is not supported` now.

## The failed records, by the error of the engine

A record that fails gives an error text, so the missing parts can be counted.
Numbers in a text are `<n>`, and the name of a table is left out.
One missing part can hide the next one: a table that the engine cannot make stops each later query on it.

| Records | Error or result |
|---|---|
| 43,748 | `unsupported syntax at Word("VIEW")` |
| 24,337 | `no such table` |
| 10,239 | `unsupported syntax at Word("UNION")` |
| 8,092 | `unsupported syntax at LeftParen` |
| 7,159 | `text in an expression is not supported` |
| 2,586 | `an aggregate function in a SELECT with GROUP BY is not supported` |
| 1,632 | `too many row combinations: this SELECT reads <n>, the statements before it read <n>, and the limit is <n>` |
| 1,595 | a text value in a column of type `I` |
| 1,199 | `a column that is not in the GROUP BY is not supported` |
| 540 | `too many row combinations: this SELECT reads more than <n>, the statements before it read <n>, and the limit is <n>` |
| 375 | `unsupported syntax at Word("JOIN")` |
| 249 | `unsupported syntax at Word("EXCEPT")` |
| 232 | `unsupported syntax at Word("INTERSECT")` |
| 189 | `unsupported syntax at Word("LEFT")` |
| 159 | `unsupported syntax at Word("INNER")` |
| 52 | `IN with a right side that is not a list in parentheses is not supported` |
| 28 | a different result |
| 14 | `unsupported character at byte <n>` |
| 11 | `unsupported syntax at Word("TRIGGER")` |
| 11 | `unsupported syntax at Word("UPDATE")` |
| 11 | `unsupported syntax at Word("total")` |
| 10 | `unsupported syntax at Word("NOT")` |
| 6 | `unsupported syntax at Word("x")` |
| 5 | `unsupported syntax at Word("UNIQUE")` |
| 2 | `the operator << is not supported` |
| 2 | `unsupported syntax at Word("OR")` |
| 2 | `unsupported syntax at Word("REPLACE")` |
| 2 | `unsupported syntax at Word("group_concat")` |
| 1 | `unsupported syntax at Word("REINDEX")` |
| 1 | `unsupported syntax at Word("TEMP")` |
| 1 | `unsupported syntax at Word("TEMPORARY")` |

"A text value in a column of type `I`" is a query of type `I` that gives a text value, for example the value of a `TEXT` column.
`render` of `tests/slt.rs` has no rendering for a text value in a column of type `I`, so the record fails.
"A different result" is a value or a number of rows that is not the expected one.
There are 28 such records, in `evidence/in1.test`, `evidence/slt_lang_aggfunc.test`, `evidence/slt_lang_replace.test`, `evidence/slt_lang_update.test`.
28 of them come after a `statement ok` record of the same file that failed.
Such a record reads a table that the failed statement would have made or filled, so the value is correct for the table that the engine holds.
A record with a different result and no failed statement before it would be a wrong value. A wrong value is always a bug.

## How it was measured

- The files are from https://github.com/gregrahn/sqllogictest at commit `c93ac416f05635ff5cc490009add936d9753d01d`, 618 of the 622 files below `test/`.
  `tests/slt/FULLSUITE.SHA256` has the sha256 of each one.
- The harness is `tests/slt.rs` with `SLT_DIR`.
  Each file gets a new database with a limit of 2,000,000,000 row combinations.
- The run was in the Rust container `yantra-rust:1.96.1`, with no network and the files read-only.

## How to repeat it

1. Put the 618 files of `tests/slt/FULLSUITE.SHA256` in a folder, with their paths below `test/` of the source, for example `<folder>/select1.test`.
   Check them with `sha256sum -c tests/slt/FULLSUITE.SHA256` in that folder.
2. In the repo, run `SLT_DIR=<folder> SLT_BASELINE=tests/slt/fullsuite.txt cargo test --release --locked --test slt -- --exact slt --nocapture`.
   It prints the line `slt: <file> <passed>/<applicable>` for each file and `slt total: <passed>/<applicable>`, and fails when a count is not equal to `tests/slt/fullsuite.txt`.
3. Add `SLT_FAILURES=100000000` to print each record that fails, with the error of the engine.

In the yantra runner, `yt fullsuite` runs step 2 on the files in the state directory of the runner.

## Limits of this measure

- A low pass rate for a part says that a missing piece stops many records of it. It does not say how much work is left behind that piece.
- SQLite does much that no part of this suite tests: storage on disk, transactions, more than one connection.
