// The permission prompts waiting on the person: each session's tool and
// its whole input, as yo's hook handed them over, with Allow and Deny,
// once. The app's Rust side holds them, and withdraws one when its session
// stops waiting; this only shows them. Every string goes in as text.

import { $, call, el } from "./ui.js";

const { listen } = window.__TAURI__.event;

function render(asks) {
  const list = $("approvals-list");
  $("approvals").hidden = asks.length === 0;
  list.replaceChildren(
    ...asks.map((a) => {
      const li = el("li");
      const who = a.name ?? a.key;
      li.append(el("p", `${who} (${a.harness}) asks to use ${a.tool}`, "ask"));
      if (a.cwd) li.append(el("p", a.cwd, "muted"));
      li.append(el("pre", a.input));
      const buttons = el("div", null, "buttons");
      const deny = el("button", "Deny");
      const allow = el("button", "Allow");
      deny.type = allow.type = "button";
      const answer = async (yes) => {
        deny.disabled = allow.disabled = true;
        await call("answer", { id: a.id, allow: yes });
      };
      deny.addEventListener("click", () => answer(false));
      allow.addEventListener("click", () => answer(true));
      buttons.append(deny, allow);
      li.append(buttons);
      return li;
    }),
  );
}

export async function setup() {
  await listen("approvals", (event) => render(event.payload));
  render((await call("approvals")) ?? []);
}
