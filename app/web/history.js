// What the selected session was told, under Send: its brief, its prompts
// (typed in its tab, or sent to it) and the messages to and from it,
// newest first. Its prompts only where its harness's hook logs them
// (Claude's), said when they aren't. Not what it said back: yo doesn't
// record a session's replies. Looked at again with each look at the
// sessions.

import { $, call, ago, el } from "./ui.js";

let busy = false;
let wanted = null; // the selected session's key, the latest asked for
let shown = null; // the key whose history is showing

// Looks again at session `key`'s history (null: none selected). A session
// picked while a look is under way is looked at once that look ends, and
// the look's own answer, for the session no longer picked, is dropped.
export async function refresh(key) {
  wanted = key;
  if (busy) return;
  busy = true;
  try {
    while (wanted) {
      const asked = wanted;
      const h = await call("history", { key: asked });
      if (wanted !== asked) continue;
      if (h) render(asked, h);
      break;
    }
    if (!wanted) {
      shown = null;
      $("history-list").replaceChildren();
    }
  } finally {
    busy = false;
  }
}

// Who said it, in a word or two.
function who(s) {
  if (s.what === "brief") return "brief";
  const m = s.message;
  if (!m) return "prompt";
  const from = m.from ?? "you";
  return `${from} → ${m.to}`;
}

function render(key, h) {
  const list = h.said;
  $("history-no-prompts").hidden = h.prompts;
  const now = Math.floor(Date.now() / 1000);
  // A different session's starts at its newest.
  if (shown !== key) $("history-list").scrollTop = 0;
  shown = key;
  $("history-list").replaceChildren(
    ...list
      .slice()
      .reverse()
      .map((s) => {
        const li = el("li");
        const head = el("div", null, "said-head");
        head.append(
          el("span", who(s), "said-who"),
          el("span", `${ago(now, Math.floor(s.ts / 1000))} ago`, "muted"),
        );
        if (s.message && (s.message.state === "claimed" || s.message.state === "not sent")) {
          head.append(el("span", s.message.state, "doubt"));
        }
        li.append(head, el("div", s.text || "-", "said-text"));
        return li;
      }),
  );
  $("history-none").hidden = list.length > 0;
}
