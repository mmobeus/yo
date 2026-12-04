// The messages between sessions, as `yo messages` lists them: every one,
// or only the selected session's. Looked at again with each look at the
// sessions while it's showing.

import { $, call, ago, el } from "./ui.js";

let picked = () => null; // the selected session's key and name
let busy = false;

export function showing() {
  return !$("messages").hidden;
}

// Looks again, if it's showing.
export async function refresh() {
  if (!showing() || busy) return;
  busy = true;
  try {
    const s = $("messages-mine").checked ? picked() : null;
    const select = { session: s ? s.name : null, from: null };
    const list = await call("messages", { select });
    if (list) render(list);
  } finally {
    busy = false;
  }
}

function render(list) {
  const now = Math.floor(Date.now() / 1000);
  const body = $("messages-list").tBodies[0];
  body.replaceChildren(
    ...list.map((m) => {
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

// Wires the messages view; `session` gives the selected session's key and
// name.
export function setup(session) {
  picked = session;
  $("show-messages").addEventListener("click", toggle);
  $("messages-mine").addEventListener("change", refresh);
}
