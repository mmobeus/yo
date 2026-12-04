// The actions on a session: send, resume, down (and down its children),
// each previewed where yo previews it, and starting a new one with its
// brief in a text box. Each is one call to the app's Rust side, which makes
// it on the yo API: what's refused is refused by yo, and said in its words.

import { $, call, say, sayDone, el } from "./ui.js";

let picked = () => null; // the selected session's key

// What the preview showed, for the down it confirms.
let pending = null;

async function send() {
  const key = picked();
  const text = $("message").value;
  if (!key || !text.trim()) return;
  say("sending…");
  const done = await call("send", { key, text });
  if (done) {
    $("message").value = "";
    sayDone(done);
  }
}

async function resume() {
  const key = picked();
  if (!key) return;
  say("resuming…");
  sayDone(await call("resume", { key }));
}

// Shows what `yo down` would do, with Down offered only if there's
// anything to do.
async function preview(children) {
  const key = picked();
  if (!key) return;
  say("");
  const down = { key, children, only: null };
  const p = await call("preview", { down });
  if (!p) return;
  // Children: only those the preview listed, so one it skipped, or one
  // started since, isn't torn down unseen.
  pending = children ? { ...down, only: p.keys } : down;
  $("down-lines").replaceChildren(...p.lines.map((l) => el("li", l)));
  $("down-go").hidden = !p.go;
  $("down-dialog").showModal();
}

async function down() {
  const d = pending;
  pending = null;
  $("down-dialog").close();
  if (!d) return;
  say("tearing down…");
  sayDone(await call("down", { down: d }));
}

// Fills `select` with `values`, the first chosen, and a blank one first
// when `blank` names it.
function choices(select, values, blank) {
  const opts = values.map((v) => {
    const o = el("option", v);
    o.value = v;
    return o;
  });
  if (blank != null) {
    const o = el("option", blank);
    o.value = "";
    opts.unshift(o);
  }
  select.replaceChildren(...opts);
}

async function openStart() {
  say("");
  const o = await call("options");
  if (!o) return;
  // A repo or a profile: `repo:NAME` or `profile:NAME`, the default repo
  // first.
  const repos = o.defaultRepo
    ? [o.defaultRepo, ...o.repos.filter((r) => r !== o.defaultRepo)]
    : o.repos;
  const where = $("start-where");
  where.replaceChildren(
    ...repos.map((r) => {
      const opt = el("option", r);
      opt.value = `repo:${r}`;
      return opt;
    }),
    ...o.profiles.map((p) => {
      const opt = el("option", `${p} (profile)`);
      opt.value = `profile:${p}`;
      return opt;
    }),
  );
  choices($("start-harness"), o.harnesses);
  $("start-form").reset();
  $("start-dialog").showModal();
  $("start-brief").focus();
}

async function start(e) {
  e.preventDefault();
  const value = (id) => $(id).value.trim() || null;
  const [kind, name] = $("start-where").value.split(/:(.*)/s);
  const s = {
    repo: kind === "repo" ? name : null,
    profile: kind === "profile" ? name : null,
    harness: value("start-harness"),
    model: value("start-model"),
    background: $("start-bg").checked,
    title: value("start-title"),
    input: value("start-input"),
    brief: $("start-brief").value,
    from: null,
  };
  if (!s.brief.trim()) {
    say("no brief: nothing started");
    return;
  }
  say("starting…");
  const done = await call("start", { start: s });
  if (done) {
    $("start-dialog").close();
    sayDone(done);
  }
}

// Wires the actions to the window; `key` gives the selected session's key.
export function setup(key) {
  picked = key;
  $("send").addEventListener("click", send);
  $("message").addEventListener("keydown", (e) => {
    // ⌘↩ sends; ↩ alone is a new line.
    if (e.key === "Enter" && e.metaKey) {
      e.preventDefault();
      send();
    }
  });
  $("resume").addEventListener("click", resume);
  $("down").addEventListener("click", () => preview(false));
  $("down-children").addEventListener("click", () => preview(true));
  $("down-go").addEventListener("click", down);
  $("down-cancel").addEventListener("click", () => {
    pending = null;
    $("down-dialog").close();
  });
  $("new").addEventListener("click", openStart);
  $("start-form").addEventListener("submit", start);
  $("start-cancel").addEventListener("click", () => $("start-dialog").close());
}
