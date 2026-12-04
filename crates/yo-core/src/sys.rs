//! `Sys`: the one place yo-core reaches outside itself (the clock, ids,
//! randomness, the environment, the process table, running commands, and
//! connecting to a server's socket or the app's).
//! The real implementation lives here; tests use [`crate::fake`] (built for
//! yo-core's own tests, and for other crates' tests with the `fake`
//! feature). The fake lives outside this module, so it doesn't share the
//! exemption below.
//!
//! The methods `clippy.toml` bans in the rest of yo-core are allowed here.
//! Files are read and written with plain `std::fs`, under paths built from
//! [`Sys::home`] and [`Sys::env`].

#![allow(clippy::disallowed_methods)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Everything nondeterministic or outside yo-core.
pub trait Sys: Send + Sync {
    fn now(&self) -> SystemTime;
    /// A new random (v4) UUID, lowercase, as `uuidgen | tr A-Z a-z` gives.
    fn new_session_id(&self) -> String;
    /// A random number in `0..n` (0 when `n` is 0). Codenames; bash: `$RANDOM`.
    fn pick(&self, n: usize) -> usize;
    /// An environment variable. `Some("")` is a variable set to nothing,
    /// which some settings treat differently from an unset one.
    fn env(&self, key: &str) -> Option<String>;
    /// The names of every environment variable set (a runner that starts a
    /// server for sessions passes on only some).
    fn env_names(&self) -> Vec<String>;
    fn home(&self) -> PathBuf;
    /// git, gh, osascript, claude, ...
    fn cmd(&self) -> &dyn CommandRunner;
    fn procs(&self) -> &dyn ProcessTable;
    fn hostname(&self) -> String;
    /// The yo binary that's running, for hooks that call yo back.
    fn exe(&self) -> PathBuf;
    /// The pid of the yo that's running.
    fn pid(&self) -> u32;
    /// The system yo runs on, as Rust names it (`macos`, `linux`): what
    /// it's built for, and only a fake says otherwise.
    fn os(&self) -> &'static str {
        std::env::consts::OS
    }
    /// Waits (iTerm loading a profile yo just wrote).
    fn sleep(&self, d: Duration);
    /// Whether yo's stdin and stdout are a terminal, so a question can be
    /// asked there. `false` unless a `Sys` says otherwise (tests never ask).
    fn interactive(&self) -> bool {
        false
    }
    /// A line from yo's stdin: the answer to a `[y/N]` question. `None` at
    /// end of input, or unless a `Sys` says otherwise (tests never read the
    /// real stdin: run from a terminal, they'd wait on it).
    fn read_answer(&self) -> Option<String> {
        None
    }
    /// A connection to the WebSocket server listening on Unix socket
    /// `path` (Codex's app-server). Refused unless a `Sys` says otherwise.
    fn connect(&self, path: &Path) -> io::Result<Box<dyn Socket>> {
        Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            format!("nothing listens on {}", path.display()),
        ))
    }
    /// A connection to the app listening on Unix socket `path` (see
    /// [`crate::approvals`]). Refused unless a `Sys` says otherwise.
    fn connect_app(&self, path: &Path) -> io::Result<Box<dyn AppConn>> {
        Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            format!("nothing listens on {}", path.display()),
        ))
    }
}

/// A connection [`Sys::connect_app`] made, to the app's socket: a line of
/// text each way.
pub trait AppConn: Send {
    /// The pid of the process at the other end, as the system has it (not
    /// as the process says).
    fn peer_pid(&self) -> io::Result<u32>;
    fn send_line(&mut self, line: &str) -> io::Result<()>;
    /// The next line, without its newline, waiting at most `wait`.
    /// `Ok(None)`: none came in time. The other end closing the connection
    /// is an error.
    fn recv_line(&mut self, wait: Duration) -> io::Result<Option<String>>;
}

/// A connection [`Sys::connect`] made: text messages each way.
pub trait Socket: Send {
    fn send(&mut self, text: &str) -> io::Result<()>;
    /// The next message, waiting at most `wait`. `Ok(None)`: none came in
    /// time. The server closing the connection is an error.
    fn recv(&mut self, wait: Duration) -> io::Result<Option<String>>;
}

impl dyn Sys + '_ {
    /// Seconds since the epoch: what the ledger stores, as bash does.
    pub fn unix_now(&self) -> i64 {
        self.now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    }

    /// An environment variable that's set and not empty (bash's `${X:-...}`).
    pub fn env_nonempty(&self, key: &str) -> Option<String> {
        self.env(key).filter(|v| !v.is_empty())
    }
}

/// Runs a command to completion. A program that can't be started is an
/// `Err`; one that runs and fails is an `Ok` with a failing status.
pub trait CommandRunner: Send + Sync {
    fn run(&self, cmd: &CommandSpec) -> io::Result<Output>;
    /// Starts a command and leaves it running after yo exits, its output
    /// discarded.
    fn spawn(&self, cmd: &CommandSpec) -> io::Result<()>;
}

/// What to run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub stdin: Option<Vec<u8>>,
    /// How long [`CommandRunner::run`] waits for it. Past that it's
    /// killed, with everything it started, and its [`Output`] is what it
    /// wrote until then, `timed_out`. `None`: as long as it takes. With a
    /// timeout it runs in a process group of its own, so a Ctrl-C in yo's
    /// terminal doesn't reach it.
    pub timeout: Option<Duration>,
}

impl CommandSpec {
    pub fn new(program: impl Into<String>) -> Self {
        CommandSpec {
            program: program.into(),
            ..CommandSpec::default()
        }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    pub fn timeout(mut self, limit: Duration) -> Self {
        self.timeout = Some(limit);
        self
    }
}

/// How a command ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// The exit code; `None` when killed by a signal.
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// It ran past its [`CommandSpec::timeout`] and was killed: `stdout`
    /// and `stderr` are what it wrote until then.
    pub timed_out: bool,
}

impl Output {
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }

    /// stdout as text, with surrounding whitespace trimmed (as `$(...)` does
    /// with trailing newlines).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim().to_string()
    }
}

/// The process table.
pub trait ProcessTable: Send + Sync {
    /// The command name of a running process, or `None` when it isn't
    /// running.
    fn comm(&self, pid: u32) -> Option<String>;
    /// Its controlling terminal (`ttys003`), if it has one.
    fn tty(&self, pid: u32) -> Option<String>;
    /// Its command line, while it's running.
    fn command(&self, pid: u32) -> Option<String>;
    /// Its parent's pid, while it's running.
    fn ppid(&self, pid: u32) -> Option<u32>;
    /// Its working directory, while it's running and it's ours to see.
    fn cwd(&self, pid: u32) -> Option<PathBuf>;
    /// The program it runs, as the system has it (the file it was started
    /// from, which it can't rewrite), while it's running: `/proc/PID/exe`
    /// where there's `/proc` (Linux), else `lsof`'s first `txt` (macOS).
    fn exe(&self, pid: u32) -> Option<PathBuf>;
    /// Of `files`, each one a running process of ours holds open, with
    /// that process's pid: from `/proc` where there is one (Linux), else
    /// `lsof` (macOS).
    fn holders(&self, files: &[PathBuf]) -> Vec<(u32, PathBuf)>;
    /// The process leading terminal `tty`'s (`/dev/ttys003`) foreground
    /// group: the one being typed to.
    fn foreground(&self, tty: &str) -> Option<u32>;
    /// Sends it `sig`; `false` when it couldn't (no such process, or not
    /// ours).
    fn signal(&self, pid: u32, sig: Signal) -> bool;
}

/// The signals yo sends: those a closed terminal would.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// A hangup: what a terminal's process gets when the terminal closes.
    Hup,
    Term,
}

impl Signal {
    pub fn name(self) -> &'static str {
        match self {
            Signal::Hup => "HUP",
            Signal::Term => "TERM",
        }
    }
}

/// The real thing.
#[derive(Debug, Default)]
pub struct RealSys;

impl Sys for RealSys {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn new_session_id(&self) -> String {
        let mut b = random_bytes();
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
        format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        )
    }

    fn pick(&self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        let b = random_bytes();
        let mut x = [0u8; 8];
        x.copy_from_slice(&b[..8]);
        let r = u64::from_le_bytes(x);
        usize::try_from(r % n as u64).unwrap_or(0)
    }

    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn env_names(&self) -> Vec<String> {
        std::env::vars_os()
            .filter_map(|(k, _)| k.into_string().ok())
            .collect()
    }

    fn home(&self) -> PathBuf {
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    fn cmd(&self) -> &dyn CommandRunner {
        self
    }

    fn procs(&self) -> &dyn ProcessTable {
        self
    }

    fn hostname(&self) -> String {
        Command::new("hostname")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "localhost".to_string())
    }

    fn exe(&self) -> PathBuf {
        RealSys::current_exe()
    }

    fn pid(&self) -> u32 {
        std::process::id()
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }

    fn interactive(&self) -> bool {
        use std::io::IsTerminal;
        std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
    }

    fn connect(&self, path: &Path) -> io::Result<Box<dyn Socket>> {
        let stream = std::os::unix::net::UnixStream::connect(path)?;
        stream.set_write_timeout(Some(SOCKET_WAIT))?;
        stream.set_read_timeout(Some(SOCKET_WAIT))?;
        let key = random_bytes();
        Ok(Box::new(RealSocket(crate::ws::Conn::open(stream, key)?)))
    }

    fn connect_app(&self, path: &Path) -> io::Result<Box<dyn AppConn>> {
        let stream = std::os::unix::net::UnixStream::connect(path)?;
        stream.set_write_timeout(Some(SOCKET_WAIT))?;
        Ok(Box::new(RealAppConn {
            stream,
            got: Vec::new(),
        }))
    }

    fn read_answer(&self) -> Option<String> {
        use std::io::BufRead;
        let mut ans = String::new();
        match std::io::stdin().lock().read_line(&mut ans) {
            Ok(n) if n > 0 => Some(ans),
            _ => None,
        }
    }
}

/// How long a socket's handshake, or a write, may take.
const SOCKET_WAIT: Duration = Duration::from_secs(10);

/// The longest line [`AppConn::recv_line`] takes: an answer is a few
/// dozen bytes.
const APP_LINE_MAX: usize = 64 << 10;

/// [`Sys::connect_app`]'s connection.
struct RealAppConn {
    stream: std::os::unix::net::UnixStream,
    /// What's been read past the last line.
    got: Vec<u8>,
}

impl AppConn for RealAppConn {
    #[cfg(target_os = "macos")]
    fn peer_pid(&self) -> io::Result<u32> {
        use nix::sys::socket::{getsockopt, sockopt::LocalPeerPid};
        let pid = getsockopt(&self.stream, LocalPeerPid).map_err(io::Error::from)?;
        u32::try_from(pid).map_err(|_| io::Error::other("no peer"))
    }

    #[cfg(not(target_os = "macos"))]
    fn peer_pid(&self) -> io::Result<u32> {
        use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
        let cred = getsockopt(&self.stream, PeerCredentials).map_err(io::Error::from)?;
        u32::try_from(cred.pid()).map_err(|_| io::Error::other("no peer"))
    }

    fn send_line(&mut self, line: &str) -> io::Result<()> {
        let mut bytes = line.as_bytes().to_vec();
        bytes.push(b'\n');
        self.stream.write_all(&bytes)
    }

    fn recv_line(&mut self, wait: Duration) -> io::Result<Option<String>> {
        let by = std::time::Instant::now() + wait;
        loop {
            if let Some(i) = self.got.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.got.drain(..=i).take(i).collect();
                return String::from_utf8(line)
                    .map(Some)
                    .map_err(|_| io::Error::other("not text"));
            }
            if self.got.len() > APP_LINE_MAX {
                return Err(io::Error::other("a line too long"));
            }
            let left = by.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.stream.set_read_timeout(Some(left))?;
            let mut buf = [0u8; 4096];
            match self.stream.read(&mut buf) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.got.extend_from_slice(&buf[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// [`Sys::connect`]'s connection: WebSocket over a Unix socket, each frame
/// masked with fresh random bytes, as a client's must be.
struct RealSocket(crate::ws::Conn<std::os::unix::net::UnixStream>);

fn mask() -> [u8; 4] {
    let b = random_bytes();
    [b[0], b[1], b[2], b[3]]
}

impl Socket for RealSocket {
    fn send(&mut self, text: &str) -> io::Result<()> {
        self.0.send(text, mask())
    }

    fn recv(&mut self, wait: Duration) -> io::Result<Option<String>> {
        // A zero timeout is "block forever" to the socket.
        let wait = wait.max(Duration::from_millis(1));
        self.0.stream().set_read_timeout(Some(wait))?;
        self.0.recv(mask())
    }
}

impl RealSys {
    fn current_exe() -> PathBuf {
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("yo"))
    }
}

impl CommandRunner for RealSys {
    fn run(&self, spec: &CommandSpec) -> io::Result<Output> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args);
        if let Some(dir) = &spec.cwd {
            cmd.current_dir(dir);
        }
        cmd.envs(spec.env.iter().map(|(k, v)| (k, v)));
        if let Some(limit) = spec.timeout {
            return run_until(cmd, spec.stdin.as_deref(), limit);
        }
        cmd.stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        if let (Some(input), Some(mut pipe)) = (&spec.stdin, child.stdin.take()) {
            pipe.write_all(input)?;
        }
        let out = child.wait_with_output()?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: out.stderr,
            timed_out: false,
        })
    }

    fn spawn(&self, spec: &CommandSpec) -> io::Result<()> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args);
        if let Some(dir) = &spec.cwd {
            cmd.current_dir(dir);
        }
        cmd.envs(spec.env.iter().map(|(k, v)| (k, v)));
        cmd.stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        // A process group of its own, so the hangup that ends yo's terminal
        // doesn't end it too.
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd.spawn()?;
        if let (Some(input), Some(mut pipe)) = (&spec.stdin, child.stdin.take()) {
            pipe.write_all(input)?;
        }
        // Not waited for: it outlives yo, as bash's `( ... ) & disown` did.
        Ok(())
    }
}

impl ProcessTable for RealSys {
    fn comm(&self, pid: u32) -> Option<String> {
        ps_field(pid, "comm=")
    }

    fn command(&self, pid: u32) -> Option<String> {
        ps_field(pid, "command=")
    }

    fn tty(&self, pid: u32) -> Option<String> {
        ps_field(pid, "tty=").filter(|t| t != "??" && t != "?")
    }

    fn ppid(&self, pid: u32) -> Option<u32> {
        ps_field(pid, "ppid=").and_then(|p| p.parse().ok())
    }

    fn cwd(&self, pid: u32) -> Option<PathBuf> {
        if proc_fs() {
            return std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
        }
        let p = pid.to_string();
        let out = lsof(&["-a", "-d", "cwd", "-F", "pn", "-p", &p]);
        out.into_iter()
            .find(|(q, _)| *q == pid)
            .map(|(_, d)| PathBuf::from(d))
    }

    fn exe(&self, pid: u32) -> Option<PathBuf> {
        if proc_fs() {
            return std::fs::read_link(format!("/proc/{pid}/exe")).ok();
        }
        let p = pid.to_string();
        let out = lsof(&["-a", "-d", "txt", "-F", "pn", "-p", &p]);
        out.into_iter()
            .find(|(q, _)| *q == pid)
            .map(|(_, f)| PathBuf::from(f))
    }

    fn holders(&self, files: &[PathBuf]) -> Vec<(u32, PathBuf)> {
        if files.is_empty() {
            return Vec::new();
        }
        // Each file as the system names it (`/proc`'s links, and `lsof`,
        // give the resolved path), beside the path it was asked by.
        let real: Vec<(PathBuf, &PathBuf)> = files
            .iter()
            .map(|f| (std::fs::canonicalize(f).unwrap_or_else(|_| f.clone()), f))
            .collect();
        let asked = |name: &Path| {
            real.iter()
                .find(|(r, _)| r == name)
                .map(|(_, f)| (*f).clone())
        };
        let mut out: Vec<(u32, PathBuf)> = if proc_fs() {
            proc_open_files()
                .into_iter()
                .filter_map(|(pid, name)| Some((pid, asked(&name)?)))
                .collect()
        } else {
            let mut args = vec!["-F".to_string(), "pn".to_string(), "--".to_string()];
            args.extend(real.iter().map(|(r, _)| r.to_string_lossy().into_owned()));
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            lsof(&args)
                .into_iter()
                .filter_map(|(pid, name)| Some((pid, asked(Path::new(&name))?)))
                .collect()
        };
        out.sort();
        out.dedup();
        out
    }

    fn foreground(&self, tty: &str) -> Option<u32> {
        let name = tty.strip_prefix("/dev/").unwrap_or(tty);
        let out = Command::new("ps")
            .args(["-t", name, "-o", "pid=,tpgid="])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        foreground_leader(&String::from_utf8_lossy(&out.stdout))
    }

    fn signal(&self, pid: u32, sig: Signal) -> bool {
        // pid 0 and 1 aren't a session's: kill would read 0 as "my group".
        pid > 1
            && Command::new("kill")
                .args([&format!("-{}", sig.name()), &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    }
}

/// Runs `cmd` until `limit`, then kills it and everything it started
/// that's still in its process group. The group is its own, so the kill
/// reaches its children's children too (a `sh -c`'s command, and what that
/// starts); the cost is that a Ctrl-C in yo's terminal doesn't reach it, so
/// it runs on after yo is interrupted. Its input and output are files, not
/// pipes, removed as soon as they're made: nothing it leaves running can
/// hold yo, and nothing needs reading while it runs, so yo-core stays on
/// one thread. What it wrote until it ended (or was killed) is read back.
fn run_until(mut cmd: Command, stdin: Option<&[u8]>, limit: Duration) -> io::Result<Output> {
    use std::io::{Seek, SeekFrom};
    use std::time::Instant;

    let input = match stdin {
        Some(bytes) => {
            let mut f = scratch_file()?;
            f.write_all(bytes)?;
            f.seek(SeekFrom::Start(0))?;
            Stdio::from(f)
        }
        None => Stdio::null(),
    };
    let (mut out, mut err) = (scratch_file()?, scratch_file()?);
    cmd.stdin(input)
        .stdout(out.try_clone()?)
        .stderr(err.try_clone()?);
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn()?;
    // Spawned, the command holds the only other handles to its files.
    drop(cmd);
    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() >= limit {
            timed_out = true;
            // Its group's id is its pid: `-pid` is the whole group.
            let _ = Command::new("kill")
                .args(["-KILL", "--", &format!("-{}", child.id())])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = child.kill();
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let read_back = |f: &mut File| -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        f.seek(SeekFrom::Start(0))?;
        f.read_to_end(&mut buf)?;
        Ok(buf)
    };
    Ok(Output {
        status: status.code(),
        stdout: read_back(&mut out)?,
        stderr: read_back(&mut err)?,
        timed_out,
    })
}

/// A new, empty file only yo can read or write (`0600`, created where none
/// was, in the temp directory), already removed: it's gone once its last
/// handle closes.
fn scratch_file() -> io::Result<File> {
    use std::fmt::Write as _;
    use std::os::unix::fs::OpenOptionsExt;

    let dir = std::env::temp_dir();
    loop {
        let name = random_bytes()
            .iter()
            .fold(String::from("yo-run-"), |mut s, b| {
                let _ = write!(s, "{b:02x}");
                s
            });
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(f) => {
                std::fs::remove_file(&path)?;
                return Ok(f);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// One `ps` column for one pid; `None` when there's no such process.
fn ps_field(pid: u32, field: &str) -> Option<String> {
    let out = Command::new("ps")
        .args(["-o", field, "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// Whether processes are read from `/proc` (Linux) rather than `lsof`.
fn proc_fs() -> bool {
    Path::new("/proc/self/fd").is_dir()
}

/// Every file each process of ours has open, from `/proc/PID/fd`: another
/// user's processes can't be read, and are left out.
fn proc_open_files() -> Vec<(u32, PathBuf)> {
    let Ok(procs) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in procs.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(e.path().join("fd")) else {
            continue;
        };
        out.extend(
            fds.flatten()
                .filter_map(|fd| std::fs::read_link(fd.path()).ok())
                .map(|f| (pid, f)),
        );
    }
    out
}

/// `lsof ARGS`, its `-F pn` output as (pid, name) pairs. Nothing when it
/// isn't installed.
fn lsof(args: &[&str]) -> Vec<(u32, String)> {
    let Ok(out) = Command::new("lsof")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    parse_lsof(&String::from_utf8_lossy(&out.stdout))
}

/// `lsof -F pn` output as (pid, name) pairs: a `p` line starts a process,
/// and each `n` line after it is one of its files.
fn parse_lsof(text: &str) -> Vec<(u32, String)> {
    let mut pid = None;
    let mut found = Vec::new();
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.parse().ok();
        } else if let (Some(n), Some(p)) = (line.strip_prefix('n'), pid) {
            found.push((p, n.to_string()));
        }
    }
    found
}

/// Of `ps -o pid=,tpgid=` for one terminal, the process leading its
/// foreground group: the one whose pid is that group's.
fn foreground_leader(ps: &str) -> Option<u32> {
    ps.lines().find_map(|l| {
        let mut cols = l.split_whitespace();
        let pid = cols.next()?;
        (cols.next() == Some(pid))
            .then(|| pid.parse().ok())
            .flatten()
    })
}

/// 16 random bytes from the system's generator.
fn random_bytes() -> [u8; 16] {
    let mut b = [0u8; 16];
    // /dev/urandom exists on every system yo runs on; if it somehow can't
    // be read, fall back to the clock rather than fail a codename.
    let read = File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    if read.is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        b = nanos.to_le_bytes();
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_are_v4_uuids() {
        let id = RealSys.new_session_id();
        assert_eq!(id.len(), 36);
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(parts[2].starts_with('4'));
        assert!(matches!(&parts[3][..1], "8" | "9" | "a" | "b"));
        assert_ne!(id, RealSys.new_session_id());
    }

    #[test]
    fn the_foreground_leader_is_the_group_being_typed_to() {
        // At its prompt the shell leads; with a child in front, the child.
        let idle = "  100   101\n  101   101\n";
        assert_eq!(foreground_leader(idle), Some(101));
        let busy = "  100   102\n  101   102\n  102   102\n  103   102\n";
        assert_eq!(foreground_leader(busy), Some(102));
        // The leader has gone (a pipeline's first command), or nothing.
        assert_eq!(foreground_leader("  101   102\n  103   102\n"), None);
        assert_eq!(foreground_leader(""), None);
    }

    #[test]
    fn lsof_output_is_each_process_and_its_files() {
        let out = "p10\nf46\nn/a/x.lock\nn/a/y.lock\np20\nfcwd\nn/w\n";
        assert_eq!(
            parse_lsof(out),
            [
                (10, "/a/x.lock".to_string()),
                (10, "/a/y.lock".to_string()),
                (20, "/w".to_string())
            ]
        );
        assert!(parse_lsof("n/orphan\n").is_empty());
    }

    #[test]
    fn a_file_held_open_is_found_with_its_holder_and_its_directory() {
        let t = crate::fake::TempDir::new().unwrap();
        let held = t.path().join("held.lock");
        let other = t.path().join("other.lock");
        let _open = File::create(&held).unwrap();
        File::create(&other).unwrap();
        let me = std::process::id();
        let got = RealSys.procs().holders(&[held.clone(), other]);
        assert_eq!(got, [(me, held)]);
        assert_eq!(
            RealSys
                .procs()
                .cwd(me)
                .map(|d| std::fs::canonicalize(d).unwrap()),
            Some(std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap())
        );
    }

    #[test]
    fn the_app_s_connection_knows_its_peer_and_carries_lines() {
        use std::io::{BufRead, BufReader};
        let t = crate::fake::TempDir::new().unwrap();
        let sock = t.path().join("a.sock");
        let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let mut conn = RealSys.connect_app(&sock).unwrap();
        let (served, _) = l.accept().unwrap();
        // The peer is this process, and its program is this test's.
        let me = std::process::id();
        assert_eq!(conn.peer_pid().unwrap(), me);
        assert_eq!(
            RealSys
                .procs()
                .exe(me)
                .map(|p| std::fs::canonicalize(p).unwrap()),
            Some(std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap())
        );
        // Nothing yet: none, in time.
        let wait = Duration::from_millis(50);
        assert_eq!(conn.recv_line(wait).unwrap(), None);
        conn.send_line("{\"ask\":1}").unwrap();
        let mut got = String::new();
        BufReader::new(&served).read_line(&mut got).unwrap();
        assert_eq!(got, "{\"ask\":1}\n");
        // Two lines in one write come one at a time.
        (&served).write_all(b"one\ntwo\n").unwrap();
        assert_eq!(conn.recv_line(wait).unwrap().as_deref(), Some("one"));
        assert_eq!(conn.recv_line(wait).unwrap().as_deref(), Some("two"));
        // The other end closing is an error, not a wait.
        drop(served);
        assert!(conn.recv_line(Duration::from_secs(5)).is_err());
    }

    #[test]
    fn a_run_past_its_deadline_is_killed_keeping_what_it_wrote() {
        let started = std::time::Instant::now();
        // The shell's child's child, which holds its output too: the
        // deadline kills it with the rest, and yo doesn't wait on its
        // output. It writes the grandchild's pid at once, well inside the
        // deadline.
        let spec = CommandSpec::new("sh")
            .args(["-c", "(sleep 30 & echo $!; wait); wait"])
            .timeout(Duration::from_secs(2));
        let out = RealSys.run(&spec).unwrap();
        assert!(out.timed_out && !out.success(), "{out:?}");
        let pid: u32 = out.text().parse().expect("the grandchild's pid");
        assert!(started.elapsed() < Duration::from_secs(5));
        // Killed, it's gone once whoever inherited it reaps it.
        let gone = (0..100).any(|_| {
            if RealSys.procs().comm(pid).is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
            false
        });
        assert!(gone, "the shell's grandchild ({pid}) is still running");

        // One that ends in time is as it would be without a deadline.
        let mut spec = CommandSpec::new("sh")
            .args(["-c", "cat; echo done >&2"])
            .timeout(Duration::from_secs(30));
        spec.stdin = Some(b"in".to_vec());
        let out = RealSys.run(&spec).unwrap();
        assert!(!out.timed_out && out.success(), "{out:?}");
        assert_eq!(
            (out.stdout, out.stderr),
            (b"in".to_vec(), b"done\n".to_vec())
        );
    }

    #[test]
    fn pick_stays_in_range() {
        for n in [1, 2, 7] {
            assert!(RealSys.pick(n) < n);
        }
        assert_eq!(RealSys.pick(0), 0);
    }
}
