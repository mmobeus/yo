# yo user guide

yo starts Claude Code work sessions in iTerm2 or tmux, keeps track of them, and brings
them back after a restart. This guide starts with the basics and adds a piece
at a time; each part opens with when you'd want it, so stop wherever yo already
does what you need. For every command, flag and config key in one place, see
the [reference](reference.md).

1. [Start here](#1-start-here): install, your first session, ending it
2. [Everyday sessions](#2-everyday-sessions): PRs, issues, titles, models
3. [Coming back to sessions](#3-coming-back-to-sessions): resume, restarts, cleanup
4. [More than one repo](#4-more-than-one-repo): registering repos, repos yo doesn't know
5. [Working in place](#5-working-in-place): no worktree
6. [Profiles](#6-profiles): grouping repos and their settings
7. [Coordinating sessions](#7-coordinating-sessions): reaching by name, a home, handing off, agents
8. [Under the hood](#8-under-the-hood): what yo sets up for each session
9. [Troubleshooting](#9-troubleshooting)

## 1. Start here

### Install

```sh
brew install mmobeus/tap/yo
yo setup --dry-run    # see what it would do
yo setup
```

It's the same on Linux, with [Homebrew on Linux](https://docs.brew.sh/Homebrew-on-Linux)
(x86_64 or arm64), which brings tmux along. Upgrade with `brew upgrade yo`,
then `yo setup` again. Each release also has the binaries as tarballs, with
a `SHA256SUMS`, on [its GitHub page](https://github.com/mmobeus/yo/releases). To build it yourself
instead, install from source with Rust ([rustup](https://rustup.rs)):

```sh
git clone https://github.com/mmobeus/yo.git && cd yo
cargo install --locked --path crates/yo-cli
yo setup
```

`yo setup` installs a few skills and settings, described later, and is safe
to run again; run it again after upgrading yo. You need git, jq and iTerm2 on
macOS (on Linux, tmux instead of iTerm2); `gh` is optional. To run sessions
in tmux on macOS, see [tmux](#tmux).

### Your first session

No configuration is needed. Stand in any clone and run:

```sh
cd ~/src/github.com/acme/backend
yo my-fix 'the retry test is flaky; find out why'
```

An iTerm tab opens with claude already reading your message. It's working in
a new git worktree at `../backend-worktrees/my-fix`, on a new branch `my-fix`
off the repo's main branch, so your clone is untouched and you
can start more sessions side by side. Claude introduces itself with a
codename ("Plucky Gary") that identifies the session.

A name that looks like a mistyped command (`yo setpu`, `yo dwon`) is
refused, and yo says which command it looks like. To use a name like that
anyway, put `--` before it: `yo -- dwon`.

Leave off the name for a quick, unnamed session:

```sh
yo                                    # titled with its codename
yo - 'prod is broken, investigate!'   # `-` lets a message follow
```

### Ending it

When the work is done (committed and pushed), run this in the session's shell,
or type `/yo-down` in claude:

```sh
yo down
```

It warns about anything uncommitted or unpushed, removes the worktree (the
branch is kept; a submodule's repository goes with it, so its uncommitted
changes and commits on no remote are warned about too), and closes the tab. If claude is still running in the tab
(you ran `yo down` in the CLI shell), it ends claude first, and says so
before you confirm: closing a tab while it shows CLI would leave claude
running with no tab. A session running in another tab is left alone.

To end another session from outside it, name it:

```sh
yo down retry-fix
```

It does the same for that session: ends it if it's running, removes its
worktree, forgets it, and closes its tab (the whole tab, CLI too). If
Claude says the session is busy, yo asks first, and `--yes` refuses. Codex
can't say whether it's working, so yo quits it the way you would: it empties
its input box (so a draft isn't sent), types `/quit` into its tab, and waits
for it to exit. It does this only where it can reach it: its tab still shows
it, not its CLI. Otherwise yo asks, and `--yes` refuses and says why, as it
does if Codex hasn't exited after 10 seconds. Without `--yes`, once you've
said yes, a Codex that doesn't quit is ended as before. Quitting with `/quit`
stops the turn it's in and the command that turn is running. Ending it any
other way (a closed tab, a signal) stops the turn, but a shell command already
running finishes. It closes the tab
only if the tab still shows that session's title or terminal, because after
iTerm restarts an old record's tab id can belong to another tab.

### Seeing what's running

```sh
yo sessions               # what each is doing, those that need you first
yo sessions --needs-me    # only the ones waiting on you
```

```
STATE                  NAME     REPO  HARNESS  SINCE  TITLE
needs you: permission  my-fix   app   claude   4m     Fix the flaky retry test
idle                   docs     app   claude   1h     Docs for the new flags
working                cleanup  app   claude   20s    cleanup
```

`needs you` is stopped on a question in its tab (`yo my-fix` brings it
forward), and `idle` has finished its turn. `-o wide` shows more, `-o json`
everything; see [`yo sessions`](reference.md#yo-sessions).

To keep an eye on them, leave this running in a tab:

```sh
yo sessions --watch       # state, cost, context and last tool, until ctrl-c
```

Or, to move through them and see more of each:

```sh
yo tui                    # j/k to move, Enter to go to its tab, ! for those needing you, q to quit
```

`yo tui` shows the same list, with a pane for the selected session: its
brief, last prompt and tool, branch and PR, cost and context. `r` and `h`
narrow it to a repo or a harness. It acts on the selected session too: `m`
sends it a message (typed into its tab, which stays where it is), `u` resumes it, `d` tears it down (and `D` the sessions
it started), each shown before you say `y`, and `S` sweeps worktrees you
check off. `n` starts a new session from a short form, with its brief
written in your editor, which makes a brief of many lines easy; see
[`yo tui`](reference.md#yo-tui).

On macOS, `yo app` opens a menu bar app whose title says how many sessions
need you (`yo 2`). A click shows the same list: Focus takes you to a
session's tab (or takes over one in the background), and the pane sends
it a message, resumes it or tears it down (shown first), and lists what it
was told: its brief, its messages and (Claude's) your prompts. New session starts one with its brief in a text box,
and Messages shows `yo messages`. While it runs, its notifications take
the place of yo's, and clicking one takes you to the session. A session
asking permission to run a tool (Claude's, and Codex's in the background)
asks the app too: the window shows the tool and its whole input, to Allow
or Deny, and Claude's own prompt stays in its tab, whichever you answer
first; see [`yo app`](reference.md#yo-app) and [approvals from the
app](reference.md#approvals-from-the-app).

What each was last doing and has used comes from an event log yo keeps for
Claude sessions (`--columns=state,name,activity,cost,prompt` picks among it).
It holds the start of your prompts and tool calls for 14 days; to keep the
text out of it, see [the event log](reference.md#the-event-log).

A session that stops to ask you something also raises a notification
(on Linux, where `notify-send` is installed), `yo: NAME needs you`; `"notify": false` in `defaults` turns that off (see
[notifications](reference.md#notifications)).

That's the whole basic loop: `yo <name> '<what to do>'`, work, `yo down`.

## 2. Everyday sessions

### Starting from a PR or an issue

```sh
yo https://github.com/acme/backend/pull/123     # review a PR
yo https://github.com/acme/backend/issues/45    # work an issue
```

A PR session's worktree is the PR's own code, tracking it so `git pull`
brings in new pushes, and claude starts on `/code-review <url>`. An issue
session starts off the main branch with the issue to read and discuss first.
Add a message to either to steer it:

```sh
yo https://github.com/acme/backend/pull/123 'focus on the migration'
```

### Picking up an existing branch

Name the branch in full and yo checks it out as-is:

```sh
yo fix/rollbacks
```

### Titles and models

Tabs are titled with the session name, `PR#123: <title>` or `Issue#45:
<title>`, or the codename. To choose your own:

```sh
yo --title='Fix flaky retry' my-fix
yo title 'Retry: found it'          # later, from inside the session (or /yo-title)
```

To run one session on a different model without changing your default:

```sh
yo --model=sonnet my-fix
```

### In the background

A session doesn't need a tab. `--bg` starts one with its harness's own
background mode, and gets on with its brief with no tab open:

```sh
yo --bg flaky-retry 'find out why the retry test is flaky'
yo sessions                      # working (background), needs you (background), ...
yo flaky-retry                   # take it over in a tab
yo flaky-retry 'and the other one?'   # Claude: take it over and type that in; Codex: send it, no tab
yo down flaky-retry              # stop it and remove its worktree
```

Taking it over opens the harness's own TUI on the live session, and closing
that tab leaves it running; `yo flaky-retry` again brings back a tab that's
still taking it over. A permission prompt shows as `needs you` in `yo
sessions`, and is answered by taking it over.

A Claude session runs with `claude --bg`, and is taken over with `claude
attach`. `--no-focus` types into a tab that's taking it over, and with
none, sends through the relay, as another session's message. `yo resume`
starts a stopped one again in the background.

A Codex session runs on an app-server yo starts for its background
sessions, and is taken over with `codex --remote`. It needs a brief. A
message goes to it through that server, as your next prompt, tab or no tab.
An idle one unloads after about a minute, and sending to it or taking it
over starts it again. In a repo Codex hasn't trusted, it runs read-only,
asking before each change. The [reference](reference.md#background-sessions)
has the details.

### Codex

Sessions run on Claude Code unless you pick another coding agent. To run one on
the Codex CLI:

```sh
yo --harness=codex my-fix 'make the retry test pass'
```

To make it the default for a repo, a profile or everywhere, set `"harness":
"codex"` there (see the [reference](reference.md#harnesses)). yo remembers
each session's harness, so `yo resume`, `resume-all` and `yo my-fix 'and
now?'` bring a Codex session back on Codex.

A Codex session gets less than a Claude one: there are no agents, settings
layer or shared memory. Codex picks its own session id, which yo picks up
from Codex's records the next time it looks, for example with `yo sessions`.
Until then, `yo sessions` shows it as `waiting?`, which a while after launch
usually means its tab is stopped at one of Codex's prompts.

Codex asks once per repo whether to trust it, and every worktree of that repo
inherits the answer. When it hasn't been asked yet, yo says so before the tab
opens. For a repo yo trusts, it offers to answer for you: at a terminal, yo
asks, and on a yes it adds the repo's main clone to `~/.codex/config.toml`
(one entry at the end; nothing else there changes).

To tell `/quit` from a closed tab, and to see when a session waits on a
permission prompt, Codex needs yo's hooks, which only `yo setup` adds, and
only when asked (they run for every Codex session, yo's or not, though they
act only on yo's). Codex runs a hook only once you've approved it, so setup
then offers to open Codex for that. With the hooks, a session you quit shows
as `ended`, and one at a permission prompt as `needs you`, with a
notification, like a Claude one. Without them, a quit session stays
resumable, and `yo down` or `yo forget` removes it; `yo sessions` still shows
whether it's working or idle. Until the hooks are approved, yo warns that the
new tab will stop at Codex's hook review.

### Antigravity (agy)

Google's Antigravity CLI is a third harness, for launching and resuming
sessions so far:

```sh
yo --harness=agy my-fix 'make the retry test pass'
yo --harness=agy --model=gemini-4-hydrogen-high my-fix 'make the retry test pass'
```

`agy models` lists the models your account can use. As with Codex, set
`"harness": "agy"` on a repo, a profile or everywhere to make it the default,
and yo resumes an agy session on agy (`agy --conversation ID`, with
`yo my-fix 'and now?'` resuming it with a prompt).

agy picks its own conversation id, which yo finds while the session runs, the
next time it looks (`yo sessions`, say). One quit before that stays
`waiting?`, with no id to resume by. agy asks whether to trust each folder it
runs in, worktrees included; for a worktree of a repo yo trusts, yo trusts it
for that session only, so nothing is saved in agy's settings.

An agy session gets less than a Codex one: no hooks (so a quit session stays
resumable, and `yo sessions` shows a running one as `running`, not working,
idle or needs you), no MCP server, skills or relay, no agents, and no
background mode. yo can't tell whether one is working, so `yo down NAME` asks
before ending it, and `--yes` refuses it. The [reference](reference.md#harnesses) has the rest.

## 3. Coming back to sessions

### How a session ends matters

| how it ends | what happens next |
| --- | --- |
| `yo down`, or `yo down NAME` from another session | gone: worktree removed (branch kept), tab closed |
| `/exit` in claude | **ended**: stays out of `resume-all`, but `yo resume <name>` reopens it |
| close the tab, quit iTerm, or a crash | **ready**: `resume-all` brings it back |
| close the tab while it shows CLI | still running, marked **(no tab)**: iTerm leaves claude running; see [Troubleshooting](#9-troubleshooting) |

### Resuming

```sh
yo resume my-fix          # by name, session id, or directory
yo my-fix 'and now?'      # the same, with a message to start on
yo resume-all             # every session that was live, e.g. after a restart
```

Claude Code itself forgets running sessions when it restarts; yo keeps its own
record, so a reboot costs nothing. To restart safely, quit iTerm rather than
`/exit`-ing each session.

A resumed session comes back as it was: same directory, title and settings.
If you quit it and its tab is still there at the shell, it comes back in that
tab, whether you run `yo resume` there or elsewhere
([when](reference.md#reopening-in-the-same-tab)).
`yo resume --model=opus my-fix` switches its model on the way back.

### Cleaning up

Sessions that end without `yo down` leave their worktrees behind. `yo sweep`
finds the ones whose work has landed:

```sh
yo sweep            # dry run: shows what's merged, unmerged, or still in use
yo sweep --apply    # remove the merged ones (branches kept)
```

It never removes a worktree with uncommitted changes (in it or in a
submodule), an open PR, or a
session that's running or would be resumed. `yo forget <name>` drops a session
from yo's records without touching its directory.

## 4. More than one repo

*When you want to start sessions in a repo without `cd`-ing into it, or use
PR links from repos you haven't cloned.*

### Registering repos

```sh
yo config add-repo ~/src/github.com/acme/backend
yo config add-repo acme/frontend      # clones it first, to ~/dev/src/github.com/acme/frontend
yo config                             # what yo knows about
```

Now a session can go to any of them from anywhere:

```sh
yo --repo=frontend my-fix
yo frontend my-fix                    # the same
yo                                    # outside any known clone: the default repo
```

Registered repos are written to `~/.config/yo/config.json`. You rarely need to
edit it by hand, but `yo config edit` opens it and checks it when you save.

### Repos yo doesn't know

A PR or issue link works for any repo. yo clones it if needed, then asks where
it belongs:

```
acme/widgets isn't configured. Where does it go?
  [1] add it to profile mmobeus
  [n] a new profile "acme" that claims every acme/* repo
  [g] just this once, as a guest (no shared memory, not pre-trusted)
choice [g]:
```

Choosing a profile (see [Profiles](#6-profiles)) registers it for good. A
**guest** is for code you haven't vetted: Claude asks before trusting the
folder, and the session doesn't share memory with your others.
`--add-to=PROFILE` or `--add-to=guest` answers in advance; with nobody at the
terminal to ask, it's a guest.

### Clones of a fork

If a clone's `origin` is your fork, keep the real repo as another remote
(`upstream`, conventionally). yo fetches PRs and the main branch from the real
repo, and your own branches from `origin`.

## 5. Working in place

*When you don't want a new worktree: handing work between sessions in the same
tree, or a directory that isn't a unit of work at all.*

```sh
yo --here - 'read HANDOFF.md and pick up where it left off'
```

The session runs where you are, on whatever is checked out; nothing is
fetched or created. Name a repo (`yo --here --repo=backend`) to run in its
clone instead. `yo down` in such a session only closes it; the directory is
left alone. With several sessions in place in one directory, `yo down` from a
tab's CLI finds its session by the tab; if it still can't tell which one it's
in, it says so and leaves the tab open.

To make in place the default for a repo, set `"mode": "here"` on it in the
config; `--worktree` then asks for a worktree for one session.

## 6. Profiles

*When you work on more than one project and want each to have its own
settings: separate memory, a different claude command or permissions, its own
iTerm window.*

A profile groups repos and gives them shared settings:

```json
{
  "profiles": {
    "acme": {
      "owners": ["acme"],
      "memory": "acme",
      "windowGroup": "acme",
      "claude": "claude --permission-mode plan"
    }
  }
}
```

- **`owners`** makes every clone of an `acme/*` repo (under
  `~/dev/src/github.com/acme/`) part of the profile, and any `acme` PR or
  issue link too. Nothing else to list.
- Repos can also be listed under the profile's `repos`, and
  `yo config add-repo <path> --profile=acme` does that for you.
- `yo acme` or `yo --profile=acme -` starts a session in the profile from
  anywhere; give the profile a `dir` to say where.

Every profile setting is in the [reference](reference.md#profile). Settings
resolve from the most specific: command-line flag, then repo, then profile,
then `defaults`.

## 7. Coordinating sessions

*When one session should direct others: a standing session you check in with,
which hands work to workers that report back.*

### Reaching a session by name

```sh
yo my-fix 'rebase on main'
```

If the session is running, your message is typed in and its tab comes to the
front. A draft already in its input is sent along with the message. With `--no-focus`, the message is typed in and the tab stays where
it is, unless the session is waiting on you (a permission prompt, say): then
yo doesn't send it, since an Enter you didn't see could answer the prompt.
If yo can't tell whether it's waiting, the tab comes forward. If the session
isn't running, it's resumed with your message. Any of these names work:
yo's session name, a session id, or the session's Claude name, which its
statusline shows after 📡. Names that match nothing start a new session, as
always. The exact lookup order is in the [reference](reference.md#yo-name).

A running Claude session whose tab yo can't find gets your message through
the relay instead: a one-off `claude -p` on Haiku that sends it with Claude's
`SendMessage`. yo says when it does. The session reads it as a message from
another session (`yo-relay`), not as you, so "go ahead and push" sent this
way is a request, not your go-ahead. yo checks that the relay sent exactly
your text to exactly that session, and if not, says the message wasn't
delivered. The relay runs the session's own Claude command (its profile's),
and gives up after a minute. To pick the way yourself, use `--via=relay` (only the relay) or
`--via=tab` (only typing). `--via=relay` also reaches a Claude session yo
doesn't know, by its Claude name: one started with `claude --bg`, say.

```sh
yo build-bot --via=relay 'the release branch is cut'
```

### A home session

A home is a standing session for the work that isn't any one repo: notes,
plans, shared memory. Make a repo for it called `NAME-home` and register it
to run in place (`yo config edit`):

```json
"repos": { "home": { "path": "~/dev/src/github.com/me/me-home", "mode": "here" } }
```

Then `yo NAME` reaches it:

```sh
yo me 'what is open this week?'
```

`yo me` brings forward its running session, else resumes the most recent one,
else starts one. Quit it with `/exit` to have the next `yo me` start fresh.

### Handing work out

From the home (or any session), start a worker that reports back:

```sh
yo --repo=backend --from=me-home --title='Fix retry' retry-fix '<the brief>'
```

`--from` tells the worker to report back to that session when it's done or
stuck: a Claude worker with `SendMessage`, a Codex one by running
`yo SESSION 'report'`. The brief is all the worker knows: the goal, links, constraints, and
what "done" means.

yo records `--from` with the worker, so the home can find its workers
later. `yo sessions --from=me-home` lists them, and from inside the home,
`yo down --children` tears down the ones that are done, quitting Codex
workers with `/quit` as `yo down NAME` does (with `--yes`, one that doesn't
quit is left as it is; without it, once you've said yes, it's ended). It skips any that are still
working (or that yo can't tell about and can't reach to quit) or have
uncommitted work, and lists them.

### yo as tools: `yo mcp`

A coordinating session can call yo as MCP tools rather than running `yo` in
its shell: `sessions`, `messages`, `start`, `send` and `down`. A brief is
then a plain string, with no shell quoting to get wrong, and the sessions
come back as data rather than a table to parse. `yo setup` offers to
register it with Claude and Codex (`yo setup --mcp` registers it without
asking), and every session of theirs then has the tools.

Each harness's own permissions apply to each tool. Claude asks the first
time a session uses each one, and "don't ask again" allows it from then on;
Codex asks before `start`, `send` and `down`. A session running in a mode
that asks nothing calls them all unasked, so a session you let tear down
sessions can tear down any of them that are done. Pass your own session's name as `from` to `start`,
as `--from` above, and the worker reports back to you. No tool answers a
permission prompt: only you do. See [`yo mcp`](reference.md#yo-mcp).

### Seeing the messages

What sessions send each other, and what yo delivers for you, is logged as
it goes. To read it:

```sh
yo messages                  # every message, oldest first
yo messages --from=me-home   # the home's and its workers'
yo messages retry-fix        # to or from one session
yo messages --watch          # the newest, until ctrl-c
```

```
WHEN  FROM       TO         VIA    STATE      TEXT
12m   me-home    retry-fix  peer   confirmed  Also check the timeout path
3m    retry-fix  me-home    peer   confirmed  Done: PR #212, tests pass
1m    you        cx-review  typed  sent       Rebase on main first
```

A message from one session to another arrives as text naming its sender,
which anyone could also type. So yo calls the sender **confirmed** only when
it also logged that session sending it; otherwise the sender is only
**claimed**. What yo delivers itself (`yo NAME 'text'`, typed, or through
a background session's server or the relay) is from the session yo ran in,
or from `you` in a shell. That's how a Codex session's messages show: it
has no way to send one of its own, so it reports with
`yo SESSION 'report'`. See [`yo messages`](reference.md#yo-messages).

### Agents

*When a repo defines agents (`.claude/agents/*.md`) with their own
instructions.*

```sh
yo --agent=cindy https://github.com/acme/backend/issues/123   # work an issue as Cindy
yo agent cindy                    # Cindy's home
yo cindy 'how is the queue?'      # reach it, however it's doing
```

The agent's instructions replace the default ones, and its tabs and
codenames lead with its name. Only agents merged on the repo's main branch, or
installed in `~/.claude/agents`, are used. Register one under `"agents"` in the config to give it a default repo
and make `yo cindy` reach its home.

An agent's home is a standing session like the home above, with its own
checkout of the main branch (`<clone>-worktrees/agent-cindy`, refreshed when
it starts), run with Remote Control as `cindy-home`. It starts workers with
`--agent=cindy --from=cindy-home`. `yo down` and `yo sweep` leave it alone.

## 8. Under the hood

*What yo sets up for each session, for when you want to change it or need to
know why something behaves as it does.*

### What creating a session does

1. Fetches the main branch (or the PR head) and adds the worktree, reusing a
   local or remote branch of the same name if there is one.
2. Pre-trusts the worktree in `~/.claude.json`, so Claude doesn't ask, and
   copies the clone's `.claude/settings.local.json` (MCP approvals) plus any
   gitignored files the repo lists in `mirror`, such as `.env`.
3. Records the session in yo's ledger (`~/.local/state/yo/sessions/`), under
   an id yo picks, which a hook keeps current through `/clear` and `/exit`.
   The record holds what yo needs to bring the session back (directory, repo,
   profile, title, agent) and what it is: its codename and its brief, the
   first message it was given.
4. Opens the tab and starts claude with yo's settings layer and your message.

### The settings layer

yo never edits `~/.claude/settings.json`; Claude Code and iTerm2 both write
it. Each session gets `claude --settings <file>` instead, composed from yo's
`claude-settings.json`, the profile's `settings` file, the session's memory
directory, and the ledger's hooks. It outranks your settings files, and lists
like permissions merge with yours. `yo setup --merge-settings` applies the
same settings to every claude session.

### Memory

Every yo session shares one auto-memory, across repos and worktrees, at
`~/.claude/memories/yo`. Point `"memories"` in the config's `defaults` at a
repo to keep it in git. A profile or repo can have its own store
(`"memory": "acme"`), `"none"` leaves Claude its per-folder memory, and
`"memories": ""` turns the shared memory off.

### Skills and the statusline

Three skills let a session drive yo, which is how a Claude session is
managed through Remote Control. `yo setup` installs them for Claude in
`~/.claude/skills`, and, when Codex is installed, for Codex in
`~/.codex/skills` (`$CODEX_HOME/skills`), where they're run as `$yo-down` and
so on (or from `/skills`):

| skill | does |
| --- | --- |
| `/yo-down` | tears this session down |
| `/yo-adopt` | records a session yo didn't start, so it survives restarts |
| `/yo-title` | retitles this session's tab |

Codex runs commands in a sandbox that keeps them away from iTerm2 and yo's
state, so its copies ask to run `yo` outside it: approve that when Codex
asks. For `yo title` and `yo adopt`, Codex offers not to ask again for
commands that start that way (it keeps the answer in `~/.codex/rules`);
`yo down` asks every time, because it removes a worktree.

The statusline shows the model, the session's Claude name (📡, what you'd
give `--from` or `yo NAME`), the branch, context used, cost and time. In a session yo
launched, it also hands the cost and context to yo, for `yo sessions`.

A Codex session gets Codex's own status line, set to something close: the
model and its reasoning effort, the directory, the branch, context used and
how much of the five-hour limit is left. It can't show yo's name (Codex
names a session only with `/rename`); the tab's title has it. A status line
of your own wins: yo leaves its out when `~/.codex/config.toml` sets
`[tui] status_line`, or `harnesses.codex` passes `-c tui.status_line=...`.

### iTerm2

- **One window, many tabs.** Sessions open as tabs in one shared window, so
  iTerm's Session Status tool, which lists one window, shows them all.
  `--new-window` opts out once, `"windowMode": "window"` always, and
  `"windowGroup"` names the window (`{repo}` in it gives one per repo).
- **Layout.** `yo setup` adds a workgroup of yo's to iTerm2: the session,
  with a shell as its terminal peer ("CLI"), one shown at a time. A tab yo
  opens enters it whatever the harness (Claude or Codex), so the session has
  the tab to itself and the peer is the shell. Without the workgroup (setup
  run with `--no-iterm`, or iTerm2's preferences unreadable), the tab is
  split: the session left, a shell right. iTerm2 reads workgroups when it
  starts, so restart it after `yo setup` adds yo's: a tab opened before then
  has no shell. Tabs you open yourself keep iTerm2's own Claude Code
  workgroup.
- **Wrapper commands.** A tab enters the workgroup when a program run as
  `claude` or `codex` is in its foreground, whatever started it. So a
  `command` of your own still gets the shell if it ends up running one: a
  wrapper script (with `exec` or without), `env X=1 claude`, a full path to
  it. It doesn't if the program runs under another name (a symlink or copy
  called `claude-beta`), or only inside a container or over ssh, and under
  `auto` that tab gets no split either. A script that is itself named
  `claude` doesn't count: iTerm2 sees the shell running it. For those, set
  `defaults.layout` to `split` (`YO_LAYOUT=split` for one session); it
  applies to every harness.
- **Titles that stick.** claude rewrites the terminal title constantly, so yo
  uses an iTerm profile (`worksesh`) that ignores that and pins the tab title.
  The workgroup's shell has a profile of its own (`yo-shell.json`), so the tab
  keeps the session's title while CLI shows. iTerm2 lists it under the odd
  name `\(parentSession.user.yoTitle)`, which is how the shell gets the title.

### tmux

Inside tmux, yo opens sessions in tmux; from anywhere else, in iTerm2 on
macOS, and in tmux on Linux. Set
`"runner": "tmux"` (in `defaults`, a profile or a repo) to use tmux from
anywhere, or pass `--runner=tmux` for one session. Each session remembers
where it runs, so `yo resume`, `yo NAME` and `yo down` find it there, from an
iTerm tab or a tmux pane alike.

- **Where they go.** Sessions are windows in a tmux session named `yo` (or
  your `windowGroup`), with the session on the left and a shell on the right;
  `--new-window` gives one a tmux session of its own. The window's name is
  the title, and it sticks: there's no profile to set up, and `yo setup` has
  nothing to do for tmux.
- **Nothing attached.** From outside tmux, yo starts the server if none runs,
  and the sessions run detached until you attach. yo says so when it opens one
  or brings one forward with no tmux client to show it, with the line to run
  (`tmux attach -t yo`). Bringing a session forward switches your most recent
  client to it; it can't raise the terminal app that client is in.
- **Which server.** Inside tmux, yo uses the server it runs in. Outside, the
  default server, or the one `tmuxSocket` names (`-L` name or `-S` path).
- **Environment.** Every window gets the server's environment, as it was when
  the server started. A server yo starts gets a login's variables only, so
  sessions don't inherit the session yo was run from. One you started
  yourself keeps what it started with.
- **Closing.** Closing a window (or `kill-window`) ends the session in it:
  unlike an iTerm2 workgroup tab, it's never left running with no tab.

## 9. Troubleshooting

**`yo forget` says the session "is still running" right after I closed its
tab.** Claude takes a moment to exit. The forget worked.

**Claude asks whether to trust the folder.** The repo is a guest, or its
profile has `"trust": false`, or it's an in-place session in a directory yo
didn't create. That's deliberate; answer it once.

**A message didn't reach a running session.** yo finds a session's tab by its
terminal; a session running only through Remote Control has none. For a
Claude session, yo sends the message through the relay instead, and says
whether it was delivered. With `--via=tab`, or for a Codex session, yo says
it wasn't delivered and suggests another way to reach it (Remote Control or
`SendMessage` for a Claude session; for a Codex one, only ending it and
resuming it). If the tab is showing CLI, yo brings it
forward but doesn't type into the shell: switch it to the chat.

**`yo sessions` says `(no tab)`**, as in `idle (no tab)`. The session's claude is still
running, but its tab is gone. iTerm2 does this when a workgroup tab is
closed while it shows CLI: only the CLI shell is ended,
and the chat runs on with no tab (it isn't under Session › Buried Sessions
either). `resume-all` lists these instead of resuming them. End one with
`kill -HUP <pid>` (the pid `yo sessions -o wide` shows), then `yo resume <name>`.
`yo down` from the CLI ends claude itself, so it doesn't leave one behind.

**`worktree path already exists`.** A session by that name already has a
worktree. If yo knows the session (`yo sessions`), `yo my-fix 'message'`
reaches it instead. Otherwise pick another name, or `yo sweep` to clean up.

**The tab says "Chat".** iTerm2's workgroup renamed it. `yo title`
with no argument restores every yo tab's name.

**The tab says "Chat" only while CLI shows.** yo's workgroup was added by an
older yo. Run `yo setup`, restart iTerm2, and open the session again. Setup
leaves alone a profile you've chosen for CLI in iTerm2's workgroup settings:
set it back to none (the first "Default" in the list) for yo to fill it.

**`yo` says the config failed to load.** The message names the bad key or the
JSON error. `yo config edit` checks the file when you save.

**Seeing what yo would do.** `--dry-run` (on starting a session, `yo NAME`,
`yo agent`, `down` and `resume-all`) prints the plan and changes nothing.

**Testing yo itself.** Build it (`cargo build`) and run `target/debug/yo` by
path with `YO_DRY_LAUNCH=1` to print the launch instead of opening iTerm. yo
still records the session before launching, so point `HOME`,
`XDG_STATE_HOME` and `YO_CONFIG` at a throwaway directory too.
