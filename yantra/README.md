# yantra

"Yantra" is Sanskrit for a machine.
It is the name of the factory around lekha.
This folder holds its runner.

The runner takes one ticket from a label to a reviewed pull request without a person.
A label on a GitHub issue starts one headless coding agent.
The agent changes files.
The runner commits them, checks the result with its own commands, opens the pull request, waits for the Qodo review, and gives the findings back to the agent.
Then it stops with a label for a person.
A person merges.
The runner never merges.

## Files

- `runner.py`: the runner.
  Python 3, standard library only.
- `brief.md`: the standing brief that each coding agent gets, before the ticket.
- `test_runner.py` and `testdata/`: the tests.
  `testdata/` holds real review records of Qodo.
- `test_guard.py`: the tests of `ci/guard.py`, of check 4 of `ci/guard.sh`, and of the checks of the runner that use them.
  They are here, and not in `ci/`, so that `yt check`, the runner and CI run them with the tests of the runner.
- `com.yantra.tick.plist`, `install.sh`, `uninstall.sh`: the launchd user agent that starts the runner on a Mac.

## Before the first ticket

A new person needs these things one time. The order is the order of the work.

1. A Mac or a Linux machine with Docker, git and Python 3.
   The runner uses only the standard library of Python.
   `install.sh` and the launchd agent are for a Mac. On Linux, start `python3 yantra/runner.py tick` from cron or from a systemd timer.
2. Your own repository. `REPO` at the top of `yantra/runner.py` is `bettersandeep/lekha`.
   In a fork, change that line to your repository first. If you do not, the runner reads the tickets of the original and cannot push.
3. The GitHub command line `gh`, from https://cli.github.com, and `gh auth login` with an account that can push branches, open pull requests and edit issues in the repository.
   `runner.py run` stops when `gh auth status` fails. `runner.py check-ticket` needs a working `gh` too: it fails when `gh issue view` fails.
4. Claude Code, the command line `claude`, from https://claude.com/claude-code, with a login.
   The runner starts it headless, one time for each round of a ticket.
5. A Qodo account, from https://www.qodo.ai, with these three parts:
   - The Qodo GitHub App on the repository, so that Qodo reviews each pull request.
   - The command line `qodo` with a login. The runner stops when `qodo read whoami --json` fails. It uses `qodo review` for the review before the commit, and `qodo read pr-review-session findings` to read the review of a pull request.
   - Optional: in the Qodo portal, page "Workflows", one workflow that adds the label `Qodo approved` when a review has no finding at Medium or higher, and one approval guard for the path `yantra/**`. The runner does not need them. They are the second gate of this repo: a clean pull request gets the label, and a change to the runner never gets it.
6. The Docker images of the section "Images" below.
7. The 618 test files of the section "The whole suite" below, in the state directory.
8. In the settings of the repository on GitHub:
   - Branch protection for `main`: a pull request is necessary, the status checks `test` and `guard` are required, administrators are included, and no force push.
   - Pages with the source "GitHub Actions", for the live page. `site/README.md` has the details.
   - One label by hand: `ticket`, with `gh label create ticket`. Each issue that the runner can take has it. The runner makes `agent-go`, `agent-working`, `ready-for-human` and `needs-human` when they are missing.
9. One ticket, as the section "A ticket" says. Check it with `python3 yantra/runner.py check-ticket <number>`, then put the label `agent-go` on it.

These steps have no script: the accounts and logins of steps 3 to 5, the portal setup of step 5, and the settings of step 8.

## A ticket

A ticket is an open GitHub issue with the label `ticket`.
Its body has these two parts, outside of a code block:

```
Acceptance criteria:
- The first criterion.
- The second criterion.

Scope: `src/`, `README.md`.
```

A scope path that ends with `/` covers everything below it.
Each other scope path is one file.
There are no globs.

A ticket can have one more line, outside of a code block, for the tests of the base that it may change (rule 7 of `AGENTS.md`):

```
Tests that may change: `TicketTest.test_good_body`, `parses`, `yantra/test_runner.py`.
```

Each name is in backticks, with commas between them.
A function has its full name, `TicketTest.test_good_body` or `tests::parses`, or the last part of it.
A file has its path: that covers the lines of the file outside a function.
`check-ticket` fails when the line is there and its form is not this one, or when there are two such lines.
Its JSON has the names as `tests_that_may_change`.

`python3 yantra/runner.py check-ticket <N>` reads a ticket and prints the result as JSON.
It changes nothing.

## The flow

`python3 yantra/runner.py run <N>` does these steps for issue `<N>`.

1. It checks that `gh` and `qodo` are logged in, that Docker runs, that the Docker images of the checks are on the machine, and that `claude` is on the PATH.
   If not, it exits with code 2 and writes nothing to GitHub.
   For a tick, the issue keeps `agent-go`.
2. It reads the issue.
   It puts the label `agent-working` on the issue, and then takes `agent-go` off.
   Then it validates the ticket.
3. It makes a new clone in the run directory and a branch from `origin/main`.
   The branch name is the first four words of the ticket title and the ticket number, for example `case-expressions-in-select-24`.
   If the remote branch is there already, it stops.
   It copies `ci/guard.sh` and the folder `ci/compare/` of `origin/main` into the run directory, and writes the command `yt` there.
   It reads `tests/compare/baseline.txt` of `origin/main` for the check `compare with SQLite`.
   It reads `tests/slt/FULLSUITE.SHA256` and `tests/slt/fullsuite.txt` of `origin/main` for the check `full suite`, and checks the files of the whole suite in the state directory.
4. It records the old score from `tests/slt/baseline.txt`.
5. It starts one agent in the clone with `claude -p`.
   The prompt is `yantra/brief.md` from the clone, the paths of the run, and the ticket.
   The time limit is 75 minutes.
6. It runs the local review: `qodo review` on the changes of the agent that are not committed yet.
   If the agent changed no file, the run needs a human, and there is no review.
   The one exception is a dispute: see "A disputed finding" below.
   The section "The local review" below has the rules.
   When that review has no open finding at the threshold, it commits the changes of the agent as one commit.
   Before the commit it runs the check of test code: see "The check of test code" below.
   Then it removes each file that git ignores, so the checks see the commit and nothing more.
7. It runs its own checks.
   Each changed path is inside the scope.
   The guard of `origin/main` passes. The section "The guard" below has its checks.
   The five build checks pass in Docker with no network.
   The section "The build checks" below lists them.
   For a change to `yantra/`, the tests of `yantra/` of `origin/main` run on the `yantra/` of the candidate: see "The tests of yantra/ of origin/main" below.
   The score is not lower than the old score.
   Then the check `compare with SQLite` runs in two containers: the Rust container builds lekha, and the Python container runs `ci/compare/compare.py` of `origin/main` on it.
   The section "The comparison with SQLite" below has the rules.
   Then the check `full suite` runs the harness of the clone on SQLite's whole sqllogictest suite.
   The section "The whole suite" below has the rules.
8. If a check fails, it starts the agent again with the name of the check, and with the output of the check in a file.
   When more than one build check fails, the agent gets each name and each output in that one round.
   Then steps 6 and 7 run again.
9. It pushes the branch and opens the pull request.
   The body has `Closes #<N>`, the criteria as a task list that is not ticked, the score, the line of the comparison with SQLite, and the report of the agent as plain text.
10. It waits for CI and for the Qodo review of the head commit.
    It reads Qodo's review record with `qodo read pr-review-session findings`.
    The review is in when the record has the status `completed` for the full SHA of the head commit.
    The time limit is 20 minutes.
    If Qodo's newest comment says that something went wrong, the runner comments `/agentic_review` one time and waits again.
11. If the record has an open finding at the threshold, it writes those findings to a file and starts the agent again.
    Then steps 6, 7, 9 and 10 run again.
12. It stops: it comments on the issue, sets the end label, and then removes `agent-working`.

The runner has 2 fix attempts for one ticket.
A failed check, a local review with findings and a pull request review with findings each use one.
The local review gets 1 of them at most in a run: when it still has an open finding after that round, the run ends `needs-human`.
So one ticket gets 3 agent starts at most, and the pull request gets 3 commits at most.
The commit of the first start has the message `Ticket #<N>: <title>`.
Each later one has `Ticket #<N>: fixes after checks or review, round <k>`.

The runner fails closed.
When a step cannot read or understand its input, the run stops as "needs a human" with the reason.
"Could not check" is never "passed".

## The build checks

`yt check` of the agent and the runner's own check before the push run the same list, in this order.
The list is `CHECKS` in `runner.py`.

| Name of the check | Container | What it runs |
|---|---|---|
| `build of the engine crate` | Rust, `yantra-rust:1.96.1` | `cargo fmt --check`, `cargo clippy --locked --offline --all-targets -- -D warnings`, `cargo test --locked --offline -- --nocapture` |
| `build of the crate server/` | the same Rust container | The same three commands, each with `--manifest-path server/Cargo.toml`. The test command has no `-- --nocapture`. |
| `build of the crate site/wasm/` | the same Rust container | The same three commands, each with `--manifest-path site/wasm/Cargo.toml`. The test command has no `-- --nocapture`. |
| `tests of the site (Python tests of site/)` | Python, `python:3.13-slim` | `python3 -m unittest discover -s site -p 'test_*.py'` |
| `tests of the runner (Python tests of yantra/)` | the same Python container | `python3 -m unittest discover -s yantra -p 'test_*.py'`, the command of CI |

- There are two containers: one Rust container for the three crates, and one Python container for the tests of the site and the tests of the runner.
  Each has `--network none --pull never` and the clone mounted read-only.
  It copies the clone to `/tmp/w` first and works there.
- No failure stops the list.
  The Rust container runs each crate also after a crate that failed, and the Python container runs also after a failure in the Rust container.
  In the Python container, the tests of the runner run also after a failure of the tests of the site, and a failure of the tests of the runner does not change the result of the tests of the site.
  So one fix round gets each check that failed.
  In one crate, format, clippy and the tests still stop at the first of them that fails.
- The exit code of the Rust container says which crates failed: 1 for the engine crate, plus 2 for `server/`, plus 4 for `site/wasm/`.
  The script of the runner sets it, so text that the code of the candidate prints cannot change the name.
  An exit code that is not 1 to 7 names no crate, for example 64 when the copy failed, or the time limit.
  Then the name of the failure is `build of the Rust crates`.
- The exit code of the Python container says which of its checks failed, in the same way: 1 for the tests of the site, plus 2 for the tests of the runner.
  An exit code that is not 1 to 3 names no check.
  Then the name of the failure is `tests in the Python container`.
- In the output of a container, a line `yantra check: start: <name>` on stdout starts each check.
  stderr of the commands goes to stdout, so the output of a check is below its line.
- The Python image has no `git`.
  A test of the runner that needs the real `git` has the mark `needs_git` in `yantra/test_runner.py`.
  Such a test is skipped in the Python container, and the output of the tests gives the reason: there is no `git` there, and CI runs the test.
  The command has no `-v`, and then unittest prints only `s` for a skip. So the mark prints the line itself, on stderr: `skipped: <test>: <reason>`.
  Today that is one test, `test_the_commit_is_the_tree_that_qodo_saw`.
  CI has `git` and runs it. The mark looks only for `git`, in each place: with no `git` the test is skipped with that line, also in CI, and it never fails for that.
  No test is removed.
- The tests of the runner test the `runner.py` of the clone, the file of the candidate.
  The runner that runs the checks is the file in its own checkout, and a ticket cannot change that one.
  So a change to `runner.py` or to the list `CHECKS` is in the checks only after its merge, when the checkout of the runner has it.
- In the runner, the name of a failed check is the name in the table.
  When more than one failed, the names have `; ` between them.
  The prompt of the fix round has the names, and the first line of the file with the output has them too: ``Failed: `<name>`, `<name>`. Each check ran.``
- In `yt check`, stderr has one line `yt check: FAILED: <name> (exit code <n> of its container)` for each check that failed.
  Its exit code is then 1.
- Exit code 125 is from Docker itself, for example for an image that is not there.
  Then the run needs a human, and `yt check` says that Docker could not start the check.
  No script of a container passes the exit code of a test on: the Python container exits with 0, with 1 to 3 for the checks that failed, or with 64 when the copy failed.
  So a test that exits with 125 is a failed test.
  When Docker cannot start the Python container, the name in the message is `tests in the Python container`.
- The time limit of 30 minutes is for one container, so the three crates share it, and the two Python checks share it.
- The score comes from the `slt:` lines of the engine crate only: the stdout of the Rust container above the line `yantra check: start: build of the crate server/`.
  A `slt:` line that a later crate prints does not count.
  That line must be in the output exactly one time.
  The tests of the engine crate print to the same stdout, so a second such line is from the code of the candidate, and the check `score` fails.
  The runner compares the score after the five checks passed.
- The commands are in `runner.py` of the checkout of the runner and in `bin/yt` of the run directory, so a candidate cannot change them.
  Neither is in the clone.

### The guard

`ci/guard.sh` runs in CI (`guard.yml` and `ci.yml`) and in the runner, before the build checks.
The runner and `guard.yml` run the guard of the base branch on the files of the change, so a change cannot weaken the guard that judges it (#136).

1. The test files of `tests/slt/` and `tests/slt/SHA256SUMS` list the same paths, and each file has its sha256.
2. `Cargo.lock` has one package.
3. In a pull request: one change does not touch the engine and the things that measure it together.
4. In a pull request: `ci/guard.py` of the base branch runs, with `python3 -I`, from a file outside the checkout.
   - The counts: for each line of `tests/slt/baseline.txt`, `tests/slt/fullsuite.txt` and `tests/compare/baseline.txt` of the base branch, the head has the line, its `passed` or `agree` count is not lower, and its `wrong` count is not higher.
     The message names the file, the line and both numbers.
     A file or a line of the base that is missing in the head fails too.
     The base side is the merge base of the head with the base branch, not its tip: a count that the base branch raised after the fork is no change of the pull request, and git keeps it in the merge. When both sides changed one line, the merge has a conflict, and its resolution is a new head that the guard judges again.
   - The test code: each change to a test of the merge base is named on the line `Tests that may change:` of the ticket of `Closes #<n>` in the body of the pull request. "The check of test code" below says what counts.
     A pull request that changes test code and has no `Closes #<n>`, or closes more than one ticket, fails.
     `Closes #<n>` in a code block or in inline code does not count, because GitHub does not act on it either.
   - The body comes from the event file of GitHub, `$GITHUB_EVENT_PATH`.
     In `guard.yml` the guard reads the ticket with `gh api repos/$GITHUB_REPOSITORY/issues/<n>` and the token of the job, which has `issues: read`.
     The ticket counts only when its `author_association` is `OWNER`, `MEMBER` or `COLLABORATOR`: any GitHub user can open an issue that names each changed test.
     The guard step of `ci.yml` runs the `guard.sh` of the pull request, so it gets no token. It sets `GUARD_SKIP_TICKET=1`: the guard then checks `Closes #<n>`, lists the changes, and reads no ticket. `guard.yml` and the runner never set it.
     The runner has no network in the guard container, so it writes the body (`Closes #<N>`) and the ticket to `guard-input/` of the run directory and mounts that folder read-only at `/guard-input`.
   - `guard.yml` runs again when the body of the pull request is edited.
   - When the base branch has no `ci/guard.py`, the guard of the base branch fails.
     The one exception is the guard of `ci.yml` on the pull request that adds `ci/guard.py`: its `guard.sh` is not the one of the base branch, so it skips check 4 and says so. The guard that counts is in `guard.yml`.
   - The guard container of the runner, `golang:1.23`, needs `python3` for check 4. Without it the guard stops with `guard: python3 is not here`.
     So a run does not start when `command -v git && command -v sha256sum && command -v python3` fails in that image, with no network: the preconditions ask the image before the first write to GitHub.

### The check of test code

Rule 7 of `AGENTS.md` has the rule. `ci/guard.py` has the one implementation, for the runner and for the guard.

- Test code is each Rust file named `tests.rs` or under a `tests/` folder, each `#[cfg(test)]` module, and each Python file `test_*.py`.
  A Rust file that its parent declares with `#[cfg(test)] mod <name>;`, on the base side or the head side, is test code as a whole.
- A function of the test code of the base changes when its text in the head differs, or when it is gone.
  Its text runs from the comment lines directly above it, over its attributes or decorators, to its last line.
  In Python, a new function with the same name after it, in the same class or module, replaces it at run time, so that changes it too.
  Python is read with `ast`. Rust is read with a small lexer that knows strings, raw strings, characters, lifetimes and nested comments.
  A file that the guard cannot read, for example with brackets that do not match, fails the check. A test reads each Rust and Python test file of the repo.
- A changed line outside a function, that is not blank, names the path of its file.
  The lines of a class, `mod`, `impl` or `trait` that the base does not have are new code, like a new function.
- A `#[cfg(test)] mod <name>;` of the base, from its first attribute to its `;`, that is gone or changed names the path of its parent file.
  Without it the tests of the declared file stop running, and that file itself shows no change. A new declaration is new code.
- The runner runs it before each commit, on the paths that differ from the last commit, against `origin/main`.
  When the ticket does not name a change, the run stops at `needs-human`, with no commit, and the comment lists each name.
  The work stays in the clone of the run directory.

### The tests of yantra/ of origin/main

A ticket that changes `yantra/` can change the tests of `yantra/` that judge it.
So for such a ticket, after the five build checks passed, the runner runs one more check, `tests of yantra/ of origin/main`.

- The runner writes each `test_*.py` and each folder `testdata/` of `yantra/` of `origin/main`, at each depth, to `main-tests/` of the run directory.
  For a test in a folder below `yantra/`, it writes the `__init__.py` of `origin/main` of each folder above the test too, because discovery needs them.
- The Python container, `python:3.13-slim`, mounts the clone and `main-tests/`, each one read-only, with no network.
  It copies the clone to `/tmp/w`, removes each `test_*.py` and each `testdata/` of the candidate at each depth, puts the files of `origin/main` in their place, and runs `python3 -m unittest discover -s yantra -p 'test_*.py' -v`.
- Exit code 0 passes.
  With exit code 1, the runner reads the lines `FAIL: <test> (<module>.<class>.<test>)` and `ERROR: ...` of the summary.
  A module of a package, `pkg.test_x`, is the file `yantra/pkg/test_x.py`.
  Each test that failed must be named on the line `Tests that may change:`, by `<class>.<test>` or `<test>`.
  A module that did not import, and a `setUpClass` that failed, need the path of the file, for example `yantra/test_runner.py`.
- When a test is not named, the run stops at `needs-human` with the list.
  When the runner cannot tell which tests failed, the run stops at `needs-human` too.
  The output is in `main-tests.txt` of the run directory.
- A test of `origin/main` that needs `git` is skipped there, as in the build check.
- The tests import the `runner.py` of the candidate, so a candidate that changes `unittest` at import can hide a failure.
  A person reads each change to `yantra/`.

### The comparison with SQLite

After the score, the runner runs one more check, `compare with SQLite`.
It is not in `CHECKS`, because it needs two containers and more mounts than the clone.
`yt check` runs it after the five build checks, also after a failure of one of them.

1. The Rust container, `yantra-rust:1.96.1`, copies the clone to `/tmp/w` and runs `cargo build --release --locked --offline`.
   It copies `target/release/lekha` to `lekha-bin/` of the run directory.
   That folder is mounted for writing, and it holds nothing else.
2. The Python container is `python:3.13-slim` with the digest that `.github/workflows/ci.yml` uses.
   It mounts `lekha-bin/`, `compare/` of the run directory and the clone, each one read-only.
   It runs `python3 /compare/compare.py --lekha /lekha/lekha --check /src/tests/compare/baseline.txt --show 20`.
   It runs only when the build passed.

- Where the code comes from: `compare/` is the copy of `ci/compare/` of `origin/main`, which the runner writes before the agent starts.
  The check never runs `ci/compare/` of the clone.
  The clone gives the code of lekha, and `tests/compare/baseline.txt` for `--check`.
- The check passes when `compare.py` exits with 0, and when for each group `agree` is not lower and `wrong` is not higher than in `tests/compare/baseline.txt` of `origin/main`.
  The runner reads the two numbers from the `compare:` lines of the output.
  A `compare:` line that it cannot read, a group with no line in that baseline, and a line of that baseline with no group fail the check.
  `yt check` and `yt compare <n>` check only the exit code of `compare.py`: `yt` does not have the baseline of `origin/main`.
- A failure gives a fix round like each other check.
  The file of the round has the reason and the report of `compare.py` with `--show 20`.
- One failure gives no fix round: exit code 3 of `compare.py`, which says that the SQLite of the image is not its oracle.
  The agent cannot fix that, so the run ends `needs-human`.
  It happens when `ci/compare/compare.py` moves to a new SQLite and `COMPARE_IMAGE` of the runner does not.
- The pull request body and the comment on the issue get one line: `Comparison with SQLite: agree <a> (main <a0>), wrong <w> (main <w0>), crash <c>`.
  The numbers are the sums of the groups.
- Each container has the time limit of 30 minutes.

### The whole suite

After the comparison with SQLite, the runner runs one more check, `full suite`.
It runs `tests/slt.rs` of the clone on 618 of the 622 files of SQLite's whole sqllogictest suite.
Four files of the suite are not in the list: `random/expr/slt_good_1.test`, `random/expr/slt_good_2.test`, `random/select/slt_good_1.test` and `random/select/slt_good_2.test`.
They are the files that no agent sees: the check of `.claude/skills/unseen-check/` and the main session keep them for that.
A container that runs the code of an agent never gets them, so the runner refuses a suite folder that has them.
`yt check` does not run it. `yt fullsuite` runs it. `yt` is in `bin/` of the run directory (section "Logs"). Outside a run, use the Docker command below.

- The files are in the folder `slt-suite/` of the state directory, outside each clone, with their paths below `test/` of the source, for example `slt-suite/index/view/10/slt_good_0.test`.
  A person puts them there one time, from https://github.com/gregrahn/sqllogictest at commit `c93ac416f05635ff5cc490009add936d9753d01d`:

  ```
  git clone https://github.com/gregrahn/sqllogictest /tmp/sqllogictest
  git -C /tmp/sqllogictest checkout c93ac416f05635ff5cc490009add936d9753d01d
  awk '{print $2}' tests/slt/FULLSUITE.SHA256 | while read -r file; do
    mkdir -p "${YANTRA_STATE:-$HOME/.local/state/yantra}"/slt-suite/"$(dirname "$file")"
    cp /tmp/sqllogictest/test/"$file" "${YANTRA_STATE:-$HOME/.local/state/yantra}"/slt-suite/"$file"
  done
  ```

  Run it in the repo. It copies only the 618 files of the list.
  A copy of the whole folder `test/` also brings the four files that no agent sees, and then the runner stops.

- Before each use, the runner checks each file against `tests/slt/FULLSUITE.SHA256` of `origin/main`: when the clone is made, and again before each run of the check.
  A missing file, a wrong sha256 or a `.test` file that the list does not have stops the run as `needs-human`.
- The Rust container, `yantra-rust:1.96.1`, mounts the clone and `slt-suite/`, each one read-only, with no network.
  It copies the clone to `/tmp/w` and runs `SLT_DIR=/suite SLT_BASELINE=tests/slt/fullsuite.txt cargo test --release --locked --offline --test slt -- --exact slt --nocapture`.
  The harness prints the line `slt: <file> <passed>/<applicable>` of each file and the line `slt total: <passed>/<applicable>`.
  A file that it cannot parse prints `slt-unparsed: <file>: <error>` and counts as 0.
- The check passes when the container exits with 0, and each count is equal to the line of `tests/slt/fullsuite.txt` of the clone and not lower than the line of `tests/slt/fullsuite.txt` of `origin/main`.
  A file with no count, or a count with no line, fails the check.
  A failure gives a fix round like each other check, with the reason and the output of the run.
- Where the code comes from: the files and the two lists of `origin/main` are outside the clone.
  The harness and the engine are those of the clone, as for the score.
- The container has the time limit of 30 minutes.

## The local review

The pull request review comes late: by then the commit is public.
So Qodo also reviews the work before the runner commits it.
The runner runs `qodo review --json`, not the agent, and the tool limits of the agent do not change.
Qodo does not review the clone. The runner takes a snapshot of the work as a git tree, puts that tree in a copy that the agent cannot write to (`review/` in the run directory), and Qodo reviews the copy.
The runner then makes the commit from the same tree, so the commit is what Qodo saw.
After each agent start the runner kills each process that the agent left behind.

- The review gets the ticket URL (`--ticket`) and a context file (`--context-file`).
  Its `notes` has the ticket title and the acceptance criteria.
  After a fix round, its `recent_work` says what the round was for and which paths changed in it.
  The runner writes both. No text of the agent is in the file.
- Qodo runs with the environment of the agent: the GitHub tokens of the runner are not in it.
- The time limit is 10 minutes.
  One review took 8 to 51 seconds in the tests.
  After the time limit, the runner kills the process group of the review and waits at most `KILL_DRAIN_S` (30) seconds for its output.
  A child that left the group and keeps a pipe open cannot hold the run or the review lock.
- One local review runs at a time on this Mac, across all lanes (ticket #233).
  When two lanes ask Qodo for a local review of this repo at the same time, Qodo ends the first one as `superseded`, and its result is not complete.
  - Before each try of `qodo review`, the runner takes an exclusive lock (`flock`) on the file `~/.local/state/yantra-review.lock`, and it lets the lock go when the try ends.
    The path is `REVIEW_LOCK` in `runner.py`, its one place. It does not depend on `YANTRA_STATE`, so each lane uses the same file.
  - Only the runner process holds the lock. `qodo review` and its children do not get the file descriptor, so when the runner dies, the system lets the lock go at once, also when the review still runs.
  - The waits between the tries with `--full` are outside the lock, so another lane can review in them.
  - The wait for the lock does not count toward the time limit of the review. When the runner waited, `run.log` has the line `local review <n>, try <k>, ...: waited <s> seconds for the lock file <path>`.
  - The wait has the limit `REVIEW_LOCK_WAIT_S` (30 minutes: two other lanes, each with one try at its time limit, and a margin).
    At the limit, the run ends `needs-human` with no commit, and the note names the lock file.
  - The tests use a lock file in a temporary folder, never the one of the Mac, so a lane that runs cannot make a test wait.
- The first review of a run has `--full`, so that no result of an older run of the ticket counts.
- A result is not complete when `finding_state.complete` or `meta.coverage.complete` is not `true`.
  Such a result is never read: it is never clean, and none of its findings counts as open or as fixed.
  The runner runs the review again (ticket #226: runs #219, #222 and #224 lost the work of the agent at the first partial result):
  - A review without `--full` that is not complete runs again at once, with `--full`.
    Its result goes through the same checks as each review: an id that an earlier review of the run had as open must be in it, or the run needs a human.
  - A review with `--full` that is not complete runs again with `--full`, up to `LOCAL_REVIEW_FULL_TRIES` (3) tries with `--full` in all.
    The waits between them are `LOCAL_REVIEW_WAITS_S`: 60 seconds, then 120 seconds. A test sets them to 0.
  - Each try is a line of `run.log`: `local review <n>, try <k>, with --full` or `without --full`, the seconds, `complete` or `not complete`, and the fields
    `meta.analysis.mode`, `meta.analysis.reason`, `finding_state.complete`, `meta.coverage.complete` and the `code` of each item of `warnings`.
    A field that is not there shows as `null`.
  - When the last try with `--full` is still not complete, the run ends `needs-human` with no commit.
    The note names the number of tries with `--full`, the number of tries in all, and the fields of the last try.
  - Only a result that is complete counts as a local review: it gets the number `<n>` and the file `local-review-<n>.json`.
  - A result that is not complete runs again with each exit code, and the line of the try in `run.log` ends with the exit code.
    The result of that try is never read, and only a complete result with exit code 0 lets the run go on.
  - A time limit, an output with no result, a result of an unknown shape, or a complete result with an exit code that is not 0 does not run again.
    It needs a human at once, as below.
- The findings have the same fields and the same words as the review record of a pull request, and the same rules apply.
  The threshold is an open finding with the level `action_required` or `remediation_recommended`.
- When the review has findings at the threshold, they go to a file in `input/`, and the agent gets a round to fix them.
  Then the review runs again.
  That round is one of the 2 fix attempts of the ticket.
- The runner commits when the local review has no open finding at the threshold.
  If one is still open and no fix round is left for it, the work goes to a person on a pull request.
  The runner runs its checks on the work, makes the commit, pushes, opens the pull request, and waits for CI and for the Qodo review of it.
  The run ends `needs-human`, and no agent starts after that.
  The body of the pull request and the comment on the ticket list each open finding.
  When a check fails or cannot run, there is no commit and no push, and the work stays in the clone of the run directory.
- If the agent changes no file in its round and its report gives no reason for each open finding, the run needs a human at once, with no commit.
  With a reason for each one, the round is a dispute. The section "A disputed finding" below has that path.
  If the agent removes each change, the run needs a human too, and Qodo is not asked.
- The pull request body and the comment on the issue get the line `Local review before the commit: <n> findings, <m> fixed, <k> open`.
  `<n>` counts the findings at the threshold in the local reviews of the run.
  Only a finding that Qodo closed as `implemented` counts as fixed.
  A finding with a different closed status is counted under that word, for example `1 dismissed` or `1 outdated`.
  The titles of the open ones, of the open `informational` ones and of the `dismissed` ones are listed too.
- The run needs a human, and there is no commit, when the review cannot run: an error of `qodo`, the time limit, a result that is not complete after the last try, or a result that the runner cannot read.
  That includes a finding with no text `id`, an id in `finding_state.still_open` or `finding_state.introduced` that has no open finding in `findings`, and a finding that the review before had as open and that the next result does not list.
  A finding that an earlier review closed can be absent from a later result: Qodo leaves it out of an incremental review.
  It also needs a human when the clone has the file `.qodo/session-context.json`, because Qodo reads that file as context and the agent could write it.
- The pull request body and the comment on the issue have a hard limit of 60000 characters. GitHub takes 65536.
  Each of these parts has its own fixed cap, in characters, so no part pushes out another one.
  The caps are constants in `runner.py`:
  - `CRITERIA_CAP`, 5000: the acceptance criteria of the ticket, all of them together.
  - `REPORT_CAP`, 9000: the report of one agent start. A ticket has 3 starts at most.
  - `REASON_CAP`, 500: the reason of the agent for one disputed finding.
  - `DISPUTE_SHOWN`, 20: the number of disputed findings that the dispute shows.
- A part above its cap is cut at the cap.
  The next line says that the text was cut, and it names the file in the run directory that has the whole text:
  `agent-prompt-1.md` for the criteria, and `agent-report-<k>.md` for a report and for a reason.
- With each part at its cap, the body and the comment are below 60000 characters. A test builds that text.
  The titles of findings and the note of the runner have no cap of their own.
  When they are very long, the text is cut at 60000 characters from the end.

## A disputed finding

A finding of the local review can be wrong.
Before this path, a round that changed nothing ended the run, and the work stayed in the run directory of one Mac: tickets #45, #69 and #73.
A person then ran the checks, made the commit and the pull request, and wrote the dispute there, all by hand.
Now the runner does those steps. The decision on the finding stays with the person.

A fix round for the local review is a dispute when both are true:

- The agent changed no file in the round.
- The report of the round has one line for each open finding at the threshold, in this form: `Finding <n>: not fixed, because <reason>`.
  `<n>` is the number of the finding in the file of the round (`## Finding <n>: <title>`).
  The reason is the rest of the line. The runner cuts only white space and the `|` of a table row from its ends.
  Markdown marks can stand before `Finding`, and one number of a numbered list with them: `1. Finding 1: ...` or `2) Finding 2: ...`.
  The list number is not `<n>`: `<n>` is the number after the word `Finding`.
  No other word or number can stand before `Finding`.
  A title can stand between the number and `not fixed`.
  Upper case and lower case are the same. When a finding has two such lines, the first one counts.

Then the runner does this:

1. It commits the snapshot that the last local review saw. The local review does not run again, because the tree is the same.
2. It runs its own checks on that commit: scope, guard, build, score, the comparison with SQLite and the whole suite.
3. When they pass, it pushes the branch and opens the pull request, or sets the new body when the pull request exists.
4. It waits for CI and for the Qodo review of the head commit, as in a normal run, also with the one `/agentic_review`.
5. It stops with `needs-human` on the issue and on the pull request. It never sets `ready-for-human` after a dispute, and it never merges.

- The body of the pull request and the comment on the issue have the part `Disputed findings of the local review`.
  For each finding it gives the number, the title, the level and the reason of the agent, word for word, in a code block.
  The number is `<n>` of the file of the round.
  So a `Closes #x`, an `@name` or HTML in the reason is plain text.
  A reason above 500 characters is cut there, and the next line names the report that has the whole reason.
  The number, the title and the level are never cut.
  The part shows the first 20 findings. For more, one line gives the number of findings that are not shown.
  It names the file `input/local-review-<k>.md` with the findings and the report with the reasons.
  The part stands directly after the line with the numbers of the local review, before the lists of titles.
  Those lists can be long, and the body and the comment are cut at 60000 characters: the cut does not take the dispute.
- The comment gives the result of the pull request review: the number of open findings at the threshold with their titles, and the state of CI.
  When the review gives no result in the time limit, or the runner cannot read it, the comment says that, and it still names the dispute.
- No agent starts after a dispute, also when a fix attempt is left and the pull request review has findings.
- When a check of step 2 fails, the runner takes its commit away again (`git reset` to the commit before it) and does not push.
  The run ends `needs-human`. The work is in the clone as changes that are not committed, and the output of the check is in `input/check-<k>.txt`.
- When a check of step 2 cannot run, for example Docker does not start it, the runner takes its commit away in the same way and does not push.
  The run ends `needs-human`, and the comment gives the cause.
- When the report has no reason for one of the open findings, the run ends `needs-human` with no commit, as before.
- Only a round for the local review can be a dispute.
  A round that changes nothing after a failed check or after the review of the pull request ends `needs-human`, as before.
- The runner does not judge the reason. A reason of one word is a dispute too. The person reads it.

## The review record

The runner does not read the text of Qodo's review comment.
That text changes its shape, and the record does not.
The one exception is the comment that says "something went wrong", because then there is no record.

Each finding in the record has a status and a level.

- The status says open or closed.
  Open: `pending`, `partial_implementation`, `not_implemented`, `focus_areas_edited`.
  Closed: `implemented`, `full_implementation`, `dismissed`, `detected_after_merge`, `outdated`.
- The level is the severity: `action_required`, `remediation_recommended` or `informational`.
  It does not say open or closed.

The threshold of the runner is an open finding with the level `action_required` or `remediation_recommended`.
Such a finding goes back to the agent.
The file for the agent has its title, description, category, level, location and evidence.
An open `informational` finding does not block, and the comment on the issue lists it as flagged, not fixed.
The comment also lists each `dismissed` finding, so that a person sees what was closed without a fix.

These cases need a human, with the reason in the comment:

- a status or a level that is not in the lists above, or a finding with no title, status or level;
- no review session in the record when the time limit ends;
- a session for an older commit when the time limit ends. The comment gives the commit that Qodo reviewed and the head commit;
- `review_complete` is false in the record, on the first review. Qodo sets that for a change that it judges trivial;
- `review_complete` is not there, or is not true or false;
- a finding with a `location` or an `evidence` that is not an object, or with `citations` that are not a list of objects.

`AGENTS.md` has the full gate under "Quality gate".

## Audit

`python3 yantra/runner.py audit [--limit N]` reads the record of the last N merged pull requests.
The default for N is 30.
It prints JSON with each finding that is open or has the status `detected_after_merge`.
The JSON also lists, as `no_full_review`, each pull request that Qodo did not review in full.
Such a pull request has no findings, and that is not the same as clean.
Qodo files `detected_after_merge` as closed, but it is a fault on the main branch that no pull request fixed.
The command only reads.

| Exit code | Meaning |
|---|---|
| 0 | No such finding at the threshold. |
| 1 | One or more such findings have the level `action_required` or `remediation_recommended`. |
| 2 | A record could not be read. The JSON names the pull request. |

A finding stays `detected_after_merge` in the record after a later pull request fixed it.
So a person reads the list and decides.

## What the runner executes from the candidate

The candidate is the tree that the agent changed.
The candidate must not change the checks that check it.

- The scope check is `git diff` of the runner on the Mac.
  It executes no file of the candidate.
- The runner's git reads no git config of the Mac, runs no hook, and gets the author from the command line.
  The runner stops when `.git/config` or `.git/hooks` of the clone changed.
- The checks run on the tree of the commit.
  A file that git ignores, such as a file in `target/` or `.yt/`, is removed before them.
- The guard is `ci/guard.sh` of `origin/main`.
  The runner mounts it over the guard of the candidate.
  So a candidate with a changed guard is checked by the guard of the base.
  That guard takes `ci/guard.py` of `origin/main` with `git show`, and the runner imports `ci/guard.py` from its own checkout.
- The build checks execute the candidate by design: `cargo fmt`, `cargo clippy` and `cargo test` run its code, its tests, `tests/slt.rs` and its cargo and toolchain files, for the engine crate, `server/` and `site/wasm/`.
  The Python tests of `site/` run the Python files of the candidate.
  The Python tests of `yantra/` run `yantra/test_runner.py` and `yantra/runner.py` of the candidate.
  The comparison with SQLite runs the lekha binary of the candidate, and `ci/compare/` of `origin/main` reads its output.
  The check `full suite` runs `tests/slt.rs` and the engine of the candidate on the files of `slt-suite/`.
  That happens in containers with no network and with the clone mounted read-only.
  The scope check runs before it, so each of those files is the file of `origin/main` unless the Scope of the ticket names it.
- So a ticket with `yantra/` in its Scope can change the tests of the runner, and with them the result of the check `tests of the runner`.
  Two checks stop a change to an existing test that the ticket does not name: the check of test code before the commit, and the guard.
  For a change to `yantra/`, the tests of `origin/main` also run on the candidate. See "The tests of yantra/ of origin/main".
  A ticket with `yantra/` in its Scope changes the measuring side, and a person reads each such pull request (rule 3 of `AGENTS.md`).
- `runner.py` and `yt` are not in the clone.
  `brief.md` is read from the clone before the first agent starts.

## Labels

The runner makes these labels when they are missing.

| Label | On | Who sets it | Meaning |
|---|---|---|---|
| `agent-go` | issue | a person | Start the runner on this ticket. |
| `agent-working` | issue | the runner | A run is in progress. |
| `ready-for-human` | pull request | the runner | CI is green, and the Qodo review of the head commit is complete with no open finding at the threshold. |
| `needs-human` | issue, and pull request if there is one | the runner | The run stopped, and the comment on the issue gives the reason. A run with a disputed finding always ends here. |

One more label does not come from the runner.

| Label | On | Who sets it | Meaning |
|---|---|---|---|
| `Qodo approved` | pull request | a workflow in the Qodo portal | Qodo finished a review of the pull request with no finding at Medium or higher. |

The workflow has the name `lekha gate: nothing at Medium or higher`.
Its setup is in the Qodo portal, not in this repo.
The label is a mark.
It is not an approval, and it says nothing about CI, the scope, the score or the check on unseen test files.
The runner does not read the label.
The runner reads Qodo's review record, and `ready-for-human` is its own result.
When a pull request outside `yantra/` has `ready-for-human` and does not have `Qodo approved`, a person finds the reason before the merge.

A pull request that changes a file in `yantra/` never gets the label, also when its review is clean.
The Qodo portal has an approval guard for the path `yantra/**`.
The runner decides what counts as done, so a person reads each change to the runner.

`ready-for-human` has one more case.
Qodo does not review a change that it judges trivial, and then `review_complete` is false in the record.
If that happens after the runner handled an earlier review of the same pull request, and no finding at the threshold is open, the pull request is ready, and the comment says so.
If it happens on the first review, the run needs a human.

At the start, the runner adds `agent-working` first.
If that fails, `agent-go` stays and the next tick takes the ticket again.
If the removal of `agent-go` fails, the runner takes `agent-working` off again.
A manual `run` does the same when the issue has `agent-go`.

At the end, the runner tries each write to GitHub 3 times.
It removes `agent-go` in each case.
It removes `agent-working` last, and only when the comment and the end label are there.
If a write still fails, the run directory gets the file `HANDOFF_FAILED` with the writes that a person must do, and the exit code is 3.
If that file cannot be written, its text goes to stderr, which is `tick.log` for a tick.

The handoff does not need the run directory.
The log never stops a run: when `run.log` cannot be written, the line goes to stderr.
When the run directory is gone during the wait for the review, the wait goes on, because it needs only GitHub and Qodo.
An error in the runner after the label change ends as `needs-human`, with the error in the comment.

Exit codes of `run` and `tick`:

| Code | Meaning |
|---|---|
| 0 | Ready for a human. |
| 1 | Needs a human. |
| 2 | The run could not start. |
| 3 | The run ended, and a last write to GitHub failed. |

## Images

The runner needs three Docker images. It never pulls an image itself, so make them one time, with a network:

```
docker build -t yantra-rust:1.96.1 -f yantra/rust.Dockerfile yantra
docker pull golang:1.23
docker pull python:3.13-slim@sha256:7249d5587b78209a006dc4a3b5340678f84ea729239193aa559962cd8c1fce50
docker tag python:3.13-slim@sha256:7249d5587b78209a006dc4a3b5340678f84ea729239193aa559962cd8c1fce50 python:3.13-slim
```

`yantra-rust:1.96.1` runs the build checks of the three crates, and it builds lekha for the comparison with SQLite.
`golang:1.23` runs the guard, because it has git and sha256sum. Check 4 of the guard also needs `python3` in it. A run does not start when the image lacks one of the three.
`python:3.13-slim` runs the Python tests of `site/` and of `yantra/`, and it is for `yt sqlite`.
The comparison with SQLite uses it with the digest of CI.
A pull by the digest does not set the tag, so the last command gives the tag to that same image.
A plain `docker pull python:3.13-slim` can bring a newer image with another SQLite: the comparison then still uses the digest, and `yt sqlite` uses the newer one.
The live page needs one more image, `lekha-wasm:1.96.1`. `site/README.md`, section "Build", has its command.
A run does not start when one of the images is missing, also the digest of `python:3.13-slim`.
A cleanup of unused Docker images removes them, and then they must be made again.

## Start and stop

Work one ticket by hand:

```
python3 yantra/runner.py run 13
```

Let the Mac take tickets without a person:

```
sh yantra/install.sh
```

This installs a launchd user agent, `com.yantra.tick`.
Each 600 seconds it runs `python3 yantra/runner.py tick`.
`tick` takes the open issue with the lowest number that has the label `agent-go`, and runs the ticket.
If there is no such issue, it exits and prints nothing.
One ticket runs at a time.
The lock is the directory `lock` in the state directory, with the pid inside.
A lock with a dead pid is taken over.
A run releases only the lock that has its own pid.
When the state directory is lost during a run, the run puts its lock back with the next log line.
If a later tick took a new lock before that, the run leaves that lock and writes this to its log.
That lock is one for each state directory. The Qodo local review has one more lock, `~/.local/state/yantra-review.lock`, for all of them: section "The local review".

To start a ticket, put the label `agent-go` on it.

Stop:

```
sh yantra/uninstall.sh
```

This also stops a run that is in progress.
The runner then kills its agent and removes the lock.
The issue keeps the label `agent-working`.
Remove it by hand, and put `agent-go` again to start a new run.
A new run needs the remote branch of the ticket to be gone.

launchd runs `runner.py` from this checkout, with the branch that is checked out here.
The agent gets `yantra/brief.md` from the new clone, which is `origin/main`.

## Update

After each update of this checkout, run `sh yantra/install.sh` again.
The installed plist holds the state path of the time of the install, and gives it to the runner as `YANTRA_STATE`.
So an old install keeps its old state directory until you install again.
`install.sh` prints the state path that it wrote into the plist.
Run directories of the old state directory stay there.

## Logs

The state directory is `~/.local/state/yantra`.
The variable `YANTRA_STATE` changes it.
Do not put the state in a cache folder, because a cleanup tool can empty that while a run waits for the review.
The path can have only letters, digits and `_ @ % + = : . / -`.
With white space, a quote or a different special character in the real path, the runner does not start: it exits with code 2 and writes nothing to GitHub.

- `tick.log`: the output of each tick from launchd.
- `slt-suite/`: 618 of the 622 files of the whole sqllogictest suite. See "The whole suite".
- `runs/<branch>-<UTC time>/run.log`: each command of one run, with its exit code and output, and UTC times.
- `runs/<branch>-<UTC time>/agent-prompt-<k>.md` and `agent-report-<k>.md`: the prompt and the report of agent start `<k>`.
- `runs/<branch>-<UTC time>/input/`: the files that the agent can read, which are the output of a failed check and the open findings of a Qodo review.
- `runs/<branch>-<UTC time>/local-review-<k>.json` and `local-review-context.json`: the result of local review `<k>`, and its context file.
- `runs/<branch>-<UTC time>/bin/yt` and `guard.sh`: the command of the agent, and the guard of `origin/main`.
- `runs/<branch>-<UTC time>/compare/` and `lekha-bin/`: `ci/compare/` of `origin/main`, and the lekha binary of the last comparison.
- `runs/<branch>-<UTC time>/guard-input/`: the body and the ticket for check 4 of the guard.
- `runs/<branch>-<UTC time>/main-tests/` and `main-tests.txt`: the tests of `yantra/` of `origin/main`, and the output of their last run on the candidate.
- `runs/<branch>-<UTC time>/HANDOFF_FAILED`: only when a last write to GitHub failed.
- `runs/<branch>-<UTC time>/repo`: the clone.

The runner does not delete run directories.

## What the agent can and cannot do

The agent can:

- read files in the clone and in the `input/` directory of the run, with the tools Read, Glob and Grep.
- edit and write files in the clone, with the tools Edit and Write.
- run one command, `yt`, with the tool Bash.

`yt` is a script that the runner writes to `bin/yt` in the run directory, outside the clone.
The agent calls it with its full path, and only that text is allowed.
A Bash rule compares the text of the command, so a call with a relative path is denied: the agent could change its working directory to a folder where it can write a file with that name.
`yt` does not depend on the working directory or on the PATH of the agent: the path of the clone and the PATH for `docker` and `git` are fixed in the script.
It builds each Docker command itself: the clone is mounted read-only, with `--network none --pull never`.
The comparison with SQLite also mounts `lekha-bin/` and `compare/` of the run directory, outside the clone.
`yt fullsuite` also mounts `slt-suite/` of the state directory, read-only.

| Command | What it does |
|---|---|
| `yt check` | The build checks of the runner: format, clippy and the tests of the engine crate, of `server/` and of `site/wasm/`, the Python tests of `site/`, and the Python tests of `yantra/`. See "The build checks". Then the comparison with SQLite, as `yt compare 20`. |
| `yt failures <n>` | The first `<n>` failing test records. `<n>` must be digits. |
| `yt compare <n>` | The two containers of the comparison with SQLite, with `--show <n>`. `<n>` must be digits. See "The comparison with SQLite". |
| `yt fullsuite` | The harness on 618 of the 622 files of the whole suite, with the counts of `tests/slt/fullsuite.txt` of the clone. See "The whole suite". |
| `yt sqlite <file>` | Runs each line of `<file>` as one statement in the real SQLite, in one in-memory database. `<file>` must be a regular file inside the clone. |
| `yt status` | `git status --porcelain` of the clone. |
| `yt diff` | `git diff` of the clone. |

The agent cannot:

- read or write a file of the Mac outside the clone.
  The only exception is that it can read `input/`.
- write in `.git/` of the clone.
- run `docker`, `git`, `gh`, `ls`, `cat` or a different command, or two commands in one call.
  The permission mode `dontAsk` denies each call that is not on the list.
- mount a directory, start a container with a network, or download an image.
- commit, push, open a pull request, set a label, comment or merge.
  The runner does the first five.
  A person merges.
- use a web tool, a sub-agent or an MCP server.
  The runner gives it only the six tools above, and no MCP configuration.
- get the hooks, plugins, skills or `CLAUDE.md` files of the user of the Mac.
  The runner starts it with `--safe-mode`.
- tick an acceptance criterion.
  The runner writes the task list not ticked.
- make the run pass with its report.
  The runner runs the checks again and does not read the report as a result.
- make its report act on GitHub.
  The report is in the pull request body as a code block, so `Closes #x`, `@name` and HTML in it are plain text.
- delete or rename a file.
  A ticket that needs that needs a person.

Limits that you must know:

- The fence is the permission rules of Claude Code and the script `yt`.
  It is not a virtual machine.
  The agent process is a process of the user of the Mac.
- The code of the candidate runs in the containers of `yt check` and of the runner's build checks.
  The containers have no network and see only the clone, read-only.
- `.yt/` in the clone is the scratch directory of the agent.
  git does not see it, so the runner does not commit it.
  The runner empties it after each agent start.
- The ticket goes into the prompt of an agent.
  Put `agent-go` only on a ticket that you read.
  The author of an issue can edit its body later.
- The output of a failed check and the findings of a review are files that the agent reads as data.
