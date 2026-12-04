// The messages between sessions, as `yo messages` lists them, newest
// first: every one, or one session's, picked from a list of the sessions
// (the sessions' own list is hidden while this shows). Looked at again
// with each look at the sessions while it's showing.

import { $, call, ago, el } from "./ui.js";

let sessions = () => []; // the sessions' names, for the picker
let busy = false;

export function showing() {
  return !$("messages").hidden;
}

// The picker's sessions, the one picked kept where it's still there.
function fill() {
  const pick = $("messages-session");
  const was = pick.value;
  const names = sessions();
  const all = el("option", "all sessions");
  all.value = "";
  pick.replaceChildren(
    all,
    ...names.map((n) => {
      const o = el("option", n);
      o.value = n;
      return o;
    }),
  );
  pick.value = names.includes(was) ? was : "";
}

// Looks again, if it's showing.
export async function refresh() {
  if (!showing() || busy) return;
  busy = true;
  try {
    fill();
    const session = $("messages-session").value || null;
    const list = await call("messages", { select: { session, from: null } });
    if (list) render(list);
  } finally {
    busy = false;
  }
}

function render(list) {
  const now = Math.floor(Date.now() / 1000);
  const body = $("messages-list").tBodies[0];
  body.replaceChildren(
    ...list
      .slice()
      .reverse()
      .map((m) => {
        const tr = document.createElement("tr");
        tr.append(
          el("td", ago(now, Math.floor(m.ts / 1000))),
          el("td", m.from ?? "you"),
          el("td", m.to),
          el("td", m.via),
          el("td", m.state),
          el("td", m.text || "-", "text"),
        );
        if (m.state === "claimed" || m.state === "not sent") tr.classList.add("doubt");
        return tr;
      }),
  );
  $("messages-none").hidden = list.length > 0;
  $("messages-legend").hidden = !list.some(
    (m) => m.state === "claimed" || m.state === "confirmed",
  );
}

// Shows the messages, or the sessions again.
function toggle() {
  const show = !showing();
  $("messages").hidden = !show;
  $("sessions-view").hidden = show;
  $("show-messages").textContent = show ? "Sessions" : "Messages";
  refresh();
}

// Wires the messages view; `names` gives the sessions' names.
export function setup(names) {
  sessions = names;
  $("show-messages").addEventListener("click", toggle);
  $("messages-session").addEventListener("change", refresh);
}
