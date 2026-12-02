// The playground. The engine is lekha.wasm. This page loads no other code.
// The button "Run on the Raspberry Pi" sends the SQL to the same engine on a Raspberry Pi.

const MAX_SQL = 2000; // Bytes. wasm/src/lib.rs has the same limit.
// The address of the engine on the Raspberry Pi. It is the server of server/.
// The Pi serves this page too (LEKHA_SITE_DIR in server/README.md). There the Pi is this server.
const PI_HOST = "lekha.bettersandeep.com";
const ON_PI = location.hostname === PI_HOST;
const PI_URL = ON_PI ? "/query" : `https://${PI_HOST}/query`;
// Real SQLite on the same Pi, as its own service (sqlite-server/), with the same answer form.
const PI_SQLITE_URL = ON_PI ? "/sqlite/query" : `https://${PI_HOST}/sqlite/query`;
const PI_TIMEOUT_MS = 5000;
const sql = document.getElementById("sql");
const result = document.getElementById("result");
// The last line of the comparison says where SQLite ran. The page has the line of a run in the browser.
const BROWSER_SOURCE = document.getElementById("compare-source").textContent;
const PI_SOURCE =
  "On the Raspberry Pi, real SQLite runs next to lekha as its own service, on the same hardware, behind Python. The times are those of each engine on the Pi, without the network.";
// Under this time the Pi shows no speed comparison. sqlite-server adds a fixed time to each script: on a Mac,
// 0.074 ms against 0.020 ms for the same script in bare SQLite, and 17.5 ms against 17.0 ms for a big one (2 Dec).
const PI_MIN_MS = 5;
const compiled = fetch("lekha.wasm")
  .then((response) => response.arrayBuffer())
  .then((bytes) => WebAssembly.compile(bytes));
let engine = null;
let newest = 0; // The number of the newest run.

// One run of the script in the engine, in three calls of lekha.wasm:
// `load` copies the script and makes a new database with the limits, `run` runs the statements,
// and `take_answer` writes the JSON of the answer and frees the database.
// engineMs is the time of `run` alone: from the start of the script to the end of its last statement,
// as the Pi measures it. It is not there when the script did not run.
function call(bytes) {
  const { memory, alloc, dealloc, load, run, take_answer: takeAnswer } = engine;
  const input = alloc(bytes.length);
  new Uint8Array(memory.buffer, input, bytes.length).set(bytes);
  const ready = load(input, bytes.length);
  dealloc(input, bytes.length);
  let engineMs;
  if (ready === 1) {
    const start = performance.now();
    run();
    engineMs = performance.now() - start;
  }
  const packed = takeAnswer();
  const output = Number(packed >> 32n);
  const length = Number(packed & 0xffffffffn);
  const json = new TextDecoder().decode(new Uint8Array(memory.buffer, output, length));
  dealloc(output, length);
  const answer = JSON.parse(json);
  return engineMs === undefined ? answer : { ...answer, engineMs };
}

// Returns { ok: true, rows } or { ok: false, error }, and engineMs when the engine ran (see call).
// The first call of a new instance is slow: the browser prepares the code of the module on its first use.
// So a new instance runs the script once with no time, and the answer and its time come from the second run.
async function execute(text) {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length > MAX_SQL) {
    return { ok: false, error: `The SQL is longer than ${MAX_SQL}\u00a0bytes.` };
  }
  let fresh = false;
  try {
    if (engine === null) {
      engine = (await WebAssembly.instantiate(await compiled)).exports;
      fresh = true;
    }
  } catch (error) {
    return { ok: false, error: `The engine did not load: ${error.message}` };
  }
  try {
    if (fresh) call(bytes); // The warm-up. Its answer and its time are not shown.
    return call(bytes);
  } catch (error) {
    // A panic of the engine is a trap. The next run gets a new instance.
    engine = null;
    return { ok: false, error: `The engine stopped on this input: ${error.message}. This is a bug in lekha.` };
  }
}

// True when the value has the shape that server/README.md gives for POST /query:
// { ok: true, rows } where each value of a row is a string or null,
// or { ok: false, error } where the error is a string.
function isAnswer(value) {
  if (value === null || typeof value !== "object") return false;
  if (value.ok === false) return typeof value.error === "string";
  if (value.ok !== true || !Array.isArray(value.rows)) return false;
  return value.rows.every(
    (row) => Array.isArray(row) && row.every((cell) => cell === null || typeof cell === "string"),
  );
}

// The time of the engine from the header Server-Timing of the Pi: "engine;dur=0.412".
// Returns the number as the server wrote it, with 3 decimals, or null when it is not there.
// The server sends Access-Control-Expose-Headers: Server-Timing, so this page can read the header.
function engineTime(header) {
  const match = /(?:^|,)\s*engine;dur=(\d+\.\d{3})\s*(?:,|$)/.exec(header ?? "");
  return match === null ? null : match[1];
}

// Sends the SQL to the engine on the Raspberry Pi.
// Returns { answer, ms, engine } with an answer in the form of execute(), the milliseconds of the
// whole request as the browser measured them, and the time of the engine on the Pi (null when the header is missing),
// or { reason } when the Pi did not answer.
// The body is a string, so the request is a simple CORS request with no preflight.
async function askPi(url, text) {
  const control = new AbortController();
  let late = false;
  // The limit covers the full request: the headers and the body of the response.
  const timer = setTimeout(() => {
    late = true;
    control.abort();
  }, PI_TIMEOUT_MS);
  const start = performance.now();
  try {
    const response = await fetch(url, {
      method: "POST",
      body: text,
      signal: control.signal,
      credentials: "omit",
      cache: "no-store",
    });
    if (response.status !== 200) return { reason: `the status was ${response.status}` };
    const body = await response.text();
    const ms = performance.now() - start;
    let answer;
    try {
      answer = JSON.parse(body);
    } catch {
      return { reason: "the response was not JSON" };
    }
    if (!isAnswer(answer)) return { reason: "the response was not in the expected form" };
    return { answer, ms, engine: engineTime(response.headers.get("Server-Timing")) };
  } catch (error) {
    if (late) return { reason: `no answer in ${PI_TIMEOUT_MS / 1000}\u00a0seconds` };
    return { reason: `the request failed (${error.message})` };
  } finally {
    clearTimeout(timer);
  }
}

// The line above the rows of a result: "1 row", or "<n> rows" for each other count, also "0 rows".
function rowCount(n) {
  return n === 1 ? "1 row" : `${n.toLocaleString("en-US")} rows`;
}

// A time of the clock of the browser has 1 decimal, and that clock moves in steps of 0.1 ms or more: a time that
// reads 0.0 was under one step. So the line says "under 0.1" for it, and a short time never reads as no time.
// The pattern takes only a whole 0.0 right before its unit: 10.0 does not match, and a time of the Pi, with its
// 3 decimals (0.000), keeps its digits. server/page/page.js has the same function.
function underStep(note) {
  return note.replace(/(^|[^\d.])0\.0(?=\xa0ms)/g, "$1under 0.1");
}

// Shows the answer. Each text goes in as text, never as HTML.
// The note is an optional line of text below the answer, with the times of timeNote.
function show(answer, note) {
  const parts = [];
  if (!answer.ok) {
    const error = document.createElement("p");
    error.className = "error";
    error.textContent = `Error: ${answer.error}`;
    parts.push(error);
  } else {
    const rows = document.createElement("p");
    rows.className = "count";
    rows.textContent = rowCount(answer.rows.length);
    parts.push(rows);
    // A result with no row has no table, so the line "0 rows" is the whole answer.
    if (answer.rows.length > 0) {
      const table = document.createElement("table");
      for (const row of answer.rows) {
        const tr = table.insertRow();
        for (const value of row) {
          const td = tr.insertCell();
          td.textContent = value ?? "NULL";
          if (value === null) td.className = "null";
        }
      }
      parts.push(table);
    }
  }
  if (note !== undefined) {
    const source = document.createElement("p");
    source.className = "hint source";
    source.textContent = underStep(note);
    parts.push(source);
  }
  result.replaceChildren(...parts);
}

// The whole time of a run or a request, in ms of the clock of the browser, with 1 decimal: that clock moves in
// steps of 0.1 ms or more. `engine` is the time of the engine of the same answer as text, or null.
// The whole time is never shown lower than it: the step of the clock can make a whole time measure short.
function wholeTime(ms, engine) {
  const tenths = engine === null ? 0 : Math.ceil(Math.round(Number(engine) * 1000) / 100);
  return Math.max(ms, tenths / 10).toFixed(1);
}

// The line below an answer: who answered, the time of the engine, and the time of the whole run or request.
// Without a time of the engine, only the whole time. The Pi and the browser have the same form, so a visitor can compare.
// `engine` is text with the digits of its clock: 1 decimal in the browser, 3 from Server-Timing of the Pi.
// A space that does not break keeps each number on the line of its unit.
function timeNote(who, engine, whole, ms) {
  const took = engine === null ? "" : ` The engine took ${engine}\u00a0ms.`;
  return `Answered by ${who}.${took} The whole ${whole} took ${wholeTime(ms, engine)}\u00a0ms.`;
}

// Runs the SQL in the engine of the browser.
// Returns true when this run was still the newest one at its end, and so showed its answer.
async function run() {
  const number = ++newest;
  const start = performance.now();
  const answer = await execute(sql.value);
  const ms = performance.now() - start;
  // An older run that ends late does not replace the answer of a newer run.
  if (number !== newest) return false;
  const engine = typeof answer.engineMs === "number" ? answer.engineMs.toFixed(1) : null;
  show(answer, timeNote("your browser", engine, "run", ms));
  compare(sql.value, answer, number);
  return true;
}

// Runs the SQL in the engine on the Raspberry Pi. Only the button "Run on the Raspberry Pi" calls this.
async function ask() {
  const number = ++newest;
  // The comparison is of a run in the browser, so it does not stay next to an answer of the Pi.
  document.getElementById("compare").hidden = true;
  const waiting = document.createElement("p");
  waiting.className = "hint source";
  waiting.textContent = "Asking the Raspberry Pi.";
  result.replaceChildren(waiting);
  // Both requests go at once. Each engine time comes from its own Server-Timing, so the two do not slow each other's number.
  const sqliteAsked = askPi(PI_SQLITE_URL, sql.value);
  const reply = await askPi(PI_URL, sql.value);
  if (number !== newest) return;
  if (reply.answer === undefined) {
    const error = document.createElement("p");
    error.className = "error";
    error.textContent = `The Raspberry Pi did not answer: ${reply.reason}.`;
    result.replaceChildren(error);
    return;
  }
  // The answer of lekha shows at once. A slow SQLite only delays the comparison.
  show(reply.answer, timeNote("the Raspberry Pi", reply.engine, "request", reply.ms));
  const sqliteReply = await sqliteAsked;
  if (number !== newest) return;
  comparePi(sql.value, reply, sqliteReply);
}

// The comparison of a run on the Pi: lekha and SQLite on the same hardware. No plans: the Pi sends none.
function comparePi(text, reply, sqliteReply) {
  document.getElementById("plans-title").hidden = true;
  document.getElementById("plans").replaceChildren();
  document.getElementById("compare-source").textContent = PI_SOURCE;
  if (sqliteReply.answer === undefined) {
    const verdict = document.getElementById("verdict");
    verdict.className = "verdict";
    verdict.textContent = `SQLite on the Raspberry Pi did not answer: ${sqliteReply.reason}.`;
    document.getElementById("sqlite-result").replaceChildren();
    document.getElementById("bars").replaceChildren();
  } else {
    const a = reply.engine === null ? null : Number(reply.engine);
    const b = sqliteReply.engine === null ? null : Number(sqliteReply.engine);
    // As in the browser: no speed comparison when SQLite gives an error.
    const timed = a !== null && b !== null && sqliteReply.answer.ok;
    if (!timed || Math.max(a, b) < PI_MIN_MS) {
      fillCompare(text, reply.answer, sqliteReply.answer, null);
      if (timed) {
        const line = document.createElement("p");
        line.className = "hint";
        line.textContent = `Both engines took under ${PI_MIN_MS} ms. SQLite on the Pi runs behind Python, which adds a small fixed time to each script, so a short script does not compare the two engines. Try a bigger script.`;
        document.getElementById("bars").replaceChildren(line);
      }
    } else {
      fillCompare(text, reply.answer, sqliteReply.answer, { a, b, aText: `${reply.engine} ms`, bText: `${sqliteReply.engine} ms`, floor: 0.0005, tiny: 0, tinyText: "" });
    }
  }
  document.getElementById("compare").hidden = false;
}

document.getElementById("run").addEventListener("click", run);
document.getElementById("pi").addEventListener("click", ask);
sql.addEventListener("keydown", (event) => {
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
    event.preventDefault();
    run();
  }
});
for (const button of document.querySelectorAll(".examples button")) {
  button.addEventListener("click", () => {
    sql.value = button.textContent;
    run();
  });
}

// The score line. fullsuite.json comes from make_fullsuite.py: the sum of tests/slt/fullsuite.txt, SQLite's whole suite.
// score.json comes from make_map.py: the run of the test files in this repo.
// The line leads with the whole suite. It calls each counted thing a record, and one sentence says what a record is:
// a record of the harness is a query with its expected rows, or a statement that must work or must fail.
// The line has one text size. A space that does not break keeps each number with its unit, and the last two words together.
Promise.all(
  ["fullsuite.json", "score.json"].map((name) =>
    fetch(name).then((response) => {
      if (!response.ok) throw new Error(`${name}: HTTP ${response.status}`);
      return response.json();
    }),
  ),
)
  .then(([suite, score]) => {
    const count = (n) => n.toLocaleString("en-US");
    const percent = (part, digits) => ((100 * part.passed) / part.applicable).toFixed(digits);
    const link = (path, text) => {
      const a = document.createElement("a");
      a.href = `https://github.com/bettersandeep/lekha/${path}`;
      a.textContent = text;
      return a;
    };
    // Each score names where its numbers come from.
    // The build of this page ran the test files of this repo at its commit, so that score links to the commit.
    // The runner measured the whole suite on a ticket before, and wrote tests/slt/fullsuite.txt. So that score
    // links to the history of the file up to this commit: its newest change is the measurement.
    const commit = encodeURIComponent(score.generated_from_commit);
    document
      .getElementById("score")
      .append(
        `SQLite's whole test suite: ${count(suite.passed)} of ${count(suite.applicable)}\u00a0records give SQLite's answer, ` +
          `${percent(suite, 2)}%, in ${count(suite.files)} of its ${count(suite.suite_files)}\u00a0files, `,
        link(`commits/${commit}/tests/slt/fullsuite.txt`, "measured by the runner"),
        `. The test files of this repo: ${count(score.passed)} of ${count(score.applicable)}\u00a0records, ${percent(score, 1)}%, `,
        link(`commit/${commit}`, `measured at the build of ${score.generated_from_commit.slice(0, 7)}`),
        ". A record is a query with its expected rows, or a statement that must work or must\u00a0fail.",
      );
    // The caption of the score map gives the number of files of the map.
    if (Number.isSafeInteger(score.files) && score.files > 0) {
      const files = score.files === 1 ? "1\u00a0test file" : `${count(score.files)}\u00a0test files`;
      document.getElementById("map-files").textContent =
        `One square for each record of the ${files} of this repo, in file order.`;
    }
  })
  .catch((error) => {
    console.error(error);
    document.getElementById("score").textContent = "The score did not load.";
  });

// The section "How the score grew".
// journey.json comes from make_journey.py: the pass count after each merge of a pull request, oldest first.
// It also has `files`, the number of test files of the measure, and `measure_changed` for each merge.
// A file from before these two fields has none of them. Then no merge changed the measure.
// challenges.json has the days of the hackathon, and the pull requests that the post of each day names.
// Each text of the two files goes in as text, never as HTML.
(() => {
  const SVG = "http://www.w3.org/2000/svg";
  const PULL_URL = "https://github.com/bettersandeep/lekha/pull/";
  const POST_START = "https://github.com/qodo-hackathon/"; // A post is a link only when its address starts with this.
  const CHART_WIDTH = 652; // The width of the map in site.css.
  const CHART_MIN_WIDTH = 280;
  const MIN_STEP = 6; // The pixels of one merge in the chart, at least. A mark of 4 pixels and a gap of 2.
  // A diamond is 12 pixels high at each step: a circle is 6 pixels at most, with its line, so the diamond is the larger mark.
  const DIAMOND_HALF_HEIGHT = 6;
  const body = document.getElementById("journey-body");
  const count = (n) => n.toLocaleString("en-US");
  const isCount = (n) => Number.isSafeInteger(n) && n >= 0;
  const isPr = (n) => Number.isSafeInteger(n) && n > 0;
  const isObject = (value) => value !== null && typeof value === "object";

  function isJourney(value) {
    return (
      isObject(value) &&
      Array.isArray(value.merges) &&
      value.merges.length > 0 &&
      value.merges.every(
        (merge) =>
          isObject(merge) &&
          isPr(merge.pr) &&
          typeof merge.title === "string" &&
          // The two fields of the measure are not checked here: a file with none of them,
          // or with only one of them, still gives the chart. measures() reads them.
          isCount(merge.passed),
      )
    );
  }

  function isChallenges(value) {
    return (
      Array.isArray(value) &&
      value.every(
        (day) =>
          isObject(day) &&
          isCount(day.day) &&
          typeof day.title === "string" &&
          typeof day.post === "string" &&
          Array.isArray(day.prs) &&
          day.prs.every(isPr),
      )
    );
  }

  async function load(name) {
    const response = await fetch(name);
    if (!response.ok) throw new Error(`${name}: HTTP ${response.status}`);
    return response.json();
  }

  // Makes an HTML element. The text goes in as text.
  function html(name, text, className) {
    const element = document.createElement(name);
    if (text !== undefined) element.textContent = text;
    if (className !== undefined) element.className = className;
    return element;
  }

  // Makes an SVG element. Each attribute value goes in as text.
  function svg(name, attributes, text) {
    const element = document.createElementNS(SVG, name);
    for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
    if (text !== undefined) element.textContent = text;
    return element;
  }

  // The link to a pull request. The number is the only value of the files in the address.
  function pullLink(pr) {
    const link = html("a", `#${pr}`, "pr");
    link.href = `${PULL_URL}${pr}`;
    return link;
  }

  // Makes a table with a head. Each column is [title, className].
  function table(columns) {
    const element = document.createElement("table");
    const head = element.createTHead().insertRow();
    for (const [title, className] of columns) {
      const th = html("th", title, className);
      th.scope = "col";
      head.append(th);
    }
    return { element, rows: element.createTBody() };
  }

  // A table can be wider than a small screen. Then this box scrolls, and the keyboard can reach it.
  function scrollBox(element, label) {
    const box = html("div", undefined, "scroll");
    box.tabIndex = 0;
    box.setAttribute("role", "region");
    box.setAttribute("aria-label", label);
    box.append(element);
    return box;
  }

  // The change of each merge from the merge before it, or null for the first merge.
  function changes(merges) {
    return merges.map((merge, i) => (i === 0 ? null : merge.passed - merges[i - 1].passed));
  }

  // What each merge did to the measure: "" when it did not change it, and a text when it did.
  // With a changed measure, a different pass count is not a gain or a loss of the engine.
  // The text is for a merge with `measure_changed`. It says "took out" when the merge has fewer files than the one before.
  // Only `measure_changed: true` gives a text. A merge without it, or with a different value, is drawn as before the field.
  // `files` counts only when it is a count for this merge and for the one before. If not, the text is "added".
  function measures(merges) {
    return merges.map((merge, i) => {
      if (merge.measure_changed !== true) return "";
      if (i > 0 && isCount(merge.files) && isCount(merges[i - 1].files) && merge.files < merges[i - 1].files) {
        return "took a test file out of the measure";
      }
      return "added a test file to the measure";
    });
  }

  // The text of one merge, for the mouse and for a screen reader.
  // `measure` is the text of measures() for this merge.
  function describe(merge, change, measure) {
    const title = merge.title === "" ? "" : `: ${merge.title}`;
    let tail = "";
    if (change !== null && change > 0) tail = `, ${count(change)} more than before`;
    else if (change === 0) tail = ", no change";
    else if (change !== null) tail = `, ${count(-change)} fewer than before`;
    const records = measure.startsWith("added") ? "more records are" : "fewer records are";
    const note = measure === "" ? "" : ` This merge ${measure}, so ${records} counted.`;
    return `Pull request #${merge.pr}${title}. ${count(merge.passed)}\u00a0records pass${tail}.${note}`;
  }

  // Draws the chart for a space in pixels. One unit of the SVG is one pixel, so the text keeps its size.
  // Each merge has MIN_STEP pixels at least, so the chart can be wider than the space. Then its box scrolls.
  // Each mark is at most `half` wide on each side of its middle, so two marks next to each other have a gap of 2 pixels
  // at least. Only the height of a diamond is more than `half`.
  // The labels of the axis are in a column of their own, which stays at the left side of the box when the chart scrolls.
  // It returns the column and the chart.
  function chart(merges, space) {
    const height = 220;
    const left = 4;
    const right = 12;
    const top = 18;
    const bottom = 28;
    const most = Math.max(...merges.map((merge) => merge.passed));
    // ponytail: 8 pixels for each character of the widest label, more than a character of 12px text needs.
    const gutter = 8 * count(most).length + 10;
    const step = Math.max(MIN_STEP, (space - gutter - left - right) / merges.length);
    const width = Math.ceil(left + right + step * merges.length);
    const half = Math.min(6, (step - 2) / 2);
    const fixed = (n) => String(Math.round(n * 10) / 10);
    const x = (i) => fixed(left + (i + 0.5) * step);
    // When each count is 0, the line is at the bottom.
    const y = (passed) => fixed(top + (height - top - bottom) * (1 - passed / Math.max(1, most)));
    const delta = changes(merges);
    const measure = measures(merges);
    // A merge that changed the measure does not count as a merge that raised the score.
    const raised = delta.filter((change, i) => change !== null && change > 0 && measure[i] === "").length;
    const changed = measure.filter((text) => text !== "").length;
    const first = merges[0];
    const last = merges[merges.length - 1];
    const root = svg("svg", {
      viewBox: `0 0 ${width} ${height}`,
      width,
      height,
      role: "group",
      "aria-label":
        `Chart: the pass count after each of ${count(merges.length)} merged pull requests, in order. ` +
        `It starts at ${count(first.passed)} with pull request #${first.pr} and ends at ${count(last.passed)} with pull request #${last.pr}. ` +
        `${count(raised)} of the merges raised the score.` +
        (changed === 0 ? "" : ` ${count(changed)} of the merges changed the test files of the measure.`),
    });

    // The axes. The marks have the same numbers, so a screen reader does not need this part.
    const axes = svg("g", { "aria-hidden": "true" });
    const labels = svg("svg", { class: "labels", viewBox: `0 0 ${gutter} ${height}`, width: gutter, height, "aria-hidden": "true" });
    // A label ends 10 pixels left of the line (6 in its column and 4 in the chart), and the first mark starts right of
    // the line, so they never touch.
    for (const passed of most === 0 ? [0] : [0, most]) {
      axes.append(svg("line", { class: "axis", x1: left, x2: width - right, y1: y(passed), y2: y(passed) }));
      labels.append(svg("text", { x: gutter - 6, y: y(passed), dy: "0.35em", "text-anchor": "end" }, count(passed)));
    }
    axes.append(svg("text", { x: left, y: height - 9 }, `#${first.pr}`));
    if (merges.length > 1) {
      axes.append(svg("text", { x: width - right, y: height - 9, "text-anchor": "end" }, `#${last.pr}`));
    }
    root.append(axes);

    // One step for each merge: the line goes to the merge, then up or down to its pass count.
    let path = `M${left} ${y(first.passed)}`;
    merges.forEach((merge, i) => {
      path += `H${x(i)}V${y(merge.passed)}`;
    });
    root.append(svg("path", { class: "steps", d: `${path}H${width - right}`, "aria-hidden": "true" }));

    // One mark for each merge. The <title> is the text that the mouse shows.
    merges.forEach((merge, i) => {
      const label = describe(merge, delta[i], measure[i]);
      const mark = svg("g", { role: "img", "aria-label": label });
      mark.append(
        svg("title", {}, label),
        svg("rect", { class: "hit", x: fixed(left + i * step), y: 0, width: fixed(step), height }),
      );
      if (measure[i] !== "") {
        // A full square, also when the sum went up: the measure changed, so this is not a gain of the engine.
        const s = fixed(Math.min(5, half));
        const side = fixed(2 * Math.min(5, half));
        mark.append(svg("path", { class: "measure", d: `M${x(i)} ${y(merge.passed)}m-${s} -${s}h${side}v${side}h-${side}z` }));
      } else if (delta[i] !== null && delta[i] > 0) {
        // `half` wide on each side, so the diamond keeps the gap to the next mark. DIAMOND_HALF_HEIGHT high on each
        // side at each step, so it is larger than a circle also at 6 pixels for each merge.
        const d = fixed(half);
        const h = fixed(DIAMOND_HALF_HEIGHT);
        mark.append(svg("path", { class: "up", d: `M${x(i)} ${y(merge.passed)}m0 -${h}l${d} ${h}l-${d} ${h}l-${d} -${h}z` }));
      } else {
        mark.append(svg("circle", { class: "flat", cx: x(i), cy: y(merge.passed), r: fixed(Math.min(2.5, half)) }));
      }
      root.append(mark);
    });
    return [labels, root];
  }

  // The chart with its text. It draws again when the width of the page changes.
  // On a narrow screen the chart is wider than its box, and the box scrolls. The keyboard can reach it.
  // The box opens scrolled to its end, at the newest merge, and a line under it says that it scrolls.
  function chartFigure(merges) {
    const figure = html("figure", undefined, "chart");
    const holder = html("div", undefined, "scroll");
    holder.tabIndex = 0;
    holder.setAttribute("role", "region");
    holder.setAttribute("aria-label", "The chart. The box scrolls when the chart is wider than the screen.");
    const first = merges[0];
    const last = merges[merges.length - 1];
    // The text of the square is there only when the file has the fields of the measure.
    // A square is also the mark of a merge that took a test file out. The text says so when the list has such a merge,
    // so it never gives a square a different reason than the text of that mark and the list "All merges".
    let square = "";
    if (merges.some((merge) => merge.measure_changed !== undefined)) {
      square = measures(merges).some((text) => text.startsWith("took"))
        ? "■ A full square is a merge that changed the test files of the measure. " +
          "It added a test file, so more records are counted, or it took a test file out, so fewer records are counted. " +
          "The text of each square says which of the two. "
        : "■ A full square is a merge that added a test file to the measure, so more records are counted. ";
      square += "It does not count as a merge that raised the score. ";
    }
    const caption = html(
      "figcaption",
      `One step for each merged pull request, in order, from #${first.pr} (${count(first.passed)}) to #${last.pr} (${count(last.passed)}). ` +
        "The height is the number of test records that pass after the merge. " +
        "◆ A large full diamond is a merge that raised the score. ○ A small open circle is a merge that did not. " +
        square +
        'The list "All merges" below has the same numbers as text.',
    );
    // A visible line for each visitor when the chart is wider than its box. The label of the box is only for a screen reader.
    const sideways = html(
      "p",
      "Scroll the chart sideways: it opens at the newest merge, and the older merges are on its left.",
      "hint",
    );
    sideways.hidden = true;
    figure.append(holder, sideways, caption);
    let drawn = 0;
    const draw = () => {
      const box = Math.floor(holder.clientWidth) || CHART_WIDTH;
      const space = Math.max(CHART_MIN_WIDTH, Math.min(CHART_WIDTH, box));
      if (space !== drawn) {
        drawn = space;
        holder.replaceChildren(...chart(merges, space));
        // The newest merge is on the right, so the box opens at its end.
        holder.scrollLeft = holder.scrollWidth;
      }
      // Also when the chart did not change: a box narrower than CHART_MIN_WIDTH gets narrower with the same chart.
      sideways.hidden = holder.scrollWidth <= holder.clientWidth;
    };
    return { figure, draw, holder };
  }

  // One row for each day: the day, its post, its pull requests,
  // and the pass count after the newest of them that is in journey.json.
  function dayTable(merges, days) {
    const position = new Map(merges.map((merge, i) => [merge.pr, i]));
    const { element, rows } = table([
      ["Day", "number"],
      ["Challenge"],
      ["Pull requests"],
      ["Pass count", "number"],
    ]);
    for (const day of days) {
      const row = rows.insertRow();
      const head = html("th", String(day.day), "number");
      head.scope = "row";
      row.append(head);
      const title = row.insertCell();
      if (day.post.startsWith(POST_START)) {
        const link = html("a", day.title);
        link.href = day.post;
        title.append(link);
      } else {
        title.textContent = day.title;
      }
      const pulls = row.insertCell();
      let newest = -1;
      day.prs.forEach((pr, i) => {
        if (i > 0) pulls.append(" ");
        pulls.append(pullLink(pr));
        // A pull request that is not in journey.json does not count.
        newest = Math.max(newest, position.get(pr) ?? -1);
      });
      const passed = row.insertCell();
      passed.className = "number";
      if (newest >= 0) passed.textContent = count(merges[newest].passed);
    }
    return scrollBox(element, "The days of the hackathon");
  }

  // The list of all merges, oldest first, in a closed <details> element.
  function mergeList(merges) {
    const details = html("details");
    details.append(html("summary", `All merges (${count(merges.length)})`));
    const { element, rows } = table([["Pull request"], ["Title"], ["Pass count", "number"], ["Change", "number"]]);
    const delta = changes(merges);
    const measure = measures(merges);
    merges.forEach((merge, i) => {
      const row = rows.insertRow();
      row.insertCell().append(pullLink(merge.pr));
      row.insertCell().textContent = merge.title;
      const passed = row.insertCell();
      passed.className = "number";
      passed.textContent = count(merge.passed);
      const change = row.insertCell();
      // The change shows only when the count went up.
      const up = delta[i] !== null && delta[i] > 0 ? `+${count(delta[i])}` : "";
      if (measure[i] === "") {
        change.className = "number";
        change.textContent = up;
      } else {
        // The text says why the count is different: this is not a gain of the engine.
        change.className = "measure";
        change.textContent = up === "" ? measure[i] : `${up}, ${measure[i]}`;
      }
    });
    details.append(scrollBox(element, "All merges, oldest first"));
    return details;
  }

  Promise.all([load("journey.json"), load("challenges.json")])
    .then(([journey, days]) => {
      if (!isJourney(journey)) throw new Error("journey.json is not in the expected form");
      if (!isChallenges(days)) throw new Error("challenges.json is not in the expected form");
      const { figure, draw, holder } = chartFigure(journey.merges);
      body.replaceChildren(
        figure,
        html(
          "p",
          "The table has one row for each day of the hackathon, and its last column is the score after the newest pull request that the post of that day names.",
        ),
        dayTable(journey.merges, days),
        mergeList(journey.merges),
      );
      // The chart is in the page now, so its width is known.
      draw();
      if (typeof ResizeObserver === "function") new ResizeObserver(draw).observe(holder);
    })
    .catch((error) => {
      console.error(error);
      body.replaceChildren(html("p", "The history did not load.", "error"));
    });
})();

// On load, the page runs the SQL in the box.
// A test hook: each ?q=<sql> in the URL runs on load, in order.
// A run or a request to the Pi that the visitor starts ends this loop,
// so a later query of the link does not replace the visitor's SQL or answer.
(async () => {
  const queries = new URLSearchParams(location.search).getAll("q");
  for (const query of queries.length ? queries : [sql.value]) {
    sql.value = query;
    if (!(await run())) break;
  }
})();


// ---- The comparison with real SQLite, in the browser ----
// sql.js is SQLite 3.45.2 compiled to WebAssembly, in vendor/sql.js/ (pinned, with its sums in its README).
// After each "Run in your browser", the page runs the same script in a new SQLite database, shows its answer, says whether
// it is the same as lekha's, compares the two engine times, and shows how each engine ran the last statement.
// One decimal for a time or a ratio of the comparison, the step of the clock of the browser.
const oneDecimal = (x) => (Math.round(x * 10) / 10).toLocaleString("en-US", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
let sqliteReady = null;
function loadSqlite() {
  if (sqliteReady === null) {
    sqliteReady = new Promise((resolve, reject) => {
      const tag = document.createElement("script");
      tag.src = "vendor/sql.js/sql-wasm.js";
      tag.onload = () => window.initSqlJs({ locateFile: (file) => `vendor/sql.js/${file}` }).then(resolve, reject);
      tag.onerror = () => reject(new Error("sql.js did not load"));
      document.head.append(tag);
    });
  }
  return sqliteReady;
}

// Splits a script at each ; that is not inside a quoted text. Empty statements are dropped.
function statements(text) {
  const out = [];
  let current = "";
  let quote = null;
  for (const char of text) {
    if (quote !== null) {
      if (char === quote) quote = null;
    } else if (char === "'" || char === '"') {
      quote = char;
    } else if (char === ";") {
      if (current.trim() !== "") out.push(current.trim());
      current = "";
      continue;
    }
    current += char;
  }
  if (current.trim() !== "") out.push(current.trim());
  return out;
}

// Runs the script in a new SQLite database, one statement at a time, as lekha does.
// Returns { ok, rows } or { ok: false, error, at } with the rows of the last statement, and the time of the statements.
function runSqlite(SQL, text) {
  const parts = statements(text);
  const db = new SQL.Database();
  let rows = [];
  let ms = 0;
  try {
    for (let i = 0; i < parts.length; i++) {
      const start = performance.now();
      let result;
      try {
        result = db.exec(parts[i]);
      } catch (error) {
        return { ok: false, error: `statement ${i + 1}: ${error.message}`, ms };
      }
      ms += performance.now() - start;
      rows = result.length === 0 ? [] : result[result.length - 1].values;
    }
    return { ok: true, rows: rows.map((row) => row.map((value) => (value === null ? null : String(value)))), ms };
  } finally {
    db.close();
  }
}

// SQLite's plan of the last statement, after the statements before it ran in a new database.
// Each line of EXPLAIN QUERY PLAN is put in plain words; the raw line stays next to it.
function sqlitePlan(SQL, text) {
  const parts = statements(text);
  if (parts.length === 0) return [];
  const last = parts[parts.length - 1];
  if (!/^\s*(SELECT|WITH|UPDATE|DELETE|INSERT|REPLACE)\b/i.test(last)) return [];
  const db = new SQL.Database();
  try {
    for (const part of parts.slice(0, -1)) {
      try {
        db.exec(part);
      } catch {
        return [];
      }
    }
    const result = db.exec(`EXPLAIN QUERY PLAN ${last}`);
    return result.length === 0 ? [] : result[0].values.map((row) => String(row[3]));
  } catch {
    return [];
  } finally {
    db.close();
  }
}

function plainStep(detail) {
  let m;
  if ((m = /^SEARCH (\S+)(?: AS \S+)? USING INTEGER PRIMARY KEY/.exec(detail))) return `finds the rows of ${m[1]} by its key, without reading the others`;
  if ((m = /^SEARCH (\S+)(?: AS \S+)? USING (?:COVERING )?INDEX (\S+)/.exec(detail))) return `finds the rows of ${m[1]} with the index ${m[2]}, without reading the others`;
  if ((m = /^SCAN (\S+)(?: AS \S+)? USING (?:COVERING )?INDEX (\S+)/.exec(detail))) return `reads all rows of ${m[1]} in the order of the index ${m[2]}`;
  if ((m = /^SCAN (CONSTANT ROW)/.exec(detail))) return "computes the values, with no table";
  if ((m = /^SCAN (\S+)/.exec(detail))) return `reads every row of ${m[1]}`;
  if (/TEMP B-TREE FOR ORDER BY/.test(detail)) return "sorts the result";
  if (/TEMP B-TREE FOR GROUP BY/.test(detail)) return "sorts the rows to make the groups";
  if (/TEMP B-TREE FOR DISTINCT/.test(detail)) return "removes the rows that are the same";
  if (/SUBQUERY/.test(detail)) return "runs a subquery";
  if (/COMPOUND/.test(detail)) return "joins the results of the parts";
  return detail.toLowerCase();
}

// The same value in both engines: numbers are compared as numbers, so 2 and 2.0 are the same.
function sameValue(a, b) {
  if (a === null || b === null) return a === b;
  const x = Number(a);
  const y = Number(b);
  if (a.trim() !== "" && b.trim() !== "" && !Number.isNaN(x) && !Number.isNaN(y)) return Math.abs(x - y) <= 1e-9 * Math.max(1, Math.abs(x), Math.abs(y));
  return a === b;
}
function sameRows(a, b) {
  return a.length === b.length && a.every((row, i) => row.length === b[i].length && row.every((v, j) => sameValue(v, b[i][j])));
}
function key(row) {
  return JSON.stringify(row.map((v) => (v === null ? null : Number.isNaN(Number(v)) ? v : Number(v))));
}

function verdictOf(lekha, sqlite, ordered) {
  if (!lekha.ok && !sqlite.ok) return ["same", "Same as SQLite: both engines give an error."];
  if (!lekha.ok) return ["unsupported", "lekha does not support this yet, and says so. SQLite answers it."];
  if (!sqlite.ok) return ["different", "Different: SQLite gives an error, and lekha gives an answer."];
  if (sameRows(lekha.rows, sqlite.rows)) return ["same", "Same answer as SQLite."];
  if (!ordered && lekha.rows.length === sqlite.rows.length) {
    const a = lekha.rows.map(key).sort();
    const b = sqlite.rows.map(key).sort();
    if (a.every((k, i) => k === b[i])) return ["same", "Same rows as SQLite, in another order. With no ORDER BY, SQL allows any order."];
  }
  return ["different", "Different from SQLite."];
}

function table(rows) {
  const t = document.createElement("table");
  for (const row of rows) {
    const tr = t.insertRow();
    for (const value of row) {
      const td = tr.insertCell();
      td.textContent = value ?? "NULL";
      if (value === null) td.className = "null";
    }
  }
  return t;
}

function bar(name, ms, max, label) {
  const line = document.createElement("div");
  line.className = "bar";
  const who = document.createElement("span");
  who.className = "who";
  who.textContent = name;
  const track = document.createElement("span");
  track.className = "track";
  const fill = document.createElement("span");
  fill.className = `fill ${name === "lekha" ? "lekha" : "sqlite"}`;
  fill.style.width = `${max > 0 ? Math.max(2, (100 * ms) / max) : 2}%`;
  track.append(fill);
  const time = document.createElement("span");
  time.className = "time";
  time.textContent = label;
  line.append(who, track, time);
  return line;
}

// The verdict, the rows of SQLite where they differ, and a bar for each engine time.
// `times` is { a, b, aText, bText, floor, tiny, tinyText }: the times of lekha and SQLite in ms and as text,
// the least time to divide by, and the time under which the clock is too coarse to compare, with its line. It is null when there is no time.
// Returns the last statement of the script.
function fillCompare(text, lekha, sqlite, times) {
  const parts = statements(text);
  const last = parts.length > 0 ? parts[parts.length - 1] : "";
  const ordered = /\bORDER\s+BY\b/i.test(last);

  const [kind, words] = verdictOf(lekha, sqlite, ordered);
  const verdict = document.getElementById("verdict");
  verdict.className = `verdict ${kind}`;
  verdict.textContent = (kind === "same" ? "✓ " : kind === "different" ? "✗ " : "• ") + words;

  const side = [];
  if (sqlite.ok) {
    const count = document.createElement("p");
    count.className = "count";
    count.textContent = `SQLite: ${rowCount(sqlite.rows.length)}`;
    side.push(count);
    if (sqlite.rows.length > 0 && kind !== "same") side.push(table(sqlite.rows));
  } else {
    const error = document.createElement("p");
    error.className = "error";
    error.textContent = `SQLite: ${sqlite.error}`;
    side.push(error);
  }
  document.getElementById("sqlite-result").replaceChildren(...side);

  const bars = [];
  if (times !== null) {
    const { a, b, aText, bText, floor, tiny, tinyText } = times;
    const max = Math.max(a, b);
    bars.push(bar("lekha", a, max, aText), bar("SQLite", b, max, bText));
    const line = document.createElement("p");
    line.className = "hint";
    if (a < tiny && b < tiny) line.textContent = tinyText;
    else if (a > b * 1.1) line.textContent = `SQLite was ${oneDecimal(a / Math.max(b, floor))} times faster on this script.`;
    else if (b > a * 1.1) line.textContent = `lekha was ${oneDecimal(b / Math.max(a, floor))} times faster on this script.`;
    else line.textContent = "About the same time.";
    bars.push(line);
  }
  document.getElementById("bars").replaceChildren(...bars);
  return last;
}

async function compare(text, lekha, number) {
  const panel = document.getElementById("compare");
  let SQL;
  try {
    SQL = await loadSqlite();
  } catch {
    panel.hidden = true;
    return;
  }
  if (number !== newest) return;
  runSqlite(SQL, text); // The first run of a new module is slow, as for lekha: a warm-up with no time.
  const sqlite = runSqlite(SQL, text);
  const plan = sqlitePlan(SQL, text);
  const show1 = (ms) => (ms < 0.1 ? "under 0.1 ms" : `${oneDecimal(ms)} ms`);
  const times = typeof lekha.engineMs === "number" && sqlite.ok
    ? { a: lekha.engineMs, b: sqlite.ms, aText: show1(lekha.engineMs), bText: show1(sqlite.ms), floor: 0.05, tiny: 0.1,
        tinyText: "Both took under 0.1 ms, too short for the clock of the browser. Try a bigger script." }
    : null;
  const last = fillCompare(text, lekha, sqlite, times);
  document.getElementById("plans-title").hidden = false;
  document.getElementById("compare-source").textContent = BROWSER_SOURCE;

  const plans = [];
  const sqliteBox = document.createElement("div");
  sqliteBox.className = "plan";
  const h1 = document.createElement("p");
  h1.className = "who";
  h1.textContent = "SQLite";
  sqliteBox.append(h1);
  if (plan.length === 0) {
    const p = document.createElement("p");
    p.className = "hint";
    p.textContent = "No plan for this statement.";
    sqliteBox.append(p);
  } else {
    const list = document.createElement("ol");
    for (const detail of plan) {
      const li = document.createElement("li");
      li.textContent = plainStep(detail);
      const raw = document.createElement("code");
      raw.textContent = detail;
      li.append(" ", raw);
      list.append(li);
    }
    sqliteBox.append(list);
  }
  const lekhaBox = document.createElement("div");
  lekhaBox.className = "plan";
  const h2 = document.createElement("p");
  h2.className = "who";
  h2.textContent = "lekha";
  const p2 = document.createElement("p");
  p2.textContent = /\bFROM\b/i.test(last)
    ? "reads the rows of each table of the statement one by one, and keeps the rows that the WHERE keeps. It uses a key or an index only for a SELECT on one table with = or IN and numbers, on the INTEGER PRIMARY KEY or on the first column of an index of an INTEGER or FLOAT column. In each other case, also in joins, UPDATE and DELETE, it reads every row."
    : "computes the values, with no table.";
  lekhaBox.append(h2, p2);
  plans.push(lekhaBox, sqliteBox);
  document.getElementById("plans").replaceChildren(...plans);
  panel.hidden = false;
}
