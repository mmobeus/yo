# yo reference

Every command, flag, config key and file, in one place. The
[guide](guide.md) explains how they fit together; `yo help` prints yo's own
summary plus the repos, profiles and agents it can see, and `yo --help` and
`yo <command> --help` list each command's flags. A flag's value can be given
as `--flag=value` or `--flag value`.

- [Commands](#commands)
- [Flags for starting a session](#flags-for-starting-a-session)
- [`yo NAME`](#yo-name)
- [Config file](#config-file)
- [Environment](#environment)
- [Files and locations](#files-and-locations)
- [Changes from the bash yo](#changes-from-the-bash-yo)

## Commands

| command | what it does |
| --- | --- |
| `yo [flags] [INPUT] [message]` | start a session (see [flags](#flags-for-starting-a-session)) |
| `yo NAME ['message'] [--no-focus] [--via=tab\|relay]` | reach a session, agent home or home by name ([`yo NAME`](#yo-name)) |
| `yo down [--dry-run] [--yes [--discard]]` | tear down the session you're in: remove its worktree (branch kept; with `--yes`, refused if that would lose uncommitted work, in it or in a submodule, without `--discard`), forget it, end its claude if it's still running in this tab, close its tab. A [background session](#background-sessions) is stopped through its harness instead, wherever yo runs (Claude's with `claude stop`, from inside it a moment after yo is done; Codex's turn interrupted, from inside it left to end), and the tab taking it over is closed. Aliases `rm`, `teardown` |
| `yo down NAME [--dry-run] [--yes [--discard]]` | tear down another session from outside it: end it if it's running, remove its worktree (branch kept; same refusals), forget it, close its recorded tab (the whole tab, CLI peer too). One still working is asked about, and refused with `--yes`. A Codex session is quit first by typing into its tab (its input box emptied, then `/quit`, then a wait of up to 10s for it to exit), where its tab shows it, since a signal leaves its terminal in a mess; one yo can't reach that way is ended, as a Claude one is. One whose harness can't say whether it's working (a Codex session whose rollout yo can't make out) and that yo can't reach that way is asked about, and refused with `--yes`, saying why, as is one that doesn't exit (asked and answered yes, one that doesn't exit is ended). The tab is closed only if it still shows the session's title or terminal. A [background session](#background-sessions) is stopped through its harness (`claude stop`, or Codex's turn interrupted; its conversation kept), never signalled, and the tab taking it over is closed if it still is. Refused for a worktree yo's own session runs in, whoever else runs there |
| `yo down --children [--dry-run] [--yes [--discard]]` | tear down the sessions this one started (recorded with `--from` naming it) that are done, Codex ones quit as `down NAME` quits them (one that doesn't exit is left with `--yes`, ended without it once you've said yes); those still working (or that yo can't tell about and can't quit), or with uncommitted work without `--discard`, are skipped and listed |
| `yo sessions [flags]` | list the ledger and what each session is doing, those that need you first ([`yo sessions`](#yo-sessions)). Alias `ls` |
| `yo messages [SESSION] [--from=SESSION] [-o json] [--watch]` | the messages between sessions, oldest first: who sent each to whom, how, and whether yo could confirm who sent it ([`yo messages`](#yo-messages)) |
| `yo tui` | the sessions, live, to move through and act on: focus, message, resume, tear down, sweep ([`yo tui`](#yo-tui)) |
| `yo app` | open the menu bar app, macOS only: how many sessions need you, the sessions, focus, send, resume, down, start, messages, and permission prompts to allow or deny ([`yo app`](#yo-app)) |
| `yo mcp` | serve yo's tools (sessions, messages, start, send, down) to Claude or Codex over MCP, on stdin and stdout; `yo setup` registers it ([`yo mcp`](#yo-mcp)) |
| `yo resume [<name\|id\|dir>] [--model=M] [--new-window\|--tab]` | reopen one session, in the tab it ran in if that's [still free](#reopening-in-the-same-tab); a Claude [background session](#background-sessions) starts again in the background (a Codex one needs nothing: it starts again when taken over or sent to); bare, list them |
| `yo resume-all [--dry-run] [--new-window\|--tab]` | reopen every session that was live; waits a few seconds for sessions whose tab was just closed, and lists those still running without a tab instead of resuming them |
| `yo title ["T"]` | retitle the session this runs in; bare, reset every yo tab's name |
| `yo adopt [--title=T] [--session-id=ID]` | record the session this runs in. In a worktree whose record holds another session that is still running, it refuses and names that session |
| `yo forget <name\|id\|dir>` | drop a session from the ledger |
| `yo agent [NAME] [--model=M] [--new-window\|--tab] [--no-focus] [--dry-run] ['message']` | start or reach agent NAME's home; bare, list agents |
| `yo sweep [--apply] [--repo=R]... [--include-stale] [--include-suspended] [--delete-branches]` | find (and remove) worktrees whose work has landed |
| `yo config [show]` | the config file, and every repo, profile and agent it registers |
| `yo config path` | the config file's path |
| `yo config edit` | open it in `$EDITOR`, then validate |
| `yo config add-repo <dir\|url\|owner/repo> [--profile=P] [--key=K]` | list a repo, cloning it first unless it's a directory |
| `yo setup [--dry-run] [--uninstall] [--link=CHECKOUT] [--merge-settings] [--no-iterm] [--force] [--hooks] [--mcp]` | install what yo needs besides its binary ([`yo setup`](#yo-setup)) |
| `yo help` | yo's guide, and what's configured |
| `yo --version` | yo's version (`0.0.0-dev` when built from a checkout) |

### `yo sessions`

| flag | what it does |
| --- | --- |
| `--needs-me` | only those waiting on you: `needs you` and `waiting?` |
| `--repo=R` | only repo R's |
| `--harness=H` | only harness H's (`claude`, `codex`) |
| `--from=SESSION` | only those started with `--from=SESSION` |
| `-o wide` | more columns |
| `-o json` | every field of every session listed, as a JSON array (`[]` when there are none) |
| `--columns=a,b,c` | exactly these columns, in this order, with no notes under the table. Not with `-o` |
| `--watch` | keep showing them, redrawn in place every 2 seconds, until ctrl-c ([watching](#watching)) |

The columns are `state`, `name`, `repo`, `harness`, `since` and `title`;
`-o wide` adds `runner` (`iterm` or `tmux`, after `harness`), `pid`,
`session-id`, `codename`, `agent`, `branch`,
`started-by` (`--from`), `created`, `activity`, `cost`, `context`, `tool`
and `prompt`. Under the table, yo says what the states shown mean.

`activity` is how long ago the session last did something, `tool` the last
tool it used and what for, and `prompt` the last prompt it was given; the
table cuts the last two to 50 characters. `cost` is what the session has
spent so far, in US dollars, and `context` how full its context is: Claude
Code's own figures, the cost an estimate at list price and not your bill.
Resuming a session carries its total on.

All five come from the [event log](#the-event-log), so only Claude sessions
that yo launched or resumed since it began keeping one have them; the rest
show `-`. `cost` and `context` also need yo's status line: a profile's or
your own `statusLine` in the settings layer replaces it, and the one
installed has to be current (`yo setup` after upgrading).

| state | meaning |
| --- | --- |
| `needs you` | blocked until you answer it, in its tab. Followed by what it waits for, where Claude says: `permission`, `input`, or Claude's own words (such as `dialog open`). A Codex session shows it at a permission prompt, with yo's hooks (see [setup](#yo-setup)) |
| `waiting?` | a Codex session with no id yet, a while after launch: likely stopped at a prompt in its tab |
| `idle` | done with its turn, waiting for your next prompt |
| `working` | in a turn |
| `running` | running, and its harness doesn't say what it's doing, or says it in a way yo doesn't know |
| `ready` | not running; `resume-all` brings it back |
| `ended` | quit with `/exit`; `yo resume` still reopens it, `resume-all` skips it |
| `gone` | its directory is gone |
| `no-id` | no session id recorded |

A running session's state can end in `(no tab)` (its tab was closed),
`(daemon)` (it runs in Codex's shared daemon, see [Harnesses](#harnesses)) or
`(background)` (its harness runs it with no tab of its own, see
[background sessions](#background-sessions)). `-o wide`'s `RUNNER` says `bg`
for a background session.

They're listed in that order, `needs you` and `waiting?` together, the
longest waiting first. `since` is how long a session has been in its state
(`30s`, `5m`, `2h`, `3d`), and `-` where yo doesn't know: `running`,
`ready`, `gone` and `no-id`. `created` is how long ago it was recorded as started.

Claude's state comes from its session files
(`~/.claude/sessions/<pid>.json`, which it doesn't document): if they change,
sessions show as `running`. Codex's comes from the end of its rollout
(`~/.codex/sessions/.../rollout-*.jsonl`, not documented either): a turn
started is `working`, one done or interrupted is `idle`, and its context,
last prompt, last tool and activity come from there too, while it runs
(Codex reports no cost): the prompt is what you typed, and the tool is
`shell` with its command or `apply_patch` with its files. A rollout yo can't
make out leaves it `running`, with `-` for what it doesn't say. Codex doesn't write a permission prompt there, so a
Codex session shows `needs you` only with yo's `PermissionRequest` hook,
from when the hook ran until Codex writes anything again.

In JSON, `state` is `needs-you`, `waiting?`, `idle`, `working`, `running`,
`ready`, `ended`, `gone` or `no-id`; `waitingFor` is Claude's own text (Codex's is `permission prompt`);
`noTab` and `daemon` are the suffixes above; and `since`, `createdAt`,
`updatedAt`, `endedAt` and `lastActivity` are unix seconds. `lastPrompt`,
`lastTool` and `lastToolSummary` are as the event log keeps them (Codex's as
its rollout says them, cut the same way, and with no text when `eventText`
is off: the config's, or `YO_EVENT_TEXT` in `yo sessions`' own environment,
not the session's as the hook reads it for Claude), as are `costUsd` and
`contextPct`. A field yo doesn't know is `null`.

Only sessions in the ledger are listed. A running session in a worktree of a
registered clone is recorded when you list; one started by hand elsewhere
appears after `yo adopt`.

#### Watching

`yo sessions --watch` redraws the list every 2 seconds until ctrl-c. It needs
a terminal, and can't be used with `-o json`. Unless `-o wide` or `--columns`
says otherwise, it shows `state`, `name`, `repo`, `harness`, `since`, `cost`,
`context`, `tool` and `title`, with no notes underneath. Lines are cut at the
terminal's edge, and a list taller than the terminal ends in how many more
lines there are; those needing you are at the top. The filters work as usual.
It asks iTerm which tabs are open every 10 seconds, or when what's running
changes, so `(no tab)` can lag by that much. Like `yo sessions`, it records
running sessions it finds in a registered clone's worktrees, without saying
so.

### `yo messages`

The messages sessions sent each other, and those yo delivered, from the
[event log](#the-event-log), oldest first:

```
WHEN  FROM       TO         VIA    STATE      TEXT
12m   me-home    retry-fix  peer   confirmed  Also check the timeout path
3m    retry-fix  me-home    peer   confirmed  Done: PR #212, tests pass
1m    you        cx-review  typed  sent       Rebase on main first
```

| flag | what it does |
| --- | --- |
| `SESSION` | only those to or from that session (its yo name, its harness's name, or its id) |
| `--from=SESSION` | only those to or from that session or one it started (recorded with `--from` naming it), as `yo sessions --from` lists them |
| `-o json` | every field: `ts` (unix ms), `from` (`null`: yo, from a shell), `from_session` and `to_session` (the harness's ids, where yo knows them), `to`, `via`, `state` and `text` |
| `--watch` | the newest that fit the terminal, redrawn every 2 seconds until ctrl-c; it needs a terminal |

- **`FROM`, `TO`:** each session's yo name, else the name its harness
  knows it by (Claude's, which a `/rename` changes), else its id. A
  message yo delivered from a shell is from `you`.
- **`VIA`:** `peer` is a session's own message (Claude's `SendMessage`);
  `typed`, `background` and `relay` are yo's deliveries: typed into its tab
  (`yo NAME 'text'`, for Claude and Codex alike), through a background
  session's server (Codex's), or through [the relay](#yo-name).
- **`STATE`:** a message from another session arrives as text naming its
  sender, which a prompt could also carry. So yo calls the sender
  `confirmed` only when the log also has that session sending it: to this
  session, with the same text, within 90 seconds (a relayed message: yo's
  own send through the relay). Otherwise it's `claimed`: only the message
  says who sent it. A message logged only as sent is `sent`, or `not sent`
  when it didn't go (Claude's `SendMessage` found no one).
- **`TEXT`:** the start of it, as the log keeps it (200 characters, on one
  line); none when `eventText` is off. With no text there's nothing to
  compare, so nothing is `confirmed`.

What's logged, and so what shows:

- A message between two Claude sessions yo launched is logged at both
  ends, and shows once. With one end outside yo, only yo's end shows.
- A Claude session's message names it by its Claude name, which yo
  launched it with as its yo name. Renamed in Claude since, it sends under
  the new name, which yo knows for it only once it has logged that session
  receiving a message under it; until then, its messages show as
  `claimed`.
- A message to a Claude session's own subagents isn't one between
  sessions, and stays a tool call.
- yo logs a delivery only once it has made it: not on a dry run, and not
  when it fails. A message to a stopped session, which yo resumes with it
  as its first prompt, isn't logged.

### `yo tui`

The same rows as `yo sessions`, in the same order, looked at again every 2
seconds, with a pane under them for the selected session: its title, last
prompt (and how long ago), last tool, branch and PR, cost and context,
worktree, the session it reports to, and its brief. It runs in the terminal
it's typed in, which it takes over until you quit, and needs one.

| key | what it does |
| --- | --- |
| ↑ ↓, `j` `k` | move |
| Enter | bring the selected session's tab to the front, as `yo NAME` does a running one. One that isn't running is left alone, with a line saying `yo resume` reopens it |
| `m` | type a one-line message, and Enter sends it as `yo NAME --no-focus 'message'` does: typed into a running session's tab, which stays where it is, so you stay in the TUI (Enter then goes to it), or a stopped session is resumed with it as its next prompt; a session that needs you is refused, and one yo can't tell about has its tab brought forward (see [`yo NAME`](#yo-name)). The footer says which. The same for Claude and Codex, except that a running Claude session whose tab yo can't find gets it through the relay, as `yo NAME` does. Esc cancels |
| `u` | resume a session that isn't running, as `yo resume NAME` does, refusing what that refuses (one still running, with its tab or without, or whose directory is gone) |
| `d` | tear the selected session down: a pane shows what `yo down NAME --dry-run` says, and `y` does it. It's planned as `yo down NAME --yes` is (the `y` is your yes), so a session still working, one yo can't tell is idle and can't quit, and uncommitted work are refused, with the reason in the footer. To lose uncommitted work, use `yo down NAME --discard` in a shell |
| `D` | tear down the sessions the selected one started, as `yo down --children` does from inside it: those that may still be working, or have uncommitted work, are skipped and listed. `y` tears down only those the pane listed, so one skipped then, or started since, is left |
| `S` | sweep: every registered repo's worktrees as `yo sweep` classifies them (`DEAD`, `STALE`, `SUSP`, `KEEP`), none checked. Space checks or unchecks one (not a `KEEP`), `a` checks every `DEAD` one, Enter asks, and `y` removes those checked, each classified again first, so one a session took up since is kept. Branches are kept. Esc goes back |
| `n` | start a session: a form of the repo or profile (each repo and profile in the config, or none, for one `yo` infers from where `yo tui` runs; the default repo to start), the harness (the config's, or one named), whether it runs in a tab or in the background (as `yo --bg`), model, title, and the session's name or an issue's or PR's URL (empty for an unnamed one). Tab or ↑ ↓ moves between fields, ← → chooses, and typing fills one in. Enter opens your editor (`$VISUAL`, else `$EDITOR`, else `vi`; its words are run with the file after them, not through a shell, so `code --wait` works) on a temporary file: what you save is the brief, as `yo --repo=REPO NAME 'brief'` takes it, so it can run to many lines. Saving it empty cancels. The session is started as that command starts it, refused as it refuses, and comes up in a tab of its own (or in the background). If it's refused, the form comes back with your brief kept, and Enter opens it again. A name that's a repo's or a profile's is refused (`yo` would read it as that repo or profile): name the session something else. A URL of a repo yo doesn't know is refused: start it once from a shell, where yo asks where it goes. Esc goes back |
| `!` | only those that need you, or all again |
| `r` | only one repo's, each in turn among the sessions' repos, then all again |
| `h` | only one harness's, the same way |
| `q`, Esc, ctrl-c | quit (Esc goes back from a pane, the message line or sweep; ctrl-c always quits) |

Each change is planned again when you say yes, not taken from what the pane
showed, and what it did (or why not) is said in the line above the keys.
yo asks nothing while it runs: a question a launch would ask at a terminal
(Codex's trust for a worktree) is answered no, and Codex asks it itself.

The columns are `--watch`'s: `state`, `name`, `repo`, `harness`, `since`,
`cost`, `context`, `tool` (cut at 50 characters; the pane has it all) and
`title`. A session's PR is its branch's, from `gh pr list` (open first,
then merged, then closed), asked once a minute per GitHub repo; a repo gh
can't list, or yo has no GitHub name for, shows none. Like `--watch`, it
asks iTerm which tabs are open every 10 seconds or when what's running
changes, and records running sessions it finds in a registered clone's
worktrees without saying so.

### The event log

yo's settings layer adds Claude hooks that run `yo _hook`: `SessionStart` and
`SessionEnd` (which also keep the ledger current), and `UserPromptSubmit`,
`PostToolUse`, `Notification` and `Stop`, which run beside the session rather
than holding it up, and `PermissionRequest`, which logs nothing and hands a
permission prompt to [`yo app`](#yo-app) while it runs ([approvals from the
app](#approvals-from-the-app)). Each of the others adds a line to `~/.local/state/yo/events/`, one
JSON-lines file per day (UTC): a start or end, a prompt, a tool used, a
request for you (a permission prompt or a question) or a turn done. Tool
calls by subagents, and Claude Code's own background-task notices, are left
out.

A message is a line of its own (`message`, with `dir`: `sent` or
`received`, `from`, `to`, `text`, `via` and `ok`), which
[`yo messages`](#yo-messages) reads: a prompt that's another session's
message (it arrives in a `<cross-session-message …>` envelope naming its
sender) rather than a prompt, so it isn't the session's last prompt, and
`SendMessage` to another session rather than a tool used. yo also logs the
messages it delivers itself (`yo NAME 'text'`, and the relay), from any
session or shell, Codex's included.

yo's status line (`statusline.sh`) also hands its input to `yo _usage`, which
adds the session's cost and context use: a line each time Claude Code runs the
status line, about one or two per response. It finds yo through `YO_BIN`,
which the settings layer sets, so a Claude session yo didn't launch logs
nothing.

**What it holds.** Prompt and message text and a summary of each tool call (its
description, else its command, file, pattern or address), each cut to 200
characters. A command or prompt can carry a secret, so the directory and
files are readable only by you (`0700`, `0600`), and days older than 14 are
deleted.

**Turning the text off.** `defaults.eventText: false` (or
`YO_EVENT_TEXT=false` in the session's environment) keeps the events and tool
names without any prompt, message or summary text, from the next event on. What's
already written stays until it's pruned, or you delete it. If the hook can't
read the config, it keeps no text.

#### Notifications

When a Claude session yo launched stops to ask you something (a permission
prompt, a question, a sign-in), yo raises a notification: `yo: NAME
needs you`, with what it's waiting for and the session's title, never prompt
text. It comes from the same `Notification` hook, so it comes when Claude
Code's own does, about 6 seconds after the prompt appears, and not while you
type. It's on unless `defaults.notify` is `false` (or `YO_NOTIFY=false` in the
session's environment); if the hook can't read the config, there's none.

On macOS it's shown through `osascript`, so macOS lists it under Script
Editor: allow Script Editor's notifications in System Settings if none
appear. Clicking one opens Script Editor rather than the session; `yo NAME`
brings the session forward. Elsewhere it's shown through `notify-send`
(libnotify), where that's installed; without it, there's none. Claude Code can notify you itself too
(`preferredNotifChannel`), so you may get two.

While [`yo app`](#yo-app) runs, the app notifies instead, and the hook
doesn't, so there's one per session: clicking the app's brings the
session's tab to the front.

### `yo app`

A menu bar app, macOS only, with no Dock icon. Its title is `yo`, then
how many sessions need you (`needs you` or `waiting?`, as `--needs-me`
counts them), if any: `yo 2`; `yo ?` when it couldn't ask yo. Clicking it
shows a window with the rows of `yo sessions`, looked at again every 2
seconds, and a pane for the selected session (as `yo tui`'s). Focus, Enter
or a double click brings that session's tab to the front, as `yo NAME`
does a running one, and puts the window away; one that isn't running is
refused with the reason underneath. A session running in the
[background](#background-sessions) is taken over in a tab, as `yo NAME`
takes one over: its button says **Take over (opens a tab)**, and Enter or a
double click asks first. ↑ ↓ or `j` `k` move. Closing the
window puts it away; its menu (a right click) quits the app.

The pane acts on the selected session too, through the same calls as
`yo tui`, with what yo says underneath:

- **Send** (or ⌘↩ in the box) sends the message, as
  `yo NAME --no-focus 'text'` does: typed into its tab, which stays where
  it is, or the session resumed with it if it isn't running. A message of
  many lines goes as it is, with nothing to quote.
- **Resume** reopens one that isn't running, as `yo resume NAME` does.
- **Down…** shows what `yo down NAME --dry-run` would say, with Down to go
  ahead; **Down its sessions…** does the same for those it started
  (`--children`), tearing down only those the preview listed. Both are
  planned as `--yes` plans them, so a session still working, or
  uncommitted work, is refused.

Under Send, **What it was told** lists the session's brief, its prompts
(typed in its tab, or sent to it) and the messages to and from it, newest
first, looked at again with the sessions. A prompt that is a message yo
delivered is listed once, as the message. Prompts are listed for Claude
sessions only, whose hook tells yo of each; a Codex session's list has its
brief and its messages, and says its prompts aren't there. What the
session said back isn't there either: yo doesn't record a session's
replies.

**New session…** starts one from a form: the repo or profile, the
harness, a name or an issue's or PR's URL (none for a name of its own), a
title, a model, whether it runs in the background (`--bg`), and the brief
in a text box. It's started as `yo --repo=REPO NAME 'brief'` starts one,
refused as that refuses; a repo that isn't registered is refused, to be
started once from a shell, where yo asks where it goes.

**Messages** shows `yo messages` in place of the sessions, newest first,
looked at again with them: every message, or one session's, picked from a
list of them (as `yo messages NAME`).

While it runs, the app sends the [notification](#notifications) when a
session comes to need you (`needs you` or `waiting?`): `yo: NAME needs
you`, with its state as `yo sessions` says it and its title. The hook
leaves it to the app: the app listens on `app/app.sock` in yo's state
directory (`0700`), which `yo app` tells it as `YO_APP_SOCKET`, and the
hook checks whether that answers, and is the app's (as
[approvals](#approvals-from-the-app) check). An app opened other than by `yo app`
doesn't listen, and the hook notifies as before. Clicking one brings the session's tab to the
front; one that's stopped since shows the window, with why. It goes by
`defaults.notify` (and `YO_NOTIFY`) as the hook does. Sessions already
waiting when the app starts aren't notified again. macOS lists the
notifications under yo, and asks the first time whether yo may send them.

`yo app` opens `yo.app` from beside the `yo` it runs, once links are
followed (`open`), started if it isn't running, its window shown if it is.
Homebrew's `yo` installs it, on macOS, beside the `yo` in its Cellar; the
macOS release tarballs carry it beside `yo`. With none there, it says
where to get one: `brew upgrade yo`, or `cargo xtask app` in a checkout,
which puts one beside `target/debug/yo` for `target/debug/yo app`. The
app asks the
`yo` beside it (`yo _api`, hidden) for everything, so the two are the same
version. It's started with the settings `yo app` had: `HOME`, `PATH`,
`SHELL`, `EDITOR`, `VISUAL`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`,
`CODEX_HOME`, and the `YO_*` settings (`YO_CONFIG`, `YO_DRY_LAUNCH`, ...),
with `YO_APP_SOCKET`, where to listen, but never a session's own (`CLAUDE_CODE_SESSION_ID`, `ITERM_SESSION_ID`,
`TMUX`, ...). An app that's already running keeps the ones it started
with: quit it to change them.

#### Approvals from the app

While the app runs, a session of yo's that asks permission to run a tool
asks the app too, through the harness's `PermissionRequest` hook: the
window lists it at the top, with the tool and its whole input as the
harness gave it (not only the model's description), and Allow or Deny,
once. A notification says `yo: NAME asks to use TOOL`; clicking it shows
the window, and the session's own needs-you notification isn't sent as
well. There's never an "always": a rule is yours to write in the
harness.

| session | from the app |
| --- | --- |
| Claude, in a tab or in the background (`--bg`) | yes. Claude's own prompt stays too, in the tab (or `claude attach`): whichever is answered first wins, and one answered there leaves the app's window by itself |
| Codex in the background (yo's app-server) | yes. Codex shows its prompt nowhere else until the app answers, so it waits in the window until you do, the session ends, or the wait runs out, after which taking the session over (`yo NAME`) shows it |
| Codex in a tab | no: Codex hides its own prompt while a hook runs, so the hook doesn't wait. It needs you, and the notification's click brings its tab forward |

A Claude session gets the hook from yo's settings layer, so only sessions
yo started (with this `yo`) ask the app. Codex's comes from
`~/.codex/hooks.json`, which `yo setup` adds when asked, and Codex runs it
for its sessions only once you've approved it. A prompt waits on the app
at most 570 seconds (the harnesses give a hook 600), then the harness's
own prompt stands, as it does with no app.

Only the app can answer: no command, `yo tui` key or `yo mcp` tool can,
so a session that can run `yo` can't approve its own prompts. Before it
sends anything, the hook checks that the app's socket is yours alone (the
socket `0600` in a `0700` directory) and that the process listening on it
is the `yo-app` in the `yo.app` beside the `yo` the hook runs; if not, it
asks nothing, says why on its stderr, and notifies as it would with no
app.

The first time it looks, macOS asks whether yo may control iTerm2 (yo asks
iTerm which tabs are open, as `yo sessions` does from a terminal), and the
app shows nothing until that's answered. The app is signed ad hoc (yo has
no Developer ID), so a new version, or a rebuilt one, may be asked again.
After `brew upgrade yo`, quit the running app (its menu bar item's menu)
and run `yo app` again: until then the old one runs, and the new `yo`'s
hook doesn't ask it to approve anything, since it isn't the app beside the
new `yo`.

### `yo mcp`

An MCP server, over stdin and stdout, that a harness starts for each of its
sessions once [`yo setup`](#yo-setup) has registered it. A session that
coordinates others calls its tools rather than running `yo` in a shell: a
brief or a message is a JSON string, not a quoted argument, and the sessions
come back as data, not a table. Each tool does what the command does, through
the same code as [`yo tui`](#yo-tui), and refuses what it refuses; each call
reads the config and ledger afresh. A tool's answer is JSON text; a refusal
comes back to the model as the tool's error.

| tool | what it does | as |
| --- | --- | --- |
| `sessions` | the sessions, those that need you first, each with its `key`, state, name, title, repo, harness, branch, PR, latest activity and `startedBy`. Arguments `needsMe`, `repo`, `harness`, `from` filter them | `yo sessions -o json` |
| `messages` | the messages between sessions, oldest first. `session` and `from` as the command's | `yo messages -o json` |
| `start` | starts a session: `brief` (required), `name` (or an issue's or PR's URL), `repo`, `profile`, `harness`, `model`, `title`, `background`, and `from`, the session it reports back to (usually the caller's own name). With no repo or profile, the repo is the one the harness runs the server in. A repo that isn't registered is refused, as `yo tui` refuses it, and a question a launch would ask at a terminal (Codex's trust for a worktree) is answered no, so Codex asks it in the tab | `yo [flags] NAME 'brief'` |
| `send` | sends `text` to `session`: typed into it if it's running, else it's resumed with it. Refused when the session waits on a prompt, and, unlike the command, when yo can't tell whether it does (the command types it with the tab brought forward, for you to see; here nobody's there to) | `yo NAME --no-focus 'text'` |
| `down` | tears down `session`, or with `children` the sessions it started, as `yo down NAME --yes` (or `--children --yes`) does: what's still working, or has uncommitted work, is refused (or skipped). It answers with the plan and what was done | `yo down NAME --yes` |

A `session` is a session's key (from `sessions`), or its name or id when
only one session has it.

The tools are marked for the harness's permissions: `sessions` and
`messages` only read, `start` and `send` reach beyond yo (a new session,
another session's input), and `down` is destructive. Each harness asks
before a call as its own settings say: Claude asks for each tool until it's
allowed (its "don't ask again" allows it from then on); Codex runs
`sessions` and `messages`, and asks before `start`, `send` and `down`
(`codex exec`, which can't ask, refuses them). In a mode that asks nothing
(Claude's `bypassPermissions`, or a tool allowed for good; Codex's
`--dangerously-bypass-approvals-and-sandbox`, or `approval_policy` set not
to ask), the model calls every tool unasked, `down` included: what `down`
refuses (work still going, uncommitted changes) is all that stands in its
way.

There's no tool for permission prompts, and never will be: a session that
could answer them could approve its own.

It speaks MCP's revisions 2024-11-05 to 2025-11-25, answering in the
client's when it's one of those (Claude Code 2.1 asks for 2025-11-25, Codex
0.172 for 2025-06-18).

### `yo setup`

Installs the skills, the settings layer and the statusline from copies built
into yo (Codex's copies of the skills too, into `$CODEX_HOME/skills`, when
Codex has its home, `~/.codex`), creates the config if there is none (with no repos, or listing the
`--link` checkout as `yo`), and adds yo's workgroup to iTerm2 if it isn't
there: the session, with a shell as its terminal peer ("CLI"). The shell has a
profile of yo's, which keeps the session's title on the tab while it shows; a
`yo` workgroup whose shell has no profile is given it. The profile yo
opens tabs with enters that workgroup when a tab runs a program called
`claude` or `codex`, in place of the workgroup triggers it copies from the
Default profile (the Default profile itself isn't changed). It's safe to run
again:

- what's already in place is left alone, and what setup installed before is
  replaced;
- anything else in the way is moved aside to `<path>.bak-<time>` first;
- a link that points somewhere yo didn't make is left alone (`--force`
  replaces it);
- `~/.local/bin/yo`, if it's a link to a checkout's build (an old
  `install.sh`), is removed, unless it's the yo running.

If Codex is installed, setup offers to add yo's hooks to
`~/.codex/hooks.json`, each running `yo _session-hook codex`, beside any hooks
already there (the file is backed up first): `SessionEnd`, so a session quit
with `/quit` shows as `ended`, and `PermissionRequest`, so one stopped at a
permission prompt shows as `needs you` and raises a notification (unless
`notify` is off). They run for every Codex session, but log and notify only
for sessions in yo's ledger. So at a terminal setup asks, and `--hooks` adds
them without asking; otherwise they're left out. Hooks that are there are
kept current on every run (an older setup's `SessionEnd` alone gets
`PermissionRequest` beside it), and `--uninstall` takes them out. Codex runs
a hook only after it's approved in Codex's hook review, so setup then offers
to open `codex` for that (`codex` itself, not `harnesses.codex.command`),
saying in the question what to do there: at "Hooks need review", choose
"Trust all and continue" (or "Review hooks" to trust only yo's two), then
`/quit` to come back to setup, which then says whether they're approved.

For each harness that's installed, setup offers to register
[`yo mcp`](#yo-mcp) as one of its MCP servers, named `yo`, running this yo's
binary: in Claude's `~/.claude.json` (`mcpServers.yo`, a user-scope server,
for every project) and in Codex's `$CODEX_HOME/config.toml`
(`[mcp_servers.yo]`, appended), each file backed up first. It's there for
every session of the harness, yo's or not, so at a terminal setup asks, and
`--mcp` adds it without asking. Once it's there, every run keeps its command
this yo's, and `--uninstall` takes it out. A server named `yo` that isn't
yo's (other arguments, or in Codex a table with more than yo writes) is
left alone, with a warning.

What it installed is recorded in `~/.local/state/yo/setup.json`. When a newer
yo has different copies, every other command says to run `yo setup` again.

| flag | effect |
| --- | --- |
| `--dry-run`, `-n` | say what it would do, and change nothing |
| `--uninstall` | take out what setup installed: its copies (unless edited since) and links into a yo checkout, and yo's iTerm2 workgroup (unless `--no-iterm`). The config and yo itself stay |
| `--link=CHECKOUT` | link the files into a yo checkout instead of copying them, so edits there are live (for working on yo) |
| `--merge-settings` | also merge yo's Claude settings into `~/.claude/settings.json`, for every claude session: yo's keys win, objects merge key by key, the rest of the file stays (backed up first). With `--uninstall`, its top-level keys are taken back out |
| `--no-iterm` | leave iTerm2's workgroups alone (off macOS, they're always left alone). Otherwise iTerm2 sees yo's workgroup (or, uninstalling, its going) after it restarts (the old workgroups are saved to `~/.config/yo/iterm-workgroups.bak-<time>.json`) |
| `--force` | replace links that point somewhere unexpected |
| `--hooks` | add yo's hooks to `~/.codex/hooks.json` without asking |
| `--mcp` | register `yo mcp` with each installed harness without asking |

### INPUT

| INPUT | session |
| --- | --- |
| omitted, or `-` | `sesh_<YYYYmmdd_HHMMSS>` (`_2`, `_3`, ... if a session already has it), titled with its codename |
| `.../pull/<n>` URL | `review_pr_<n>`: a worktree at the PR's head that tracks `refs/pull/<n>/head`, seeded with `<reviewCmd> <url>` |
| `.../issues/<n>` URL | `issue_<n>` off the base branch, seeded to work the issue |
| an existing branch | that branch, checked out as-is |
| anything else | a new branch `<INPUT>` off the base branch (`<prefix>/<INPUT>` with a `branchPrefix`) |

`yo <repo> [INPUT] [message]` and `yo <profile> [INPUT] [message]` pick the
repo or profile positionally.

Claude is told its codename at the end of the first message. When that
message is a slash command (it starts with `/`, as a PR session's
`<reviewCmd> <url>` does), everything after the command is its arguments,
so yo leaves the message as it is and passes the codename with
`--append-system-prompt` instead.

### `yo sweep` verdicts

| verdict | meaning | removed by `--apply` |
| --- | --- | --- |
| `DEAD` | PR merged, no commits beyond base, or a clean PR-review checkout | yes |
| `STALE` | unmerged commits | with `--include-stale` |
| `SUSP` | a session `resume-all` would bring back | with `--include-suspended` |
| `KEEP` | uncommitted changes, in it or in a submodule (or commits a submodule has on no remote), an open PR, a live session, the current directory, or an agent's home | never |

## Flags for starting a session

| flag | effect |
| --- | --- |
| `--repo=R` | the repo, instead of the one the cwd is in |
| `--profile=P` | run under profile P (beats the repo's own) |
| `--here` (`--in-place`) | no worktree: the named repo's clone, else the cwd |
| `--worktree` | a worktree, where in place would be the default |
| `--title="T"` | the tab and Session Status title |
| `--from=SESSION` | report back to that session when done or stuck (a Claude session uses `SendMessage`; a Codex one runs `yo SESSION 'report'`); recorded, for `yo sessions --from` and `yo down --children` |
| `--model=M` | this session's model (`opus`, `sonnet`, `haiku`, `opus[1m]`, a full id) |
| `--agent=NAME` | run as agent NAME; it must be merged on the base branch or in `~/.claude/agents` |
| `--harness=H` | the coding agent to run it on (see [Harnesses](#harnesses)) |
| `--runner=R` | where it runs: `iterm` or `tmux` (see [Runners](#runners)), or `bg`, as `--bg` |
| `--bg` | in the background, with no tab: see [background sessions](#background-sessions). With `--runner=iterm\|tmux` too, that's where it's taken over |
| `--add-to=PROFILE\|guest` | where an unconfigured URL's repo goes, without asking |
| `--new-window` (`--window`), `--tab` | a window of its own, or a tab in the shared one |
| `--dry-run` (`-n`) | print the plan and change nothing |

## `yo NAME`

With no flags and at most a message, `yo NAME ['message']` tries, in order:

1. **A repo or profile named NAME:** its usual meaning, a new session there.
2. **A registered agent:** its home, as `yo agent NAME`.
3. **A live session whose Claude name is NAME** (a Remote Control name like
   `cindy-home` counts).
4. **A ledger session** by yo name, session id or id prefix (8+ characters).
5. **A repo keyed `NAME-home`, or whose clone's directory is `NAME-home`:** the
   session running there, else the most recently used ready one, else a new
   one in place. Sessions quit with `/exit` are skipped.
6. **Otherwise:** a new session named NAME, unless NAME looks like a
   mistyped command: within one edit of a command or alias of up to 4
   letters (`down`, `ls`), or two of a longer one (`setup`, `sessions`),
   counting a swap of neighbours as one edit, and only for names made of
   lowercase letters and `-`. Then yo refuses and says which command it looks
   like (`yo setpu`: "'setpu' looks like `yo setup`"), and starts nothing.
   `yo -- NAME` always starts a session named NAME; so does any flag.

Reaching a running session types the message into it, then Enter, and brings
its tab forward (its iTerm tab, or its tmux window). In tmux, with no
client attached to show it, yo types the message all the same, selects its
window, and prints the `tmux attach` that shows it. If its tab is showing the workgroup's CLI, the tab comes
forward but nothing is typed. If it has no tab, a Claude session gets the
message through the relay (below); otherwise yo says how else to reach it,
or to end it and resume it. Reaching a stopped one resumes it with the message as its first
prompt. Any flag, or `--` before NAME, skips steps 2–5 and the mistyped
command check, except `--dry-run`, `--no-focus` and `--via`.

The tab comes forward after the message is sent, so keys you press while it's
typed (about half a second) stay in the tab you're in. If that's the
session's own tab, they can end up in the message. A session that needs you,
or that yo can't tell about (below), is brought forward first and then typed
into, so you see an Enter that could answer a prompt; there too, keys you
press can end up in the message. A draft
already in the session's input isn't cleared: the message is added to it, and
Enter sends both. With `--no-focus` too.

`--no-focus` types the message into a running session's tab without
bringing the tab forward, and says so: for scripts, or a session messaging
another, that shouldn't take your focus. Claude and Codex are reached the
same way, typed into their terminal (Codex's `codex queue` isn't used). It
needs a message, and refuses rather than start a session: a NAME that names
no session, an agent whose home has none, or a `NAME-home` repo with none.
It says how to start one instead. Only the session's own terminal will do: if its tab is showing the
workgroup's CLI, or it has no tab, the message isn't delivered, and yo says
so. A stopped session is resumed in a tab, as without it.

Typed unseen, the message's Enter could answer a prompt nobody saw, so
`--no-focus` (and `yo tui`'s `m`) first checks what the session is doing.
One that needs you (`needs you` in `yo sessions`: Claude's session file
says it's waiting, or a Codex session's `PermissionRequest` hook logged a
prompt since it last moved on) is refused, saying why, and nothing is
typed. One yo can't tell about gets the message with its tab brought
forward, as without the flag, and yo says why: a status it doesn't know,
or a working Codex session with no prompt logged when yo's hooks in
`~/.codex/hooks.json` aren't current and approved (`yo setup` fixes that;
an older yo's path, after an upgrade, isn't current), or whose event log
yo can't read. The check is made when the send is planned and again just
before typing, but it's best effort: a session can reach a prompt in the
moment between, and Claude's session file can lag its prompt.

**The relay** sends a message to a running Claude session with Claude
Code's `SendMessage`, from a `claude -p` that yo runs for that one message:
on Haiku, with only the `SendMessage` and `ListAgents` tools, no MCP
servers and no saved session, named `yo-relay`. It runs the Claude
command the session itself was started with, as configured for its repo
and profile (so a profile's `CLAUDE_CONFIG_DIR=... claude` reaches the
session in that Claude environment), or the default one for a session yo
has no record of; in yo's state directory, without the variables of the
session or tab yo runs in. The text and the session's name go to it on
stdin. A relay still running after 60 seconds is stopped: the message
counts as delivered only if what it did by then shows it was, and
otherwise yo says it was stopped and wasn't delivered. Ctrl-C stops yo
but not a relay it has started: that runs on until it's done, so the
message may still arrive. The session gets the message in its inbox, as another
session's: Claude Code never counts such a message as its person's consent,
and a session set to hold or refuse messages from other sessions may do
that (`crossSessionInbound`). yo reads the relay's stream-json and counts
the message delivered only if it made exactly one `SendMessage` call, to
that session's name, with exactly the text given (whitespace at its start
and end aside), and the tool said it
succeeded. Anything else is a failed delivery: yo says why and exits 1,
saying too if the relay sent something elsewhere or changed. It costs one
short Haiku turn per message. With `YO_DRY_LAUNCH`, yo only says what it
would relay.

`--via` says how the message gets there:

| `--via` | a running session gets the message |
| --- | --- |
| (none) | typed into its tab; for a Claude session whose tab yo can't find, through the relay |
| `tab` | typed into its tab, or not at all |
| `relay` | through the relay only, by its Claude name (Claude sessions only) |

`--via=relay` needs a message, and never starts or resumes a session: a
stopped one is refused, and so is a session whose Claude name another
running Claude session has too (the relay addresses by name, so it could
reach the other; without `--via`, such a session isn't relayed to either).
A [background session](#background-sessions) is reached by taking it over
in a tab, or (Codex) by its server, instead: see there.

`--via=tab` never starts or resumes a session either: a NAME that names
none, a home or agent's home with none running, and a stopped session are
refused. A NAME yo has no session for is taken as a Claude
session's name, which the relay looks up: one started outside yo, such as a
`claude --bg` one. An agent's NAME is refused (use its home session's
name). `--via` with a flag that starts a session is refused.

### Background sessions

`yo --bg NAME 'brief'` (or `--runner=bg`) starts a session in the
background, on its harness's own background mode: no tab, and it goes on
when no terminal shows it. The `runner` setting doesn't take `bg`: it's
chosen per session. `yo sessions` lists it as any other, with
`(background)` after its state, `needs you` included. Its prompts are
answered by taking it over (`yo NAME`), which opens a tab (through the
runner it was last taken over in, else the one new sessions launch on)
running the harness's TUI on the live session, or brings forward a tab
that's still taking it over. Closing that tab leaves the session running.

**Claude** runs it with `claude --bg`: Claude Code's own supervisor runs
it. It gets everything a session in a tab gets (the worktree, the codename,
the settings layer and yo's hooks, its name), and the ledger records
Claude's job id beside its session id, which yo learns once it's running
(`--bg` picks its own). yo runs `claude --bg` without the variables of the
session or tab yo runs in, since a supervisor it starts would hand them on
to every background session.

- **`yo NAME`** takes it over with `claude attach JOB`. A stopped one is
  taken over the same way, which starts it again.
- **`yo NAME 'text'`** takes it over, then types the text into it, once
  the takeover is running and has had a moment to draw (up to about 30
  seconds for a stopped one to start). If yo can't tell the new tab is
  taking it over, it says the text wasn't typed.
- **`--no-focus`** types the text into a tab that's taking it over, without
  bringing it forward, refused as for any session that needs you. With no
  such tab, it goes through the relay, as another session's message, and
  yo says so.
- **`yo resume NAME`** and `resume-all` start a stopped one again in the
  background, as it was (`claude --bg --resume ID`, with no other flag:
  any would start a copy under a new id). With a message, `yo resume` takes
  it over instead, and types it.
- **`yo down`** stops it with `claude stop JOB`, keeping its conversation,
  then removes its worktree as for any session. A signal would only have
  its supervisor start it again.

Claude's docs say an idle background session nobody has taken over is
stopped after about an hour; `yo sessions` then says `ready`, and `yo NAME`
starts it again.

**Codex** runs it as a thread on yo's own Codex app-server: one per machine
(`codex app-server --listen unix://...`), which yo starts when it's first
needed and leaves running, with only your login's variables (so not the
tab's or session's yo was run from). It isn't Codex's shared daemon, and
`yo sessions` tells the two apart. The thread is told its codename as
developer instructions, starts in its worktree with its brief as its first
turn (so `--bg` needs a brief for Codex), and its id is its session id,
recorded at once. Codex asks nothing in the background: in a repo it
trusts, the thread can write in its worktree; in one it doesn't, it runs
read-only, asking before every change, and yo says so when it starts it
(offering to trust the repo, as for a tab). yo's `PermissionRequest` hook
runs there too, so a prompt shows as `needs you`, with the notification.

- **`yo NAME`** takes it over with `codex --remote unix://SOCKET resume
  ID`, starting yo's server first if it isn't running.
- **`yo NAME 'text'`** sends the text as your next prompt, with no tab: into
  its running turn, or as a new turn when it's idle. A tab taking it over
  shows it as yours. A session that needs you gets it too, and still needs
  you; yo says so. `--no-focus` changes nothing, and `--via=tab` takes it
  over and types it instead.
- **`yo resume NAME`** and `resume-all` have nothing to do: a Codex thread
  starts again when it's taken over or sent a message.
- **`yo down`** interrupts its running turn, keeping its conversation, then
  removes its worktree as for any session. Run from inside it, its turn is
  left to end on its own.

An idle thread nobody's connected to unloads from the server about a
minute after it goes idle; `yo sessions` then says `ready`, and taking it
over or sending to it loads it again. yo restarts its server when `codex`
is upgraded (or the configured command changes), but only once no thread is
loaded on it. Until then, after an upgrade it uses the old one and says so;
for another command (another `CODEX_HOME`, say), whose account and config
aren't the old one's, it refuses to start, send to or take over a session,
saying why (`yo down` still stops a session's turn there). Its files are in
`~/.local/state/yo/codex/`, and its socket is checked before every
connection: Codex makes it a link to a socket in `/tmp/codex-daemon-UID/`,
and yo refuses one that anyone but you could reach.

### Reopening in the same tab

A session quit in its tab leaves a shell there. Resuming it (`yo resume`,
`resume-all`, `yo NAME`, an agent's home) types the command into that pane
instead of opening another tab, when all of these hold:

- the pane is still open and shown: yo marks the session's pane at launch and
  at `yo adopt` (iTerm's `user.yoSession` variable; tmux's `@yo-session`
  pane option). A tab opened by an older yo has no mark;
- its login shell (in tmux, the pane's own shell) is in the foreground, so
  nothing else is running in it,
  `ssh`, `su` and a second shell included. Or the resume is run from that very
  shell: then the command is typed once yo exits;
- neither `--tab` nor `--new-window` was given.

Otherwise the session gets a new tab, as before. Anything half typed at the
prompt is abandoned (ctrl-c) before the command, and keys pressed while yo
waits for the new prompt are cleared (ctrl-u).

Run from the pane itself, yo has already said "reopening" when the command is
typed, so it can't fall back to a new tab: nothing is typed if the shell isn't
back at its prompt within 5 seconds of yo exiting (`yo resume x; make`, say),
if yo is still running 10 minutes later (`resume-all` waiting at a question),
or if the pane has closed. The session is left as it was (one ended with
`/exit` stays ended, so `resume-all` skips it): `yo resume <name>` reopens it.

## Config file

`$YO_CONFIG`, else `${XDG_CONFIG_HOME:-~/.config}/yo/config.json`. Unknown keys
are an error. A leading `~/` in a path is your home directory.

```json
{
  "defaults": { ... },
  "profiles": { "NAME": { ..., "repos": {}, "reposIn": [], "agents": {} } },
  "repos":    { "KEY": { ... } },
  "reposIn":  [ "DIR" ],
  "agents":   { "NAME": { ... } },
  "harnesses": { "NAME": { "command": "...", "args": [ ... ] } }
}
```

Precedence: command-line flag, then repo, then profile, then `defaults`. A
setting's environment variable, if set, beats the file.

### `defaults`

| key | sets | default | env |
| --- | --- | --- | --- |
| `branchPrefix` | prefix for branches yo creates, as `<prefix>/<name>` | none | `YO_BRANCH_PREFIX` |
| `mode` | `worktree` or `here` | `worktree` | `YO_MODE` |
| `harness` | the harness new sessions run on | `claude` | `YO_HARNESS` |
| `runner` | where new sessions run: `iterm` or `tmux` | tmux inside tmux, else iTerm (on macOS) | `YO_RUNNER` |
| `defaultRepo` | the repo used outside any known clone | the first repo | `YO_DEFAULT_REPO` |
| `claude` | the claude harness's command (beats `harnesses.claude.command`) | `claude --permission-mode auto` | `YO_CLAUDE_CMD` |
| `memories` | the shared memory root; `""` turns shared memory off | `~/.claude/memories` | `YO_MEMORIES` |
| `memory` | the store inside it | `yo` | `YO_MEMORY_STORE` |
| `settings` | yo's base settings layer | `claude-settings.json` beside the config | `YO_CLAUDE_SETTINGS` |
| `cloneRoot` | where unknown repos are cloned, and where owners are scanned | `~/dev/src/github.com` | `YO_CLONE_ROOT` |
| `cloneProtocol` | `ssh` or `https` | `ssh` | `YO_CLONE_PROTOCOL` |
| `guestProfile` | a profile to run guests under | none | `YO_ADHOC_PROFILE` |
| `eventText` | `false`: the [event log](#the-event-log) keeps no prompt or tool text | `true` | `YO_EVENT_TEXT` |
| `notify` | `false`: no [notification](#notifications) when a session needs you | `true` | `YO_NOTIFY` |
| `reviewCmd` | the command a PR session is seeded with | `/code-review` | `YO_REVIEW_CMD` |
| `layout` | `auto`, `split` or `workgroup` | `auto` | `YO_LAYOUT` |
| `windowMode` | `tab` or `window` | `tab` | `YO_WINDOW_MODE` |
| `windowGroup` | the shared window's label; `{repo}` expands | `yo` | `YO_WINDOW_GROUP` |
| `winWidth`, `winHeight` | a new window's size | `1403`, `824` | `YO_WIN_WIDTH`, `YO_WIN_HEIGHT` |
| `itermProfile` | the generated title-locking iTerm profile | `worksesh` | `YO_ITERM_PROFILE` |
| `tmuxSocket` | the tmux server yo uses outside tmux: a socket name (`-L`) or a path (`-S`) | tmux's default | `YO_TMUX_SOCKET` |

### Profile

| key | sets |
| --- | --- |
| `owners` | GitHub owners whose clones (`<cloneRoot>/<owner>/*`) and URLs join this profile |
| `repos` | repos in it: `{ KEY: REPO }` |
| `reposIn` | directories whose clones join it, keyed by directory name |
| `agents` | agents: `{ NAME: AGENT }` |
| `mode` | `here` or `worktree` |
| `harness` | the harness its sessions run on |
| `runner` | the runner its sessions run on |
| `memory` | its memory store: a name inside `memories`, an absolute path, or `none` |
| `branchPrefix` | prefix for branches |
| `claude` | the claude command |
| `settings` | a Claude settings file stacked over yo's layer |
| `dir` | its home directory, used when no repo is named |
| `windowGroup` | the shared window its sessions join |
| `trust` | `false`: don't pre-trust its worktrees |

### Repo

| key | sets |
| --- | --- |
| `path` | the clone (required) |
| `base` | the base branch; default, the clone's default branch |
| `github` | `owner/repo`; default, worked out from the remotes |
| `mcp` | MCP servers from the repo's `.mcp.json` to pre-approve |
| `mirror` | gitignored files to copy into each worktree, such as `.env` |
| `titlePrefix` | tab title prefix; default `[key] `, none for the default repo |
| `memory`, `branchPrefix`, `mode`, `harness`, `runner` | as for a profile, for this repo |

### Agent

| key | sets |
| --- | --- |
| `repo` | the repo its sessions default to, and where its home lives (required) |
| `title` | the name tabs and codenames lead with; default, NAME capitalized |

### Runners

A runner is where a session runs: `iterm` (an iTerm2 tab, macOS) or `tmux`
(a tmux window). A new session's runner is `--runner`, else its repo's
`runner`, its profile's, then `defaults.runner`; with none set, tmux when yo
runs inside tmux, else iTerm on macOS and tmux elsewhere. The ledger records
it, so resuming, reaching and tearing down a session go through the runner it
started on, wherever yo runs: a tmux session is reached from an iTerm tab, and
the other way round. A running session yo has no record of is reached through
whichever runner shows its terminal.

In tmux:

- Sessions in the shared window go in a tmux session named after
  `windowGroup` (`yo`), made if it isn't there (with the server, if none
  runs); `--new-window` gets a tmux session of its own. Each is a window with
  the session in the left pane and a shell in the right.
- The window's name is its title, which the harness doesn't change (tmux
  ignores a program's title once a window is named).
- yo uses the server it runs in, inside tmux; else `tmuxSocket`, else tmux's
  default. A record's session is reached on that same server.
- Every window gets the server's environment, from when the server started.
  A server yo starts gets only a login's own variables (`HOME`, `PATH`,
  `SSH_AUTH_SOCK`, `LANG` and `LC_*`, `XDG_*`, yo's `YO_*` settings, ...),
  so a session started from inside another doesn't inherit its identity.
- Killing a window ends what runs in it, so no session outlives its window,
  and there's nothing to set up: `yo setup` has no tmux steps.

### Harnesses

A harness is the coding agent a session runs: `claude` (Claude Code),
`codex` (the Codex CLI) or `agy` (Google's Antigravity CLI). A
session's harness is `--harness`, else its repo's `harness`, its profile's,
then `defaults.harness`. The ledger records it, so resuming and reaching a
session use the harness it started on. An agent's home runs on its repo's
harness.

`harnesses.NAME` sets how yo runs one:

| key | sets |
| --- | --- |
| `command` | its command, as shell words; default, the harness's own (`claude --permission-mode auto`, `codex`, `agy`) |
| `args` | arguments added after the command, each one word |

A command that never runs a program called `claude`, `codex` or
`antigravity` (what `agy` runs) on this machine gets no shell from yo's iTerm2 workgroup: set `layout` to `split`
(see [the guide](guide.md#iterm2)).

For `claude`, the older `claude` setting (a profile's, `defaults.claude`,
`YO_CLAUDE_CMD`) beats `harnesses.claude.command`.

A flag the session's harness has nothing for (`--agent`, `--model`) is an
error that names the harness, never ignored.

What each harness gets:

| | `claude` | `codex` | `agy` |
| --- | --- | --- | --- |
| session id | yo picks it (`--session-id`) | Codex picks it; yo reads it from Codex's records (`~/.codex/sessions`) the next time it looks at the ledger | agy picks it; yo finds it the next time it looks at the ledger, as the conversation lock (`~/.gemini/antigravity-cli/presence`) held by an `agy` in the session's directory whose first prompt tells it the session's codename (for a slash-command brief, which tells none, one whose lock was made within a minute of launch). Only while it runs: one quit before yo looked stays `waiting?` |
| the codename | at the end of the first message | as developer instructions (`-c developer_instructions=...`) | at the end of the first message (`-i`); not for a slash command |
| no message | asked to introduce itself | the same, which is also what makes Codex record the session | the same, which is also what makes agy start the conversation |
| `--model` | yes | yes (`-m`) | yes (`--model`) |
| `--agent`, agents' homes | yes | no | no |
| settings layer, shared memory | yes | no | no |
| process | the session's own `claude` | the session's own `codex`: yo passes `--no-daemon`, unless `harnesses.codex` has it or `--remote`. See "Codex's shared daemon" below | the session's own `agy` (it runs as `antigravity`) |
| trust | a worktree of a trusted repo is pre-trusted | Codex asks once per repo (its main clone), and its worktrees inherit that. For a worktree of a trusted repo it hasn't trusted, yo asks at a terminal and on a yes adds the clone to `~/.codex/config.toml`; otherwise it warns that Codex will ask in the tab | agy asks for each folder, by its exact path: a worktree doesn't inherit its repo's. A worktree of a trusted repo is trusted for that session only (`--settings '{"trustedWorkspaces":[...]}'`, which agy doesn't save), unless `harnesses.agy` passes its own `--settings`; otherwise, for a folder not in agy's `trustedWorkspaces`, yo warns that agy will ask in the tab |
| running or not | `~/.claude/sessions` | the thread lock a running `codex` holds (`~/.codex/thread-writer-locks`), found through `/proc` on Linux, `lsof` on macOS | the conversation lock a running `agy` holds (`~/.gemini/antigravity-cli/presence`), and that process's directory, found as for Codex |
| quit deliberately | `/exit` marks it ended | with yo's hooks (`yo setup` adds them, when asked, and Codex approves them), `/quit` and ctrl-d mark it ended. Without them, a quit session stays ready, so `resume-all` brings it back | no: a quit session stays ready |
| working, idle, needs you | its session files | its rollout says working or idle; `needs you` (and the notification) from yo's `PermissionRequest` hook | no: a running one is `running` |
| usage | cost and context, from yo's status line | context, from its rollout; no cost | no |
| messages | typed into its tab (with `--no-focus` and from `yo tui`, the tab left where it is), else through the relay (`SendMessage`); a stopped one is resumed with it | the same, typed too, not `codex queue`; resumed with `codex resume ID MESSAGE`; no relay | typed into its tab; resumed with `agy --conversation ID -i MESSAGE`; no relay |
| in the background (`--bg`) | `claude --bg`, taken over with `claude attach`, stopped with `claude stop` (see [background sessions](#background-sessions)) | a thread on yo's own app-server, taken over with `codex --remote`, messaged and stopped through the server; needs a brief | no |
| status line | yo's `statusline.sh`: model, name, branch, context, cost, time | Codex's own, set with `-c tui.status_line=[...]`: model and reasoning effort, directory, branch, context used, five-hour limit left. Not yo's name: Codex has no way to set one at launch. Left out when `~/.codex/config.toml` sets `tui.status_line`, or `harnesses.codex` (its `command` or `args`) mentions it. A status line set in a Codex profile (`-p`) is still overridden | agy's own |
| `--from` report back | with `SendMessage` | by running `yo SESSION 'report'`, which types it in | by running `yo SESSION 'report'`, as Codex |
| inside a session | `CLAUDE_CODE_SESSION_ID` | `CODEX_THREAD_ID` | not known: yo can't tell it runs inside one |

**agy, so far.** yo launches and resumes `agy` sessions, finds their ids and
lists the running ones. Not yet: its hooks (so a quit shows as ended, and
working, idle or needs you), yo's MCP server and skills in agy, a relay,
agents (`--agent`), and a clean quit for `yo down`: yo can't tell whether an
agy session is working, nor quit it, so `yo down NAME` asks first and on a
yes ends it with a signal; `--yes` refuses it, and `--children` skips it. Where an agy session ran is
known only while it runs: agy keeps it in SQLite, which yo doesn't read.

**Codex's shared daemon.** A Codex you start by hand (plain `codex`) runs in a
background server shared with your other Codex tasks, and `/quit` there only
disconnects: the turn goes on. If you `$yo-adopt` one, yo can't reach or end
it. `yo sessions` shows it as `running (daemon)`; `yo NAME` and `yo down` say
so and never signal the server; `down NAME --yes` and `--children` leave it
alone; nothing closes or retitles its tab from inside it. `codex agents` lists
it (select it, then `x` stops its turn). To bring it under yo, quit it and
`yo resume` it.

## Environment

| variable | effect |
| --- | --- |
| `YO_CONFIG` | the config file to read |
| `YO_*` in the `defaults` table | override that setting for one run |
| `YO_DRY_LAUNCH=1` | print the tab title, directory and harness command instead of opening a tab (the ledger is still written) |
| `XDG_CONFIG_HOME`, `XDG_STATE_HOME` | move yo's config and state |
| `YO_SESSION_KEY` | set by yo on the harness it launches in a tab: the session's ledger record. Ignored inside a Claude background session, whose environment is Claude's supervisor's; a Codex one's has none (its server starts with your login's variables only) |
| `YO_BIN` | set by yo's settings layer in a Claude session: the yo its status line hands usage to |

## Files and locations

| what | where |
| --- | --- |
| config | `~/.config/yo/config.json` |
| base settings layer, statusline | `~/.config/yo/claude-settings.json`, `~/.config/yo/statusline.sh` |
| ledger | `~/.local/state/yo/sessions/*.json`: one record per session (id, directory, repo, profile, mode, title, codename, brief, agent, `runner`: `iterm` (when absent) or `tmux`, for a session recorded from a live one the runner showing its terminal; and `tab`: the tab it was last opened in (iTerm: `<window id>/<tab id>`; tmux: its window, `@3`), recorded at launch and by `yo adopt`; `background`: a [background session](#background-sessions)'s id (Claude's job id, Codex's thread id); and `from`: the session it reports back to, from `--from`, for `yo sessions --from` and `yo down --children`) |
| event log | `~/.local/state/yo/events/YYYY-MM-DD.jsonl` ([the event log](#the-event-log)) |
| yo's Codex app-server | `~/.local/state/yo/codex/` (mode `0700`): `server.sock` (Codex's link to its socket), `server.json` (its pid and command), `server.log` ([background sessions](#background-sessions)) |
| composed settings, per session label | `~/.local/state/yo/settings/<label>.json` |
| shared memory | `~/.claude/memories/yo`, or `<memories>/<memory>` |
| skills | `~/.claude/skills/yo-down`, `yo-adopt`, `yo-title`; for Codex, the same names in `$CODEX_HOME/skills` (`~/.codex/skills`) |
| what `yo setup` installed | `~/.local/state/yo/setup.json` |
| worktrees | `<clone>-worktrees/<name>`, branch `<name>` (or `<prefix>/<name>`) |
| an agent's home | `<clone>-worktrees/agent-<name>`, Remote Control and session name `<name>-home` |
| unknown repos | `<cloneRoot>/<owner>/<repo>` |
| iTerm title-lock profile | `~/Library/Application Support/iTerm2/DynamicProfiles/worksesh.json` |
| iTerm profile of the workgroup's shell | `~/Library/Application Support/iTerm2/DynamicProfiles/yo-shell.json` |

## Changes from the bash yo

`yo` was a bash script until phase 1 of the [core design](design/core.md)
replaced it with a Rust binary. What a command does is the same; these are
the differences you'd notice (the design's "Testing the port" has the full
list):

- yo is installed with Homebrew (or `cargo install`), and `yo setup` does
  what `install.sh` did besides installing the binary; it needs neither
  python3 nor jq itself. Its files are copies built into yo unless `--link` is given; there's
  no `--copy`, `--bin`, `--claude-dir` or `--config-dir` (`HOME` and
  `XDG_CONFIG_HOME` move them), and the starting config lists no repos
  unless `--link` names a checkout.
- Flags are parsed by clap: `--flag value` works as well as `--flag=value`,
  usage errors read differently, and there's `yo --help` and
  `yo <command> --help`. `yo help` still prints the guide and the registry.
- `yo -d` and `yo --resume` are gone: use `yo down` (or `rm`, `teardown`)
  and `yo resume`.
- `--discard` needs `--yes`; `--here` and `--worktree` can't both be given.
- Starting a session, `yo NAME`, `yo agent`, `down` and `resume-all` take
  `--dry-run`.
- A session name with an empty or dot-only part, or a part starting with
  `-`, is refused.
- A bad config's error names the key and where it is in the file.
- Create's progress reads a little differently: `codename:`, `session:` and
  `brief:` lines, and no git chatter.
- `down --yes` with uncommitted work refuses up front, naming the changes.
- `down` and `sweep` remove a worktree with submodules (git does that only
  with `--force`) once yo has checked each submodule: uncommitted changes,
  or commits on no remote, would go with it, and are refused like the
  worktree's own, naming the submodule.
- `sweep` keeps a worktree whose `git status` can't be read.
- An agent's home in an untrusted repo gets no copied `settings.local.json`
  or `mirror` files.
