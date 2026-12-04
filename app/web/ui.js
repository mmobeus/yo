// What the window's modules share: finding an element, saying a line in
// the footer, and calling the app's Rust side with what went wrong said
// there. Every string from yo goes in as text, never as HTML.

const { invoke } = window.__TAURI__.core;

export const $ = (id) => document.getElementById(id);

// Says `text` in the footer, or clears it.
export function say(text) {
  $("said").textContent = text ?? "";
}

// Calls command `name`: what it gave, or null with why said.
export async function call(name, args) {
  try {
    return await invoke(name, args);
  } catch (e) {
    say(String(e));
    return null;
  }
}

// Says what a done call did, one line per note.
export function sayDone(done) {
  if (done) say(done.notes.join("; "));
}

// How long ago `then` was, at `now` (unix seconds): 40s, 5m, 3h, 2d.
export function ago(now, then) {
  if (then == null) return "";
  const s = Math.max(0, now - then);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

// An element with `text` in it, as text.
export function el(tag, text, cls) {
  const e = document.createElement(tag);
  if (text != null) e.textContent = text;
  if (cls) e.className = cls;
  return e;
}

// Whether a key went to something being typed into, or a dialog is open:
// the list's own keys leave it alone then.
export function typing(e) {
  const t = e.target;
  return (
    t instanceof HTMLInputElement ||
    t instanceof HTMLTextAreaElement ||
    t instanceof HTMLSelectElement ||
    document.querySelector("dialog[open]") != null
  );
}
