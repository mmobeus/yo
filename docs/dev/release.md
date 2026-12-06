# Releasing yo

The tag is the version. `Cargo.toml` keeps a placeholder (`0.0.0-dev`), and a
build from a checkout (`cargo build`, `cargo install --path`) says
`yo 0.0.0-dev`. A release is a `v<version>` tag on a commit whose CI passed:
on `main` for a normal release, on a `release/X.Y` branch for a hotfix. There
is no release PR, and nothing to bump.

Since any `v*` tag publishes, the repo's "release tags" ruleset lets only
repository admins create, move or delete `v*` tags. A released tag never
moves: its tarballs and the formula's checksums are tied to it.

Pushing the tag runs `.github/workflows/release.yml`, which calls
`cargo xtask release`:

1. It takes the version from the tag: `vX.Y.Z`, or `vX.Y.Z-<pre>` (for
   example `v0.2.0-rc.1`) for a pre-release. Anything else fails.
2. Three build jobs run `cargo xtask dist`, which builds `yo` for its
   machine's targets with `YO_VERSION` set to that version (yo-cli reads it
   at compile time), and packs each, with `LICENSE`, as
   `dist/yo-<platform>.tar.gz`. On macOS it builds the app (`app/`) for each
   target too, assembles it as `yo.app` with that version in its
   `Info.plist`, signs it ad hoc, and packs it beside `yo`:

   | runner | target | tarball |
   | --- | --- | --- |
   | `macos-latest` | `aarch64-apple-darwin` | `yo-darwin_arm64.tar.gz` |
   | `macos-latest` | `x86_64-apple-darwin` | `yo-darwin_amd64.tar.gz` |
   | `ubuntu-latest` | `x86_64-unknown-linux-musl` | `yo-linux_amd64.tar.gz` |
   | `ubuntu-24.04-arm` | `aarch64-unknown-linux-musl` | `yo-linux_arm64.tar.gz` |

   Linux builds only its native target, so it needs no cross linker; musl
   makes the binary static, for any distro. The native one has to say
   `yo <version>` to `--version`, since the formula's test checks that.
3. The release job gathers the four tarballs into `dist/` and runs
   `cargo xtask release`, which writes `dist/SHA256SUMS` (for
   `sha256sum -c`) and creates the GitHub Release with generated notes, the
   tarballs and `SHA256SUMS`. It refuses to release without all four. A
   pre-release is marked as one.
4. For a release (not a pre-release), it dispatches `update-formula` to
   `mmobeus/homebrew-tap` with the formula's name (`yo`), the tag and the
   four checksums (`sha256_arm64` and `sha256_amd64` for macOS, as before,
   and `sha256_linux_arm64`, `sha256_linux_amd64`). The tap's workflow
   sets each on the line after its tarball's url and commits the new
   `Formula/yo.rb`. A pre-release leaves the tap alone, so brew never sees
   it.

The workflow runs from the tagged commit, so a tag is released with the
`release.yml` and `xtask` that commit has. Tags from before this flow
(`v0.1.1` and earlier) check the tag against `Cargo.toml`; don't cut a
hotfix branch from one.

## Cutting a release

From an up-to-date `main` whose CI passed:

```sh
git tag v0.2.0 && git push origin v0.2.0
```

Then `brew upgrade yo` (or `brew install mmobeus/tap/yo`) picks it up, on
macOS and on Linux, once the tap's workflow has run; `yo --version` says
`yo 0.2.0`.

## A hotfix

Only when a fix has to ship without what's merged to `main` since the last
release. Land the fix on `main` first, then:

```sh
git switch -c release/0.2 v0.2.0       # or the branch, if an earlier hotfix made it
git cherry-pick <the fix's commit>
git push -u origin release/0.2         # CI runs on release/ branches too
# once CI passes:
git tag v0.2.1 && git push origin v0.2.1
```

A `release/X.Y` branch is made on demand and can be deleted once its tag is
pushed; the tag keeps the commit. Hotfix only the newest release line: the
tap follows whichever release went out last, so a `v0.1.x` after `v0.2.0`
would move brew back to 0.1.

## Trying it out

`cargo xtask dist` builds this machine's tarballs without publishing
anything: the macOS pair on a Mac, the native musl one on Linux. With
`YO_VERSION=0.2.0` (or `YO_RELEASE_TAG=v0.2.0`, as the workflow sets it) it
builds them to say that version; without, they say the placeholder.

To try the whole workflow without touching brew, push a pre-release tag
(`v0.2.1-rc.1`, from `main` or a `release/` branch), check the GitHub
Release, then delete it and the tag:

```sh
gh release delete v0.2.1-rc.1 --cleanup-tag --yes
```

## What it needs

| variable | what |
| --- | --- |
| `YO_RELEASE_TAG` | the tag being released; the workflow sets it from the pushed tag, for `dist` (the version) and `release` |
| `GH_TOKEN` | creates the release; the workflow's own token, with `contents: write` |
| `HOMEBREW_TAP_TOKEN` | can dispatch to `mmobeus/homebrew-tap`: a token from the org's Homebrew GitHub App (`HOMEBREW_APP_ID`, `HOMEBREW_APP_PRIVATE_KEY`, org secrets this repo has access to) |
| `YO_VERSION` | `cargo xtask dist` only, and optional: the version the build says when `YO_RELEASE_TAG` isn't set |

`cargo xtask dist` needs none of the others. The macOS binaries and `yo.app`
aren't notarized, and the app is signed ad hoc: a formula's download isn't
quarantined, so macOS doesn't need either. The formula installs `yo.app`
beside `yo` in its Cellar (`bin.install "yo.app"`), where `yo app` looks.
