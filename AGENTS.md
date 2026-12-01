# AGENTS.md

Rules for the coding agents and the people who work in this repo.
Qodo reads this file as review context.

## What this repo is

lekha is a small SQL database that gives the same answers as SQLite.
AI coding agents write it.
SQLite's public sqllogictest files score it: `tests/slt.rs` runs them and prints one line per file, `slt: <file> <passed>/<applicable>`.

## Setup

- Rust 1.96.1. `rust-toolchain.toml` pins it.
- No other tool and no dependency.
- Build: `cargo build`

## Verify

Run these before each commit.
CI runs the same commands.

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --nocapture
```

To see the first 20 failing test records with the SQL, the expected result and the result or error:

```
SLT_FAILURES=20 cargo test --test slt -- --nocapture
```

To run the harness on SQLite's whole sqllogictest suite, with the 618 files of `tests/slt/FULLSUITE.SHA256` in a folder outside the repo.
`yantra/README.md`, section "The whole suite", has the commands that make that folder:

```
SLT_DIR=<folder> SLT_BASELINE=tests/slt/fullsuite.txt cargo test --release --test slt -- --exact slt --nocapture
```

To run without a local Rust install (no network, read-only source), build the image one time and use it:

```
docker build -t yantra-rust:1.96.1 -f yantra/rust.Dockerfile yantra
docker run --rm --network none -v "$PWD":/src:ro yantra-rust:1.96.1 sh -c 'cp -r /src /tmp/w && cd /tmp/w && cargo test --locked --offline -- --nocapture'
```

The plain image `rust:1.96.1` does not work for this: it has no rustfmt and no clippy, which `rust-toolchain.toml` asks for, and it cannot download them with no network.

## Rules

### 1. An error is an answer. A guess is not.

- Scope: `src/**`.
- Rule: when the engine does not support an input, it returns an error. It never returns a value that it did not compute by SQLite's rules. Do not add a default branch that returns something plausible.
- Reason: the score counts a wrong value and an error in the same way, as one failed record. They are not the same. An error tells the next ticket what to build. A wrong value can pass by luck on one record and then hide. After the first capability (pull request #4), 5,435 records failed, and each one was an error for a feature that was not there. That list became the backlog.
- Check: none that is automatic. The review and the hidden test file are the checks.

### 2. The engine does not contain SQLite

- Scope: `Cargo.toml`, `Cargo.lock`, `src/**`.
- Rule: no dependency, no `unsafe`, and no call to an external program or library.
- Reason: the fastest way to pass each test is to link SQLite and hand it the query. That gives a full score and builds nothing.
- Check: `ci/guard.sh` fails when `Cargo.lock` has more than one package, and the cargo commands in CI use `--locked`, so a dependency that is only in `Cargo.toml` stops the build. The crate forbids `unsafe` code.

### 3. The test data is not yours to change

- Scope: `tests/slt/**/*.test`, `tests/slt/SHA256SUMS`, `tests/slt/FULLSUITE.SHA256`, `tests/slt.rs`, `ci/`, `ci/compare/`, `tests/compare/` but not its baseline, `.github/`, `yantra/`, `.claude/skills/unseen-check/`.
- Rule: a ticket for the engine does not edit a test file, the checksum file or the harness. If the harness is wrong, that is a separate ticket.
- Reason: the score is the one number that this project trusts. A change that raises the score by a change to the thing that measures it is worse than no change.
- Check: `ci/guard.sh` compares the list of test files with the list in `tests/slt/SHA256SUMS`, path by path, and each file with its checksum. In a pull request it also fails when one change touches the code (`src/`, `Cargo.toml`, `Cargo.lock`, `server/`, `site/`) and the things that measure it (`tests/slt/` but not the baseline and not `tests/slt/fullsuite.txt`, `tests/slt.rs`, `tests/compare/` but not the baseline, `.github/`, `ci/` with `ci/compare/`, `yantra/`, `.claude/skills/unseen-check/`). A pull request that changes only the measuring side is not stopped by a check. A person reads those.

### 4. The baseline is the measured number

- Scope: `tests/slt/baseline.txt`, `tests/slt/fullsuite.txt`, `tests/compare/baseline.txt`.
- Rule: write the exact number that the test prints, the exact count of each file of the whole suite that `yt fullsuite` prints, and the exact `agree` and `wrong` numbers that `ci/compare/compare.py` prints. The number goes up or stays the same. The guard fails a pull request that lowers it.
- Reason: the number in the repo is always the true score, so nobody has to run the tests to know it.
- Check: the test fails when the measured count is not equal to the baseline. `compare.py --check` fails when a measured `agree` or `wrong` number is not equal to `tests/compare/baseline.txt`. With `SLT_DIR`, the test fails when a count is not equal to `tests/slt/fullsuite.txt`. "It does not go down": the runner fails a run when the score goes down, when a count of the whole suite goes down, or when an `agree` number goes down or a `wrong` number goes up, against the base branch. The guard (check 4 of `ci/guard.sh`, in `ci/guard.py`) checks each pull request, also one that a person makes: it compares each count of `tests/slt/baseline.txt`, `tests/compare/baseline.txt` and `tests/slt/fullsuite.txt` between the base branch, at the merge base of the head, and the head, and fails when a count of passed or agreeing records is lower, when a count of `wrong` is higher, or when a file or a line of the base is missing in the head. Its message names the file, the line and both numbers. `tests/compare/baseline.txt` has no `crash` column, so the guard has no `crash` count to compare.

### 5. Take SQLite's behaviour from a source, not from memory

- Scope: `tests/slt.rs`, and each place in `src/**` that copies a rule of SQLite.
- Rule: for the test file format, read `tests/slt/FORMAT.wiki`. For SQL behaviour, name the SQLite document or the test record that shows it, in a code comment or in the pull request. A measurement of SQLite, which is a query and what SQLite gave for it, goes into `docs/sqlite-measurements.md`, in the section with the name of the item of the code. The code has a short comment that names the section: 6 lines at most above an item, and 10 lines at most for the module comment at the top of a file.
- Reason: pull request #3. The harness was written from a description of the format that came from memory. Qodo found three places where it differed from the format document, and all three were real.
- Check: none that is automatic. The review is the check.

### 6. A check does not come from the change that it checks

- Scope: `ci/guard.sh`, `.github/workflows/ci.yml`, `yantra/runner.py`, and each new check.
- Rule: a check runs from the base branch, or from a place outside the tree of the change. The change cannot edit, replace or redirect it. When you add a check, say in a comment where its code comes from at run time.
- Reason: four findings of Qodo in three pull requests are this one mistake. In #7 a pull request could change a test file and its checksum together. In #17 the runner ran the guard from the agent's copy, and the agent could reach the git config that the runner's push reads. In #22 a relative path let the agent put its own script where the runner's command was expected.
- Check: the runner takes `ci/guard.sh` from `origin/main`, and the one command of the agent is a file outside its clone. The workflow `guard.yml` runs on `pull_request_target`, so GitHub takes it from the base branch and a pull request cannot change or remove it. It runs the guard of the base branch on the files of the pull request. The guard takes `ci/guard.py` from the base branch with `git show`, writes it outside the checkout and runs it with `python3 -I`, so the file of the pull request never runs. The runner imports `ci/guard.py` from its own checkout. The guard step in `ci.yml` is a fast signal only, because that file comes from the pull request. So it gets no token, and with `GUARD_SKIP_TICKET=1` it reads no ticket. A pull request that changes only the workflow can still weaken a check, for example with `continue-on-error`. No check stops that today. A person reads each change to `.github/`. Not covered: a red guard blocks a merge only when the person or the runner reads the checks. The runner needs each check to be green.

### 7. A test of the base changes only when the ticket names it

- Scope: test code. Test code is each Rust file named `tests.rs` or under a `tests/` folder, each `#[cfg(test)]` module, and each Python file `test_*.py`. A file that its parent declares with `#[cfg(test)] mod <name>;` is a `#[cfg(test)]` module, for example `src/select/tables/insert_tests.rs`.
- Rule: a function in test code that exists in the base (a test or a helper) changes when its text in the head differs from its text in the base, or when it is gone. A changed line of test code outside a function is named by the path of its file. Each changed function and each such file must be named on the line `Tests that may change:` of the ticket. New functions need no name.
- The line: one line of the ticket, `Tests that may change: `, then the names, each in backticks, with commas between them. A function has its full name, `TicketTest.test_good_body` or `tests::parses`, or the last part of it, `test_good_body`. A file has its path. `python3 yantra/runner.py check-ticket <n>` checks the form of the line.
- The text of a function runs from the comment lines directly above it, over its attributes or decorators, to its last line. So a new `#[ignore]` or `@unittest.skip` changes the test. Blank lines do not count. In Python, a new function with the name of a function of the base, after it in the same class or module, changes the function of the base, because it replaces it at run time. The lines of a class, `mod`, `impl` or `trait` that the base does not have are new code, like a new function. A `#[cfg(test)] mod <name>;` of the base that is gone or changed is a changed line of test code of its parent file, because without it the tests of the declared file stop running.
- Reason: the rule "the body of an existing test does not change" was broken in #190, #195, #197, #208 and #214, and each merge accepted it afterwards. #197 removed an assertion and added nothing in its place.
- Check: the runner checks the work before each commit and stops at `needs-human` with the list of names. The guard (check 4 of `ci/guard.sh`) checks each pull request with the ticket of `Closes #<n>` in its body. A pull request that changes test code and has no `Closes #<n>`, or more than one, fails the guard. The guard reads the ticket only when its author is the owner, a member or a collaborator of the repo. For a ticket that changes `yantra/`, the runner also runs the Python tests of `yantra/` of `origin/main` against the `yantra/` of the candidate: a test of `origin/main` that fails must be named on the line, or the run stops at `needs-human`.
- Not covered: the author of the ticket can edit its body after the run. A `#[cfg(test)]` function that is not in a `#[cfg(test)]` module is not test code. The tests of `origin/main` import the `runner.py` of the candidate, so a candidate that changes `unittest` itself at import can hide a failure. A person reads each change to `yantra/`.

## Quality gate

The yantra runner enforces this gate on each ticket, in this order.
A person merges.
The runner never merges.

1. Local review: before each commit, Qodo reviews the work that is not committed yet (`qodo review`). A finding at the threshold goes back to the agent 1 time in a run, and that uses a fix round of step 9. The runner commits when no such finding is open. When one is open and the agent disputes it, or no fix round is left for it, the work goes to a person on a pull request (see "A disputed finding" below). If the review cannot run, there is no commit. Qodo reviews a snapshot of the work in a copy that the agent cannot write to, and the runner makes the commit from that same snapshot.
2. Scope: each changed path of the commit is inside the `Scope:` line of the ticket.
3. Guard: `ci/guard.sh` from the base branch passes.
4. Build, lint and tests: `cargo fmt --check`, `cargo clippy` with warnings as errors, and `cargo test` pass.
5. Score: the test prints the exact number that is in `tests/slt/baseline.txt`, and the number does not go down.
6. Comparison: the Rust image builds `target/release/lekha`, and `ci/compare/compare.py` of the base branch compares it with SQLite, with `--check tests/compare/baseline.txt --show 20`. It exits with 0, and for each group `agree` is not lower and `wrong` is not higher than in `tests/compare/baseline.txt` of the base branch.
7. Full suite: the harness of the change runs on 618 of the 622 files of SQLite's whole sqllogictest suite, which the runner keeps outside each clone and checks against `tests/slt/FULLSUITE.SHA256` of the base branch. Each count is equal to `tests/slt/fullsuite.txt` of the change and not lower than in `tests/slt/fullsuite.txt` of the base branch.
8. Review: the Qodo review of the head commit is complete. The runner reads Qodo's review record, not the text of its comment.
9. Findings: each open `action_required` and `remediation_recommended` finding is fixed. There are at most 2 fix rounds for one ticket: failed checks, findings of the local review and findings of the pull request review use the same 2 rounds. So the agent starts at most 3 times. Each commit is a commit by the runner.
10. Open `informational` findings and `dismissed` findings are listed for the person. The runner does not fix them.

A finding is open when its status is `pending`, `partial_implementation`, `not_implemented` or `focus_areas_edited`.
A status, a level or a record shape that the runner does not know is never read as clean.
When Qodo skips a head commit that it judges trivial, the gate passes only after an earlier full review of the same pull request.

### A disputed finding

The agent can judge a finding of the local review (step 1) wrong.
Then it changes no file in its fix round, and its report has one line for each open finding at the threshold: `Finding <n>: not fixed, because <reason>`.
`<n>` is the number of the finding in the file that the agent got.
That is a dispute. The decision on it is the decision of a person, and the work must reach that person.

- The runner runs steps 2 to 7 on the work: scope, guard, build, score, comparison and full suite.
- When they pass, the runner makes the commit from the snapshot that Qodo reviewed, pushes the branch, and opens the pull request, or updates it when it exists.
- The body of the pull request and the comment on the ticket name each disputed finding: its title, its level, and the reason of the agent, word for word from the report.
- The runner waits for step 8, the Qodo review of the pull request, and puts its result in the comment. It starts no fix round after a dispute.
- The end state is `needs-human`, never `ready-for-human`. The disputed findings are still open.
- When a check of steps 2 to 7 fails or cannot run, or the report has no reason for one of the open findings, the run ends `needs-human` with no commit and no push. The work stays in the clone of the run directory.
- A finding of the local review that is still open after its fix round goes the same way, with no dispute: the checks, the commit, the pull request, the wait for step 8, and the end state `needs-human`. The body of the pull request and the comment list each open finding, and say that no fix round was left for them.
- Only a fix round for the local review can be a dispute. A round with no change after a failed check, or after the review of the pull request, ends `needs-human` as before.

The end states:

- `ready-for-human`: each step passed, and CI is green on the head commit.
- NOT DONE, `needs-human`: a finding at the threshold is still open after the rounds, a finding of the local review is disputed, a check could not run, the review does not cover the head, or a round changed nothing.

The label `Qodo approved` on a pull request is not a step of this gate.
A workflow in the Qodo portal sets it when a review ends with no finding at Medium or higher.
An approval guard in the portal stops the label for each pull request that changes a file in `yantra/`.
The label does not replace `ready-for-human`, CI or the person who merges.
`yantra/README.md`, section "Labels", has the details.

`python3 yantra/runner.py audit` lists the findings that Qodo recorded after a merge. Qodo files them as closed, but no pull request fixed them.

## Pull requests

- One ticket per pull request. The description starts with `Closes #<issue>` and lists the acceptance criteria of the ticket.
- A fix for a review finding is a separate commit, with a test that fails on the commit before it.
- A person merges a pull request when CI is green and the quality gate passed.
