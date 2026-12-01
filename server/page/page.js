// The home page of lekha-server. "Run" sends the SQL to POST /query of this server.
// This page loads no other code and talks to no other host.

const TIMEOUT_MS = 5000;
// The limit of this server for the SQL, in bytes of UTF-8. It is MAX_BODY of server/src/lib.rs.
const MAX_BODY = 2000;
const TOO_LONG = `The SQL is longer than ${MAX_BODY.toLocaleString("en-US")}\u00a0bytes`;
const sql = document.getElementById("sql");
const result = document.getElementById("result");
let newest = 0; // The number of the newest run.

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

// The time of the engine from the header Server-Timing of POST /query: "engine;dur=0.412".
// Returns the number as the server wrote it, with 3 decimals, or null when it is not there.
function engineTime(header) {
  const match = /(?:^|,)\s*engine;dur=(\d+\.\d{3})\s*(?:,|$)/.exec(header ?? "");
  return match === null ? null : match[1];
}

// Sends the SQL to this server.
// Returns { answer, ms, engine } with an answer of POST /query, the milliseconds of the whole
// request as the browser measured them, and the time of the engine (null when the header is missing),
// or { reason } when the server did not answer.
async function ask(text) {
  // The server refuses a body that is too long from the headers and closes the connection.
  // A browser that is still sending can then see a failed request and not the status 413
  // (server/README.md, "Limits"). So the page measures the SQL too.
  const tooLong = new TextEncoder().encode(text).length > MAX_BODY;
  const control = new AbortController();
  let late = false;
  // The limit covers the full request: the headers and the body of the response.
  const timer = setTimeout(() => {
    late = true;
    control.abort();
  }, TIMEOUT_MS);
  const start = performance.now();
  try {
    const response = await fetch("/query", {
      method: "POST",
      body: text,
      signal: control.signal,
      cache: "no-store",
    });
    if (response.status === 413) return { reason: `the status was 413. ${TOO_LONG}` };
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
    const reason = late
      ? `no answer in ${TIMEOUT_MS / 1000}\u00a0seconds`
      : `the request failed (${error.message})`;
    // No status came. When the SQL is too long, that is the likely cause, so say it.
    return { reason: tooLong ? `${reason}. ${TOO_LONG}` : reason };
  } finally {
    clearTimeout(timer);
  }
}

// A paragraph with the text. Each text goes into the page as text, never as markup.
function paragraph(className, text) {
  const p = document.createElement("p");
  p.className = className;
  p.textContent = text;
  return p;
}

// The line above the rows of a result: "1 row", or "<n> rows" for each other count, also "0 rows".
// The same as site/site.js.
function rowCount(n) {
  return n === 1 ? "1 row" : `${n.toLocaleString("en-US")} rows`;
}

// The whole time of the request, in ms of the clock of the browser, with 1 decimal: that clock moves
// in steps of 0.1 ms or more. `engine` is the time of the engine of the same answer as text, or null.
// The whole time is never shown lower than it: the step of the clock can make a whole time measure short.
// The same as site/site.js.
function wholeTime(ms, engine) {
  const tenths = engine === null ? 0 : Math.ceil(Math.round(Number(engine) * 1000) / 100);
  return Math.max(ms, tenths / 10).toFixed(1);
}

// The line below an answer: who answered, the time of the engine, and the time of the whole
// request. Without the header, only the time of the whole request.
// The time of the engine is the text of the header, with its 3 decimals.
// A space that does not break keeps each number on the line of its unit.
function timeNote(engine, ms) {
  const took = engine === null ? "" : ` The engine took ${engine}\u00a0ms.`;
  return `Answered by the Raspberry Pi.${took} The whole request took ${wholeTime(ms, engine)}\u00a0ms.`;
}

// A time of the clock of the browser has 1 decimal, and that clock moves in steps of 0.1 ms or more: a time that
// reads 0.0 was under one step. So the line says "under 0.1" for it, and a short time never reads as no time.
// The pattern takes only a whole 0.0 right before its unit: 10.0 does not match, and a time of the engine, with its
// 3 decimals (0.000), keeps its digits. The same as site/site.js.
function underStep(note) {
  return note.replace(/(^|[^\d.])0\.0(?=\xa0ms)/g, "$1under 0.1");
}

// Shows the answer of the engine: a line with the row count and the rows as a table,
// or the error in a box of its own.
function show(answer, ms, engine) {
  const parts = [];
  if (!answer.ok) {
    parts.push(paragraph("error", `Error: ${answer.error}`));
  } else {
    parts.push(paragraph("count", rowCount(answer.rows.length)));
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
  parts.push(paragraph("hint source", timeNote(engine, ms)));
  // The line of the times is the last part.
  const note = parts[parts.length - 1];
  note.textContent = underStep(note.textContent);
  result.replaceChildren(...parts);
}

// Runs the SQL of the box on this server.
async function run() {
  const number = ++newest;
  result.replaceChildren(paragraph("hint source", "Asking the server."));
  const reply = await ask(sql.value);
  // An older run that ends late does not replace the answer of a newer run.
  if (number !== newest) return;
  if (reply.answer === undefined) {
    result.replaceChildren(paragraph("error", `The server did not answer: ${reply.reason}.`));
    return;
  }
  show(reply.answer, reply.ms, reply.engine);
}

document.getElementById("run").addEventListener("click", run);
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

// The curl command with the host of this page.
document.getElementById("curl").textContent =
  `curl --data-binary 'SELECT 7 / 2' ${location.origin}/query`;

// On load, the page runs the SQL in the box.
run();
