// yo app's window: the session list, the selected one's detail, and focus
// (which takes a background session over, in a tab: asked first, unless
// its button says so); the actions on it (actions.js), what it was told
// (history.js), the messages (messages.js), and the
// permission prompts waiting on the person (approvals.js). It renders
// what the app's Rust side hands it and decides nothing: the words (a
// session's state, why focus was refused) are yo's. Every string from yo
// goes in as text, never as HTML.

import { $, ago, call, say, sayDone, typing } from "./ui.js";
import * as actions from "./actions.js";
import * as approvals from "./approvals.js";
import * as history from "./history.js";
import * as messages from "./messages.js";

const { listen } = window.__TAURI__.event;

let look = { listing: null, error: null };
let picked = null; // the selected session's key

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
        const was = picked;
        picked = s.key;
        render();
        if (picked !== was) history.refresh(picked);
      });
      tr.addEventListener("dblclick", () => focusAsking(s));
      return tr;
    }),
  );
  $("empty").hidden = !listing || all.length > 0;
  detail(all.find((s) => s.key === picked), listing);
}

function detail(s, listing) {
  $("detail").hidden = !s;
  if (!s) return;
  // Focusing a background session takes it over, in a tab.
  $("focus").textContent = s.runner === "bg" ? "Take over (opens a tab)" : "Focus";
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
  say("");
  sayDone(await call("focus", { key }));
}

// The background session to take over, once the person agrees.
let taking = null;

// Focuses `s`; a background one, which focusing takes over in a tab, only
// once the person agrees (a double-click or Enter can be meant as a look).
function focusAsking(s) {
  if (!s) return;
  if (s.runner !== "bg") {
    focus(s.key);
    return;
  }
  taking = s.key;
  $("take-over-text").textContent =
    `${s.name ?? s.key} runs in the background. Take it over, in a tab of its own?`;
  $("take-over-dialog").showModal();
}

$("take-over-go").addEventListener("click", () => {
  const key = taking;
  taking = null;
  $("take-over-dialog").close();
  focus(key);
});
$("take-over-cancel").addEventListener("click", () => $("take-over-dialog").close());
$("take-over-dialog").addEventListener("close", () => (taking = null));

$("focus").addEventListener("click", () => focus(picked));
actions.setup(() => picked);
messages.setup(() => rows().flatMap((r) => (r.name ? [r.name] : [])));

document.addEventListener("keydown", (e) => {
  if (typing(e) || messages.showing()) return;
  const all = rows();
  const at = all.findIndex((s) => s.key === picked);
  if (e.key === "ArrowDown" || e.key === "j") {
    if (at < all.length - 1) picked = all[at + 1].key;
  } else if (e.key === "ArrowUp" || e.key === "k") {
    if (at > 0) picked = all[at - 1].key;
  } else if (e.key === "Enter") {
    focusAsking(all[at]);
    return;
  } else {
    return;
  }
  e.preventDefault();
  render();
  history.refresh(picked);
});

// What the app's Rust side says on its own (a notification's session that
// couldn't be focused).
await listen("said", (event) => say(String(event.payload)));

await listen("look", (event) => {
  look = event.payload;
  render();
  messages.refresh();
  history.refresh(picked);
});
look = (await call("look")) ?? look;
render();
history.refresh(picked);
await approvals.setup();
