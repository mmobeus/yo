// yo app's window: the session list, the selected one's detail, and focus.
// It renders what the app's Rust side hands it and decides nothing: the
// words (a session's state, why focus was refused) are yo's. Every string
// from yo goes in as text, never as HTML.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);

let look = { listing: null, error: null };
let picked = null; // the selected session's key

// How long ago `then` was, at `now` (unix seconds): 40s, 5m, 3h, 2d.
function ago(now, then) {
  if (then == null) return "";
  const s = Math.max(0, now - then);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

function cell(text) {
  const td = document.createElement("td");
  td.textContent = text ?? "";
  td.title = text ?? "";
  return td;
}

function rows() {
  return look.listing ? look.listing.rows : [];
}

function render() {
  const listing = look.listing;
  const needs = listing ? listing.needsYou : 0;
  $("count").textContent = listing
    ? `${needs} need${needs === 1 ? "s" : ""} you · ${listing.rows.length} sessions`
    : "";
  $("error").hidden = !look.error;
  $("error").textContent = look.error ?? "";

  const all = rows();
  if (!all.some((s) => s.key === picked)) picked = all.length ? all[0].key : null;

  const body = $("sessions").tBodies[0];
  body.replaceChildren(
    ...all.map((s) => {
      const tr = document.createElement("tr");
      tr.dataset.key = s.key;
      if (s.key === picked) tr.classList.add("picked");
      if (s.state === "needs-you" || s.state === "waiting?") tr.classList.add("needs");
      tr.append(
        cell(s.stateWords),
        cell(s.name ?? s.key),
        cell(s.repo),
        cell(s.runner === "bg" ? `${s.harness} (bg)` : s.harness),
        cell(ago(listing.now, s.since)),
        cell(s.title),
      );
      tr.addEventListener("click", () => {
        picked = s.key;
        render();
      });
      tr.addEventListener("dblclick", () => focus(s.key));
      return tr;
    }),
  );
  $("empty").hidden = !listing || all.length > 0;
  detail(all.find((s) => s.key === picked), listing);
}

function detail(s, listing) {
  $("detail").hidden = !s;
  if (!s) return;
  const lines = [
    ["title", s.title],
    ["state", s.stateWords],
    ["prompt", s.lastPrompt && `${s.lastPrompt}  (${ago(listing.now, s.lastActivity)} ago)`],
    ["tool", s.lastTool && [s.lastTool, s.lastToolSummary].filter(Boolean).join(": ")],
    ["branch", s.branch && (s.pr ? `${s.branch}  (PR #${s.pr.number}, ${s.pr.state})` : s.branch)],
    ["cost", s.costUsd != null ? `$${s.costUsd.toFixed(2)}` : null],
    ["context", s.contextPct != null ? `${Math.round(s.contextPct)}%` : null],
    ["runs in", s.runner],
    ["worktree", s.worktree],
    ["reports to", s.startedBy],
    ["brief", s.brief],
  ];
  $("detail")
    .querySelector("dl")
    .replaceChildren(
      ...lines
        .filter(([, v]) => v)
        .flatMap(([k, v]) => {
          const dt = document.createElement("dt");
          dt.textContent = k;
          const dd = document.createElement("dd");
          dd.textContent = v;
          return [dt, dd];
        }),
    );
}

async function focus(key) {
  if (!key) return;
  $("said").textContent = "";
  try {
    const done = await invoke("focus", { key });
    $("said").textContent = done.notes.join("; ");
  } catch (e) {
    $("said").textContent = String(e);
  }
}

$("focus").addEventListener("click", () => focus(picked));

document.addEventListener("keydown", (e) => {
  const all = rows();
  const at = all.findIndex((s) => s.key === picked);
  if (e.key === "ArrowDown" || e.key === "j") {
    if (at < all.length - 1) picked = all[at + 1].key;
  } else if (e.key === "ArrowUp" || e.key === "k") {
    if (at > 0) picked = all[at - 1].key;
  } else if (e.key === "Enter") {
    focus(picked);
    return;
  } else {
    return;
  }
  e.preventDefault();
  render();
});

await listen("look", (event) => {
  look = event.payload;
  render();
});
look = await invoke("look");
render();
