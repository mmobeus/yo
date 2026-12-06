//! A fake [`Sys`] for tests: a settable clock, queued ids and picks, a
//! private environment, canned command answers with every call recorded, and
//! a process table, a fake app-server to connect to, and a fake app.
//! Built for yo-core's own tests, and for other crates'
//! tests with the `fake` feature (as a dev-dependency only).
//!
//! It makes no outside call of its own. [`TempDir`] gives a test a
//! throwaway directory to use as `HOME` and the state directory.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::sys::{AppConn, CommandRunner, CommandSpec, Output, ProcessTable, Signal, Socket, Sys};

/// The pid of the yo under test.
pub const FAKE_PID: u32 = 4242;

/// A fake system. Everything starts empty: no variables, no processes, and
/// every command fails (exit 127) until it's given an answer.
pub struct FakeSys {
    now: Mutex<SystemTime>,
    ids: Mutex<VecDeque<String>>,
    picks: Mutex<VecDeque<usize>>,
    env: Mutex<BTreeMap<String, String>>,
    home: PathBuf,
    hostname: String,
    commands: FakeCommands,
    procs: FakeProcs,
    slept: Mutex<Vec<Duration>>,
    /// Foregrounds that change when it's asked to sleep for a duration:
    /// what changes while yo waits.
    on_sleep: Mutex<Vec<(Duration, String, u32)>>,
    interactive: Mutex<bool>,
    answers: Mutex<VecDeque<String>>,
    server: Arc<FakeServer>,
    app: Arc<FakeApp>,
    os: Mutex<&'static str>,
    exe: Mutex<PathBuf>,
}

impl FakeSys {
    /// A fake whose `HOME` is `home`, at 2026-11-26 08:54:22 UTC.
    pub fn new(home: impl Into<PathBuf>) -> Self {
        FakeSys {
            now: Mutex::new(UNIX_EPOCH + Duration::from_secs(1_795_683_262)),
            ids: Mutex::new(VecDeque::new()),
            picks: Mutex::new(VecDeque::new()),
            env: Mutex::new(BTreeMap::new()),
            home: home.into(),
            hostname: "fakehost".to_string(),
            interactive: Mutex::new(false),
            answers: Mutex::new(VecDeque::new()),
            commands: FakeCommands::default(),
            procs: FakeProcs::default(),
            slept: Mutex::new(Vec::new()),
            on_sleep: Mutex::new(Vec::new()),
            server: Arc::new(FakeServer::default()),
            app: Arc::new(FakeApp::default()),
            os: Mutex::new("macos"),
            exe: Mutex::new(PathBuf::from("/opt/yo/bin/yo")),
        }
    }

    /// The system yo runs on ([`Sys::os`]): macOS until it's set, wherever
    /// the tests run.
    pub fn set_os(&self, os: &'static str) {
        *lock(&self.os) = os;
    }

    /// The yo that's running ([`Sys::exe`]): `/opt/yo/bin/yo` until it's
    /// set, as one under the temporary `HOME` can be (with `yo.app` beside
    /// it, or not).
    pub fn set_yo_exe(&self, exe: &Path) {
        *lock(&self.exe) = exe.to_path_buf();
    }

    /// A fake app-server (JSON-RPC, as Codex's) listening on `path`: each
    /// request is answered with what [`FakeSys::reply`] set for its method
    /// (else an error), after a notification a client must skip.
    pub fn listen(&self, path: &Path) {
        lock(&self.server.listening).push(path.to_path_buf());
    }

    /// Stops the fake app-server listening on `path`.
    pub fn unlisten(&self, path: &Path) {
        lock(&self.server.listening).retain(|p| p != path);
    }

    /// The result a request for `method` gets (each time, until set again).
    pub fn reply(&self, method: &str, result: Value) {
        lock(&self.server.replies).insert(method.to_string(), Ok(result));
    }

    /// The error a request for `method` gets.
    pub fn reply_error(&self, method: &str, message: &str) {
        lock(&self.server.replies).insert(method.to_string(), Err(message.to_string()));
    }

    /// Every message sent to a fake app-server so far, in order.
    pub fn sent(&self) -> Vec<Value> {
        lock(&self.server.sent).clone()
    }

    /// The methods of the requests sent so far, in order.
    pub fn sent_methods(&self) -> Vec<String> {
        self.sent()
            .iter()
            .filter(|m| m.get("id").is_some())
            .filter_map(|m| m["method"].as_str().map(str::to_string))
            .collect()
    }

    /// Puts yo at a terminal (it isn't by default).
    pub fn set_interactive(&self) {
        *lock(&self.interactive) = true;
    }

    /// Queues the next lines `read_answer` gives; with none left, it's at
    /// end of input.
    pub fn push_answers<I: IntoIterator<Item = S>, S: Into<String>>(&self, answers: I) {
        lock(&self.answers).extend(answers.into_iter().map(Into::into));
    }

    pub fn set_now(&self, secs: u64) {
        *lock(&self.now) = UNIX_EPOCH + Duration::from_secs(secs);
    }

    /// Queues the next ids `new_session_id` returns.
    pub fn push_ids<I: IntoIterator<Item = S>, S: Into<String>>(&self, ids: I) {
        lock(&self.ids).extend(ids.into_iter().map(Into::into));
    }

    /// Queues the next answers `pick` gives (each taken modulo `n`).
    pub fn push_picks(&self, picks: impl IntoIterator<Item = usize>) {
        lock(&self.picks).extend(picks);
    }

    pub fn set_env(&self, key: &str, value: &str) {
        lock(&self.env).insert(key.to_string(), value.to_string());
    }

    /// Answers a command run with exactly this program and these args.
    pub fn answer(&self, program: &str, args: &[&str], out: Output) {
        lock(&self.commands.answers).push(Answer {
            program: program.to_string(),
            args: args.iter().map(|a| (*a).to_string()).collect(),
            out,
        });
    }

    /// Answers with success and this stdout.
    pub fn answer_ok(&self, program: &str, args: &[&str], stdout: &str) {
        self.answer(program, args, ok(stdout));
    }

    /// Every sleep asked for.
    pub fn slept(&self) -> Vec<Duration> {
        lock(&self.slept).clone()
    }

    /// Every command spawned (left running) so far.
    pub fn spawned(&self) -> Vec<CommandSpec> {
        lock(&self.commands.spawned).clone()
    }

    /// Every command run so far, in order.
    pub fn calls(&self) -> Vec<CommandSpec> {
        lock(&self.commands.calls).clone()
    }

    /// A running process, with its command name and tty.
    pub fn add_process(&self, pid: u32, comm: &str, tty: Option<&str>) {
        self.add_child(pid, comm, tty, 1);
    }

    /// Running process `pid`'s command line.
    pub fn set_command(&self, pid: u32, command: &str) {
        if let Some(p) = lock(&self.procs.table).get_mut(&pid) {
            p.command = Some(command.to_string());
        }
    }

    /// Running process `pid` runs the program at `exe`.
    pub fn set_exe(&self, pid: u32, exe: &Path) {
        if let Some(p) = lock(&self.procs.table).get_mut(&pid) {
            p.exe = Some(exe.to_path_buf());
        }
    }

    /// A fake app listening on `path`, as process `pid`: each line sent to
    /// it gets `reply` (with `{id}` replaced by the request's id), or, with
    /// `None`, nothing until the wait is over.
    pub fn app_listen(&self, path: &Path, pid: u32, reply: Option<&str>) {
        *lock(&self.app.listening) = Some((path.to_path_buf(), pid, reply.map(str::to_string)));
    }

    /// The lines sent to the fake app so far.
    pub fn app_got(&self) -> Vec<String> {
        lock(&self.app.got).clone()
    }

    /// Running process `pid`'s working directory; `None`: one that can't
    /// be read.
    pub fn set_cwd(&self, pid: u32, dir: Option<&Path>) {
        if let Some(p) = lock(&self.procs.table).get_mut(&pid) {
            p.cwd = dir.map(Path::to_path_buf);
        }
    }

    /// Running process `pid` holds `file` open.
    pub fn hold_open(&self, pid: u32, file: &Path) {
        if let Some(p) = lock(&self.procs.table).get_mut(&pid) {
            p.open.push(file.to_path_buf());
        }
    }

    /// A running process whose parent is `ppid`. Given again, it keeps
    /// the files it holds and its directory.
    pub fn add_child(&self, pid: u32, comm: &str, tty: Option<&str>, ppid: u32) {
        let mut table = lock(&self.procs.table);
        let (cwd, open) = table
            .remove(&pid)
            .map(|p| (p.cwd, p.open))
            .unwrap_or_default();
        table.insert(
            pid,
            Proc {
                comm: comm.to_string(),
                tty: tty.map(str::to_string),
                ppid,
                command: None,
                cwd,
                exe: None,
                open,
            },
        );
    }

    /// `pid` leads `tty`'s (`ttys003`) foreground group.
    pub fn set_foreground(&self, tty: &str, pid: u32) {
        lock(&self.procs.foreground).insert(tty.to_string(), pid);
    }

    /// Once it's asked to sleep for `d`, `pid` leads `tty`'s foreground
    /// group: a terminal that changes while yo waits.
    pub fn set_foreground_after_sleep(&self, d: Duration, tty: &str, pid: u32) {
        lock(&self.on_sleep).push((d, tty.to_string(), pid));
    }

    /// `pid` shrugs off `sig` (by default a signal ends the process, and its
    /// children with it, as a shell passes a hangup on).
    pub fn ignore_signal(&self, pid: u32, sig: Signal) {
        lock(&self.procs.ignored).push((pid, sig));
    }

    /// Every signal sent so far, in order, whether or not it ended anything.
    pub fn signals(&self) -> Vec<(u32, Signal)> {
        lock(&self.procs.sent).clone()
    }
}

/// A successful command's output.
pub fn ok(stdout: &str) -> Output {
    Output {
        status: Some(0),
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
        timed_out: false,
    }
}

/// A command killed at its deadline ([`crate::sys::CommandSpec::timeout`]),
/// having written `stdout` until then.
pub fn timed_out(stdout: &str) -> Output {
    Output {
        status: None,
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
        timed_out: true,
    }
}

/// A failed command's output.
pub fn failed(code: i32) -> Output {
    Output {
        status: Some(code),
        ..Output::default()
    }
}

impl Sys for FakeSys {
    fn now(&self) -> SystemTime {
        *lock(&self.now)
    }

    fn os(&self) -> &'static str {
        *lock(&self.os)
    }

    fn new_session_id(&self) -> String {
        lock(&self.ids)
            .pop_front()
            .unwrap_or_else(|| "00000000-0000-4000-8000-000000000000".to_string())
    }

    fn pick(&self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        lock(&self.picks).pop_front().unwrap_or(0) % n
    }

    fn env(&self, key: &str) -> Option<String> {
        lock(&self.env).get(key).cloned()
    }

    fn env_names(&self) -> Vec<String> {
        lock(&self.env).keys().cloned().collect()
    }

    fn home(&self) -> PathBuf {
        self.home.clone()
    }

    fn cmd(&self) -> &dyn CommandRunner {
        &self.commands
    }

    fn procs(&self) -> &dyn ProcessTable {
        &self.procs
    }

    fn hostname(&self) -> String {
        self.hostname.clone()
    }

    fn interactive(&self) -> bool {
        *lock(&self.interactive)
    }

    fn read_answer(&self) -> Option<String> {
        lock(&self.answers).pop_front()
    }

    fn exe(&self) -> PathBuf {
        lock(&self.exe).clone()
    }

    /// Doesn't wait; records how long it was asked to.
    fn pid(&self) -> u32 {
        FAKE_PID
    }

    fn sleep(&self, d: Duration) {
        lock(&self.slept).push(d);
        let mut hooks = lock(&self.on_sleep);
        for (_, tty, pid) in hooks.extract_if(.., |(at, _, _)| *at == d) {
            self.set_foreground(&tty, pid);
        }
    }

    fn connect_app(&self, path: &Path) -> io::Result<Box<dyn AppConn>> {
        match &*lock(&self.app.listening) {
            Some((p, pid, reply)) if p == path => Ok(Box::new(FakeAppConn {
                app: Arc::clone(&self.app),
                pid: *pid,
                reply: reply.clone(),
                next: None,
            })),
            _ => Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                format!("nothing listens on {}", path.display()),
            )),
        }
    }

    fn connect(&self, path: &Path) -> io::Result<Box<dyn Socket>> {
        if !lock(&self.server.listening).iter().any(|p| p == path) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                format!("nothing listens on {}", path.display()),
            ));
        }
        Ok(Box::new(FakeSocket {
            server: Arc::clone(&self.server),
            inbox: VecDeque::new(),
        }))
    }
}

#[derive(Default)]
struct FakeServer {
    listening: Mutex<Vec<PathBuf>>,
    replies: Mutex<BTreeMap<String, Result<Value, String>>>,
    sent: Mutex<Vec<Value>>,
}

struct FakeSocket {
    server: Arc<FakeServer>,
    inbox: VecDeque<String>,
}

impl Socket for FakeSocket {
    fn send(&mut self, text: &str) -> io::Result<()> {
        let m: Value = serde_json::from_str(text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        lock(&self.server.sent).push(m.clone());
        if let (Some(id), Some(method)) = (m.get("id"), m["method"].as_str()) {
            self.inbox
                .push_back(json!({"method": "fake/noticed", "params": {}}).to_string());
            let reply = match lock(&self.server.replies).get(method) {
                Some(Ok(r)) => json!({"id": id, "result": r}),
                Some(Err(e)) => json!({"id": id, "error": {"code": -32600, "message": e}}),
                None => {
                    json!({"id": id, "error": {"code": -32601, "message": format!("no fake reply for {method}")}})
                }
            };
            self.inbox.push_back(reply.to_string());
        }
        Ok(())
    }

    fn recv(&mut self, _wait: Duration) -> io::Result<Option<String>> {
        Ok(self.inbox.pop_front())
    }
}

struct Answer {
    program: String,
    args: Vec<String>,
    out: Output,
}

#[derive(Default)]
struct FakeCommands {
    answers: Mutex<Vec<Answer>>,
    calls: Mutex<Vec<CommandSpec>>,
    spawned: Mutex<Vec<CommandSpec>>,
}

impl CommandRunner for FakeCommands {
    fn run(&self, cmd: &CommandSpec) -> io::Result<Output> {
        lock(&self.calls).push(cmd.clone());
        let answers = lock(&self.answers);
        // The latest answer wins, so a test can override an earlier one.
        let hit = answers
            .iter()
            .rev()
            .find(|a| a.program == cmd.program && a.args == cmd.args);
        Ok(hit.map_or_else(
            || Output {
                status: Some(127),
                stdout: Vec::new(),
                stderr: format!("fake: no answer for {} {:?}", cmd.program, cmd.args).into_bytes(),
                timed_out: false,
            },
            |a| a.out.clone(),
        ))
    }

    fn spawn(&self, cmd: &CommandSpec) -> io::Result<()> {
        lock(&self.spawned).push(cmd.clone());
        Ok(())
    }
}

#[derive(Default)]
struct FakeApp {
    /// Where it listens, its pid, and its reply.
    listening: Mutex<Option<(PathBuf, u32, Option<String>)>>,
    got: Mutex<Vec<String>>,
}

struct FakeAppConn {
    app: Arc<FakeApp>,
    pid: u32,
    reply: Option<String>,
    next: Option<String>,
}

impl AppConn for FakeAppConn {
    fn peer_pid(&self) -> io::Result<u32> {
        Ok(self.pid)
    }

    fn send_line(&mut self, line: &str) -> io::Result<()> {
        lock(&self.app.got).push(line.to_string());
        let id = serde_json::from_str::<Value>(line)
            .ok()
            .and_then(|v| v["id"].as_str().map(str::to_string))
            .unwrap_or_default();
        self.next = self.reply.as_ref().map(|r| r.replace("{id}", &id));
        Ok(())
    }

    fn recv_line(&mut self, _wait: Duration) -> io::Result<Option<String>> {
        Ok(self.next.take())
    }
}

struct Proc {
    comm: String,
    tty: Option<String>,
    ppid: u32,
    /// Its command line, when it's more than `comm`.
    command: Option<String>,
    cwd: Option<PathBuf>,
    exe: Option<PathBuf>,
    /// The files it holds open.
    open: Vec<PathBuf>,
}

#[derive(Default)]
struct FakeProcs {
    table: Mutex<BTreeMap<u32, Proc>>,
    foreground: Mutex<BTreeMap<String, u32>>,
    ignored: Mutex<Vec<(u32, Signal)>>,
    sent: Mutex<Vec<(u32, Signal)>>,
}

impl ProcessTable for FakeProcs {
    fn comm(&self, pid: u32) -> Option<String> {
        lock(&self.table).get(&pid).map(|p| p.comm.clone())
    }

    fn command(&self, pid: u32) -> Option<String> {
        lock(&self.table)
            .get(&pid)
            .map(|p| p.command.clone().unwrap_or_else(|| p.comm.clone()))
    }

    fn tty(&self, pid: u32) -> Option<String> {
        lock(&self.table).get(&pid).and_then(|p| p.tty.clone())
    }

    fn ppid(&self, pid: u32) -> Option<u32> {
        lock(&self.table).get(&pid).map(|p| p.ppid)
    }

    fn cwd(&self, pid: u32) -> Option<PathBuf> {
        lock(&self.table).get(&pid).and_then(|p| p.cwd.clone())
    }

    fn exe(&self, pid: u32) -> Option<PathBuf> {
        lock(&self.table).get(&pid).and_then(|p| p.exe.clone())
    }

    fn holders(&self, files: &[PathBuf]) -> Vec<(u32, PathBuf)> {
        let table = lock(&self.table);
        let mut out: Vec<(u32, PathBuf)> = table
            .iter()
            .flat_map(|(pid, p)| p.open.iter().map(move |f| (*pid, f.clone())))
            .filter(|(_, f)| files.contains(f))
            .collect();
        out.sort();
        out
    }

    fn foreground(&self, tty: &str) -> Option<u32> {
        let name = tty.strip_prefix("/dev/").unwrap_or(tty);
        lock(&self.foreground).get(name).copied()
    }

    fn signal(&self, pid: u32, sig: Signal) -> bool {
        lock(&self.sent).push((pid, sig));
        let mut table = lock(&self.table);
        if !table.contains_key(&pid) {
            return false;
        }
        if lock(&self.ignored).contains(&(pid, sig)) {
            return true;
        }
        let mut gone = vec![pid];
        while let Some(p) = gone.pop() {
            table.remove(&p);
            gone.extend(table.iter().filter(|(_, c)| c.ppid == p).map(|(k, _)| *k));
        }
        true
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A directory removed when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> io::Result<Self> {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("yo-test-{}-{n}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        // Resolved, so paths compare equal to what canonicalize gives
        // (macOS's /var is a link to /private/var).
        Ok(TempDir(dir.canonicalize()?))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A fake Codex: what the real one leaves under `~/.codex` (checked
/// against Codex 0.172.0), for the Codex harness's tests.
pub struct FakeCodex<'a> {
    pub sys: &'a FakeSys,
}

impl FakeCodex<'_> {
    /// Turns running process `pid` into Codex's shared daemon: no terminal,
    /// running `app-server`.
    pub fn daemon(&self, pid: u32) {
        self.sys.add_process(pid, "codex", None);
        self.sys
            .set_command(pid, "codex app-server --listen unix:// --managed-daemon");
    }

    /// Turns running process `pid` into yo's own app-server
    /// ([`crate::harness::codex::server`]): no terminal, listening on
    /// yo's socket, and recorded as yo's.
    pub fn yo_server(&self, pid: u32) {
        let f = crate::harness::codex::server::Files::new(self.sys);
        std::fs::create_dir_all(&f.dir).unwrap();
        std::fs::write(&f.about, format!(r#"{{"pid":{pid},"program":"codex"}}"#)).unwrap();
        self.sys.add_process(pid, "codex", None);
        self.sys.set_command(
            pid,
            &format!("codex app-server --listen unix://{}", f.sock.display()),
        );
    }

    /// Session `id`'s rollout, as the TUI (`source: "cli"`, or what's
    /// given) writes it: filed under `day` (`YYYY/MM/DD`), starting `at` (a
    /// UTC timestamp like `2026-11-27T03:53:30.908Z`) in `cwd`, told it's
    /// `codename` in its developer instructions, as yo tells it.
    pub fn rollout(
        &self,
        day: &str,
        id: &str,
        cwd: &Path,
        at: &str,
        source: &str,
        codename: &str,
    ) -> PathBuf {
        let dir = self.sys.home().join(".codex/sessions").join(day);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join(format!("rollout-{}-{id}.jsonl", at.replace(':', "-")));
        let meta = serde_json::json!({
            "timestamp": at, "ordinal": 0, "type": "session_meta",
            "payload": {
                "session_id": id, "id": id, "timestamp": at,
                "cwd": cwd.to_string_lossy(), "originator": "codex-tui",
                "cli_version": "0.172.0", "source": source,
                "base_instructions": {"text": "You are Codex..."},
            },
        });
        let event =
            r#"{"timestamp":"x","ordinal":1,"type":"event_msg","payload":{"type":"task_started"}}"#;
        let dev = serde_json::json!({
            "timestamp": at, "ordinal": 2, "type": "response_item",
            "payload": {"type": "message", "role": "developer", "content": [{
                "type": "input_text",
                "text": format!("<permissions>...</permissions> Your codename for this session is \"{codename}\". Introduce yourself with it."),
            }]},
        });
        std::fs::write(&f, format!("{meta}\n{event}\n{dev}\n")).unwrap();
        f
    }

    /// Sessions `(id, pid, cwd)` running: their thread locks, held open
    /// by their processes, in their directories.
    pub fn running(&self, live: &[(&str, u32, &Path)]) {
        let locks = self.sys.home().join(".codex/thread-writer-locks");
        std::fs::create_dir_all(&locks).unwrap();
        std::fs::write(locks.join(".coordination.lock"), "").unwrap();
        for (id, pid, cwd) in live {
            let f = locks.join(format!("{id}.lock"));
            std::fs::write(&f, "").unwrap();
            self.sys.add_process(*pid, "codex", Some("ttys020"));
            self.sys.hold_open(*pid, &f);
            self.sys.set_cwd(*pid, Some(cwd));
        }
    }

    /// A lock a crashed session left behind: no process holds it.
    pub fn stale_lock(&self, id: &str) {
        let locks = self.sys.home().join(".codex/thread-writer-locks");
        std::fs::create_dir_all(&locks).unwrap();
        std::fs::write(locks.join(format!("{id}.lock")), "").unwrap();
    }
}
