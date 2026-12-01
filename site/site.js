// The playground. The engine is lekha.wasm. This page loads no other code.
// The button "Ask the Pi" sends the SQL to the same engine on a Raspberry Pi.

const MAX_SQL = 2000; // Bytes: MAX_SCRIPT_BYTES of src/public.rs. A test of wasm/ checks it.
// The address of the engine on the Raspberry Pi. It is the server of server/.
const PI_URL = "https://lekha.bettersandeep.com/query";
const PI_TIMEOUT_MS = 5000;
const sql = document.getElementById("sql");
const result = document.getElementById("result");
const compiled = fetch("lekha.wasm")
  .then((response) => response.arrayBuffer())
  .then((bytes) => WebAssembly.compile(bytes));
let engine = null;
let newest = 0; // The number of the newest run.

// Returns { ok: true, rows } or { ok: false, error }.
// When the engine ran, the answer also has engineMs: the milliseconds of the call of `run` of
// lekha.wasm, which runs the script and writes the JSON of the answer.
// The browser rounds performance.now(), for example to 0.1 ms or to 1 ms, so a short script can give 0.
async function execute(text) {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length > MAX_SQL) {
    return { ok: false, error: `The SQL is longer than ${MAX_SQL} bytes.` };
  }
  try {
    engine ??= (await WebAssembly.instantiate(await compiled)).exports;
  } catch (error) {
    return { ok: false, error: `The engine did not load: ${error.message}` };
  }
  const { memory, alloc, dealloc, run } = engine;
  try {
    const input = alloc(bytes.length);
    new Uint8Array(memory.buffer, input, bytes.length).set(bytes);
    const start = performance.now();
    const packed = run(input, bytes.length);
    const engineMs = performance.now() - start;
    dealloc(input, bytes.length);
    const output = Number(packed >> 32n);
    const length = Number(packed & 0xffffffffn);
    const json = new TextDecoder().decode(new Uint8Array(memory.buffer, output, length));
    dealloc(output, length);
    return { ...JSON.parse(json), engineMs };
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
// whole request and the time of the engine on the Pi (null when the header is missing),
// or { reason } when the Pi did not answer.
// The body is a string, so the request is a simple CORS request with no preflight.
async function askPi(text) {
  const control = new AbortController();
  let late = false;
  // The limit covers the full request: the headers and the body of the response.
  const timer = setTimeout(() => {
    late = true;
    control.abort();
  }, PI_TIMEOUT_MS);
  const start = performance.now();
  try {
    const response = await fetch(PI_URL, {
      method: "POST",
      body: text,
      signal: control.signal,
      credentials: "omit",
      cache: "no-store",
    });
    if (response.status !== 200) return { reason: `the status was ${response.status}` };
    const body = await response.text();
    const ms = Math.round(performance.now() - start);
    let answer;
    try {
      answer = JSON.parse(body);
    } catch {
      return { reason: "the response was not JSON" };
    }
    if (!isAnswer(answer)) return { reason: "the response was not in the expected form" };
    return { answer, ms, engine: engineTime(response.headers.get("Server-Timing")) };
  } catch (error) {
    if (late) return { reason: `no answer in ${PI_TIMEOUT_MS / 1000} seconds` };
    return { reason: `the request failed (${error.message})` };
  } finally {
    clearTimeout(timer);
  }
}

// The line above the rows of a result: "1 row", or "<n> rows" for each other count, also "0 rows".
function rowCount(n) {
  return n === 1 ? "1 row" : `${n.toLocaleString("en-US")} rows`;
}

// Shows the answer. Each text goes in as text, never as HTML.
// The note is an optional line of text below the answer.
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
    source.textContent = note;
    parts.push(source);
  }
  result.replaceChildren(...parts);
}

// The line below an answer: who answered, the time of the engine, and the time of the whole run or request.
// Without a time of the engine, only the whole time. The Pi and the browser have the same form, so a visitor can compare.
function timeNote(who, engine, whole, ms) {
  const took = engine === null ? "" : ` The engine took ${engine} ms.`;
  return `Answered by ${who}.${took} The whole ${whole} took ${ms} ms.`;
}

// Runs the SQL in the engine of the browser.
// Returns true when this run was still the newest one at its end, and so showed its answer.
async function run() {
  const number = ++newest;
  const start = performance.now();
  const answer = await execute(sql.value);
  const ms = Math.round(performance.now() - start);
  // An older run that ends late does not replace the answer of a newer run.
  if (number !== newest) return false;
  const engine = typeof answer.engineMs === "number" ? answer.engineMs.toFixed(3) : null;
  show(answer, timeNote("your browser", engine, "run", ms));
  return true;
}

// Runs the SQL in the engine on the Raspberry Pi. Only the button "Ask the Pi" calls this.
async function ask() {
  const number = ++newest;
  const waiting = document.createElement("p");
  waiting.className = "hint source";
  waiting.textContent = "Asking the Raspberry Pi.";
  result.replaceChildren(waiting);
  const reply = await askPi(sql.value);
  if (number !== newest) return;
  if (reply.answer === undefined) {
    const error = document.createElement("p");
    error.className = "error";
    error.textContent = `The Raspberry Pi did not answer: ${reply.reason}.`;
    result.replaceChildren(error);
    return;
  }
  show(reply.answer, timeNote("the Raspberry Pi", reply.engine, "request", reply.ms));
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
    const percent = (part) => ((100 * part.passed) / part.applicable).toFixed(2);
    const link = (path, text) => {
      const a = document.createElement("a");
      a.href = `https://github.com/bettersandeep/lekha/${path}`;
      a.textContent = text;
      return a;
    };
    const small = (...parts) => {
      const note = document.createElement("small");
      note.className = "commit";
      note.append(...parts);
      return note;
    };
    // The deployment measured only the repo's test files, at this commit. So the commit follows that score
    // only. The counts of the whole suite are the checked-in tests/slt/fullsuite.txt, with no commit of their
    // measurement, so their note links to that file at this commit.
    const commit = encodeURIComponent(score.generated_from_commit);
    const measured = small(" (measured at commit ", link(`commit/${commit}`, score.generated_from_commit.slice(0, 7)), ")");
    const source = small(
      "The counts of the whole suite are the ones of ",
      link(`blob/${commit}/tests/slt/fullsuite.txt`, "tests/slt/fullsuite.txt"),
      ".",
    );
    document
      .getElementById("score")
      .append(
        `${count(suite.passed)} of ${count(suite.applicable)} records of SQLite's whole test suite give SQLite's answer: ${percent(suite)}%, ` +
          `in ${count(suite.files)} of its ${count(suite.suite_files)} files. ` +
          `In the test files of this repo: ${count(score.passed)} of ${count(score.applicable)} records, ${percent(score)}%`,
        measured,
        ". A record is a query with its expected rows, or a statement that must work or must fail. ",
        source,
      );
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
    return `Pull request #${merge.pr}${title}. ${count(merge.passed)} records pass${tail}.${note}`;
  }

  // Draws the chart for a width in pixels. One unit of the SVG is one pixel, so the text keeps its size.
  function chart(merges, width) {
    const height = 220;
    const left = 56;
    const right = 12;
    const top = 18;
    const bottom = 28;
    const most = Math.max(...merges.map((merge) => merge.passed));
    const step = (width - left - right) / merges.length;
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
    for (const passed of most === 0 ? [0] : [0, most]) {
      axes.append(
        svg("line", { class: "axis", x1: left, x2: width - right, y1: y(passed), y2: y(passed) }),
        svg("text", { x: left - 8, y: y(passed), dy: "0.35em", "text-anchor": "end" }, count(passed)),
      );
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
        mark.append(svg("path", { class: "measure", d: `M${x(i)} ${y(merge.passed)}m-5 -5h10v10h-10z` }));
      } else if (delta[i] !== null && delta[i] > 0) {
        mark.append(svg("path", { class: "up", d: `M${x(i)} ${y(merge.passed)}m0 -6l6 6l-6 6l-6 -6z` }));
      } else {
        mark.append(svg("circle", { class: "flat", cx: x(i), cy: y(merge.passed), r: 2.5 }));
      }
      root.append(mark);
    });
    return root;
  }

  // The chart with its text. It draws again when the width of the page changes.
  function chartFigure(merges) {
    const figure = html("figure", undefined, "chart");
    const holder = html("div");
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
    figure.append(holder, caption);
    let drawn = 0;
    const draw = () => {
      const space = Math.floor(holder.clientWidth) || CHART_WIDTH;
      const width = Math.max(CHART_MIN_WIDTH, Math.min(CHART_WIDTH, space));
      if (width === drawn) return;
      drawn = width;
      holder.replaceChildren(chart(merges, width));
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
