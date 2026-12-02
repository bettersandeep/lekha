# lekha

A small SQL database that gives the same answers as SQLite.
AI coding agents wrote all of its code, SQLite's public test suite scores it, and Qodo reviews each change before it merges.
"Lekha" is Sanskrit for a written record.

**Try it in your browser: https://bettersandeep.github.io/lekha/**

| | |
|---|---|
| Score on the test files in the repo | **290,637 of 307,849** records of 47 SQLite test files give the same answer as SQLite. `cargo test` prints it |
| Score on SQLite's whole test suite | **5,799,875 of 5,899,831** records of 618 of the 622 files of SQLite's sqllogictest suite, 98.31%. 414 files pass in full. [docs/completeness.md](docs/completeness.md) has the numbers for each part and what is missing |
| Test files that the agents never saw | **40,048 of 40,048** records of four files, with 0 wrong values, on `main` at `9a79383`. The check of `.claude/skills/unseen-check/` runs two of the files. A person runs the other two by hand with the same harness |
| Generated SQL compared with real SQLite | **2,736 of 16,000** statements agree with SQLite 3.46.1, with 0 wrong values and 0 crashes. 3,115 are an error in lekha, and 10,149 come after such an error in their case and are not run. [docs/compare.md](docs/compare.md) has the groups |
| When the engine cannot answer | An error. Never a guessed value |
| Code | Rust, with no dependencies |

## Contents

- [Try it](#try-it)
- [What it can do](#what-it-can-do)
- [How the score grew](#how-the-score-grew)
- [The factory](#the-factory)
- [The hackathon posts](#the-hackathon-posts)
- [Where things are](#where-things-are)
- [Reference: the exact rules of the engine](#reference)

## Try it

In the browser: https://bettersandeep.github.io/lekha/.
The button "Run" uses the engine in your browser.
The button "Ask the Pi" sends the same script to the same engine on a Raspberry Pi 5 with 8 GB in the project owner's home, which also serves https://lekha.bettersandeep.com/.
Each answer shows how long the engine took, and how long the whole run or request took.

From a terminal, with no install:

```
curl --data-binary 'CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1),(2),(3); SELECT a FROM t WHERE a > 1' https://lekha.bettersandeep.com/query
```

From the source, with Rust 1.96.1:

```
git clone https://github.com/bettersandeep/lekha && cd lekha
cargo test --locked -- --nocapture
```

The test prints the score of each test file, for example `slt: random/expr/slt_good_0.test 10012/10012`, and the line `slt total:`.
It takes about 2 minutes.

From the source, with Docker and no Rust on the machine:

```
docker build -t yantra-rust:1.96.1 -f yantra/rust.Dockerfile yantra
docker run --rm --network none -v "$PWD":/src:ro yantra-rust:1.96.1 sh -c 'cp -r /src /tmp/w && cd /tmp/w && cargo test --locked --offline -- --nocapture'
```

The command line reads one statement from each line:

```
printf 'CREATE TABLE t(a INTEGER)\nINSERT INTO t VALUES(1),(2),(3)\nSELECT a FROM t WHERE a > 1\n' | cargo run --release --locked -- run
```

It prints `ok 0`, `ok 0`, `ok 2`, `int 2`, `int 3` and `end`.
The section [The command line](#the-command-line) has the whole form.

As a library, with the line `lekha = { git = "https://github.com/bettersandeep/lekha" }` below `[dependencies]` in `Cargo.toml`:

```rust
fn main() -> Result<(), lekha::Error> {
    let mut db = lekha::Database::new();
    let rows = db.execute_script("CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1),(2); SELECT a FROM t WHERE a > 1")?;
    println!("{rows:?}");
    Ok(())
}
```

## What it can do

| Area | Built | Not built yet |
|---|---|---|
| Statements | `CREATE TABLE` with `INTEGER`, `FLOAT`, `TEXT` and `VARCHAR(<n>)` columns, an `INTEGER PRIMARY KEY` and `DEFAULT`, `CREATE INDEX`, `CREATE UNIQUE INDEX`, `INSERT ... VALUES`, `INSERT ... SELECT`, `INSERT ... DEFAULT VALUES`, `INSERT` with a column list, `INSERT OR ROLLBACK`, `OR ABORT`, `OR FAIL`, `OR IGNORE` and `OR REPLACE`, `REPLACE`, `UPDATE` with `OR <rule>`, an alias, row values, `FROM`, `WHERE`, `ORDER BY` and `LIMIT`, `DELETE` with an alias, `WHERE`, `ORDER BY` and `LIMIT`, `DROP TABLE`, `DROP INDEX`, `SELECT`, a script of statements with `;` between them, and transactions in memory with `BEGIN`, `COMMIT`, `END` and `ROLLBACK` | `NOT NULL`, `UNIQUE` and `CHECK` in a column, `RETURNING`, upserts, views, triggers, savepoints, storage on disk |
| `SELECT` | `FROM` with one or more tables, `CROSS JOIN`, aliases, `*`, `WHERE`, `DISTINCT`, aggregate functions over the rows of a table and of each group, `GROUP BY` with a number, an alias or an expression in each term, `HAVING` with and without `GROUP BY`, `ORDER BY` with a number, an alias or an expression in each term and with `ASC`, `DESC`, `NULLS FIRST` and `NULLS LAST`, `LIMIT` and `OFFSET`, subqueries in an expression | `JOIN ... ON`, `COLLATE`, a column outside an aggregate function when the `SELECT` has no single `MIN` or `MAX`, a `LIMIT` that cuts between two rows with no sure order, `UNION`, a subquery in `FROM` |
| Expressions | Arithmetic, comparisons, `AND`, `OR`, `NOT`, `IS NULL`, `BETWEEN`, `IN` with a list or a subquery, a subquery as an operand, `EXISTS`, `CASE`, `CAST`, `COALESCE`, `NULLIF`, `abs`, `changes()`, real literals such as `1.5` | Text in an expression, `LIKE`, bit operators, real literals of another form such as `1e5` |
| Values | Integers, real numbers, NULL, and text that a table stores and a `SELECT` gives back | Text as an operand, and blobs |

Each thing that is not built gives an error.
The [Reference](#reference) has the exact rules.

## How the score grew

Each step is one ticket that an agent built and a person merged.
The chart shows the first test file.
The second test file came with the ticket for tables, and 10,012 of its 10,012 records pass.

```mermaid
xychart-beta
    title "Queries right after each ticket (of 10,012)"
    x-axis ["start", "arithmetic", "NULL", "aggregates", "CAST", "comparisons", "CASE", "limits", "real numbers", "BETWEEN, IN", "tables"]
    y-axis "queries right" 0 --> 10012
    line [0, 4577, 5021, 7981, 8995, 8995, 9644, 9644, 9986, 10000, 10012]
```

| Ticket | Pull request | Score after |
|---|---|---|
| [#2](https://github.com/bettersandeep/lekha/issues/2) integer arithmetic | [#4](https://github.com/bettersandeep/lekha/pull/4) | 4,577 |
| [#10](https://github.com/bettersandeep/lekha/issues/10) NULL, COALESCE, NULLIF | [#12](https://github.com/bettersandeep/lekha/pull/12) | 5,021 |
| [#11](https://github.com/bettersandeep/lekha/issues/11) COUNT, MIN, MAX, SUM | [#14](https://github.com/bettersandeep/lekha/pull/14) | 7,981 |
| [#18](https://github.com/bettersandeep/lekha/issues/18) CAST to INTEGER | [#19](https://github.com/bettersandeep/lekha/pull/19) | 8,995 |
| [#20](https://github.com/bettersandeep/lekha/issues/20) comparisons, AND, OR, NOT | [#23](https://github.com/bettersandeep/lekha/pull/23) | 8,995 |
| [#24](https://github.com/bettersandeep/lekha/issues/24) CASE | [#30](https://github.com/bettersandeep/lekha/pull/30) | 9,644 |
| [#13](https://github.com/bettersandeep/lekha/issues/13) SQLite's limits | [#33](https://github.com/bettersandeep/lekha/pull/33) | 9,644 |
| [#45](https://github.com/bettersandeep/lekha/issues/45) real numbers, CAST to REAL, AVG | [#56](https://github.com/bettersandeep/lekha/pull/56) | 9,986 |
| [#69](https://github.com/bettersandeep/lekha/issues/69) BETWEEN and IN | [#75](https://github.com/bettersandeep/lekha/pull/75) | 10,000 |
| [#74](https://github.com/bettersandeep/lekha/issues/74) tables: CREATE TABLE, INSERT, SELECT with FROM | [#78](https://github.com/bettersandeep/lekha/pull/78) | 10,012 |

The live page shows the same history for each merged pull request.

## The factory

This repo is an entry in the Qodo Software Factory Hackathon.
It holds two things: the database, and the factory around it, which has the name yantra.
The factory is the working process that takes a ticket to a reviewed pull request, and to a person who decides.

![The factory: from a ticket to main, and after](docs/factory.png)

Blue is a gate, yellow is a step that a person does by hand, red is a stop.
The source of the picture is `docs/factory.mmd`.

How one piece of work moves:

1. A ticket has acceptance criteria and a `Scope:` line, the files that the agent may touch.
2. A person puts the label `agent-go` on a ticket.
3. The runner starts one coding agent in a new clone. The agent can edit that clone and run one command.
4. Before each commit, Qodo reviews the work that is not committed.
5. The runner, not the agent, checks the scope, the guard, the build, the tests and the score.
6. The runner opens the pull request, waits for CI and for the Qodo review, and gives the findings back to the agent 2 times at most.
7. Then it stops with the label `ready-for-human` or `needs-human`.
8. A person merges.

- `AGENTS.md`: the rules for the agents and the quality gate. Each rule names the check behind it.
- `yantra/`: the runner. `yantra/README.md` has the flow, the labels and the limits of the agent.
  Its section "Before the first ticket" lists what a new person needs to run the factory: the tools, the accounts, the images and the settings.
- [`docs/runs.md`](docs/runs.md): each run of the runner, with its end state, the reason of each stop, and the pull request.
- `ci/guard.sh`: a pull request cannot change the engine and the things that measure it in one change.
- `.claude/skills/unseen-check/`: the check on SQLite test files that the agents never see.
- `.pr_agent.toml`: the setup of the Qodo review.
- Branch [`evidence`](https://github.com/bettersandeep/lekha/tree/evidence): the saved reviews, logs and screenshots that the hackathon posts link to.

The first commit is a seed that did not come through a pull request: an empty crate, CI and the licence.
Each change after the seed arrives as a pull request with a Qodo review.
The branch `main` is protected: a change needs a pull request and the checks `test` and `guard`.

## The hackathon posts

This repo is the entry for the 20 daily challenges.
Each post has the evidence of its day.

| Day | Post |
|---|---|
| 1 | [Your factory’s first delivery](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/2#discussioncomment-19962274) |
| 2 | [Your factory, your rules](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/4#discussioncomment-19963044) |
| 3 | [Connect your factory to the backlog](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/5#discussioncomment-19965513) |
| 4 | [Automate your factory’s first job](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/6#discussioncomment-19967069) |
| 5 | [Make your factory self-improve](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/7#discussioncomment-19967407) |
| 6 | [Ask your codebase before you build](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/8#discussioncomment-19967573) |
| 7 | [Close the feedback loop](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/9#discussioncomment-19968280) |
| 8 | [Review before you commit](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/10#discussioncomment-19975349) |
| 9 | [Set up quality gates](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/11#discussioncomment-19975350) |
| 10 | [Factory with verification](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/12#discussioncomment-19975351) |
| 11 | [Make the reviewer yours](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/13#discussioncomment-19974453) |
| 12 | [Give your factory the full picture](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/14#discussioncomment-19974091) |
| 13 | [Teach your factory a new skill](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/15#discussioncomment-19974117) |
| 14 | [Turn your quality gate into a workflow](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/16#discussioncomment-20007141) |
| 15 | [Show your factory](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/17#discussioncomment-20007057) |
| 16 | [Scan your repo with Arnica](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/18#discussioncomment-20001308) |
| 17 | [What did your agent decide?](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/19#discussioncomment-19984865) |
| 18 | [Turn a red build into useful feedback](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/20#discussioncomment-19968283) |
| 19 | [What is your factory learning?](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/21#discussioncomment-19984866) |
| 20 | [Monitor your factory’s output](https://github.com/qodo-hackathon/software-factory-hackathon/discussions/22#discussioncomment-19975353) |

## Where things are

| Path | What it holds |
|---|---|
| `src/` | The engine: the lexer, expressions, tables and scripts. `src/main.rs` is the command line `lekha` |
| `tests/slt/`, `tests/slt.rs` | SQLite's test files, the harness and the baseline of the score |
| `server/` | `lekha-server`, the HTTP server that runs on the Raspberry Pi |
| `site/` | The live page, and the engine built for the browser |
| `yantra/` | The runner of the factory, and the brief that each agent gets |
| `ci/guard.sh` | The check that a change cannot edit the engine and its measure together |
| `AGENTS.md` | The rules for the agents and the quality gate |
| `docs/` | The diagram of the factory. `sqlite-measurements.md`: the queries that the rules of the engine are measured with. `completeness.md`: the score on SQLite's whole test suite, by part. `compare.md`: the comparison of generated SQL with real SQLite. `runs.md`: each run of the runner |

lekha is under the MIT licence, in `LICENSE`.

## Reference

This part is the exact contract of the engine.
The agents keep it current with each ticket, and Qodo derives its review rules from it.

### Design decisions

- Language: Rust, with no dependencies.
- Answers: the same as SQLite, checked with SQLite's public test suite.
- When the engine does not support an input, it returns an error. It never returns a guessed value.

### Tests and the score

`tests/slt.rs` runs each `*.test` file under `tests/slt/` against a new database.
The files use the sqllogictest format of SQLite.
A record passes when the engine gives the same result as SQLite.
Records that are only for other databases do not count.
A record can give its result as `<N> values hashing to <md5>`. It passes when the engine gives the same number of values and the same md5.
The md5 is 32 hex characters in lower case. A hash line in another form is a line that the harness does not understand.
The harness fails when it does not understand a line of a test file.

The test prints one line for each file: `slt: <file> <passed>/<applicable>`.
`<applicable>` is the number of records that apply to SQLite.
`<passed>` is the number of these records that pass.

`tests/slt/baseline.txt` holds the exact `<passed>` number of each file.
The test fails when the measured number is not equal to the number in the baseline.
A change that makes more records pass must set the new number in the baseline.
The number must not go down.

`SLT_FAILURES=20 cargo test -- --nocapture` also prints the first 20 records that fail in each file.

The database of each file has a limit of 2,000,000,000 row combinations, so that the run of each file ends.
One query of `select5.test` of the whole suite reads 10 to the power 64 row combinations, and the limit makes it an error.

`tests/slt/` has 47 of the 622 files of SQLite's whole sqllogictest suite.
`select4.test` and `select5.test` are not in it: in the debug build of `cargo test` the two files run for more than 50 minutes.
They run in the whole suite, with a release build.
The whole suite is 1.1 GB, too large for the repo.
`tests/slt/FULLSUITE.SHA256` lists the sha256 and the path of 618 of the 622 files.
Four files of the suite are not in the list: `random/expr/slt_good_1.test`, `random/expr/slt_good_2.test`, `random/select/slt_good_1.test` and `random/select/slt_good_2.test`.
They are the files that no agent sees: the check of `.claude/skills/unseen-check/` and the main session keep them for that.
A container that runs the code of an agent never gets them, so the runner refuses a suite folder that has them.
With `SLT_DIR=<folder>` the harness runs the files of that folder, and compares with the file that `SLT_BASELINE` names.
`tests/slt/fullsuite.txt` holds the exact `<passed>` number of each of the 618 files.
`docs/completeness.md` has the result and the command.

Score: 10012 of 10012 records pass in `random/expr/slt_good_0.test`.
Score: 10012 of 10012 records pass in `random/select/slt_good_0.test`.
Score: 9977 of 10012 records pass in `random/aggregates/slt_good_0.test`.
Score: 9963 of 10012 records pass in `random/groupby/slt_good_0.test`.
Score: 1032 of 1032 records pass in `index/random/1000/slt_good_4.test`.
Score: 4261 of 4261 records pass in `index/commute/10/slt_good_10.test`.
Score: 1031 of 1031 records pass in `select2.test`.
Score: 10907 of 10907 records pass in `index/delete/1/slt_good_0.test`.
Score: 10052 of 10052 records pass in `index/orderby_nosort/10/slt_good_14.test`.
Score: 10112 of 10622 records pass in `index/view/10000/slt_good_0.test`.

#### Test data

`tests/slt/random/expr/slt_good_0.test` is the file `test/random/expr/slt_good_0.test` from https://github.com/gregrahn/sqllogictest at commit `c93ac416f05635ff5cc490009add936d9753d01d`.
That repository is a git mirror of https://www.sqlite.org/sqllogictest/.
The sha256 of the file is `90af1bebe0f8320c0221907bd7bcf1942c5bdf9ba9cf95642fe851136b9db42c`.
`tests/slt/random/select/slt_good_0.test` is the file `test/random/select/slt_good_0.test` from the same repository at the same commit.
Each of its queries reads from a table, and 1,297 of them read from two or more tables.
The sha256 of the file is `ac3221c9a510007545b561ce2fe625b982c43df4d9d305d2e1d8d2f0048834c3`.
`tests/slt/random/aggregates/slt_good_0.test` is the file `test/random/aggregates/slt_good_0.test` from the same repository at the same commit.
Many of its queries have an aggregate function over the rows of a table.
35 of its records fail today. The first four of them fail because the engine has no table list in parentheses in a `FROM`, such as `FROM ( tab0 AS cor0 CROSS JOIN tab0 cor1 )`.
The sha256 of the file is `892136396d7de8e769775cacfef3c93a57f0bc961f0d7433ff5f1ba9050470f2`.
`tests/slt/random/groupby/slt_good_0.test` is the file `test/random/groupby/slt_good_0.test` from the same repository at the same commit.
49 of its records fail today, each one because an item names a column that is not a term of the `GROUP BY`.
The sha256 of the file is `e7ee14a796828b90c09aa79d8b258950b38af6936679d69a29fbd8ea8d9dd876`.
`tests/slt/index/random/1000/slt_good_4.test` is the file `test/index/random/1000/slt_good_4.test` from the same repository at the same commit.
Its tables have a primary key, and columns for real numbers and for text. It fills one table with 1,000 rows and copies them to four tables with indexes.
The sha256 of the file is `33edf5431dfb42df5f8133e89a795592f3bbe6f5ca0c6c09b8fa1bce61b26c3d`.
`tests/slt/index/commute/10/slt_good_10.test` is the file `test/index/commute/10/slt_good_10.test` from the same repository at the same commit.
Its tables have a primary key and columns for real numbers and for text, and it makes indexes.
100 of its queries have an `IN` with a subquery.
The sha256 of the file is `f910651a0a3c9a914a9c48875b78d1a61116efa85db6b13a6158906cdf9a20f5`.
`tests/slt/select2.test` is the file `test/select2.test` from the same repository at the same commit.
It fills one table with `INSERT` statements that have a column list, and its queries have `abs`, `CASE` and subqueries.
The sha256 of the file is `a8ecc3d206c4d4b2cd6a154c18999e558ec97168cd7e327a4369e23aaf31be64`.
`tests/slt/index/delete/1/slt_good_0.test` is the file `test/index/delete/1/slt_good_0.test` from the same repository at the same commit.
It makes tables and indexes, deletes rows with `DELETE`, and drops the tables again.
The sha256 of the file is `d9589860a9111f5abca7027c1b41fdcbc268d129748e788cd612905f09bce008`.
`tests/slt/index/orderby_nosort/10/slt_good_14.test` is the file `test/index/orderby_nosort/10/slt_good_14.test` from the same repository at the same commit.
Each of its queries has an `ORDER BY`.
The sha256 of the file is `cf970e676632a167f7be2cd7d346a01e9802434412feb3bee8d812078ebcf1ad`.
`tests/slt/index/view/10000/slt_good_0.test` is the file `test/index/view/10000/slt_good_0.test` from the same repository at the same commit.
It makes views, and its queries have `UNION` and other compound forms.
The sha256 of the file is `f823defdacd5170797b4f866981dbad64ecf89bc7c7815e9f8fad593fde8c42f`.
`tests/slt/evidence/in1.test` is the file `test/evidence/in1.test` from the same repository at the same commit.
The sha256 of the file is `83d8958a4f86de196a0756e548f24c71db6edf2679d70393d546d542c84fc2fd`.
`tests/slt/evidence/in2.test` is the file `test/evidence/in2.test` from the same repository at the same commit.
The sha256 of the file is `2002fcdee665882916dea3de6172ba0ae9b5aae704d661d8f7daa810e1222383`.
`tests/slt/evidence/slt_lang_aggfunc.test` is the file `test/evidence/slt_lang_aggfunc.test` from the same repository at the same commit.
The sha256 of the file is `2a9d602e33c76766cba21d2f9a0e6ffda286f76445950ab187b544276c37abc9`.
`tests/slt/evidence/slt_lang_createtrigger.test` is the file `test/evidence/slt_lang_createtrigger.test` from the same repository at the same commit.
The sha256 of the file is `9ec9d0b25990c213ba79cc75d21f7ecf8fd24978de72a747292fbeaa0463d18a`.
`tests/slt/evidence/slt_lang_createview.test` is the file `test/evidence/slt_lang_createview.test` from the same repository at the same commit.
The sha256 of the file is `027aa3ca2c07667f457e454a1a919e797eb4c9430b706cdac58e00795efdb42e`.
`tests/slt/evidence/slt_lang_dropindex.test` is the file `test/evidence/slt_lang_dropindex.test` from the same repository at the same commit.
The sha256 of the file is `a593521aabf323073d3c82d073ab4d0b3927f1d5eb3d6557831278737b6be44a`.
`tests/slt/evidence/slt_lang_droptable.test` is the file `test/evidence/slt_lang_droptable.test` from the same repository at the same commit.
The sha256 of the file is `4f4ecbc72c6a6d82b5cf54b2905431256ca8a901ff861c82d8d8b6a58ffef04b`.
`tests/slt/evidence/slt_lang_droptrigger.test` is the file `test/evidence/slt_lang_droptrigger.test` from the same repository at the same commit.
The sha256 of the file is `e0c3a8b2a796649ea4d4961345793338b3f593e117f10056104f17289f84f6c2`.
`tests/slt/evidence/slt_lang_dropview.test` is the file `test/evidence/slt_lang_dropview.test` from the same repository at the same commit.
The sha256 of the file is `b57fde4c9d87bda2aa71c52c0fc45c0484e6fea68aae112dafc213feaecdf087`.
`tests/slt/evidence/slt_lang_reindex.test` is the file `test/evidence/slt_lang_reindex.test` from the same repository at the same commit.
The sha256 of the file is `675a78909e606c372e5a5e33d4ae098fac2e9d1e87fde6d181fdf16e4a0e706b`.
`tests/slt/evidence/slt_lang_replace.test` is the file `test/evidence/slt_lang_replace.test` from the same repository at the same commit.
The sha256 of the file is `4c385d89f22e3e168a3f2e173d2fcd69faf13ca51942e9687e0d0207d0052ed9`.
`tests/slt/evidence/slt_lang_update.test` is the file `test/evidence/slt_lang_update.test` from the same repository at the same commit.
The sha256 of the file is `75c0dd5cc3ea56d33f584b7a8fdaa1fc362bb004deca9b0a519422decf5e2de2`.
`tests/slt/index/between/1/slt_good_0.test` is the file `test/index/between/1/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `1303814093ce3643286131731bb8d88877959ef5d61832bec329273476809256`.
`tests/slt/index/between/10/slt_good_5.test` is the file `test/index/between/10/slt_good_5.test` from the same repository at the same commit.
The sha256 of the file is `11d593e1657c8b01be3408d4ed3ba5eae710ae0ac0f9d39c368f0c5cbfc86c7d`.
`tests/slt/index/between/100/slt_good_3.test` is the file `test/index/between/100/slt_good_3.test` from the same repository at the same commit.
The sha256 of the file is `7adad8e48f68c6e23f16934b439e1c6bebc41d02323709f06f71e99f4b60411f`.
`tests/slt/index/between/1000/slt_good_0.test` is the file `test/index/between/1000/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `c7ba87eeaa0a8aa33de3bc3520e377c0a45f354f97496d87c5350f6e66da2a9b`.
`tests/slt/index/commute/100/slt_good_1.test` is the file `test/index/commute/100/slt_good_1.test` from the same repository at the same commit.
The sha256 of the file is `d288de845cbf6a4ae4a377cedbb31087246b600459f4c0ebc98faafb0ef0b90b`.
`tests/slt/index/commute/1000/slt_good_0.test` is the file `test/index/commute/1000/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `6725861d1982dfd527480ec4c1f9d0e16c358ff8ccab9b2c437a87452e838f98`.
`tests/slt/index/delete/10/slt_good_3.test` is the file `test/index/delete/10/slt_good_3.test` from the same repository at the same commit.
The sha256 of the file is `352404ae22cc130138f3214835b966ac4724a0f9d95a90798f2ec51f7185f7fb`.
`tests/slt/index/delete/100/slt_good_1.test` is the file `test/index/delete/100/slt_good_1.test` from the same repository at the same commit.
The sha256 of the file is `3ac57df562b2c4bc783a808fca04603c0ed54fa41a42208c75da03d372ab5c7d`.
`tests/slt/index/delete/1000/slt_good_1.test` is the file `test/index/delete/1000/slt_good_1.test` from the same repository at the same commit.
The sha256 of the file is `3a0eb24ba385020e1c0cc87f1e09c551eceb33f9dbca566854ea98d0b003a89e`.
`tests/slt/index/delete/10000/slt_good_0.test` is the file `test/index/delete/10000/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `5013d737050739ad2310020c60a3e8b9fbde7ce5f2074ca1ead8f31c7bfc51de`.
`tests/slt/index/in/10/slt_good_5.test` is the file `test/index/in/10/slt_good_5.test` from the same repository at the same commit.
The sha256 of the file is `21bc60ff0bcd4a6e32864995be52e95651bbcc7c4e9d8a02a24b089776a654e2`.
`tests/slt/index/in/100/slt_good_0.test` is the file `test/index/in/100/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `15489251fbbab0e0e0a159eab1c6b65dcc7b95edf23e9566211f86705e765da5`.
`tests/slt/index/in/1000/slt_good_0.test` is the file `test/index/in/1000/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `95ee3e599c60fadca35823ab652657ba674c15508683d59800fef0bbf9720ea7`.
`tests/slt/index/orderby/10/slt_good_4.test` is the file `test/index/orderby/10/slt_good_4.test` from the same repository at the same commit.
The sha256 of the file is `6ae37eef2a9c9255844356d8c4de1ff74158268dd2b52cbaff92b27e69422cdb`.
`tests/slt/index/orderby/100/slt_good_2.test` is the file `test/index/orderby/100/slt_good_2.test` from the same repository at the same commit.
The sha256 of the file is `946c2d52e07edd792e4d3fafef7130748254b1b5444895e87089506fc6b797a5`.
`tests/slt/index/orderby/1000/slt_good_0.test` is the file `test/index/orderby/1000/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `9ca4cc67277dbd69eefd3668c35ecc41dc889aeadc6c9f7faf6f3cc9054aa9f3`.
`tests/slt/index/orderby_nosort/100/slt_good_5.test` is the file `test/index/orderby_nosort/100/slt_good_5.test` from the same repository at the same commit.
The sha256 of the file is `91c0a949ed8f538d0106b31c6453ea469101a5483f9336eda15651cd6b95a251`.
`tests/slt/index/orderby_nosort/1000/slt_good_1.test` is the file `test/index/orderby_nosort/1000/slt_good_1.test` from the same repository at the same commit.
The sha256 of the file is `63477cbb40d2fefa527e7cde4374cbe8d499b2591b0ab3091ca022bdef777eef`.
`tests/slt/index/random/10/slt_good_5.test` is the file `test/index/random/10/slt_good_5.test` from the same repository at the same commit.
The sha256 of the file is `be1ee64210c07acaa2224e964a1aa63b5194e4d845c14e58968a892418d50a1c`.
`tests/slt/index/random/100/slt_good_0.test` is the file `test/index/random/100/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `059c932bbd3a3b91118c45065cee12f20f5617b4cf4f8a6479ec7df94eb4e216`.
`tests/slt/index/view/10/slt_good_6.test` is the file `test/index/view/10/slt_good_6.test` from the same repository at the same commit.
The sha256 of the file is `72965e47c445c4e2f157f972188729636497d13386fe95224335e74039c6ad88`.
`tests/slt/index/view/100/slt_good_3.test` is the file `test/index/view/100/slt_good_3.test` from the same repository at the same commit.
The sha256 of the file is `ca5cd19b85e04dd5964b76b463ac4076858b5afb0d81d1ca52b2a22bbca234ba`.
`tests/slt/index/view/1000/slt_good_0.test` is the file `test/index/view/1000/slt_good_0.test` from the same repository at the same commit.
The sha256 of the file is `04709463ba885de6de7ea174c19eac41c878b75d11739713a277ab9d81c720d3`.
`tests/slt/select1.test` is the file `test/select1.test` from the same repository at the same commit.
The sha256 of the file is `e93b83d64d06f78aee0e690455b6c604e86ad9a339f77d927a782cefb6b0e1d5`.
`tests/slt/select3.test` is the file `test/select3.test` from the same repository at the same commit.
The sha256 of the file is `d5c321683bfe903c9be95ebe80a8d23da4d8f4a39193b2087dbc34cb4e137623`.
The licence of the files is in `tests/slt/COPYRIGHT.md`.
The author offers GPL, BSD, MIT or CC0, and this repo uses the files under MIT.

### Statements

The engine runs fourteen statements: `CREATE TABLE`, `CREATE INDEX`, `CREATE UNIQUE INDEX`, `INSERT`, `REPLACE`, `UPDATE`, `DELETE`, `DROP TABLE`, `DROP INDEX`, `SELECT`, `BEGIN`, `COMMIT`, `END` and `ROLLBACK`.
It runs one statement, or a script of statements with a `;` between them.
Each other statement is an error, for example `DROP VIEW`, `DROP TRIGGER`, `SAVEPOINT`, `RELEASE` and a statement that starts with `WITH`.

#### Tables

The tables and their indexes live in the `Database` value, in memory.
A new `Database` has no tables, and nothing is written to a file.
`Database::execute` gives an empty list of rows for each statement that is not a `SELECT`.
The rules of this part are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections of the items of `src/select/tables.rs`, `src/select/index.rs` and `src/select/remove.rs`, and in the sections `mod update`, `mod target`, `mod conflict`, `mod defaults` and `mod changes`.

#### CREATE TABLE

`CREATE TABLE <name> ( <column> <type> {, <column> <type>} )` makes a table with no rows.
A `<type>` is `INTEGER`, `FLOAT`, `TEXT` or `VARCHAR(<n>)`, where `<n>` is an integer literal. `VARCHAR(<n>)` is `TEXT`: the `<n>` has no effect, as in SQLite.
One column at most is `<column> INTEGER PRIMARY KEY`.
A column can have `DEFAULT`, before or after `PRIMARY KEY`: the section "DEFAULT".
Each other form is an error: another type name such as `INT`, `REAL` and `BLOB`, no type, `VARCHAR` with no `(<n>)`, `UNIQUE`, `NOT NULL`, `CHECK`, `PRIMARY KEY` after a type that is not `INTEGER`, `PRIMARY KEY` on two columns, `PRIMARY KEY (<columns>)` as a table constraint, `AUTOINCREMENT`, `IF NOT EXISTS`, `TEMP`, `AS SELECT`, a schema name, `WITHOUT ROWID` and `STRICT`.
A table name that exists, a table name that an index has, the same column name two times, and a table name that starts with `sqlite_` are errors, as in SQLite.
A name that is a SQLite keyword is an error for a table and for a column. SQLite accepts some keywords as a name, for example `key`.

#### INSERT

`INSERT INTO <name> VALUES ( <value> {, <value>} ) {, ( <value> {, <value>} )}` adds one row for each list.
The number of values of each list must be the number of columns of the table.
A `<value>` is an expression, or a string literal such as `'abc'`.
An expression in `VALUES` cannot name a column, and an aggregate function is an error there, as in SQLite.
A subquery in `VALUES` is an error. SQLite gives a value.

`INSERT INTO <name> SELECT ...` adds one row for each row of the result of the `SELECT`, which is each `SELECT` that the engine runs.
The `SELECT` must give one value for each column of the table, also when it gives no row.
The engine reads the rows of the `SELECT` before the table gets a row, so `INSERT INTO t SELECT * FROM t` adds each row of the table one time, as in SQLite.

`INSERT INTO <name> ( <column> {, <column>} )` with `VALUES` or with a `SELECT` puts each value in the column with its name, and a column that the list does not name gets its default: the section "DEFAULT". A column with no `DEFAULT` gets NULL.
`INSERT INTO <name> DEFAULT VALUES` adds one row with the default of each column. With a column list it is the error `0 values for <n> columns`, as in SQLite.
`INSERT INTO <name> AS <alias>` takes the alias. It has no effect: in SQLite it names the table in an upsert, and the engine has no upsert.
The `SELECT` of an `INSERT` is each `SELECT` that the engine runs. A compound `SELECT` and a `WITH` are errors there, as in each other place. SQLite adds their rows.
A name that is no column of the table and a wrong number of values are errors, as in SQLite.
A column two times in the list is no error: the column gets the first of its values, as in SQLite.
A list that does not name the `INTEGER PRIMARY KEY` column is an error. SQLite gives a new number to that column.

What a column stores is what SQLite stores:
- A column of the type `INTEGER` stores an integer. It stores a real number with no fraction as an integer, and each other real number as a real number.
- A column of the type `FLOAT` stores a real number. It stores an integer as the nearest real number.
- A column of the type `TEXT` or `VARCHAR(<n>)` stores a text, also one that is longer than `<n>`.
- Each column that is not the primary key stores NULL.

A text in a column of the type `INTEGER` or `FLOAT`, and a number in a column of the type `TEXT` or `VARCHAR(<n>)`, are errors. SQLite stores them.
In the `INTEGER PRIMARY KEY` column, a value that another row of the table has is the error `UNIQUE constraint failed: <table>.<column>`, as in SQLite.
A NULL, a real number and a text in that column are errors. SQLite gives a new number for NULL, and stores a real number with no fraction.

`INSERT OR <rule>` and `REPLACE INTO` follow the section "Conflict rules".
A schema name, `RETURNING` and an upsert (`ON CONFLICT`) are errors.
With no rule, and with `OR ABORT`, when one row of a statement is an error, the statement adds no row.

#### CREATE INDEX

`CREATE INDEX <index> ON <table> ( <column> [ASC | DESC] {, <column> [ASC | DESC]} )` gives no rows.
The engine keeps the name, the table and the columns of the index. It does not use an index to find rows, so an index changes the result of no `SELECT`.
A table that does not exist, a column that does not exist, an index name that an index has and an index name that a table has are errors, with the text of SQLite.

`CREATE UNIQUE INDEX` has the same form.
It is an error when two rows of the table are equal in each column of the index.
After it, an `INSERT` of a row that is equal to a row of the table in each column of the index is the error `UNIQUE constraint failed: <table>.<column>, <table>.<column>`, and the statement adds no row.
A row with a NULL in a column of the index is equal to no row. The integer 1 and the real number 1.0 are equal. A text is equal to a text with the same bytes. All three are as in SQLite.
A row that breaks the primary key and a unique index gives the error of the primary key, and a row that breaks two unique indexes gives the error of the newer one, as in SQLite.

Each other form is an error: `IF NOT EXISTS`, an expression as an index column, `COLLATE`, a `WHERE` after the columns, and a schema name.

#### DROP TABLE and DROP INDEX

`DROP TABLE <name>` removes the table, its rows and each index of the table.
After it, a `CREATE TABLE` with the same name works, and so does a `CREATE INDEX` with the name of an index of the old table.
`DROP INDEX <name>` removes one index, and the unique check of that index is gone.
A name that is no table gives `no such table: <name>`, and a name that is no index gives `no such index: <name>`, as in SQLite.
With `IF EXISTS` after `TABLE` or `INDEX`, such a name is no error.
`DROP VIEW`, `DROP TRIGGER` and a schema name are errors.

#### DELETE

`DELETE FROM <table>` removes each row of the table.
`DELETE FROM <table> WHERE <expr>` removes each row for which the expression is true: not 0 and not NULL.
The expression follows the rules of the `WHERE` of a `SELECT` on that one table: a name is a column of the table, and an aggregate function and a text value are errors.
A subquery in the `WHERE` of a `DELETE` is an error. SQLite gives a value.
When the `WHERE` is an error for one row, the statement removes no row.
After a `DELETE`, a new row can have the primary key value and the unique index values of a row that is gone.
`DELETE FROM <table> AS <alias>` gives the table the alias as its only name: `t.a` is then an error, as in SQLite.
`ORDER BY <terms> LIMIT <limit>` and `LIMIT <limit>` after the `WHERE` remove the rows that `SELECT rowid FROM <table> WHERE ... ORDER BY ... LIMIT ...` gives in SQLite, which has the option `SQLITE_ENABLE_UPDATE_DELETE_LIMIT`: the section "ORDER BY and LIMIT in UPDATE and DELETE".
`INDEXED BY`, `RETURNING` and a schema name are errors.

#### UPDATE

`UPDATE [OR <rule>] <table> [AS <alias>] SET <assignment> {, <assignment>} [FROM <tables>] [WHERE <expr>] [ORDER BY <terms>] [LIMIT <limit>]` changes the rows for which the `WHERE` is true, or each row with no `WHERE`.
An assignment is `<column> = <value>` or `( <column> {, <column>} ) = ( <value> {, <value>} )`. A value is an expression, or a string literal as the whole value, as in `VALUES`. A value that is only a column copies its value, also a text.
Of two assignments of one column the last one counts, as in SQLite. Each value comes from the row before its change: `SET a = b, b = a` swaps two columns.
The column stores the value as an `INSERT` stores it (section "INSERT"). A column that the table does not have is `no such column`, and a list of columns with another number of values is `2 columns assigned 3 values`, as in SQLite.
The `WHERE` follows the rules of the `WHERE` of a `DELETE`. A subquery, an aggregate function and a text in an expression are errors.
The alias is the only name of the table, as in a `DELETE`.

The rows change one at a time, and each row is checked against the rows of the table of that time, so `UPDATE t SET a = a + 1` on a unique column with the values 1, 2 and 3 is `UNIQUE constraint failed` there and here. The order of the rows is the order of SQLite 3.46.1:
- With no `WHERE`, on a table with no index, when the statement changes the `INTEGER PRIMARY KEY`, with `OR REPLACE`, and with a `LIMIT`: the order of the rowids, which is the order of the `INTEGER PRIMARY KEY` or of the inserts.
- When the statement changes the `INTEGER PRIMARY KEY` or has `OR REPLACE`, SQLite first makes the list of the rowids of the `WHERE`, and then finds the row of each rowid in the table of that time. After a `REPLACE` that can be a row that the statement changed before: `UPDATE OR REPLACE p SET a = a + 1` on the keys 1, 2 and 3 leaves the one row with the key 4, there and here.
- With a `WHERE` on a table with an index, SQLite can read the rows in the order of an index. The engine does not follow it. When two rows or more change and can clash in a unique index of a changed column, that order decides the result, and the statement is an error. SQLite gives a result.

`FROM <tables>` takes the tables of a `FROM` of a `SELECT`: a comma and `CROSS JOIN`, with aliases. A name in an expression is a column of the table of the `UPDATE` or of a table of the `FROM`. The table of the `UPDATE` in the `FROM` is the error `target object/alias may not appear in FROM clause`, as in SQLite.
Each row changes one time. A row that matches two rows of the `FROM` with other values is an error: lang_update.html says that SQLite takes one of them, and not which one. Two matches with the same values are one change.
The `FROM` reads the rows of before the statement. The order of a join is not known, so an `UPDATE` with `FROM` whose rows can clash in a unique index is an error.
An `UPDATE` with `FROM` counts its row combinations for the limit of the database, as a `SELECT` does.
These are errors, and SQLite gives a result: `JOIN` without `CROSS`, an `ORDER BY` or a `LIMIT` with `FROM`, and an `UPDATE` with `FROM` of the `INTEGER PRIMARY KEY` column.
`RETURNING`, `INDEXED BY`, a schema name, an upsert and a subquery are errors.

#### ORDER BY and LIMIT in UPDATE and DELETE

SQLite 3.46.1 of the comparison has the option `SQLITE_ENABLE_UPDATE_DELETE_LIMIT`.
An `UPDATE` or a `DELETE` with `LIMIT` changes the rows that `SELECT rowid FROM <table> WHERE ... ORDER BY ... LIMIT ...` gives, and an `UPDATE` changes them in the order of their rowids.
The terms are expressions of the columns of the table, with `ASC`, `DESC`, `NULLS FIRST` and `NULLS LAST`. A number as a term is an error: SQLite reads `1` as the rowid.
`ORDER BY` with no `LIMIT` is the error `ORDER BY without LIMIT on DELETE` or `... on UPDATE`, as in SQLite. An aggregate function in a term is `misuse of aggregate: max()`.
The `LIMIT` and its `OFFSET` follow the section "LIMIT and OFFSET". Of two rows with equal terms the row with the lower rowid comes first there and here.
On a table with an index SQLite can read the rows in the order of the index, so a cut between two rows with no sure order is the error `a LIMIT or an OFFSET between two rows with no sure order is not supported`.

#### Conflict rules

`INSERT OR <rule>`, `REPLACE` and `UPDATE OR <rule>` follow https://www.sqlite.org/lang_conflict.html for the constraints of the engine: the `INTEGER PRIMARY KEY` and the unique indexes. A row with NULL in a column of a unique index clashes with no row.
A statement with no rule has `ABORT`. `REPLACE INTO` is `INSERT OR REPLACE INTO`.
- `ABORT`: the constraint error, and the statement changes no row.
- `ROLLBACK`: as `ABORT`, and then the open transaction ends with a rollback: the tables of the `BEGIN` come back, and a later `COMMIT` is `cannot commit - no transaction is active`. With no transaction it is `ABORT`.
- `FAIL`: the constraint error, and the rows that the statement changed or added before the row that failed stay.
- `IGNORE`: the row that clashes is not added or not changed, and the statement goes on.
- `REPLACE`: each row that the row clashes with is removed, and the row goes in. A new row can remove a row of the same statement.

Each row is checked against the table with the changes of the rows before it, in the order of SQLite: the primary key first, then the newest unique index first.
A statement with a rule computes the rows of its `VALUES` one at a time, as SQLite does: `INSERT OR FAIL INTO t VALUES (4, 4), (1, 1), (5, abs(-9223372036854775807 - 1))` keeps the row 4 and gives the constraint error, because the third row is never computed.
An error that is no constraint error stops the statement with each rule, and the statement changes nothing. SQLite does so for `integer overflow` in a value. A value that a column does not store here (section "INSERT") is such an error too.
The rows of the `SELECT` of an `INSERT ... SELECT` are computed before the first row goes in. When the `SELECT` is an error, the statement changes nothing. With `OR FAIL` and `OR ROLLBACK`, SQLite can reach a constraint error of an earlier row first.
The constraints `NOT NULL`, `CHECK` and `UNIQUE` in a column are not built, so their rules are not either.

#### DEFAULT

A column of `CREATE TABLE` can have `DEFAULT <default>`: a number with or without `+` or `-`, a string literal, `NULL`, `( <expr> )`, `CURRENT_TIME`, `CURRENT_DATE` or `CURRENT_TIMESTAMP`. Of two `DEFAULT`s the last one counts, as in SQLite.
An `INSERT` that leaves out a column, and `DEFAULT VALUES`, give the column its default, and the column stores it as each other value. A column with no `DEFAULT` gets NULL.
The expression of `( <expr> )` names no column. It is computed one time at the `CREATE TABLE`, and its error comes at each `INSERT` that needs the value: `DEFAULT (abs(-9223372036854775807 - 1))` makes the table, and `INSERT INTO t(b) VALUES (1)` is then `integer overflow`, there and here. SQLite computes such a default one time for each `INSERT`, also for one that adds no row.
`CURRENT_TIME`, `CURRENT_DATE` and `CURRENT_TIMESTAMP` are texts of the UTC time of the clock of the machine, read one time for a statement: `HH:MM:SS`, `YYYY-MM-DD` and `YYYY-MM-DD HH:MM:SS`. The page in the browser has no clock, so they are an error there.
These are errors, and SQLite makes the table: a name, `TRUE`, `FALSE`, a blob and a sign before a string as a default, and in `( <expr> )` a text, an aggregate function, a subquery and `CURRENT_TIME`. `DEFAULT (changes())` makes the table, and its value is an error at each `INSERT` that needs it.
The `INTEGER PRIMARY KEY` gets no default: SQLite gives it a new number, and an `INSERT` that leaves it out is an error here (section "INSERT").

#### changes()

`changes()` gives the number of rows that the last `INSERT`, `REPLACE`, `UPDATE` or `DELETE` of the database added, changed or removed: https://www.sqlite.org/lang_corefunc.html#changes. A new database gives 0.
A row that `REPLACE` removes does not count, and a row that `IGNORE` skips does not count.
A statement reads the count of before it. `CREATE`, `DROP`, `BEGIN`, `COMMIT`, `END`, `ROLLBACK` and `SELECT` keep the count.
After a constraint error the count is 0, or with `OR FAIL` the number of rows before the row that failed, as in SQLite. After each other error of a write statement the engine does not know the count of SQLite, and `changes()` is the error `changes() after a write statement that is an error is not supported` until the next write statement.
`changes()` with an argument is `wrong number of arguments to function changes`.

#### SELECT with FROM

`SELECT [ALL | DISTINCT] <item> {, <item>} FROM <table> {<join> <table>} [WHERE <expr>] [GROUP BY <term> {, <term>}] [HAVING <expr>] [ORDER BY <term> {, <term>}] [LIMIT <limit>]` reads from tables.
A `<table>` is `<name>`, `<name> AS <alias>` or `<name> <alias>`, and a `<join>` is a comma or `CROSS JOIN`.
With no aggregate function and no `GROUP BY`, the result has one row for each combination of one row of each table.
`ON`, `USING`, `JOIN` without `CROSS`, `INNER`, `LEFT`, `NATURAL`, a schema name and a subquery in `FROM` are errors.
So are `UNION`, and an `OFFSET` with no `LIMIT`.
The sections "Aggregate functions with FROM", "GROUP BY and HAVING", "ORDER BY", "LIMIT and OFFSET" and "Subqueries" have the rules of these parts.

SQL does not promise an order of the rows of a `SELECT` with no `ORDER BY`, and SQLite makes no promise about it either. The test files do not test this order: each of their queries sorts the result.
The engine gives the order of SQLite 3.46.1 in the forms that the measurements show, also with no `LIMIT`:
- A table with no `INTEGER PRIMARY KEY` and no index: the order of the inserts.
- A table with an `INTEGER PRIMARY KEY` and no index: the order of the key, with and without a `WHERE`. `SELECT * FROM p` gives the rows with the lowest key first. An `ORDER BY` keeps that order for rows with equal sort keys, and a `DISTINCT` keeps the first one of two equal rows in it.
- With more tables and no `WHERE`, the first table of the `FROM` is the outer loop, and each table is in its own order.
- One table with an `INTEGER PRIMARY KEY` and one index on one `INTEGER` or `FLOAT` column, with no `GROUP BY`, no aggregate function, no `DISTINCT` and no `ORDER BY`: SQLite reads the index or the table, and the engine reads the rows in the same order. With a term of the `WHERE` on the column of the index (`<`, `<=`, `>`, `>=`, `BETWEEN`, `IN`) and none on the key, the rows come in the order of the index: its values, NULL first, and the key for equal values. A `DESC` index gives the values the other way, with NULL last. With `=` or `IS NULL` on that column, or with no such term, the rows come in the order of the key. With no such term on a table of 3 columns or more, SQLite reads the index in place of the table when the index has each column that the statement reads, and then the rows come in the order of the index: `SELECT id, v FROM p` on `p(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)` with an index on `v`. `+v > 3`, `v + 0 > 3`, `v <> 3`, `NOT BETWEEN` and `NOT IN` read no index. With terms on the key and on the column together, only the measured combinations work.

In each other form the order of the rows can differ from SQLite with no `LIMIT`, and the rows are the same: an `OR` on the key or the column of the index, an index of two columns or on a text column, two indexes, a `GROUP BY` or an `ORDER BY` on a table with an index, and two or more tables with a `WHERE`. With a `LIMIT` that cuts between two rows there, the result is an error: the section "LIMIT and OFFSET".

#### Column names

A column in an expression is `<column>`, `<table>.<column>` or `<alias>.<column>`.
Table names, aliases and column names are case-insensitive.
A table that has an alias has only that name: `SELECT t.a FROM t AS x` is an error.
A name that matches no column is an error, and so is a name that matches a column of two tables of the `FROM`.
The same table two times with no alias, and the same alias two times, are not errors on their own: `SELECT 1 FROM t, t` gives rows. A column of such a table is an error when its name with the table name in front matches two columns: `SELECT t.a FROM t, t` and `SELECT * FROM t, t` are errors.
`<schema>.<table>.<column>`, the hidden column `rowid`, and `true` and `false` are errors. SQLite gives a value for them.

#### The star

`*` as an item gives each column of each table of the `FROM`, in the order of the `FROM`.
`<table>.*` and `<alias>.*` give the columns of that table.
Both can stand next to other items, and the limit of 2000 result columns counts each column of a `*`.

#### WHERE

`WHERE <expr>` keeps a row when the expression is true: not 0 and not NULL.
A name in the `WHERE` is a column of a table. The alias of a result column is an error there. SQLite accepts it.
The engine computes the items of a row only when the `WHERE` keeps the row.

#### DISTINCT

`DISTINCT` removes a row when an earlier row has the same values.
For this, NULL is the same value as NULL, and an integer and a real number with the same value are the same value, as in SQLite.
A row of a `DISTINCT` with a text value is the error `text in an expression is not supported`. SQLite compares the texts.

#### Text values

A column of a table can hold a text.
A `SELECT` gives the text when the item is only that column, `x` or `t.x`, or a `*`.
In each other place a text value is the error `text in an expression is not supported`: in an operator, in a function, in a `CASE`, in the `WHERE`, and in a row of a `DISTINCT`. SQLite gives a value there.
A string literal is allowed in one place: as a whole value of the `VALUES` of an `INSERT`. In each other place it is the same error, so `SELECT 'a'` is an error.
A string literal starts with `'` and ends at the next `'`, and `''` inside it is one `'`. A string with no end is an error, and so is a name in double quotes.
An `IN` does not remove this error, as it removes an error of arithmetic: for a column `x` with a text value, `1 IN (x, 1)` and `x IN ()` are errors. SQLite gives 1 and 0.
A text in a part that is not computed is no error: `1 IN (1, x)` is 1, as in SQLite, because no element after the first equal one is computed.

#### Aggregate functions with FROM

A `SELECT` with `FROM` can have aggregate functions in its items, in its `HAVING` and in the terms of its `ORDER BY`: `COUNT(*)`, `COUNT(<expr>)`, `SUM`, `MIN`, `MAX` and `AVG`, each with `ALL` or `DISTINCT` in front of the argument.
With a `GROUP BY`, each one is computed over the row combinations of one group: the section "GROUP BY and HAVING".
With no `GROUP BY`, the result is one row, computed over the row combinations that the `WHERE` keeps.
With no such row combination, and with a table that has no row, the result is still one row: `COUNT` gives 0, and each other aggregate function gives NULL.
A NULL counts only for `COUNT(*)`, and `DISTINCT` counts each value one time.
An item can be an expression around aggregate functions, with two or more of them: `SELECT - COUNT(*) * 2 + MAX(a) FROM t`.
`SUM` of integers is an integer, and an integer overflow in it is the error `integer overflow`, as in SQLite. `SUM` with a real value is a real number, and `AVG` is a real number.
For `MIN`, `MAX` and a `DISTINCT`, the first one of two equal values stays, so the integer 1 before the real number 1.0 gives the integer.
The engine computes each aggregate function in one pass over the row combinations. For each group it keeps the first row combination, and for a bare column the one of the minimum or maximum, or the last one with NULL while the function has no value.

A bare column is a column outside an aggregate function, next to an aggregate function, that is no term of the `GROUP BY`.
When the `SELECT` has exactly one aggregate function and that one is a `MIN` or a `MAX`, a bare column has its value from the row combination of the minimum or the maximum: `SELECT MAX(a), b FROM t`. That is the rule of the section "Bare columns in an aggregate query" of https://www.sqlite.org/lang_select.html.
When two row combinations have the minimum, SQLite takes the first one that it reads. The engine does the same for one table that has no primary key and no index, and with no `DISTINCT` in the function.
With no row combination, a bare column is NULL.
When each value of the `MIN` or `MAX` is NULL, SQLite 3.46.1 takes the last row combination of the group that it reads, and no document promises it. The engine does the same for one table that has no primary key and no index: `SELECT MIN(v), w FROM m WHERE k = 2` gives the `w` of the last row with `k = 2`.

These are errors:
- Each other bare column: `SELECT a, COUNT(*) FROM t`, `SELECT MAX(a), MIN(a), b FROM t` and `SELECT MAX(a), b FROM t HAVING MAX(a) > 1`, which has two aggregate functions. SQLite gives a value of one row, and its document does not say which row.
- A bare column when two row combinations have the minimum or the maximum, have other values in the bare columns, and are not in the order of the inserts of one table, or the function has `DISTINCT`. SQLite gives a value.
- A bare column when the function has `DISTINCT`, and SQLite 3.46.1 takes the row combination of a value that the function saw before, also of a second NULL, with other values in the bare columns: `SELECT MIN(DISTINCT v), w FROM d` on the rows `(3, 10)`, `(1, 20)`, `(3, 30)`. SQLite gives `(1, 30)` there, the row of the second 3.
- A bare column when the `MIN` or `MAX` has no value, the group has two or more row combinations, and the `FROM` is not one table with no primary key and no index. SQLite gives a value.
- An aggregate function in the `WHERE`, in a term of the `GROUP BY`, in a `LIMIT`, and inside an aggregate function, as in SQLite.
- An aggregate function in a term of the `ORDER BY` of a `SELECT` with `FROM` that has no `GROUP BY` and no aggregate function in an item, as in SQLite.
- A text value in the argument of an aggregate function. SQLite gives a value.
- An item with an integer overflow outside of `SUM`, such as `MAX(a) + 9223372036854775807`. SQLite gives a real number.
- `COUNT()` with no argument, `total` and `group_concat`. SQLite gives a value.

The rules are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections `mod aggregate`, `Bare` and `Sum`.

#### GROUP BY and HAVING

`GROUP BY <term> {, <term>}` makes one result row for each group.
A term is one of these, as in SQLite:
- An integer literal, also with a sign or in parentheses: the number of a result column, from 1. A number that is 0, negative or higher than the number of result columns is an error. An integer that does not fit 32 bits is a constant.
- A name. It is a column of a table of the `FROM` when one has it, and if not, the first result column with that alias: in `SELECT a AS b, COUNT(*) FROM t GROUP BY b` the term is the column `b`.
- Each other expression: `GROUP BY a + 1`. A constant makes all rows one group.

A group is the row combinations that the `WHERE` keeps and that have the same values in each term. NULL is one group, as in SQLite.
With no row combination after the `WHERE`, the result has no row.
An item, the `HAVING` and a term of the `ORDER BY` can have aggregate functions, each one computed over the row combinations of the group, and the terms: a column that is a term, and an expression that is the same as a term. `SELECT (a + 1) * 2, COUNT(*) FROM t GROUP BY a + 1` works.
Each other column is a bare column, with the rules of the section "Aggregate functions with FROM". With no single `MIN` or `MAX` it is the error `a column that is not in the GROUP BY is not supported`: in `SELECT a FROM t GROUP BY a + 1` the column `a` is not the term. SQLite gives a value of one row of the group.
A `*` works when each of its columns is a term.
`HAVING <expr>` keeps a group when the expression is true: not 0 and not NULL.
`HAVING` works with no `GROUP BY` when an item has an aggregate function: all rows are then one group, and the result has one row or none. With no `GROUP BY` and no aggregate function in an item, a `HAVING` is an error, as in SQLite, also with an aggregate function in the `HAVING`.
A `SELECT` without `FROM` can have a `HAVING` with the same rule: `SELECT COUNT(*) HAVING 0` gives no row.
`DISTINCT` removes equal rows after the groups are made.
SQLite makes no promise about the order of the groups. With no `LIMIT`, the engine gives them in the order of the first row combination of each group, and this order is no promise. With a `LIMIT`, it gives them in the order of SQLite 3.46.1: the section "LIMIT and OFFSET".
The engine makes the groups in one pass over the row combinations. It keeps one entry for each group, with the first row combination of the group.
An integer and a real number with the same value are one group, and the group has the value of the first row combination that SQLite reads. The engine reads the row combinations in that order for tables with no index, when the `FROM` has one table or no `WHERE`. A table with an `INTEGER PRIMARY KEY` is in that order only in a `SELECT` with a `LIMIT`.

These are errors:
- An aggregate function in a term, also when the term is the number or the alias of a result column with one: `aggregate functions are not allowed in the GROUP BY clause`, as in SQLite.
- An alias in a larger term: `SELECT a AS z FROM t GROUP BY z + 1` is `no such column: z`. SQLite gives a value. An alias in the `HAVING` is the same error.
- A text value in a term. SQLite gives a value.
- An integer and a real number with the same value in one group, when the engine does not read the row combinations in the order of SQLite: a table with an index, two or more tables with a `WHERE`, and a table with an `INTEGER PRIMARY KEY` in a `SELECT` with no `LIMIT`. The first row combination is then not sure. SQLite gives a value.
- An integer and a real number with the same value in one group, in a `SELECT` with a `MIN` or a `MAX`. SQLite takes the value from the row of the minimum or maximum, and the engine keeps only the first row combination for a term.
- `GROUP BY` in a `SELECT` without `FROM`. SQLite gives a value.

The two errors of an integer and a real number in one group are errors only when an item, the `HAVING` or an `ORDER BY` term reads the term outside an aggregate function. With none, the value of the term is in no result: `SELECT count(*), max(f) FROM e GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END` gives the rows of SQLite.

The rules are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections `mod group`, `Parser::group_by`, `Groups` and `Bare`.

#### ORDER BY

`ORDER BY <term> {, <term>}` in a `SELECT` sorts the rows of the result. It works with `FROM` and without `FROM`, with `GROUP BY`, with aggregate functions, with `DISTINCT`, and in `INSERT ... SELECT`.
A term is `<expr> [ASC | DESC] [NULLS FIRST | NULLS LAST]`, and the `<expr>` is one of these, as in SQLite:
- An integer literal, also with a sign or in parentheses: the number of a result column, from 1. A number that is 0, negative or higher than the number of result columns is an error, also when the result has no row. An integer that does not fit 32 bits is a constant.
- A name that is the alias of a result column, also in parentheses: the first result column with that alias. A column of a `*` has its name as an alias. A name that is an alias and a column of the `FROM` is the alias: `SELECT b AS a FROM t ORDER BY a` sorts by `b`. In a larger expression, and with its table in front, the name is the column: `ORDER BY a + 0` and `ORDER BY t.a` sort by the column `a`.
- Each other expression, also one that is no result column: `SELECT a FROM t ORDER BY b` and `ORDER BY a + b`. A term that is the same expression as a result column is that result column. A constant sorts no row.

The rows come in the order of the first term, and a later term decides for rows that are equal in each term before it. `DESC` turns the order of its term.
Without `NULLS`, NULL is below each number: it comes first in `ASC` and last in `DESC`. `NULLS FIRST` and `NULLS LAST` put it first or last in both.
An integer and a real number compare by their exact numbers, as `<` does. All of this is as in SQLite.
The sort comes after `DISTINCT`, and after `GROUP BY` and `HAVING`. In a `SELECT` with groups, a term follows the rules of an item: it can have aggregate functions and the terms of the `GROUP BY`.
Two rows with equal sort keys have no promised order. SQLite makes no promise about it. The engine keeps the order that the rows had before the sort, and this order is no promise. With a `LIMIT`, SQLite 3.46.1 keeps that order too, and the section "LIMIT and OFFSET" says when the engine has the rows in the order of SQLite before the sort.
The engine computes each term for each row of a `SELECT` with `FROM`, and no term of a `SELECT` without `FROM` and of an `EXISTS`, as SQLite does.
With no `LIMIT`, the limit of `Database::set_result_row_limit` counts the rows before the sort, as it does with no `ORDER BY`.

These are errors, and SQLite gives a result for each one:
- `COLLATE` in a term.
- A term that is no result column in a `SELECT DISTINCT`: `SELECT DISTINCT a FROM t ORDER BY b` and `ORDER BY a + 1`. SQLite sorts by a row that the engine does not know. A term that is the same expression as a result column works.
- An alias in a larger term: `SELECT a AS z FROM t ORDER BY z + 1` is `no such column: z`.
- A term with a column that is no term of the `GROUP BY` and in no aggregate function, with the rules of a bare column.
- A term on a column that has a text value.

The rules are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections `mod order`, `terms` and `sort`.

#### LIMIT and OFFSET

`LIMIT <count>`, `LIMIT <count> OFFSET <offset>` and `LIMIT <offset>, <count>` at the end of a `SELECT` cut the rows of the result, after the sort.
They work in each `SELECT` that the engine runs: with and without `ORDER BY`, with and without `FROM`, with groups, in `INSERT ... SELECT` and in a subquery.
These rules are as in SQLite:
- The result leaves out the first `<offset>` rows and then has `<count>` rows at most. A count of 0 gives no row, and then no other part of the `SELECT` is computed, the offset too: `SELECT abs(-9223372036854775807 - 1) LIMIT 0` gives no row and no error.
- The items of a row that the offset removes are not computed in these forms: with no `ORDER BY`, no `DISTINCT` and no aggregate function without `GROUP BY`, when the engine reads the rows in the order of SQLite (the list below). That is so for one table, for two or more tables with no `WHERE`, and for the groups of a `GROUP BY`. The `WHERE`, the `HAVING` and the arguments of the aggregate functions are computed for each row.
- In each other form the engine computes the items of each row before the cut: with `ORDER BY`, with `DISTINCT`, with an aggregate function and no `GROUP BY`, and in the forms where the order is not sure. SQLite does not compute them when it reads the rows in the order of the `ORDER BY` with no sort, as in `SELECT abs(b - 9223372036854775807 - 2) FROM m ORDER BY id LIMIT 2 OFFSET 1` on a primary key `id`. So an error in an item of a removed row is an error here, and SQLite gives the rows.
- A negative count is no limit, and a negative offset is 0.
- Each of the two is an expression that names no column: `LIMIT 1 + 1` and `LIMIT (SELECT 2)` work, and a name is an error.
- A real number that is exactly an integer is that integer: `LIMIT 2.0`. NULL and each other real number, such as `1.5` and `CAST(-9223372036854775807 - 1 AS REAL)`, are the error `datatype mismatch`, also when the `SELECT` reads no row.

SQL does not promise the order of the rows of a `SELECT` with no `ORDER BY`, and of two rows with equal sort keys. A `LIMIT` cuts in that order, so the engine follows SQLite 3.46.1 there. Each rule is measured on 256 or 400 generated tables, and `docs/sqlite-measurements.md` has it in the sections `same_order` and `mod scan`. These forms work, for tables with no index:
- One table with no primary key: the rows in the order of their inserts.
- One table with an `INTEGER PRIMARY KEY`: the rows in the order of the key, with and without a `WHERE`. `SELECT * FROM p LIMIT 2` gives the two rows with the lowest keys.
- One table with an `INTEGER PRIMARY KEY` and one index on one column, in the forms of the section "SELECT with FROM": the order of the index or of the key. On `t(id INTEGER PRIMARY KEY, v INTEGER)` with an index on `v`, `SELECT id, v FROM t WHERE v > 23 LIMIT 3` gives the three rows with the lowest `v` above 23.
- Two or more tables with no `WHERE`: the first table of the `FROM` is the outer loop, and each table is in its own order.
- `GROUP BY` with no `ORDER BY`: the groups in the order of the terms, with NULL first. `SELECT a FROM t GROUP BY a LIMIT 1` gives the lowest `a`. A term that is the `INTEGER PRIMARY KEY` of the one table is the exception: the groups are in the order of the key, as SQLite reads the table. `SELECT v, id FROM p GROUP BY v, id LIMIT 2` gives the two lowest `id`.
- `DISTINCT` with no `ORDER BY`: the first one of two equal rows stays, in the order above.
- `ORDER BY` with equal sort keys at the cut: the rows that are equal in each term keep the order above. `SELECT a, b FROM t ORDER BY a LIMIT 1` gives the first row of the table with the lowest `a`.
- `GROUP BY` with `ORDER BY`: the groups are in the order of the terms before the sort. When the `ORDER BY` has as many terms as the `GROUP BY`, term `n` of the `GROUP BY` has the `DESC` of term `n` of the `ORDER BY`: `SELECT a, COUNT(*) FROM t GROUP BY a ORDER BY COUNT(*) DESC LIMIT 3` gives groups with the same count in the order of `a DESC`. A term that is an `INTEGER PRIMARY KEY` has no `DESC`: with one table, and with more tables when it is the one term of the `GROUP BY`, the groups are in the order of the key, ascending. `SELECT id, COUNT(*) FROM p GROUP BY id ORDER BY COUNT(*) DESC LIMIT 1` gives the lowest `id`.

The limit of `Database::set_result_row_limit` counts the rows after `LIMIT` and `OFFSET`. In the forms above, a statement with a `LIMIT` holds no more result rows than the rows of the `LIMIT` and `OFFSET`, and a row that takes the result above that limit is the error at once: `ORDER BY b LIMIT 1` on a large table holds one row. Two things are outside this bound: a `SELECT` with groups keeps one entry for each group, and a `DISTINCT` keeps each row that it has seen. In the forms that are errors below, the engine holds each row before the cut, and the limit of row combinations is the bound.

These are errors, and SQLite gives a result for each one:
- A cut between two rows whose order is not sure: `a LIMIT or an OFFSET between two rows with no sure order is not supported`. The order is not sure for a table with an index outside the forms of the section "SELECT with FROM", and for two or more tables with a `WHERE`: SQLite picks the index and the order of the loops by the columns and the `WHERE` of the statement, and the measurements give no one rule there. `SELECT id, v FROM t WHERE v > 10 OR id < 5 LIMIT 2` is such an error. It is not sure for a `GROUP BY` with an `ORDER BY` that has a `DESC`, the same number of terms, and one term two times, or an `INTEGER PRIMARY KEY` next to other terms of two or more tables. In these forms a cut works only when it removes no row, or when the two rows at the cut differ in a term of the `ORDER BY`, or when the rows there have the same values.
- A text value: `LIMIT '2'`. SQLite reads the number in it.
- An `OFFSET` with no `LIMIT` is an error in SQLite too.

The rules are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections `mod limit`, `Parser::limit`, `same_order`, `Grouping::directions` and `Top`.

#### Subqueries

`<expr> IN ( <select> )` and `<expr> NOT IN ( <select> )` work in each expression of a `SELECT`, with `FROM` and without `FROM`.
The `<select>` is each `SELECT` that the engine runs, with one result column. Two or more result columns are the error `sub-select returns 2 columns - expected 1`, as in SQLite.
The value follows the matrix of the section "BETWEEN and IN", with the rows of the subquery as the list. A subquery with no row gives 0 for `IN` and 1 for `NOT IN`, also when the left operand is NULL.
A name in the subquery of an `IN` is a column of the `FROM` of the subquery. A name that is only a column of the outer query is an error there. SQLite gives a value.
So the engine runs the subquery of an `IN` one time for a statement, and not one time for each row, and it keeps the rows as a set.
A row of the subquery with a text value is the error `text in an expression is not supported`. SQLite compares the text.
An integer and a real number are equal by their exact numbers. When one side is a real number and the other one is an integer that no real number is equal to, such as 9007199254740993, the `IN` is an error: SQLite compares the two by the types of their columns, which the engine does not have.
A list of one subquery, `x IN ((<select>))`, is `x IN (<select>)`, as in SQLite: the rows of the subquery are the list.

`( <select> )` works as an operand in each expression of a `SELECT`, with `FROM` and without `FROM`.
Its value is the first column of the first row of the subquery, and NULL when the subquery has no row.
The subquery has one result column: two or more are the error `sub-select returns 2 columns - expected 1`, as in SQLite, so a row value such as `(SELECT 1, 2)` is an error.
A subquery with two or more rows gives the value of its first row, as in SQLite, in these two forms:
- With `ORDER BY`: the first row of the sort. When two rows are equal in each term and are not the same value, such as the integer 1 and the real number 1.0, the first row is not sure.
- With no `ORDER BY` and no `GROUP BY`, on one table that has no primary key and no index: the first row in the order of the inserts that the `WHERE` keeps. `DISTINCT` changes nothing there. The subquery computes only the item of that row.

Each other subquery with two or more rows is the error `a subquery with more than one row is not supported`, and SQLite gives the value of a first row: a table with an `INTEGER PRIMARY KEY` or with an index, two or more tables in the `FROM`, and `GROUP BY`, each one with no `ORDER BY`. SQLite reads those rows in an order of its own.
A `LIMIT` in the subquery cuts its rows first, with the rules of the section "LIMIT and OFFSET": `(SELECT a FROM t LIMIT 1 OFFSET 2)` gives the third row of one table with no primary key and no index.
A text as the value of a subquery is the error `text in an expression is not supported`. SQLite gives the text.

`EXISTS ( <select> )` gives 1 when the subquery has one row or more, and 0 when it has none. `NOT EXISTS` is the `NOT` of that.
The subquery of an `EXISTS` can have each number of result columns, and a row with a text is a row.
An `EXISTS` computes no item of its subquery, as in SQLite, so an error in an item is no error of the statement: `SELECT EXISTS(SELECT abs(-9223372036854775807 - 1) FROM t GROUP BY a)` gives 1 for a table with a row. It computes the `WHERE`, the arguments of the aggregate functions and the `HAVING` of each group.

A name in a subquery that is an operand or an `EXISTS` is a column of the `FROM` of the subquery when one of its tables has it. If not, it is a column of the outer query, with the rules of the section "Column names".
So a name that both have is the column of the subquery, `<table>.<column>` names the outer table, and an alias of the subquery hides an outer table with the same name: `SELECT (SELECT t.a FROM u AS t) FROM t` reads `u.a`. All three are as in SQLite.
A subquery that names a column of the outer query gives its value for each row of the outer query, and the engine runs it for each row.
A subquery that names no column of the outer query runs one time for a statement, on the first row that needs it.
The subquery can have aggregate functions, `GROUP BY`, `HAVING`, `DISTINCT`, `ORDER BY` and `LIMIT`, with the rules of their sections.
A subquery in a subquery works when the inner one names only its own columns and the columns of the query directly around it. A name from two levels out is an error. SQLite gives a value.
A subquery in a subquery counts for the limit of 100 levels of nesting.
Each error in a subquery is an error for the statement, and no `IN` around it removes it.
The count of `Database::set_row_combination_limit` adds the row combinations of each run of a subquery: the whole product of its tables, also when an `EXISTS` stops at its first row.
The limit of `Database::set_result_row_limit` does not count the rows of a subquery: with a limit of 1,000, `SELECT 1 IN (SELECT a FROM big)` gives one row for each number of rows of `big`. The limit of row combinations is the bound of a subquery.

These are errors, and SQLite gives a value for each one:
- A subquery in the `VALUES` of an `INSERT`, in the `WHERE` of a `DELETE`, in an `UPDATE` and in a `DEFAULT`, and a subquery in `FROM`.
- `IN <table>` such as `1 IN t1`, and a row value such as `(1, 2) IN (SELECT 1, 2)`.
- An aggregate function in a subquery whose argument names a column of the outer query and no column of the subquery, such as `SELECT (SELECT MAX(t.a) FROM u) FROM t`. SQLite computes it over the rows of the outer query.
- A subquery that names a column of the outer query, next to an aggregate function of the outer query: `SELECT (SELECT COUNT(*) FROM u WHERE u.a = t.a), COUNT(*) FROM t`. With `GROUP BY`, such a subquery can name only the terms.

The rules are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections `mod subquery`, `Parser::subselect`, `Rows`, `Parser::outer_column`, `Compute::subquery`, `Plan::run`, `first` and `own_aggregates`.

#### Size and speed

The engine has no limit on the number of tables, of columns of a table or of rows.
The check of a primary key value and of a unique index for a new row is one lookup. It does not read the rows of the table.
A `DELETE` reads each row of its table one time.
An `UPDATE`, and an `INSERT` with a rule other than `ABORT`, read the rows of the table one time more for each unique index or primary key that they can break, to make a map from its keys to the rows. Then the check of each row is one lookup in each map.
A `BEGIN` and a `COMMIT` copy no row, no table and no index, so their work does not depend on the size of the database. Inside a transaction each change keeps what undoes it (section "Transactions"), so a `ROLLBACK` works on the rows that changed since the `BEGIN`. The undo of a `DELETE` puts its rows back at their places, in place: the rows before its first place stay where they are, and each row after it moves one time, as in the `DELETE`.
The engine reads the tokens of each expression one time and computes its value from a tree for each row combination, so a `SELECT` on large tables is slow.
A subquery that names a column of the outer query reads its tables again for each row of the outer query.

#### A table that does not exist

A table that does not exist gives `no such table`, as in SQLite, also in a database with no table: `SELECT 1 FROM t` in a new database gives `no such table: t`.

### Scripts

`Database::execute` runs one statement, and a `;` is an error there.
`Database::execute_script` runs a script: the statements of a text in order, with a `;` between them.
It gives the rows of the last statement.
One `;` after the last statement is allowed.
A text with no statement is an error, and so is an empty statement between two `;`. These two are decisions of this project: SQLite 3.46.1 gives no rows and no error for the text `;`.
The script stops at the first statement that is an error, and the statements before it are done.
The error text then starts with the number of that statement, from 1: `statement 3: no such column: b`.
A transaction can cover more than one statement of a script, and more than one call of `execute_script` or `execute` on one `Database`.
When the script stops at an error while a transaction is open, the transaction stays open, as in SQLite: the statements of the transaction before the error are done inside it, and a later `COMMIT` keeps them or a later `ROLLBACK` undoes them. `Database::in_transaction` tells whether a transaction is open.
The section "Transactions" has the rules.
A script with one statement gives the error text of `execute`, with no such start.
A byte number in an error text is the place in the whole script.
The engine has no comment, and each `;` of the text is between two statements, also a `;` inside a string literal.
So a script with a `;` inside a string literal is an error: `INSERT INTO t VALUES('a;b')` gives `the string literal at byte 21 has no end`. SQLite stores the text `a;b`, and so does `Database::execute` for the same statement.

### Transactions

The rules are from https://www.sqlite.org/lang_transaction.html and are measured on SQLite 3.46.1. `docs/sqlite-measurements.md` has the queries in the sections `mod transaction` and `execute_script`.
A transaction holds the changes of the tables in memory. There is no file.
An open transaction keeps an undo log in memory: for each change since the `BEGIN`, what undoes it. `COMMIT` and `END` drop the log, and `ROLLBACK` applies it in reverse order. An `INSERT` keeps the number of rows before it and no key: its undo takes the primary key values and the keys of the unique indexes from the rows that it removes. A `DELETE` moves its rows into the log with their places, an `UPDATE` moves the old value of each changed row into the log with its place, `DROP TABLE` and `DROP INDEX` move the table or the index into the log with its place, and `CREATE TABLE` and `CREATE INDEX` keep what removes them. A statement with a conflict rule keeps up to three entries, in this order: the rows that a `REPLACE` removed, the old values of the changed rows, and the number of rows before its new rows. Nothing is copied. SQLite does the same with pages: for a database in memory it keeps the original of each page that the transaction changes, in its rollback journal in memory (section `mod transaction` of `docs/sqlite-measurements.md`).
The rule for the code: each code path that changes stored data records its undo entry while a transaction is open. `UPDATE`, `REPLACE` and `INSERT OR <rule>` follow it.
The log holds each row that a `DELETE` or a `REPLACE` removed, each old value of an `UPDATE`, and each table and index that a `DROP` removed until the transaction ends: `COMMIT` and `END` free them, `ROLLBACK` puts them back in the tables, and a `Database` that goes away frees them with it. So a `DELETE FROM t` on a table of a million rows inside a transaction keeps the million rows in memory until then.
The limits of row combinations and of result rows (section "The limits") do not count the log: they count row combinations and the rows of a result, not memory. A `DELETE`, a `DROP`, an `INSERT ... VALUES` and an `UPDATE` with no `FROM` read no row combination. The work limit counts each entry of the log with the work of its undo when the statement writes it, so it bounds the rows that the log can hold. An `INSERT ... SELECT` adds to the count of row combinations as each `SELECT` does, and its entry in the log is one number of rows, whatever it inserts.
Before a `ROLLBACK` changes a table, it checks each entry of the log against the tables, in the order in which it applies them. An entry that does not fit is an error that names it, `the undo log does not fit the tables at entry 2 of 5: ...`: the `ROLLBACK` then changes nothing and the transaction stays open. No statement makes such a log. The check compares the places and the numbers of tables, rows, columns and indexes, so a code path that forgets to record its entry gives this error when the numbers no longer match, not tables that are half rolled back. A forgotten entry whose numbers still match is not found by the check.

- `BEGIN [DEFERRED | IMMEDIATE | EXCLUSIVE] [TRANSACTION]` starts a transaction. In SQLite the three kinds differ in when the transaction starts to read and to write the database file, and so in its locks. A `Database` here has no file and no lock, so the three are one kind. The keywords are case-insensitive.
- `COMMIT [TRANSACTION]` and `END [TRANSACTION]` end it and keep each change since the `BEGIN`.
- `ROLLBACK [TRANSACTION]` ends it and undoes each change since the `BEGIN`: the rows of each table, the tables that were made or dropped, and the indexes that were made or dropped, with their unique checks. The rows come back in their order, so a `SELECT` with no `ORDER BY` gives them in the order of before, as in SQLite.
- `BEGIN` inside a transaction is the error `cannot start a transaction within a transaction`, and the transaction stays open.
- `COMMIT` and `END` with no transaction are the error `cannot commit - no transaction is active`, and `ROLLBACK` with no transaction is `cannot rollback - no transaction is active`.
- A statement that is an error inside a transaction changes nothing, as outside one, and the transaction stays open. There are two exceptions, as in SQLite (section "Conflict rules"): a constraint error of `OR FAIL` keeps the rows before the row that failed, and a constraint error of `OR ROLLBACK` ends the transaction with a rollback. Measured on SQLite with a type error in the third row of an `INSERT` of five rows, `INSERT INTO p VALUES(1, 1), (2, 2), ('x', 3), (4, 4), (5, 5)` on `p(pk INTEGER PRIMARY KEY, a INTEGER)`: the error adds no row there and here, and a later `COMMIT` keeps the rows of the statements before it. The same holds for a `UNIQUE` error in the third row, and for an integer overflow in the third row of an `INSERT ... SELECT` and of a `DELETE`.
- `Database::in_transaction` is true between a `BEGIN` and its `COMMIT`, `END` or `ROLLBACK`.
- A transaction that is open when the `Database` goes away ends with it. Nothing else holds its changes.
- Each other form is an error here: a name after `TRANSACTION`, which SQLite accepts, and `SAVEPOINT`, `RELEASE` and `ROLLBACK TO`, which SQLite runs.

The text of a syntax error differs from SQLite, as for each statement: `BEGIN x` gives `unsupported syntax at Word("x")` here and `near "x": syntax error` there.
The type error above is `datatype mismatch` there and `text in a column of the type INTEGER or FLOAT is not supported` here.
A text in an `INTEGER` column is an error here and a value in SQLite (section "INSERT"), so `INSERT INTO t VALUES(1), (2), ('x'), (4), (5)` on `t(a INTEGER)` adds five rows inside a transaction there and none here.
SQLite 3.46.1 keeps the first two rows of `INSERT INTO s VALUES(1), (2), ('x'), (4), (5)` inside a transaction when `s` is a `STRICT` table, and gives `cannot store TEXT value in INTEGER column s.a`. The engine has no `STRICT` table, so it has no such case.

### The limits

A `Database` can have three limits: the row combinations of its `SELECT`s, the rows of the result of one `SELECT`, and the work of all its statements. A new `Database` has none.
They are limits of this engine for a caller that runs the SQL of a stranger. SQLite has no such limit.
`Database::set_limits` sets the three at once from a `Limits`, and `Database::limits` gives them. `lekha::PUBLIC_LIMITS` has the limits of the page and the server (section "The page and the server").

`Database::set_row_combination_limit` sets the highest number of row combinations that the `SELECT`s of the database read.
A `SELECT` with `FROM` reads one row combination for each combination of one row of each table of its `FROM`, also when its `WHERE` keeps few of them. Three tables of 400 rows each are 64 million.
The database counts them from the time when it is new: the count adds up over the statements of each `execute_script` call and over each `execute` call, and no statement that works sets it back.
A `SELECT` that takes the count above the limit is an error that names the limit, before it reads the first row: `too many row combinations: this SELECT reads 60000, the statements before it read 60000, and the limit is 100000`.
The `SELECT` of an `INSERT ... SELECT` counts as each other `SELECT` does, for this limit and for the limit on the rows of a result.
Each run of a subquery counts for this limit as a `SELECT` does: the section "Subqueries" says how many times a subquery runs. A run of a subquery that takes the count above the limit is the same error, and the number after `the statements before it read` then has the row combinations that the statement counted before that run.
A statement that is an error adds nothing to the count: the count goes back to the number of before the statement. That holds for each error, not only for this one, and also when the outer query or a subquery of the statement counted before the error. So the row combinations that such a statement read are not in the count.
An `INSERT ... VALUES`, a `DELETE`, an `UPDATE` with no `FROM`, each `CREATE` and `DROP`, and `BEGIN`, `COMMIT`, `END` and `ROLLBACK` read no row combination. An `UPDATE` with `FROM` reads one for each combination of one row of its table and one row of each table of its `FROM`, and counts them as a `SELECT` does.
Each limit counts the statements inside a transaction as it counts them outside one. A `ROLLBACK` undoes the changes of the tables and gives back none of the row combinations that were counted. This is a rule of this engine: SQLite has no such limit.
A `SELECT` without `FROM` reads none of its own. It adds the row combinations of each run of its subqueries: `SELECT (SELECT COUNT(*) FROM t)` adds the rows of `t`.
A `SELECT` with a table that has no row reads none too, so it is never this error.
A number of row combinations that does not fit 64 bits is above each limit, and the error text then has `reads more than 18446744073709551615`.

`Database::set_result_row_limit` sets the highest number of rows in the result of one `SELECT`.
A `SELECT` with more rows is an error that names the limit, `the result has more than 1000 rows`, and with no `LIMIT` it stops at the first row above the limit.
The limit counts the rows of the result of the statement, after its `LIMIT` and `OFFSET`. It does not count the rows of a subquery.
A `SELECT` with a `LIMIT` holds no more result rows than this limit and the rows of its `LIMIT` and `OFFSET`, in the forms of the section "LIMIT and OFFSET" where the order of the rows is sure. In the other forms it can hold each row before the cut, and the limit of row combinations is the bound there.
The limit holds for each `SELECT` of a script, not only for the last one.

`Database::set_work_limit` sets the highest number of work units that all statements of the database do together.
The limit of row combinations bounds what a `SELECT` reads. The work limit bounds what a statement does: what it computes for each row, what it sorts and groups, and what each write costs with its keys and its undo entry. A `WHERE` of 2,000 bytes on 100,000 row combinations, and an `INSERT` into a table with 30 unique indexes, are within the limit of row combinations and not within a work limit of 1,000,000.
The database counts the units from the time when it is new, over the statements of each `execute_script` call and over each `execute` call, as it counts row combinations. There are two differences:

- The work of a statement that is an error stays counted: each unit that it did before its error, also when the error is another one than this limit. So a script cannot run a costly statement that fails again and again for free.
- A `ROLLBACK` gives back no work, as for row combinations.

A statement that takes the count above the limit is an error that names the limit, `too much work: the statements of this database need more than the work limit of 1000000 units`, and it changes nothing, as each statement that is an error. Inside a transaction the transaction stays open. The count stays above the limit, so each later statement with work is the same error. A statement with no unit, such as `SELECT 1` or `COMMIT`, still runs.
A `ROLLBACK`, and the rollback of a constraint error of `OR ROLLBACK`, never fail on this limit and cost no unit: each statement in a transaction pays for the undo of its entry in the log when it writes the entry. The log applies its entries in reverse order, so each entry finds its table with the rows that it had when the entry was written, and the units paid are the bound of its undo.
A write pays for each row and key that it changes before it changes the first one. A statement that passes the limit there changes nothing.

The units:

- Rows read: one for each row combination of a `SELECT`, the same count as for the limit of row combinations, also for the `SELECT` of an `INSERT ... SELECT`, for an `UPDATE` with `FROM` and for each run of a subquery. One for each row that a `DELETE` or an `UPDATE` reads for its `WHERE`. A `WHERE` that is false before the rows reads none: `DELETE FROM t WHERE 0` is 0 units. The terms of a `WHERE` with no column, no subquery, no aggregate function and no `changes()` are computed one time before the rows on each plan, and their operators count one time. A `SELECT` and an `UPDATE` with `FROM` count their row combinations before those terms, also when one is false: `SELECT 1 FROM d, d AS e WHERE 1 > 2` on a table `d` of 10 rows is 101 units.
- Operators: one for each operator that is computed, each function call, `count(*)`, `CAST`, `CASE` and run of a subquery in an expression, one for each `AND`, `OR` and `NOT` of a condition, one for each element of an `IN` list that is compared, two for a `BETWEEN`, or one where its first comparison decides a condition (a `WHEN` of a `CASE`, and a `WHERE` on one table with no index), and one for each comparison of the base of a `CASE` with a `WHEN`. A column and a literal are free. `SELECT 1 + 2 * 3` is 2 units.
- Rows sorted: one for each row of an `ORDER BY`, also of a `DELETE` or an `UPDATE` that orders its rows, for each row that a `LIMIT` with an `ORDER BY` offers to its rows, for each row that a `DISTINCT` looks up, for each row combination that a `GROUP BY` puts in its group, and for each group of a `GROUP BY` with an `ORDER BY`. For a table with an `INTEGER PRIMARY KEY`, one for each of its rows when the engine puts them in the order of the key.
- Rows written: one for each row that an `INSERT` adds, one lookup for its primary key and one for each unique index, and its keys: one for the primary key value and two for each unique index, its place and its key in the index. A row of an `INSERT OR <rule>` or of an `UPDATE` costs 1, and 3 for each unique constraint, when the statement puts it in its draft, and an `UPDATE` adds 1 for the read of the row. Each row that `REPLACE` removes from the draft costs 1 for each unique constraint, the lookups of its keys. At the end the statement pays for each row that it changes, adds or moves, 1 and two times its keys, and for each row that it removes, 1 and its keys.
- A `DELETE` costs one for each row that it removes, and for each row that stays 1 and its keys: it moves the row and makes its keys again. `DELETE FROM t` with no `WHERE` costs one for each row.
- `CREATE INDEX` costs one for each row, one more for each key of a unique index, and for each row 1 and one for each of its keys after the index: the engine makes the primary key value and the places in the unique indexes of each row again. A unique index stops at the first row whose key is there already, and costs the rows up to that one and their keys.
- The `DEFAULT ( <expr> )` of a column of `CREATE TABLE` costs its operators, one time, when the table is made. `DROP INDEX` costs one for each key of a unique index, and each row with its keys after the drop.
- Undo entries, only in an open transaction: 2 for each entry, and what its undo does: the rows that it removes or puts back with their keys, the rows that it moves, and the rows whose keys it makes again. `CREATE TABLE` and `DROP TABLE` cost 2 there, and 0 outside a transaction.
- `BEGIN`, `COMMIT`, `END` and `ROLLBACK` cost nothing.

A count that does not fit 64 bits is above each limit.

### The page and the server

The live page and the server run each request as one script on a new database: `execute_script`, with the limits of `lekha::PUBLIC_LIMITS` for the whole request: 100,000 row combinations, 1,000 rows for an answer, and 1,000,000 work units. The server and the page take their limits and the size limit of the SQL, `lekha::PUBLIC_SQL_BYTES`, from the engine, so they cannot differ.
The SQL of a request has 2,000 bytes at most.
There is no hidden state. Nothing is kept after a request, so a script that reads a table makes that table first, and the page and the server give the same answer for the same text.
A transaction can cover statements of the script, and a transaction that is still open at the end of the request ends with its database.
Each answer of `POST /query` of the server has the header `Server-Timing: engine;dur=<milliseconds with 3 decimals>`: the time of the engine from the start of the script to the end of its last statement, without the new database, the read of the request and the write of the answer. After a panic it stops at the panic. It is there for an answer that works and for one that is an error. With CORS on, `Access-Control-Expose-Headers: Server-Timing` lets the project page read it. The body does not change.
Each page shows the time of the engine and the time of the whole request or run, in one form: "Answered by the Raspberry Pi. The engine took 0.412 ms. The whole request took 182.4 ms." In the browser, the time of the engine is the call of `run` of `lekha.wasm`, which runs only the statements, as on the Pi; the page warms a new instance of the module with one run that it does not time. A time of the browser has 1 decimal, the steps of its clock, and a time of the Pi has the 3 decimals of `Server-Timing`.

### The command line

The binary `lekha` is the command line of the engine. It uses only the public items `Database`, `Value` and `VERSION` of the crate.

- `lekha` and `lekha --version` print `lekha <version>`.
- `lekha run` reads SQL from its standard input and writes each result to its standard output, in the protocol below.
- Each other argument list prints the line `usage: lekha [--version | run]` on standard error and exits with code 2.

`lekha run` is made for the comparison harness, which runs the same SQL on lekha and on SQLite and counts each difference.

The input:

- The input is lines of UTF-8 text. A line ends with a newline, and the last line needs none.
- A line with text is one SQL statement. It runs with `Database::execute` on the current database. The command line does not split, change or join statements, so a `;` is the error of `execute`.
- An empty line, or a line with only spaces, ends the current database. The next statement runs on a new database. Each input starts with a new database.
- Each new database has two limits: `set_row_combination_limit(50_000_000)` and `set_result_row_limit(100_000)`. So a generated query cannot run without end. "The limits" has their rules. It has no work limit.

The output:

- For each statement, the output is one header line and then one line for each result row.
- The header is `ok <n>` when the statement ran, and `<n>` is the number of result rows. `CREATE TABLE` and `INSERT` give `ok 0`.
- The header is `error <text>` when the statement is an error, and no row line follows. Each newline and each tab of the error text is written as one space.
- The values of a row are separated by one tab. A value has one of four forms:
  - `null`.
  - `int <decimal>`, for example `int -9223372036854775808`.
  - `real <text>`. The text is the shortest decimal form that gives back the same `f64`, as Rust's `{:?}` formats an `f64`: `real 1.5`, `real 1e20`, `real -0.0`. `float()` of Python gives the same number for the text. A reader compares the numbers, not the texts.
  - `text <hex>`. The hex is the UTF-8 bytes of the text, two lower-case hex digits for each byte: `text 6869` for `hi`. The empty text is `text ` with nothing after the space.
- After the last statement of a database comes the line `end`. So the number of lines does not depend on the values, and a crash of the program shows as a missing `end`.
- A database with no statement writes nothing: two empty lines one after the other are as one, and an empty input gives an empty output.

A panic inside the engine is caught for each statement. Its header is `error panic: <message>`.
Each later statement of the same database does not run, and its header is `error skipped after a panic`.
The next database starts as usual after the next empty line.
The panic message of Rust also goes to standard error.
A panic is never a pass in the comparison: it is a bug of the engine, also when SQLite gives an error for the same statement.

The program works in a stream. It writes the result of a statement before it reads the next line, and it holds one input line and the rows of one result in memory, not the whole input.
It writes a result row by row, so the text of a result is in memory one line at a time.

The exit code is 0 when each line was read, also when statements were errors or panics.
It is 1 when a line is not UTF-8 or the input cannot be read, with a message on standard error. The output then stops with no `end` line for the current database.
It is 3 when the output cannot be written, with a message on standard error. Code 1 is only for the input, and code 2 is only for the usage line.

An example input, where the fifth line is empty:

```
CREATE TABLE t(a INTEGER)
INSERT INTO t VALUES(1),(-2),(NULL)
SELECT a, CAST(a AS REAL) / 2 FROM t
SELECT b FROM t

SELECT a FROM t
```

Its exact output. Each of the three row lines has one tab between its two values:

```
ok 0
ok 0
ok 3
int 1	real 0.5
int -2	real -1.0
null	null
error no such column: b
end
error no such table: t
end
```

### Expressions

The engine runs `SELECT [ALL | DISTINCT] <item> {, <item>} [HAVING <expr>] [ORDER BY <term> {, <term>}] [LIMIT <limit>]` without `FROM`. Its result is one row, or no row when the `HAVING` or the `LIMIT` removes it. The sections "GROUP BY and HAVING", "ORDER BY" and "LIMIT and OFFSET" have the rules of these parts.
An item is an expression with an optional alias.

#### Operators and precedence

An expression can use integer literals, real literals of the form `<digits>.<digits>`, `NULL`, unary `+` and `-`, binary `+ - * / %`, the comparisons `= == <> != < <= > >=`, `IS NULL`, `IS NOT NULL`, `BETWEEN`, `NOT BETWEEN`, `IN` and `NOT IN` with a list or with a subquery, a subquery in parentheses as an operand, `EXISTS`, `NOT`, `AND`, `OR`, parentheses, `COALESCE`, `NULLIF`, `abs`, `changes()`, `COUNT`, `MIN`, `MAX`, `SUM`, `AVG`, `CAST(<expr> AS INTEGER)`, `CAST(<expr> AS REAL)` and `CASE`.
The precedence of the operators is the table in section 2 of https://www.sqlite.org/lang_expr.html, and operators of one row group from left to right.

#### Comparisons and logic

A comparison gives 1 or 0, and NULL when an operand is NULL.
`IS NULL` and `IS NOT NULL` give 1 or 0.
`NOT`, `AND` and `OR` follow the three-valued logic of SQLite: a value is true when it is not 0 and not NULL, `NULL AND 0` is 0, `NULL OR 1` is 1, and `NOT NULL` is NULL.
A `NOT` can be the operand of another operator, and it then takes the rest of the expression up to the next `AND` or `OR`: `- NOT 0 = 5` is `- (NOT (0 = 5))`, as in SQLite.
In an item and in an operand the engine computes both operands of `AND` and `OR`, as SQLite does, so an error of `abs`, of a text or of a subquery in either operand is an error for the statement: `1 OR abs(-9223372036854775807 - 1)` is an error there and here.
When one operand is 0 for `AND`, or true for `OR`, an integer overflow in the other operand is no error, because the result does not need it: `1 OR 9223372036854775807 + 1` is 1. An overflow that stops a `CASE` or a `COALESCE` in the other operand stays an error: the sections "CASE" and "Functions".
An `AND` with the integer literal 0 as an operand is 0, and its other operand is not computed, because SQLite's parser replaces it with 0: `abs(-9223372036854775807 - 1) AND 0` is 0.
SQLite's parser drops that operand, and the left operand of `IN ()`, before it reads the names, so a name that is not there in it is no error, as in SQLite: `SELECT 0 AND nosuch` is 0 and `SELECT nosuch IN ()` is 0. An aggregate function in it makes no aggregate query: `SELECT 0 AND COUNT(*) FROM t` gives a row for each row of `t`. Each other error in it, such as a wrong number of arguments, is still an error here. SQLite gives 0 for `SELECT 0 AND abs(1, 2)`.
In an `ORDER BY` and a `GROUP BY` such an `AND` is the number 0, so it is out of range, as in SQLite.
In a condition of a `CASE`, `AND` and `OR` compute their right operand only when the result depends on it: the section "CASE".
SQLite computes the terms of a `WHERE`, the operands of the `AND`s at the top, in an order that its planner picks.
For one table with no index and no `INTEGER PRIMARY KEY`, and a `WHERE` with no subquery and no column of the query around it, the engine follows that order, as measured on SQLite 3.46.1: each term with no column first, one time before the rows, and then the other terms in their order, each one a condition as in a `CASE`, up to the first that is false or NULL. So `SELECT a FROM t WHERE a <> 1 AND abs(-9223372036854775807 - (b = 10))` gives the row with `a = 2` when `t` has the rows `(1, 10)` and `(2, 20)`, as in SQLite, and `SELECT a FROM t WHERE a = 5 AND abs(-9223372036854775807 - 1)` is an error, as in SQLite, also when `t` has no row. A `DELETE` on such a table follows the same order.
On each other plan (a table with an index, two tables or more, an `UPDATE`, a `DELETE`, and an `UPDATE` with `FROM`) the terms with no column come one time before the rows too, in their order up to the first that is false, and then each row computes each operand of the other terms. So `SELECT a FROM t, u WHERE abs(-9223372036854775807 - 1)` and `UPDATE t SET a = 1 WHERE abs(-9223372036854775807 - 1)` are "integer overflow" here and in SQLite, also with an index and with no row, and `SELECT a FROM t, u WHERE 1 = 2 AND abs(-9223372036854775807 - 1)` gives no row.
A `SELECT` with a term `column = constant` at the top of its `WHERE` puts the constant in place of the column in the other terms, as SQLite does, with the type of the column: the last such term of a column gives it, and a `CAST` or a column as the constant gives none. A term with no column left is computed one time before the rows, so `SELECT a FROM t WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))` is "integer overflow" here and in SQLite, also when `t` has no row. A `DELETE` does not do that, as in SQLite.
In each other `WHERE` and in a `HAVING` the engine computes both operands of `AND` and `OR`, so it gives an error where SQLite can give rows. With a constant in place of a column, it also checks each term with that constant for an error, on each row.
`docs/sqlite-measurements.md` has the queries in the sections `where_terms` and `propagation`.

#### BETWEEN and IN

`x BETWEEN y AND z` is `x >= y AND x <= z`, from section 6 of https://www.sqlite.org/lang_expr.html, so it is 0 when `y` is larger than `z`, and a NULL operand gives NULL unless the other comparison is false.
`x NOT BETWEEN y AND z` is the `NOT` of that.
`x IN (<list>)` follows the matrix of section 8 of the same document: NULL when `x` is NULL, 1 when `x` is equal to an element, NULL when it is equal to none and the list has a NULL, and 0 in each other case.
`x NOT IN (<list>)` is the `NOT` of that.
With an empty list, `IN ()` is 0 and `NOT IN ()` is 1, also when `x` is NULL.
`BETWEEN` and `IN` are in the row of `=` in the precedence table, so `NOT x BETWEEN y AND z` is `NOT (x BETWEEN y AND z)` and `NOT x IN (1)` is `NOT (x IN (1))`.
The `AND` of a `BETWEEN` is not the logical `AND`: `1 BETWEEN 0 AND 2 AND 0` is `(1 BETWEEN 0 AND 2) AND 0`.
`BETWEEN` and `IN` compare an integer and a real number by their exact numbers, as `<` and `=` do.
`IN` with a table name or with a row value is an error. The section "Subqueries" has `IN` with a subquery.
An `IN` with all that is on its left is the left operand of an operator of a higher row after its list, as in SQLite: `1 IN (1) + 1` is `(1 IN (1)) + 1`, and `3 + 1 IN (4) * 2` is `((3 + 1) IN (4)) * 2`.
The engine computes each operand of `BETWEEN`, as SQLite does, but in a condition of a `CASE` and in the `WHERE` of the section "Comparisons and logic": `1 BETWEEN 2 AND abs(-9223372036854775807 - 1)` is an error.
When one of the two comparisons is 0, an integer overflow in the other bound is no error, because the result does not need it: `1 BETWEEN 2 AND 9223372036854775807 + 1` is 0, as in SQLite.
It computes the elements of the list of `IN` in order and stops at the first one that is equal to the left operand, as SQLite does: `1 IN (1, abs(-9223372036854775807 - 1))` is 1.
It computes each element, as SQLite does, when the list has three or more elements and no column, no subquery and no aggregate function: `1 IN (1, 2, abs(-9223372036854775807 - 1))` is an error.
It computes each element of an `IN` with a column on its left that is in a `WHERE` or a `HAVING` with only `AND` and `OR` above it, because SQLite does so when it reads that `IN` with an index. Where SQLite reads no index, that is an error here and rows there. A `WHERE` whose order of terms the engine follows (the section "Comparisons and logic") is not such a place: SQLite reads no index there, and the list stops at the first equal element.
A value that the engine does not compute, such as an integer overflow, is an error for the statement, with two exceptions where SQLite's result does not depend on that value: the left operand of an empty list, and the elements of a list before an element that is equal to the left operand.
So `9223372036854775807 + 1 IN ()` is 0 and `1 IN (9223372036854775807 + 1, 1)` is 1, and `1 IN (2, 9223372036854775807 + 1)` is an error.
An overflow that stops a `CASE` or a `COALESCE` in an element is not removed: the sections "CASE" and "Functions".
The rules for `BETWEEN` and `IN` are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections `Parser::between`, `Parser::in_list` and `Parser::equality`.

#### Operators that are errors

Each other operator is an error: `~`, `||`, the bit operators, `LIKE`, `GLOB`, `ISNULL`, `NOTNULL`, `NOT NULL` as a postfix, `IS DISTINCT FROM`, and `IS` or `IS NOT` with a right side that is not the literal `NULL`.
`1 IS NULL + 1` is also an error, because SQLite reads it as `1 IS (NULL + 1)`.

#### Arithmetic

The arithmetic follows SQLite.
Division truncates toward zero.
The result of `%` has the sign of the left operand.
Division or modulo by zero gives NULL.
Arithmetic with a NULL operand gives NULL.

#### Functions

`COALESCE` takes two or more arguments and returns the first one that is not NULL, or NULL when all are NULL.
`NULLIF` takes two arguments and returns NULL when they are equal, and the first argument in each other case.
`abs` takes one argument and returns its absolute value: an integer for an integer, a real number for a real number, and NULL for NULL.
`abs` of the integer -9223372036854775808 is the error `integer overflow`, as in SQLite, and no `IN` removes this error once it is computed: `1 IN (abs(-9223372036854775807 - 1), 1)` is an error, as in SQLite.
`abs` of the negative zero is the negative zero, as in SQLite, and `ALL` or `DISTINCT` in front of its argument has no effect.
`abs` is not an aggregate function: with `FROM` it gives one value for each row.
A `SELECT` without `FROM` has one row, so each aggregate function sees one value.
`COUNT(*)` returns 1.
`COUNT` with one argument returns 1 when the argument is not NULL, and 0 when it is NULL.
`MIN`, `MAX` and `SUM` take one argument and return it.
`AVG` takes one argument and returns it as a real number, or NULL when it is NULL.
The argument of an aggregate function can start with `ALL` or `DISTINCT`.
An aggregate function inside the argument of an aggregate function is an error.
`MIN` and `MAX` with two or more arguments are errors.
Function names are case-insensitive.
`COALESCE` computes its arguments in order and stops at the first one that is not NULL, as SQLite does: `COALESCE(1, abs(-9223372036854775807 - 1))` is 1. An argument with an error stops it too, with that error, and no `IN`, `AND` or `OR` around the `COALESCE` removes that error, because SQLite's value of that argument can be NULL: `1 IN (COALESCE(9223372036854775807 + 1, abs(-9223372036854775807 - 1)), 1)` is an error here and 1 in SQLite.
The engine computes each argument of each other function, so an error in an argument is an error for the statement.

#### Values and real numbers

A value of an expression is an integer, a real number or NULL. The section "Text values" has the rules for a text.
A real number comes from a real literal, from a column of a table, from `CAST(<expr> AS REAL)`, from `AVG` and from arithmetic with a real operand.
A real literal has the form `<digits>.<digits>`, such as `1.5`, and it gives the real number that SQLite gives: `SELECT 1.5 + 2` gives 3.5.
The forms `1.`, `.5`, `1e5` and `1.5e3` are errors. SQLite accepts them.
A real literal with more than 15 digits is an error: for some long literals SQLite gives another number than the nearest one, and the engine does not copy that. The count has the digits before the point with no zero in front, and each digit after the point.
`+`, `-`, `*` and `/` give a real number when one operand is real, and unary `-` keeps a real number real.
`%` casts both operands to INTEGER, and with a real operand its result is a real number.
A real number divided by zero gives NULL, and so does `%` when the right operand is 0 after the cast.
An integer and a real number compare by their exact numbers: `CAST(9223372036854775807 AS REAL) = 9223372036854775807` is 0.
A real number is true when it is not zero.
A real result that is not a finite number is an error. SQLite keeps an infinity.
Integer overflow is an error too. SQLite changes to a real number there.
`lekha::real_text` gives the text of a real number as SQLite's `CAST(<real> AS TEXT)` gives it, for example `1.0`, `3.5` and `9.22337203685478e+18`.
The server and the browser page print a real number with it.
The rules for real numbers are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries, in the sections of the items of `src/select/value.rs`, `src/select.rs` and `src/lib.rs`.

#### CAST

`CAST(<expr> AS INTEGER)` returns an integer without change.
It truncates a real number toward zero, and a real number outside the range of an integer gives the nearest limit of the range.
`CAST(<expr> AS REAL)` returns the value as a real number.
A `CAST` of NULL gives NULL.
`CAST`, `AS`, `INTEGER` and `REAL` are case-insensitive.
A `CAST` to each other type is an error, and so is a `CAST` with no type.

#### CASE

`CASE WHEN <cond> THEN <result> {WHEN <cond> THEN <result>} [ELSE <result>] END` gives the result of the first `WHEN` whose condition is true, which means not 0 and not NULL.
`CASE <base> WHEN <value> THEN <result> {WHEN <value> THEN <result>} [ELSE <result>] END` gives the result of the first `WHEN` whose value equals the base, and a NULL base or a NULL value never matches.
With no match, a `CASE` gives the `ELSE` result, or NULL when there is no `ELSE`.
The rules are from section 7 of https://www.sqlite.org/lang_expr.html.
The keywords of a `CASE` are case-insensitive.
A `CASE` with no `WHEN`, a `WHEN` with no `THEN` and a missing `END` are errors.
A `CASE` computes the base, then the conditions in order up to the first one that matches, and then only the result of that branch, or the `ELSE`, as SQLite does. So an error in a part that is not computed is no error: `CASE WHEN 1 THEN 1 ELSE abs(-9223372036854775807 - 1) END` is 1, and a subquery in such a part does not run and adds nothing to the count of `Database::set_row_combination_limit`.
A condition whose decision needs a value with an error, also an integer overflow, is an error for the statement. SQLite gives 1 for `CASE WHEN 9223372036854775807 + 1 THEN 1 ELSE 2 END`.
An integer overflow in an operand of `AND`, `OR` or `BETWEEN` in a condition is no error when the next operand decides, as in SQLite: `CASE WHEN 9223372036854775807 + 1 > 0 AND 1 = 2 THEN 1 ELSE 2 END` is 2.
No `IN`, `AND` or `OR` around the `CASE` removes the error of its base or of a condition, because SQLite's value of that part picks the branch, and the branch can be an error in SQLite: `1 OR CASE WHEN 9223372036854775807 + 1 > 0 THEN abs(-9223372036854775807 - 1) END` is an error, as in SQLite, and `1 IN (CASE WHEN 9223372036854775807 + 1 THEN 1 END, 1)` is an error here and 1 in SQLite.
In a condition of a `CASE` without a base, `AND`, `OR` and `BETWEEN` compute their right part only when the result depends on it, and `NOT` takes the condition under it with the opposite rule for NULL, as SQLite does: `CASE WHEN 1 OR abs(-9223372036854775807 - 1) THEN 1 END` and `CASE WHEN 1 BETWEEN 2 AND abs(-9223372036854775807 - 1) THEN 1 ELSE 2 END` are 1 and 2.
A name that is not there is an error also in a part that is not computed, as in SQLite, but in an operand of an `AND` with the integer literal 0 and in the left operand of `IN ()`: the section "Comparisons and logic".
The rules are measured on SQLite 3.46.1, and `docs/sqlite-measurements.md` has the queries in the section `Parser::case`.

#### Errors and limits

The engine returns an error for each other statement, expression or function, for a wrong number of arguments and for integer overflow.
A SQLite keyword is not accepted as an alias.
An expression that is nested more than 100 levels deep is an error.
This is the engine's own limit on parentheses, unary operators, `CASE`, `CAST`, function calls and subqueries inside each other.
SQLite accepts deeper nesting: 1001 pairs of parentheses and 999 unary minus signs work there.
Three limits are from https://www.sqlite.org/limits.html.
A `SELECT` has 2000 result columns at most.
A function call has 1000 arguments at most, the default since SQLite 3.48.0.
The expression tree has a height of 1000 at most.
An integer literal, a real literal, `NULL` and `COUNT(*)` have height 1, parentheses add nothing, and each operator, `CAST`, `CASE` and function call has the height of its highest part plus 1.
So a sum of 1000 terms works and a sum of 1001 terms is an error.
`BETWEEN` and `IN` differ, as measured on SQLite 3.46.1: `x BETWEEN y AND z` has the height of `x` plus 1, `IN` with one element that has no aggregate function counts that element with one level more, each `NOT` form is one level more, and `IN ()` and `NOT IN ()` have height 1.
An `AND` with the integer literal 0 as an operand has height 1, because SQLite's parser replaces it with the literal 0.
A subquery as an operand, an `EXISTS` and an `IN` with a subquery are one level above the highest expression of the subquery. SQLite also adds the height of each expression of a subquery to the height of the expression around the subquery, and that sum is 1000 at most: `(SELECT 1)` with 997 operators around it works, and with 998 it is an error. The engine follows both rules.

### Rules and checks

`AGENTS.md` has the rules for the agents, and each rule says which check enforces it.
`tests/slt/FORMAT.wiki` is the format document of sqllogictest, copied without change from the same source as the test file.
`tests/slt/SHA256SUMS` has the checksum of each test file.
`ci/guard.sh` runs in CI before the build and checks the test data, the dependencies, and that a pull request does not change the engine and its measure in one change.
The measure includes `yantra/`.
`ci/compare/` runs generated SQL on the engine and on real SQLite, and counts each difference.
`docs/compare.md` has the details.
`tests/compare/baseline.txt` holds its exact `agree` and `wrong` numbers for each group.
The measure includes `ci/compare/` and `tests/compare/`.
`tests/compare/baseline.txt` and `tests/slt/fullsuite.txt` are exceptions, like `tests/slt/baseline.txt`, so an engine pull request can raise them.

### The runner

`yantra/` holds the runner of the factory.
A person puts the label `agent-go` on a ticket.
The runner starts one coding agent on the ticket, checks the result with its own commands, opens the pull request, waits for the Qodo review, and gives the findings back to the agent 2 times at most.
Then it stops with the label `ready-for-human` or `needs-human`.
A person merges.
`yantra/README.md` has the flow, the labels, the logs, and what the agent can and cannot do.

### The server

`server/` holds `lekha-server`, a small HTTP server that runs one SQL script per request on the engine, on a new database.
A script is one statement, or more with a `;` between them, and the answer is the rows of the last statement.
The server keeps nothing after a request.
`GET /` of the server is a home page where a visitor types a script and sees the answer of that server, with the time of the engine and of the whole request.
Each answer of `POST /query` has the header `Server-Timing`. The section "The page and the server" says what it holds.
`server/README.md` has the routes, the page, the three limits of a script (row combinations, result rows and work), the other limits and how to run it.

### The live page

`site/` holds the live page.
The section "How the score grew" shows the score after each merged pull request, and the pull requests of each day of the hackathon.
`site/README.md` has the two files that it reads, and the script that makes one of them.
The box holds a script: one statement, or more with a `;` between them. On load, it holds a script with a table, `GROUP BY`, `ORDER BY` and `LIMIT`, and the page runs it.
The list "Examples that work" has 10 examples, each with a short name: tables, `WHERE`, `GROUP BY`, `ORDER BY`, `LIMIT`, `CROSS JOIN`, a subquery, `CASE`, the rules of NULL and of division, and `ROLLBACK`.
The list "Not built yet" has three scripts that give an error today. A result says how many rows it has.
The button "Run" runs the script in the engine in the browser, on a new database.
The button "Ask the Pi" sends the script with `POST` to `https://lekha.bettersandeep.com/query`, where `lekha-server` runs on a Raspberry Pi 5 with 8 GB in the project owner's home.
The two have the same limits, `lekha::PUBLIC_LIMITS`: 100,000 row combinations, 1,000 rows and 1,000,000 work units for one run, and nothing is kept after a run.
The result then says that the answer came from the Raspberry Pi, the time of the engine from the header `Server-Timing`, and how many milliseconds the whole request took. Without the header, it says only the time of the whole request.
After "Run", the result has the time of the engine in the browser in the same form.
The score line leads with SQLite's whole test suite, from `tests/slt/fullsuite.txt`, and then gives the test files of this repo. It calls them records, and says what a record is. The whole suite links to the history of `tests/slt/fullsuite.txt`, which the runner measured, and the test files of this repo link to the commit of the build of the page.
When the Pi gives no answer in 5 seconds, a status that is not 200, or text that is not the JSON of `server/README.md`, the page says that the Pi did not answer.
A link with `?q=<sql>` runs in the browser only.
The address is the constant `PI_URL` in `site/site.js`.
