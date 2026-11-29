// The home page of lekha-server. "Run" sends the SQL to POST /query of this server.
// This page loads no other code and talks to no other host.

const TIMEOUT_MS = 5000;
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

// Sends the SQL to this server.
// Returns { answer, ms } with an answer of POST /query,
// or { reason } when the server did not answer.
async function ask(text) {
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
    if (response.status === 413) {
      return { reason: "the status was 413. The SQL is longer than 2,000 bytes" };
    }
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
    return { answer, ms };
  } catch (error) {
    if (late) return { reason: `no answer in ${TIMEOUT_MS / 1000} seconds` };
    return { reason: `the request failed (${error.message})` };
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

// Shows the answer of the engine: the rows as a table, or the error as text.
function show(answer, ms) {
  const parts = [];
  if (!answer.ok) {
    parts.push(paragraph("error", `Error: ${answer.error}`));
  } else {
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
  parts.push(paragraph("hint source", `The request took ${ms} ms.`));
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
  show(reply.answer, reply.ms);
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
