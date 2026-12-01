# site

The demo site of lekha.
It has three parts: the playground page, the score map and the history of the score.
That is their order in `index.html`, after the header: the section "Try it", the score map, and "How the score grew".
The order in the file is the order for a screen reader and for the keyboard.
The header has a lead of two sentences: lekha runs in two places, on a Raspberry Pi 5 with 8 GB of memory in the owner's home, which answers each "Ask the Pi", and in the browser with no install, which answers each "Run"; and the engine gives the same answer as SQLite or says that it cannot answer, and never guesses.
A line after the lead says that AI coding agents wrote the code, and links to the picture of the factory named yantra.
Then the score in plain words, with the commit of the measurement in smaller text.
It leads with SQLite's whole suite: the records that pass, of all records, and the percent, from `suite.json`.
Then the same three numbers for the test files in this repo, from `score.json`.
The count has each record of the harness: a query with its expected rows, a statement that must work, and a statement that must fail. So the line says "records", and one sentence says what a record is.

- At a width of 1100 pixels or more, the page has two columns: "Try it" on the left, the score map and the history on the right.
- Below 1100 pixels the page is one column in the order of the file.
- At each width the score map is in a box that is 360 pixels high at most, with its border, and the box scrolls. The keyboard can reach the box. The map keeps its text alternative and its caption.

The workflow `.github/workflows/pages.yml` builds the site and publishes it with GitHub Pages on each push to `main`.

## Files

- `make_map.py`: draws the score map.
  Python 3, standard library only.
- `test_make_map.py`: the test of `make_map.py`.
- `make_suite.py`: writes `suite.json`, the score on SQLite's whole suite, for the score line.
  Python 3, standard library only.
- `test_make_suite.py`: the test of `make_suite.py`.
- `make_journey.py`: writes `journey.json`, the score after each merge of a pull request.
  Python 3, standard library only.
  It calls `git`.
- `test_make_journey.py`: the test of `make_journey.py`.
- `test_build.py`: the test of `build.sh`.
  It uses no `git` program.
- `test_site_text.py`: a test of texts in `site.js`, `index.html` and `site.css`.
  It reads the files as text and does not run them.
  One test checks that "Try it" is before the score map in `index.html`.
- `challenges.json`: the days of the hackathon.
  A person edits it.
- `test_run_order.html`: the test of the order of the runs on the page.
- `wasm/`: a separate crate that compiles the engine to WebAssembly.
- `index.html`, `site.css`, `site.js`: the page.
- `build.sh`: builds the folder `dist/`, which is ready to publish.
- `Dockerfile`: the image for the build of the site: Rust with the wasm target, `git` and `python3`.

git ignores each output: `slt-map.tsv`, `score-map.svg`, `score.json`, `suite.json`, `journey.json`, `dist/` and `wasm/target/`.
The outputs are not in the repo, because a copy in the repo would be wrong after the next change of the score.

## The score map

The map has one square for each applicable test record, in the order of the run.
A green square is a record that passes.
An amber square is a record that fails.
The map comes from a real run of the test harness.

Run the harness with `SLT_MAP`, then draw the map.
The two commands use no network.

```
docker run --rm --network none -v "$PWD":/src:ro -v "$PWD/site":/out yantra-rust:1.96.1 sh -c 'cp -r /src /tmp/w && cd /tmp/w && SLT_MAP=/out/slt-map.tsv cargo test --locked --offline --test slt'
docker run --rm --network none -v "$PWD/site":/site python:3.13-slim python3 /site/make_map.py /site/slt-map.tsv "$(git rev-parse HEAD)"
```

The first command writes `site/slt-map.tsv`.
Each line is `<file>`, `<line>` and `P` or `F`, with a tab between them.
The second command writes `site/score-map.svg` and `site/score.json`.
The same input gives the same output, byte for byte.

## The score on the whole suite

`make_suite.py` writes `site/suite.json` for the first numbers of the score line.
It takes no argument and uses no network.
It reads `tests/slt/fullsuite.txt`: one line `<file> <passed>` for each of the 618 files of SQLite's whole suite that the harness runs.

```
{"passed": <passed>, "applicable": 5899831, "files": 618}
```

`passed` is the sum of the counts, and `files` is the number of lines.
`tests/slt/fullsuite.txt` has no count of all records, so `applicable` is the constant `APPLICABLE` of the script: the count of all records of the line `slt total:` of the harness on the whole suite, and of the row "All 14 parts" of `docs/completeness.md`.
A test checks the constant against that row.
The files of the suite are fixed by `tests/slt/FULLSUITE.SHA256`, so the constant changes only with a change of the measure.
A line that is not `<file> <count>`, a file with no line, and more records that pass than `APPLICABLE` are errors, with status 1.
`build.sh` runs it, and an error stops the build.

## The history of the score

The section "How the score grew" of the page shows the score after each merge of a pull request.
`site.js` builds it from two files: `journey.json` and `challenges.json`.

`make_journey.py` writes `site/journey.json`.
It takes no argument and uses no network:

```
python3 site/make_journey.py
```

It reads the history of the checkout with `git`: the first-parent line of `HEAD`.
A merge of a pull request is a commit with the subject `Merge pull request #<n> from <branch>`.
The first line of its body is the title of the pull request.
The pass count is the sum of the counts of all lines of `tests/slt/baseline.txt` at that commit, and 0 when the file is not there.
The time is the commit time of the merge, in UTC.
`files` is the number of lines of `tests/slt/baseline.txt` at that commit, and 0 when the file is not there.
Each line is one test file of the measure.
`measure_changed` is true when `files` is not the same as for the merge before it in the list.
For the first merge of the list, it is true when `files` is more than 0.
A merge that adds a test file makes the pass count higher when the engine passes some of its records already.
That is not a gain of the engine, and `measure_changed` tells the page so.
The same history gives the same file, byte for byte.

```
{
 "generated_from_commit": "<commit>",
 "merges": [
  {"pr": 3, "title": "<title>", "merged_at": "<YYYY-MM-DDTHH:MM:SSZ>", "passed": 0, "files": 0, "measure_changed": false}
 ]
}
```

The merges are in order, oldest first.
A shallow clone has a short history, so the file has only the merges of that clone.
That is not an error.
For the full history, make a full clone, or run `git fetch --unshallow`.
A history with no merge of a pull request is an error: the script writes no file and ends with status 3.
A baseline line that is not `<file> <count>` is an error too.
That error, and each other error, ends with status 1.

`challenges.json` has one entry for each day of the hackathon: `day`, `title`, `post` and `prs`.
`post` is the address of the post of that day.
`prs` has the numbers of the merged pull requests that the post names.
`make_journey.py` does not read this file.

The section has three parts:

- A chart, as an inline SVG: one step for each merge, with the pass count as the height.
  A large full diamond is a merge that raised the score, and a small open circle is a merge that did not.
  A full square is a merge with `measure_changed`: it added a test file to the measure, so more records are counted.
  It is a square also when the pass count went up, and it does not count in the sentence that says how many merges raised the score.
  The text below the chart explains the square.
  Each mark has the pull request, its title and its pass count as a `<title>` and as an `aria-label`.
  For a square, that text also says that the merge added a test file to the measure.
  `site.js` draws the chart for the width of the page, and draws it again when the width changes.
- A table with one row for each day of `challenges.json`.
  Its last column is the pass count after the newest pull request of that day that is in `journey.json`.
  A pull request that is not in `journey.json` is a link, and does not count.
- A closed `<details>` element with the list of all merges.
  The column "Change" names a merge with `measure_changed` as one that added a test file to the measure.

A merge with `measure_changed` and fewer `files` than the merge before it took a test file out of the measure.
The mark is the same square, and its text and the list say "took a test file out of the measure".
When the list has such a merge, the text below the chart says that a square added a test file or took one out, and that the text of each square says which.

A `journey.json` from before the fields `files` and `measure_changed` has none of them.
The page still draws the chart: each merge is a diamond or a circle, and the text below the chart does not name the square.
A file with only one of the two fields also gives the chart.
Only `measure_changed: true` makes a merge a square.
A merge without it is a diamond or a circle, also when it has `files`.
A square with no `files`, or with no `files` for the merge before it, has the text "added a test file to the measure".

When one of the two files does not load, or is not in this form, the section says "The history did not load."
Each text of the two files goes into the page as text.
A link to a pull request uses only its number.
The title of a day is a link only when `post` starts with `https://github.com/qodo-hackathon/`.

## The playground page

The page runs a SQL script in the real engine, in the browser.
The engine is `lekha.wasm`.
The page uses no script of a different site, no font from the network and no tracking.
Its only server is the Raspberry Pi of "Ask the Pi".

A script is one statement, or more statements with a `;` between them. One `;` after the last statement is allowed.
The box has room for 6 lines.
Each run makes a new database, runs the whole script on it, and shows the rows of the last statement.
Nothing is kept after a run: a table lives for one run, so a script that reads a table makes that table first.
"Run", "Ask the Pi", Ctrl + Enter and a link with `?q=` take the whole text of the box as one script.
The script stops at the first statement that is an error. When the script has more than one statement, the error text starts with the number of that statement, from 1: `statement 2: no such column: b`.
A text with no statement, and an empty statement between two `;`, are errors.

One run has two limits. The server of `server/` has the same two numbers, so "Run" and "Ask the Pi" give the same answer for the same script.

- 100,000 row combinations for all `SELECT`s of the script together. A `SELECT` with `FROM` reads one row combination for each combination of one row of each of its tables: 3 tables of 10 rows each are 1,000. A `SELECT` that takes the count above the limit is an error before it reads a row.
- 1,000 rows for the result of a `SELECT`. A result with more rows is an error, also for a `SELECT` that is not the last statement.

The `SELECT` of an `INSERT ... SELECT` counts for the two limits, as each other `SELECT` does.

A result starts with a line that says how many rows it has: "1 row", "2 rows", also "0 rows". A result with no row has no table.
An error is a box with a thick left border in the colour of an error, so it does not look like a result.
"Ask the Pi" sits next to "Run", with the same padding, font and weight.

A line below the answer says where the engine ran and how long it took:

- After "Run": "Answered by the engine in your browser. The engine took 0.051 ms." The time is the call of `run` of `lekha.wasm`, with the JSON that it writes, and not the load of the module. A browser gives the page a coarse clock, so the time of a short script can show as 0.000 ms. When the engine did not run the script, for example for SQL that is too long, there is no line.
- After "Ask the Pi": "Answered by the Raspberry Pi. The engine took 0.412 ms. The whole request took 182 ms." The time of the engine is the header `Server-Timing: engine;dur=<ms>` of the server, which `server/README.md` describes. The page can read it because the server sends `Access-Control-Expose-Headers: Server-Timing`. Without the header, the line has only the time of the whole request.

One line below the buttons says that "Ask the Pi" runs the script on a Raspberry Pi. It has 40 characters at most, so it fits one line at 390 pixels.
Ctrl or Cmd + Enter also runs. The button "Run" says so in its `title`, and in `aria-keyshortcuts` for a screen reader.

Each example has a short name above its SQL. A click on the SQL puts it in the box and runs it.
The list "Examples that work" has 10 examples:

- "Group, count and sort": a table, `count(*)` and `sum(b)` with `GROUP BY`, `ORDER BY a DESC` and `LIMIT 10`.
- "Make a table and filter it with WHERE".
- "Sort and keep the first rows": `ORDER BY a DESC LIMIT 2`.
- "Join two tables": `CROSS JOIN` with a `WHERE` on the two tables.
- "Find rows with a subquery": `IN (SELECT ...)`.
- "Choose a value with CASE".
- "Division by zero gives NULL, as in SQLite".
- "Integer division drops the fraction, as in SQLite".
- "A comparison with NULL gives NULL".
- "Undo with ROLLBACK": two rows in a transaction, undone, and the count 1.

On load, the box holds the first example, and the page runs it, so the first screen shows a result.
The list "Not built yet: these give a clear error, never a guess" has `SELECT 1 << 2`, an `UPDATE` of a table and `SAVEPOINT s`.
A test of `wasm/` runs each example of the two lists, and checks the rows of each example that works against the answer of SQLite.
The examples that left the page when the list became 10 keep a test in `server/src/lib.rs`: `examples_that_left_the_page_keep_their_answers`.

The engine crate forbids `unsafe` and has no dependency.
So `wasm/` is a separate crate with its own `Cargo.lock`.
It depends only on the engine, by path.
It exports three functions by hand: `alloc`, `dealloc` and `run`.
The `unsafe` code for the shared memory is only in `wasm/src/lib.rs`.
`run` takes a SQL script of 2,000 bytes at most and returns JSON: `{"ok":true,"rows":[["3",null]]}` or `{"ok":false,"error":"..."}`.
It calls `Database::execute_script` on a new database, with the two limits above.
Each value is a string, so a large integer keeps each digit, a text value of a table is that text, and NULL is `null`.
A panic of the engine is a trap in WebAssembly.
`site.js` catches the trap, shows an error, and makes a new instance for the next run.
Each run has a number, and the page shows an answer only when it is the answer of the newest run.

## Build

Make the image one time, with a network.
It downloads the Rust standard library for the target `wasm32-unknown-unknown`, and the Debian packages `git` and `python3`.

```
docker build -t lekha-wasm:1.96.1 - < site/Dockerfile
```

An image from before the section "How the score grew" has no `git` and no `python3`.
Make it again with the same command.

Make the score map first.
`build.sh` runs `make_journey.py` and `make_suite.py`, so the build needs `python3`, `git`, the `.git` folder of the checkout and `tests/slt/fullsuite.txt`.
It copies `suite.json` to `dist/`.
The image has the two programs, and the command below copies the `.git` folder with the checkout.
It copies `journey.json` and `challenges.json` to `dist/`.
When the history has no merge of a pull request (status 3), the build goes on with no `journey.json`.
A shallow clone of a commit that is not such a merge is that case.
Then the section of the page says "The history did not load.", and the rest of the page works.
`build.sh` removes a `journey.json` of an earlier build first, so the page never shows the history of a different checkout.
Each other error of `make_journey.py` stops the build.
`test_build.py` tests this with programs in the place of `python3` and `cargo`.
Then build `site/dist` with no network:

```
docker run --rm --network none -v "$PWD":/src:ro -v "$PWD/site/dist":/out lekha-wasm:1.96.1 sh -c 'cp -r /src /tmp/w && cd /tmp/w && sh site/build.sh && cp site/dist/* /out/'
```

Look at the result:

```
python3 -m http.server 8000 --bind 127.0.0.1 --directory site/dist
```

Then open `http://127.0.0.1:8000/`.
The page needs a web server.
From a `file:` address, most browsers do not let the page read `lekha.wasm`.

## Tests

```
python3 -m unittest discover -s site -p 'test_*.py'
docker run --rm --network none -v "$PWD":/src:ro yantra-rust:1.96.1 sh -c 'cp -r /src /tmp/w && cd /tmp/w/site/wasm && cargo fmt --check && cargo clippy --locked --offline --all-targets -- -D warnings && cargo test --locked --offline'
```

`ci.yml` runs the two commands above on each pull request, without Docker.
It does not build `wasm/` for the wasm target, and it does not open the page.
The `pages` workflow does the wasm build after the merge.

The page has a test hook.
Each `?q=<sql>` in the address runs on load, in order.
For example, `http://127.0.0.1:8000/?q=SELECT%201%20%2F%200` shows `NULL`.
Each `q` is one script with its own new database, so a table of one `q` is not there for the next `q`.
For example, `?q=CREATE%20TABLE%20t(a%20INTEGER)%3B%20INSERT%20INTO%20t%20VALUES(7)%3B%20SELECT%20a%20FROM%20t` shows `7`.
No test opens the page, so this example is not run by a check.

`test_run_order.html` tests that an older run that ends late does not replace the answer of a newer run.
It needs `site/dist`, and no workflow runs it.
Start a server for the folder `site`, not for `site/dist`:

```
python3 -m http.server 8000 --bind 127.0.0.1 --directory site
```

Then open `http://127.0.0.1:8000/test_run_order.html`.
It shows `PASS` or `FAIL` with the reason.

## GitHub Pages

A person must switch on one setting of the repo, one time: Settings, Pages, Build and deployment, Source: "GitHub Actions".
Before that, the `deploy` job of the workflow fails.

The workflow makes a shallow clone today.
So the published page shows a short history: only the merges that the clone has.
The full history needs a change of the checkout step of `pages.yml` (`fetch-depth: 0`).
