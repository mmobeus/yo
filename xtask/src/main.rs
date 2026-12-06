//! yo's gates. `cargo xtask ci` runs every default gate, in the order CI
//! runs them; each gate also has its own subcommand. CI only calls these.
//!
//! The default gates need no secrets and nothing from the network beyond
//! fetching crates. Anything else is its own subcommand. Configuration comes
//! from the environment (and a gitignored `.env`, if present); see
//! `docs/dev/env.md`.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::OnceLock;

/// Variables from `.env`, passed to every command a gate runs.
static DOTENV: OnceLock<Vec<(String, String)>> = OnceLock::new();

const USAGE: &str = "\
usage: cargo xtask <gate>

default gates (cargo xtask ci runs these, in this order):
  lint        cargo fmt --check, cargo clippy -D warnings
  arch        architecture rules over cargo metadata
  deny        cargo-deny: licenses, bans (duplicates, allowed crates), sources
  test        unit and integration tests (cargo nextest), doctests
  app         the app (app/, a workspace of its own), on macOS only: its
              lint, arch, deny and tests, then yo.app assembled beside
              target/debug/yo, for `target/debug/yo app`

other gates (need the network):
  advisories  cargo-deny: the RustSec advisory database

releasing (see docs/dev/release.md):
  dist        build yo into dist/ as tarballs: both macOS targets on macOS
              (each with yo.app beside yo), the native musl one on Linux (saying YO_RELEASE_TAG's version,
              or YO_VERSION, to --version, if set)
  release     publish dist/'s tarballs, every target's, as a GitHub Release
              and update the Homebrew tap (needs YO_RELEASE_TAG, GH_TOKEN,
              HOMEBREW_TAP_TOKEN)
";

type Gate = fn(&Path) -> Result<(), String>;

const DEFAULT_GATES: &[(&str, Gate)] = &[
    ("lint", lint),
    ("arch", arch),
    ("deny", deny),
    ("test", test),
    ("app", app),
];

const OTHER_GATES: &[(&str, Gate)] = &[
    ("advisories", advisories),
    ("dist", |root| {
        dist(root, dist_version()?.as_deref()).map(|_| ())
    }),
    ("release", release),
];

#[allow(clippy::print_stdout, clippy::print_stderr)]
fn main() -> ExitCode {
    let root = workspace_root();
    match load_dotenv(&root.join(".env")) {
        Ok(vars) => DOTENV.get_or_init(|| vars),
        Err(e) => {
            eprintln!("xtask: .env: {e}");
            return ExitCode::FAILURE;
        }
    };

    let args: Vec<String> = std::env::args().skip(1).collect();
    let gates: Vec<(&str, Gate)> = match args.as_slice() {
        [] => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [cmd] if cmd == "help" || cmd == "--help" || cmd == "-h" => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [cmd] if cmd == "ci" => DEFAULT_GATES.to_vec(),
        [cmd] => match DEFAULT_GATES
            .iter()
            .chain(OTHER_GATES)
            .find(|(name, _)| name == cmd)
        {
            Some(gate) => vec![*gate],
            None => {
                eprint!("xtask: unknown gate {cmd:?}\n\n{USAGE}");
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprint!("xtask: expected one gate\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    for (name, gate) in gates {
        eprintln!("==> {name}");
        if let Err(e) = gate(&root) {
            eprintln!("xtask: {name} failed: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn lint(root: &Path) -> Result<(), String> {
    run(root, "cargo", &["fmt", "--all", "--check"])?;
    run(
        root,
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
    )
}

fn test(root: &Path) -> Result<(), String> {
    need_tool(root, "nextest", "cargo install --locked cargo-nextest")?;
    run(
        root,
        "cargo",
        &[
            "nextest",
            "run",
            "--workspace",
            "--locked",
            "--no-tests=warn",
        ],
    )?;
    run(root, "cargo", &["test", "--workspace", "--locked", "--doc"])
}

fn deny(root: &Path) -> Result<(), String> {
    need_tool(root, "deny", "cargo install --locked cargo-deny")?;
    run(
        root,
        "cargo",
        &["deny", "--locked", "check", "licenses", "bans", "sources"],
    )
}

fn advisories(root: &Path) -> Result<(), String> {
    need_tool(root, "deny", "cargo install --locked cargo-deny")?;
    run(root, "cargo", &["deny", "--locked", "check", "advisories"])?;
    run(
        &root.join("app"),
        "cargo",
        &["deny", "--locked", "check", "advisories"],
    )
}

/// The app's gates, in `app/` (its own workspace, `deny.toml` and lock
/// file), then `yo.app` assembled beside `target/debug/yo`. On macOS only:
/// the app is built there first (Linux needs WebKitGTK), and CI's macOS
/// job runs this gate.
#[allow(clippy::print_stderr)]
fn app(root: &Path) -> Result<(), String> {
    if std::env::consts::OS != "macos" {
        eprintln!("skipped: the app builds on macOS only (CI's macOS job runs it)");
        return Ok(());
    }
    let dir = root.join("app");
    need_tool(root, "deny", "cargo install --locked cargo-deny")?;
    run(&dir, "cargo", &["fmt", "--check"])?;
    run(
        &dir,
        "cargo",
        &[
            "clippy",
            "--all-targets",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    arch_in(&dir, APP_FORBIDDEN)?;
    run(
        &dir,
        "cargo",
        &["deny", "--locked", "check", "licenses", "bans", "sources"],
    )?;
    run(&dir, "cargo", &["test", "--locked"])?;
    // custom-protocol: the UI from the binary, as tauri-cli would build it.
    run(
        &dir,
        "cargo",
        &["build", "--locked", "--features", "custom-protocol"],
    )?;
    run(root, "cargo", &["build", "--locked", "-p", "yo-cli"])?;
    let out = root.join("target/debug");
    let bundle = assemble(
        &dir.join("target/debug/yo-app"),
        &dir.join("icons/icon.png"),
        &out,
        &cargo_version(root)?,
    )?;
    eprintln!("built {}: `target/debug/yo app` opens it", bundle.display());
    Ok(())
}

/// The app's bundle, `yo.app`, in `out` (replacing one there): its binary,
/// an `Info.plist` that keeps it out of the Dock and says `version`, and
/// its icon, signed ad hoc (no Developer ID: see "Distribution" in the
/// design).
fn assemble(binary: &Path, icon: &Path, out: &Path, version: &str) -> Result<PathBuf, String> {
    let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let bundle = out.join("yo.app");
    let contents = bundle.join("Contents");
    match std::fs::remove_dir_all(&bundle) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(at(&bundle, e)),
        _ => {}
    }
    for d in ["MacOS", "Resources"] {
        std::fs::create_dir_all(contents.join(d)).map_err(|e| at(&contents, e))?;
    }
    let exe = contents.join("MacOS/yo-app");
    std::fs::copy(binary, &exe).map_err(|e| at(binary, e))?;
    let png = std::fs::read(icon).map_err(|e| at(icon, e))?;
    let icns = contents.join("Resources/icon.icns");
    std::fs::write(&icns, icns_of(&png)).map_err(|e| at(&icns, e))?;
    let plist = contents.join("Info.plist");
    std::fs::write(&plist, info_plist(version)).map_err(|e| at(&plist, e))?;
    run(
        out,
        "codesign",
        &["--force", "--sign", "-", &bundle.to_string_lossy()],
    )?;
    Ok(bundle)
}

/// The bundle's `Info.plist`. `LSUIElement`: a menu bar app, with no Dock
/// icon or menu bar menus of its own.
fn info_plist(version: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>yo-app</string>
  <key>CFBundleIconFile</key>
  <string>icon</string>
  <key>CFBundleIdentifier</key>
  <string>com.github.mmobeus.yo</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>yo</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>{version}</string>
  <key>CFBundleVersion</key>
  <string>{version}</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
"#
    )
}

/// An `.icns` holding one 256x256 PNG (its `ic08` entry).
fn icns_of(png: &[u8]) -> Vec<u8> {
    let entry = u32::try_from(8 + png.len()).unwrap_or(u32::MAX);
    let total = entry.saturating_add(8);
    let mut out = Vec::with_capacity(png.len() + 16);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(b"ic08");
    out.extend_from_slice(&entry.to_be_bytes());
    out.extend_from_slice(png);
    out
}

/// A target a release ships.
struct Target {
    triple: &'static str,
    /// What its tarball is called, `yo-<platform>.tar.gz`: the formula
    /// picks one by OS and CPU, and tools that install from GitHub Releases
    /// (mise, ubi) by the OS and arch in the name.
    platform: &'static str,
    /// The OS and arch that build it, as `std::env::consts` says them.
    os: &'static str,
    arch: &'static str,
}

/// Every target a release ships. macOS builds both of its own; Linux builds
/// only its native one (on an arm64 and an x86_64 runner), so it needs no
/// cross linker. musl, so the Linux binary is static and runs on any distro.
const TARGETS: &[Target] = &[
    Target {
        triple: "aarch64-apple-darwin",
        platform: "darwin_arm64",
        os: "macos",
        arch: "aarch64",
    },
    Target {
        triple: "x86_64-apple-darwin",
        platform: "darwin_amd64",
        os: "macos",
        arch: "x86_64",
    },
    Target {
        triple: "aarch64-unknown-linux-musl",
        platform: "linux_arm64",
        os: "linux",
        arch: "aarch64",
    },
    Target {
        triple: "x86_64-unknown-linux-musl",
        platform: "linux_amd64",
        os: "linux",
        arch: "x86_64",
    },
];

/// The targets a machine of `os` and `arch` (as `std::env::consts` says
/// them) builds.
fn host_targets(os: &str, arch: &str) -> Vec<&'static Target> {
    TARGETS
        .iter()
        .filter(|t| t.os == os && (os == "macos" || t.arch == arch))
        .collect()
}

/// A tarball in `dist/`, and its SHA-256.
struct Built {
    platform: &'static str,
    path: PathBuf,
    sha256: String,
}

impl Built {
    fn new(root: &Path, platform: &'static str) -> Result<Built, String> {
        let path = root.join("dist").join(format!("yo-{platform}.tar.gz"));
        if !path.is_file() {
            return Err(format!("no {}", path.display()));
        }
        let sha256 = sha256(root, &path)?;
        Ok(Built {
            platform,
            path,
            sha256,
        })
    }
}

/// The version `dist` builds, from `YO_RELEASE_TAG` and `YO_VERSION`.
fn dist_version() -> Result<Option<String>, String> {
    let var = |k: &str| {
        std::env::var(k)
            .ok()
            .or_else(|| dotenv(k))
            .filter(|v| !v.is_empty())
    };
    pick_version(var("YO_RELEASE_TAG"), var("YO_VERSION"))
}

/// The release tag's version (as the release workflow's build jobs set
/// `YO_RELEASE_TAG`), else `version`, else none. A tag that isn't a
/// release tag is an error, not a fallback.
fn pick_version(tag: Option<String>, version: Option<String>) -> Result<Option<String>, String> {
    match tag {
        Some(tag) => Ok(Some(tag_version(&tag)?.0.to_string())),
        None => Ok(version),
    }
}

/// Builds `yo` for each of this machine's targets and packs it, with the
/// license (and, on macOS, `yo.app`: see [`dist_app`]), as
/// `dist/yo-<platform>.tar.gz`. With a version, yo is built to
/// say it to `--version` (`YO_VERSION`, which yo-cli reads at compile
/// time); without one, it says Cargo.toml's placeholder.
#[allow(clippy::print_stderr)]
fn dist(root: &Path, version: Option<&str>) -> Result<Vec<Built>, String> {
    let targets = host_targets(std::env::consts::OS, std::env::consts::ARCH);
    if targets.is_empty() {
        return Err(format!(
            "no release target builds on {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
    }
    let version = match version {
        Some(v) => {
            parse_version(v)?;
            v.to_string()
        }
        None => cargo_version(root)?,
    };
    let out = root.join("dist");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut built = Vec::new();
    for t in &targets {
        run(root, "rustup", &["target", "add", t.triple])?;
        let args = [
            "build",
            "--release",
            "--locked",
            "-p",
            "yo-cli",
            "--target",
            t.triple,
        ];
        eprintln!("$ YO_VERSION={version} cargo {}", args.join(" "));
        let status = command(root, "cargo")
            .args(args)
            .env("YO_VERSION", &version)
            .status()
            .map_err(|e| format!("cargo: {e}"))?;
        if !status.success() {
            return Err(format!("cargo {}: {status}", args.join(" ")));
        }
        let tarball = out.join(format!("yo-{}.tar.gz", t.platform));
        let bin_dir = root.join("target").join(t.triple).join("release");
        let mut files = vec!["yo"];
        if t.os == "macos" {
            dist_app(root, t, &bin_dir, &version)?;
            files.push("yo.app");
        }
        let tarball_s = tarball.to_string_lossy();
        let bin_dir_s = bin_dir.to_string_lossy();
        let root_s = root.to_string_lossy();
        let mut args = vec!["-czf", &*tarball_s, "-C", &*bin_dir_s];
        args.extend(&files);
        // MIT: the notice goes with every copy.
        args.extend(["-C", &*root_s, "LICENSE"]);
        run(root, "tar", &args)?;
        let b = Built::new(root, t.platform)?;
        eprintln!("{}  {}", b.sha256, b.path.display());
        built.push(b);
    }
    // The one this machine runs says the version the formula tests for.
    let native = targets
        .iter()
        .find(|t| t.arch == std::env::consts::ARCH)
        .ok_or("none of the targets is this machine's arch")?;
    let bin = root.join("target").join(native.triple).join("release/yo");
    let said = output(root, &bin.to_string_lossy(), &["--version"])?;
    let want = format!("yo {version}");
    if said.trim() != want {
        return Err(format!(
            "{} --version says {said:?}, not {want:?}",
            bin.display()
        ));
    }
    Ok(built)
}

/// The app, built for `t` (a release build, with `custom-protocol`, as
/// `cargo xtask app` builds it) and assembled as `yo.app` in `bin_dir`,
/// beside that target's `yo`, saying `version`: the macOS tarballs carry
/// it, and the formula installs it beside `yo`, where `yo app` looks.
fn dist_app(root: &Path, t: &Target, bin_dir: &Path, version: &str) -> Result<(), String> {
    let dir = root.join("app");
    run(
        &dir,
        "cargo",
        &[
            "build",
            "--release",
            "--locked",
            "--features",
            "custom-protocol",
            "--target",
            t.triple,
        ],
    )?;
    assemble(
        &dir.join("target").join(t.triple).join("release/yo-app"),
        &dir.join("icons/icon.png"),
        bin_dir,
        version,
    )
    .map(|_| ())
}

/// `SHA256SUMS`, in the format `sha256sum -c` and `shasum -c` read.
fn sums(built: &[Built]) -> String {
    built
        .iter()
        .map(|b| format!("{}  yo-{}.tar.gz\n", b.sha256, b.platform))
        .collect()
}

/// Releases `YO_RELEASE_TAG`, `v<version>`, from the tarballs in `dist/`:
/// the release workflow's build jobs run `dist` on each OS and arch, and
/// its release job gathers every tarball there before running this. They
/// go on a GitHub Release with a `SHA256SUMS`, then the tap is told the new
/// version and checksums. The version comes from the tag, not Cargo.toml,
/// and the tag can be on any branch (a hotfix's is on `release/X.Y`). A
/// pre-release (`v0.2.0-rc.1`) is marked one and leaves the tap alone: brew
/// should only see real releases, and the tap's workflow takes only
/// `X.Y.Z`. `GH_TOKEN` creates the release; `HOMEBREW_TAP_TOKEN` can
/// dispatch to `mmobeus/homebrew-tap`.
#[allow(clippy::print_stderr)]
fn release(root: &Path) -> Result<(), String> {
    let need = |k: &str| {
        std::env::var(k)
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("{k} is not set (see docs/dev/release.md)"))
    };
    let tag = need("YO_RELEASE_TAG")?;
    need("GH_TOKEN")?;
    let tap_token = need("HOMEBREW_TAP_TOKEN")?;
    let (_, pre) = tag_version(&tag)?;
    let built = TARGETS
        .iter()
        .map(|t| Built::new(root, t.platform))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{e}: a release ships every target, built by `dist` on each OS"))?;
    let sums_path = root.join("dist/SHA256SUMS");
    std::fs::write(&sums_path, sums(&built))
        .map_err(|e| format!("{}: {e}", sums_path.display()))?;
    let mut args = vec![
        "release".to_string(),
        "create".into(),
        tag.clone(),
        "--verify-tag".into(),
        "--title".into(),
        tag.clone(),
        "--generate-notes".into(),
    ];
    if pre {
        args.push("--prerelease".into());
    }
    args.extend(built.iter().map(|b| b.path.to_string_lossy().into_owned()));
    args.push(sums_path.to_string_lossy().into_owned());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run(root, "gh", &args)?;
    if pre {
        eprintln!("{tag} is a pre-release, so the tap is left as it is");
        return Ok(());
    }

    let sha = |p: &str| {
        built
            .iter()
            .find(|b| b.platform == p)
            .map(|b| b.sha256.clone())
            .unwrap_or_default()
    };
    // The darwin names predate Linux, and the tap's other formulas send
    // them too.
    let fields = [
        "event_type=update-formula".to_string(),
        "client_payload[formula]=yo".into(),
        format!("client_payload[version]={tag}"),
        format!("client_payload[sha256_arm64]={}", sha("darwin_arm64")),
        format!("client_payload[sha256_amd64]={}", sha("darwin_amd64")),
        format!("client_payload[sha256_linux_arm64]={}", sha("linux_arm64")),
        format!("client_payload[sha256_linux_amd64]={}", sha("linux_amd64")),
    ];
    let mut args = vec!["api", "repos/mmobeus/homebrew-tap/dispatches"];
    for f in &fields {
        args.extend(["-f", f.as_str()]);
    }
    eprintln!("$ gh {}", args.join(" "));
    let status = command(root, "gh")
        .args(&args)
        .env("GH_TOKEN", tap_token)
        .status()
        .map_err(|e| format!("gh: {e}"))?;
    if !status.success() {
        return Err(format!("gh api .../dispatches: {status}"));
    }
    Ok(())
}

/// A release tag's version, and whether it's a pre-release (marked one on
/// GitHub, and kept from the tap).
fn tag_version(tag: &str) -> Result<(&str, bool), String> {
    let version = tag
        .strip_prefix('v')
        .ok_or_else(|| format!("the tag is {tag}; a release tag is v<version>"))?;
    Ok((version, parse_version(version)?))
}

/// Checks a release version is `X.Y.Z`, or `X.Y.Z-<pre>` for a
/// pre-release, and says whether it's a pre-release. It ends up in the
/// binary, a release's title and the tap's formula, so nothing else gets in.
fn parse_version(v: &str) -> Result<bool, String> {
    let bad = || format!("{v:?} isn't a release version (X.Y.Z or X.Y.Z-pre)");
    let (core, pre) = match v.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (v, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    let number = |p: &&str| {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (*p == "0" || !p.starts_with('0'))
    };
    if parts.len() != 3 || !parts.iter().all(number) {
        return Err(bad());
    }
    if let Some(pre) = pre {
        let ident =
            |i: &str| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !pre.split('.').all(ident) {
            return Err(bad());
        }
    }
    Ok(pre.is_some())
}

/// Cargo.toml's version (the placeholder a non-release build says), as
/// `cargo metadata` has it for yo-cli.
fn cargo_version(root: &Path) -> Result<String, String> {
    let meta = output(
        root,
        "cargo",
        &["metadata", "--no-deps", "--format-version", "1", "--locked"],
    )?;
    let v: serde_json::Value = serde_json::from_str(&meta).map_err(|e| e.to_string())?;
    v["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == "yo-cli")
        .and_then(|p| p["version"].as_str())
        .map(str::to_string)
        .ok_or_else(|| "no yo-cli in cargo metadata".to_string())
}

fn sha256(root: &Path, file: &Path) -> Result<String, String> {
    let out = output(root, "shasum", &["-a", "256", &file.to_string_lossy()])?;
    out.split_whitespace()
        .next()
        .filter(|h| h.len() == 64)
        .map(str::to_string)
        .ok_or_else(|| format!("shasum said {out:?}"))
}

/// A command's stdout, when it succeeds.
fn output(root: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let out = command(root, program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program} {}: {}: {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Crates that must never be in a crate's (non-dev) dependency tree.
/// See "Architecture rules" in docs/design/core.md.
const FORBIDDEN: &[(&str, &[&str], &str)] = &[
    (
        "yo-core",
        &["tokio", "axum", "agent-client-protocol", "ratatui", "tauri"],
        "yo-core stays synchronous and light",
    ),
    (
        "yo-tui",
        &["yo-core", "yo-local", "yo-client", "yo-daemon"],
        "the TUI sees only the yo API (yo-proto); yo-cli hands it an implementation",
    ),
    (
        "yo-proto",
        &["yo-core"],
        "the yo API's types stand alone, for the app and the daemon's clients",
    ),
];

/// The app's rule, checked in `app/`'s workspace by the `app` gate.
const APP_FORBIDDEN: &[(&str, &[&str], &str)] = &[(
    "yo-app",
    &["yo-core", "yo-local", "yo-daemon"],
    "the app holds no yo logic; it uses only yo-client and yo-proto",
)];

fn arch(root: &Path) -> Result<(), String> {
    arch_in(root, FORBIDDEN)
}

/// `rules` (crate, what it mustn't depend on, why) over the workspace in
/// `dir`.
fn arch_in(dir: &Path, rules: &[(&str, &[&str], &str)]) -> Result<(), String> {
    let out = command(dir, "cargo")
        .args(["metadata", "--format-version", "1", "--locked"])
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let meta: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;

    let names: BTreeMap<&str, &str> = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?)))
        .collect();
    // Package id -> the ids it depends on, other than as a dev-dependency.
    let deps: BTreeMap<&str, Vec<&str>> = meta["resolve"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|node| {
            let id = node["id"].as_str()?;
            let normal = node["deps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|d| {
                    d["dep_kinds"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|k| k["kind"].as_str() != Some("dev"))
                })
                .filter_map(|d| d["pkg"].as_str())
                .collect();
            Some((id, normal))
        })
        .collect();

    let mut errors = Vec::new();
    for (krate, forbidden, rule) in rules {
        let Some(start) = names.iter().find(|(_, n)| *n == krate).map(|(id, _)| *id) else {
            errors.push(format!("{krate}: not in the workspace"));
            continue;
        };
        // Breadth-first, remembering how each crate was reached.
        let mut via: BTreeMap<&str, &str> = BTreeMap::new();
        let mut queue = VecDeque::from([start]);
        while let Some(id) = queue.pop_front() {
            for &dep in deps.get(id).into_iter().flatten() {
                if dep != start && !via.contains_key(dep) {
                    via.insert(dep, id);
                    queue.push_back(dep);
                }
            }
        }
        for &id in via.keys() {
            let name = names.get(id).copied().unwrap_or(id);
            if forbidden.contains(&name) {
                let mut path = vec![name];
                let mut at = id;
                while let Some(&from) = via.get(at) {
                    path.push(names.get(from).copied().unwrap_or(from));
                    at = from;
                }
                path.push(krate);
                path.dedup();
                path.reverse();
                errors.push(format!("{} ({rule})", path.join(" -> ")));
            }
        }
    }
    // yo-core's fake Sys is for tests: a crate may turn on its `fake`
    // feature only as a dev-dependency.
    for p in meta["packages"].as_array().into_iter().flatten() {
        for d in p["dependencies"].as_array().into_iter().flatten() {
            let fake = d["features"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|f| f.as_str() == Some("fake"));
            if d["name"].as_str() == Some("yo-core") && fake && d["kind"].as_str() != Some("dev") {
                errors.push(format!(
                    "{} -> yo-core with `fake` (the fake Sys is for tests: use it only as a dev-dependency)",
                    p["name"].as_str().unwrap_or("?")
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "forbidden dependencies:\n  {}",
            errors.join("\n  ")
        ))
    }
}

#[allow(clippy::print_stderr)]
fn run(root: &Path, program: &str, args: &[&str]) -> Result<(), String> {
    eprintln!("$ {program} {}", args.join(" "));
    let status = command(root, program)
        .args(args)
        .status()
        .map_err(|e| format!("{program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {}: {status}", args.join(" ")))
    }
}

fn need_tool(root: &Path, sub: &str, install: &str) -> Result<(), String> {
    let found = command(root, "cargo")
        .args([sub, "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if found {
        Ok(())
    } else {
        Err(format!(
            "cargo-{sub} is not installed; install it with: {install}"
        ))
    }
}

/// A variable from `.env`, when the environment doesn't set it.
fn dotenv(key: &str) -> Option<String> {
    DOTENV
        .get()?
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

/// A command run from the workspace root, with `.env`'s variables.
fn command(root: &Path, program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(root)
        .envs(DOTENV.get().into_iter().flatten().cloned());
    cmd
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
        .to_path_buf()
}

/// Reads `KEY=VALUE` lines. Blank lines and `#` comments are skipped, and a
/// variable already set in the environment wins over the file.
fn load_dotenv(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut vars = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {}: expected KEY=VALUE", n + 1));
        };
        let key = key.trim();
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(value);
        if std::env::var_os(key).is_none() {
            vars.push((key.to_string(), value.to_string()));
        }
    }
    Ok(vars)
}

#[cfg(test)]
mod tests {
    use super::{Built, host_targets, parse_version, pick_version, sums, tag_version};
    use std::path::PathBuf;

    #[test]
    fn each_machine_builds_its_targets() {
        let triples = |os, arch| {
            host_targets(os, arch)
                .iter()
                .map(|t| t.triple)
                .collect::<Vec<_>>()
        };
        let mac = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
        assert_eq!(triples("macos", "aarch64"), mac);
        assert_eq!(triples("macos", "x86_64"), mac);
        assert_eq!(triples("linux", "aarch64"), ["aarch64-unknown-linux-musl"]);
        assert_eq!(triples("linux", "x86_64"), ["x86_64-unknown-linux-musl"]);
        assert!(triples("windows", "x86_64").is_empty());
    }

    #[test]
    fn the_tag_gives_dist_its_version_before_yo_version() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(
            pick_version(s("v0.3.0-rc.1"), s("9.9.9")),
            Ok(s("0.3.0-rc.1"))
        );
        assert_eq!(pick_version(None, s("9.9.9")), Ok(s("9.9.9")));
        assert_eq!(pick_version(None, None), Ok(None));
        assert!(pick_version(s("0.3.0"), s("9.9.9")).is_err());
    }

    #[test]
    fn checksums_file() {
        let b = |platform, sha256: &str| Built {
            platform,
            path: PathBuf::new(),
            sha256: sha256.into(),
        };
        let a = "a".repeat(64);
        let c = "c".repeat(64);
        assert_eq!(
            sums(&[b("darwin_arm64", &a), b("linux_amd64", &c)]),
            format!("{a}  yo-darwin_arm64.tar.gz\n{c}  yo-linux_amd64.tar.gz\n")
        );
    }

    #[test]
    fn release_tags() {
        assert_eq!(tag_version("v0.2.0"), Ok(("0.2.0", false)));
        assert_eq!(tag_version("v0.2.0-rc.1"), Ok(("0.2.0-rc.1", true)));
        assert!(tag_version("0.2.0").is_err());
        assert!(tag_version("v0.2").is_err());
        assert!(tag_version("release-0.2.0").is_err());
    }

    #[test]
    fn release_versions() {
        assert_eq!(parse_version("0.1.2"), Ok(false));
        assert_eq!(parse_version("10.0.0"), Ok(false));
        assert_eq!(parse_version("0.1.3-rc.1"), Ok(true));
        assert_eq!(parse_version("1.0.0-alpha-2"), Ok(true));
        for bad in [
            "",
            "0.1",
            "0.1.2.3",
            "v0.1.2",
            "0.01.2",
            "0.1.x",
            "0.1.2-",
            "0.1.2-rc..1",
            "0.1.2-rc 1",
            "0.1.2+build",
            "0.1.2-rc;rm",
        ] {
            assert!(parse_version(bad).is_err(), "{bad:?}");
        }
    }
}
