# How complete is lekha, against SQLite's whole test suite

Measured on 30 Nov 2026, on the engine at commit `d10588e`.

SQLite's sqllogictest suite has 622 test files in 14 parts, 1.1 GB in total.
lekha's score comes from two of these parts, and it is 100% there.
This file is the measure for all parts: a sample of each one, with the same harness that makes the score.

## The result

| Part of the suite | Files in the sample | Records that pass | Of | Percent |
|---|---|---|---|---|
| `random/expr` | 1 | 10,012 | 10,012 | 100.0 |
| `random/select` | 1 | 10,012 | 10,012 | 100.0 |
| `random/aggregates` | 2 | 14,810 | 20,024 | 74.0 |
| `random/groupby` | 2 | 25 | 20,024 | 0.1 |
| `select1` to `select5` | 5 | 69 | 10,706 | 0.6 |
| `evidence` | 12 | 54 | 489 | 11.0 |
| `index/between` | 1 | 0 | 3,792 | 0.0 |
| `index/commute` | 1 | 0 | 4,261 | 0.0 |
| `index/delete` | 1 | 0 | 10,907 | 0.0 |
| `index/in` | 1 | 0 | 10,038 | 0.0 |
| `index/orderby` | 1 | 0 | 10,052 | 0.0 |
| `index/orderby_nosort` | 1 | 0 | 10,052 | 0.0 |
| `index/random` | 1 | 0 | 1,032 | 0.0 |
| `index/view` | 1 | 0 | 10,622 | 0.0 |
| **All parts of the sample** | 31 | **34,982** | **132,023** | **26.5** |

The files of `random/expr` and `random/select` in this sample are not the files of the score and not the files of the unseen check.
They are a seventh and an eighth file, and each one passes in full.

## What is missing, by the number of records that it stops

A record that fails gives an error text, so the missing parts can be counted.
One missing part can hide the next one: a table that the engine cannot make stops each later query on it.

| Records | Error of the engine | What is missing |
|---|---|---|
| 41,955 | `unsupported character` | Real literals such as `562.42` and text such as `'abc'`, with `FLOAT` and `TEXT` columns |
| 19,998 | `unsupported syntax at Word("GROUP")` | `GROUP BY` |
| 18,719 | `no such table` | Follows from a `CREATE TABLE` that failed: `PRIMARY KEY`, `UNIQUE`, `VARCHAR`, `FLOAT`, `TEXT` |
| 5,142 | `the aggregate function ... is not supported in a statement with a table` | `COUNT`, `SUM`, `MIN`, `MAX`, `AVG` over the rows of a table |
| 2,407 | `unsupported syntax at Word("SELECT")`, `Word("EXISTS")`, `LeftParen` | Subqueries |
| 1,716 | `unsupported syntax at Word("INDEX")` | `CREATE INDEX` |
| 1,182 | `unsupported syntax at Word("abs")` | The function `abs` |
| 1,150 | `unsupported syntax at Word("DROP")` | `DROP TABLE`, `DROP INDEX`, `DROP VIEW`, `DROP TRIGGER` |
| 1,144 | `unsupported syntax at Word("ORDER")` | `ORDER BY` |
| 750 | `unsupported syntax at Word("DELETE")` | `DELETE` |
| 751 | a wrong number of rows | Follows from an `INSERT` with a column list that failed, in `select2` and `select3`. The tables are empty there |

## Wrong values

In each file where the engine made the tables and the rows, no record gave a wrong value.
The 751 records with a wrong number of rows are all in two files where the `INSERT` statements failed with an error first.

## How it was measured

- The files are from https://github.com/gregrahn/sqllogictest at commit `c93ac416f05635ff5cc490009add936d9753d01d`.
- For each part with many files, the sample has the smallest file, or the first one or two files.
- The harness is `tests/slt.rs` with one change for this measure: a limit of 2,000,000,000 row combinations for one file, so that a join of many tables is an error and not a run with no end.
- The run was in a container with no network.

## How to repeat it

1. Take the 31 files below from the source above, and put them under `tests/slt/` in a copy of this repo.
2. Add one line for each file to `tests/slt/baseline.txt` in that copy, with the count 0.
3. In `tests/slt.rs` of that copy, add this line after the line `let mut db = Database::new();` of the function that runs each file: `db.set_row_combination_limit(2_000_000_000);`
4. Run `SLT_FAILURES=100000000 cargo test --release --locked --test slt -- --nocapture`. The test fails, because the baseline has the count 0. Its output has one line `slt: <file> <passed>/<applicable>` for each file, and each record that fails with what the engine gave.

The repo does not have these files or that line: the copy is only for this measure.

The 31 files, as paths below `test/` of the source:

- `evidence/slt_lang_dropindex.test`
- `evidence/slt_lang_droptrigger.test`
- `evidence/slt_lang_droptable.test`
- `evidence/slt_lang_dropview.test`
- `evidence/slt_lang_replace.test`
- `evidence/slt_lang_reindex.test`
- `evidence/slt_lang_createview.test`
- `evidence/in2.test`
- `evidence/slt_lang_update.test`
- `evidence/slt_lang_createtrigger.test`
- `evidence/slt_lang_aggfunc.test`
- `evidence/in1.test`
- `index/between/1000/slt_good_0.test`
- `index/commute/10/slt_good_10.test`
- `index/delete/1/slt_good_0.test`
- `index/in/10/slt_good_5.test`
- `index/orderby/10/slt_good_4.test`
- `index/orderby_nosort/10/slt_good_14.test`
- `index/random/1000/slt_good_4.test`
- `index/view/10000/slt_good_0.test`
- `random/aggregates/slt_good_0.test`
- `random/aggregates/slt_good_1.test`
- `random/expr/slt_good_5.test`
- `random/groupby/slt_good_0.test`
- `random/groupby/slt_good_1.test`
- `random/select/slt_good_5.test`
- `select2.test`
- `select1.test`
- `select5.test`
- `select3.test`
- `select4.test`

## Limits of this measure

- It is a sample of 31 of 622 files.
- A pass rate of 0.0 for a part says that the first missing piece stops the whole file. It does not say how much work is left behind that piece.
- SQLite does much that no part of this suite tests: storage on disk, transactions, more than one connection.
