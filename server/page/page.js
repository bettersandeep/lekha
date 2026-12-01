// The home page of lekha-server. "Run" sends the SQL to POST /query of this server.
// This page loads no other code and talks to no other host.

const TIMEOUT_MS = 5000;
// The limit of this server for the SQL, in bytes of UTF-8. It is MAX_BODY of server/src/lib.rs.
const MAX_BODY = 2000;
const TOO_LONG = `The SQL is longer than ${MAX_BODY.toLocaleString("en-US")} bytes`;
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

// The time of the engine, in milliseconds, from the header "Server-Timing: engine;dur=<ms>"
// of POST /query (server/README.md). null when the header or its entry "engine" is missing.
// A proxy can add entries of its own, and the browser joins them with ", ".
// site/site.js has the same function.
function engineMs(header) {
  if (header === null) return null;
  for (const entry of header.split(",")) {
    const match = /^\s*engine;dur=(\d+(?:\.\d+)?)\s*$/.exec(entry);
    if (match !== null) return Number(match[1]);
  }
  return null;
}

// The line below an answer: where the engine ran, and how long it took.
// Without the time of the engine, the line has only the time of the whole request.
function timing(engine, ms) {
  const took = engine === null ? "" : ` The engine took ${engine.toFixed(3)} ms.`;
  return `Answered by the Raspberry Pi.${took} The whole request took ${ms} ms.`;
}

// Sends the SQL to this server.
// Returns { answer, ms, engine } with an answer of POST /query, the time of the whole request
// and the time of the engine (or null), or { reason } when the server did not answer.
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
    const ms = Math.round(performance.now() - start);
    let answer;
    try {
      answer = JSON.parse(body);
    } catch {
      return { reason: "the response was not JSON" };
    }
    if (!isAnswer(answer)) return { reason: "the response was not in the expected form" };
    return { answer, ms, engine: engineMs(response.headers.get("Server-Timing")) };
  } catch (error) {
    const reason = late
      ? `no answer in ${TIMEOUT_MS / 1000} seconds`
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
// site/site.js has the same function.
function rowCount(n) {
  return n === 1 ? "1 row" : `${n.toLocaleString("en-US")} rows`;
}

// Shows the answer of the engine: the line with the count of rows and the rows as a table,
// or the error in the box of an error. The note is the line below the answer.
function show(answer, note) {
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
  parts.push(paragraph("hint source", note));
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
  show(reply.answer, timing(reply.engine, reply.ms));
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
