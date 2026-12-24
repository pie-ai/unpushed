# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
While the version is below 1.0, breaking changes may land in minor releases.

## [Unreleased]

### Fixed

- `--help`, the man page, the README and the project page now say which
  checkouts are found inside a repository: every checkout git does not track,
  at any depth, not only those in ignored directories. The search still stops
  at a checkout and looks into an ignored directory one level deep. Outside a
  repository nothing changed: one level, no recursion.
- The project page listed `Enter` as opening gitui and said the list refreshes
  every few seconds; it now matches the program (`g` opens gitui, the refresh
  runs once a minute) and lists `e`, `s`/`S` and `r`/`R`.

## [0.8.1] - 2026-12-18

### Changed

- The background refresh runs once a minute instead of every five seconds.
  Each round looks at every tracked file of every repository, which added up
  with large checkouts or several instances open. `r` and `R` still read at
  once, and `--refresh 5` restores the old interval.

### Fixed

- A checkout whose files no longer match the stat data in its index — one that
  was copied, restored from a backup or moved to another volume — no longer
  has every file hashed again on each scan. The scan now writes the refreshed
  stat data back to the index, as `git status` does, so the work is done once.
  With the background refresh this had kept a core or two busy for as long as
  the interface was open.
- The background refresh waits for the previous round to finish and pauses for
  the full interval after it. Rounds that took about as long as the interval
  used to follow each other without a break, and longer ones overlapped.

## [0.8.0] - 2026-12-15

### Added

- A repository that holds checkouts itself is recognised. When the directory
  lies inside a git repository, at any depth, that repository is listed first
  under its directory name, so it can be pushed from the list like the others,
  and the checkouts in the directories it ignores follow. Checkouts of the same
  name are told apart by their path below the repository.

### Changed

- Started inside a single repository, `unpushed` now lists that repository
  instead of reporting that there are no checkouts. Started in the directory
  that holds the checkouts of a meta repository, it lists the meta repository
  as well.

## [0.7.0] - 2026-12-09

### Added

- `e` opens the repository in an external tool — an editor, an IDE. It lists
  the configured tools; a digit or `Enter` starts one, and `a` adds another
  from a small form. Tools live in `~/.config/unpushed/config.toml` (or under
  `$XDG_CONFIG_HOME`) as `[[tool]]` blocks with `name`, `command` and an
  optional `detach = true` for programs with a window of their own. The command
  is a shell line run in the repository, with its path in `$UNPUSHED_REPO`.

## [0.6.0] - 2026-12-07

### Added

- `s` stashes the uncommitted changes of a repository and `S` pops the stash
  again, from the list, the commit tree, the diff and the action menu. This is
  the way past a rebase refused for a dirty tree: `s`, `b`, `S`. A pop that
  conflicts is rolled back and the stash kept, so the tree is never left
  half-applied.
- `--version` prints the repository URL below the version. `-V` stays the bare
  `unpushed <version>` line.

### Changed

- `r` and `R` now fetch after re-reading, as the start does. The local numbers
  are back at once and the remote ones follow as each fetch lands, so a refresh
  shows what has arrived on the remote. `f`/`F` still fetch on their own.
- The rebase refusal for uncommitted changes now names `s` as the way out.

## [0.5.0] - 2026-12-07

### Added

- Homebrew now works on Linux as well. The formula only had `on_macos`, so
  `brew install` failed there even though the statically linked Linux binaries
  were sitting in the release.
- Packages for Arch (AUR, `unpushed-bin`), Fedora/RHEL/openSUSE (`.rpm`, with a
  signed dnf repository) and Alpine (`.apk`, with a signed apk repository).
  The dnf repository is signed with the same key as apt; apk uses its own RSA
  key, since it has no notion of GPG.

- NetBSD, FreeBSD and OpenBSD are checked before every release: each builds and
  passes the full test suite from source, under emulation, with no
  platform-specific code. `cargo install unpushed` is the way in on all three —
  there are no prebuilt BSD binaries.

- `PgUp`/`PgDn` move the cursor ten rows at a time in the repository list and
  the commit tree, as they already paged through the diff.

### Changed

- The repository actions — `p`, `b`, `B`, `g`, `f`, `r` and `Enter` — now work
  from the diff view too. Reading a diff is exactly when you decide to push it,
  and having to go back up two levels first was friction.

### Fixed

- After a successful push, the commit tree and diff now close and you are back
  on the overview. They used to stay open, still listing the commits that had
  just gone out, which read as if the push had done nothing. A refused push
  still keeps the tree open — that is when you want to look.
- After a rebase the commit tree re-reads the commits and the diff closes. A
  rebase replays the commits under new hashes, so both were pointing at commits
  that no longer existed.
- The bulk push confirmation (`A`, `P`) always shows its `[y] push  [n] cancel`
  line. With more than twelve repositories, or in a short terminal, that line
  was pushed out of the dialog, leaving no hint how to answer. The list of
  targets now scrolls with `j`/`k`, `PgUp`/`PgDn` and `Home`/`End` instead of
  ending in "… and N more", and the help line names the keys.
- The repository list scrolls with the cursor. With more repositories than
  fit on screen, moving down used to take the cursor out of view while the list
  stayed put.

## [0.4.0] - 2026-10-19

### Added

- `b` rebases onto the branch's upstream, which is what clears a refused push —
  until now the tool said "rebase first" and offered no way to do it. `B`
  rebases onto the remote's default branch instead, for bringing a topic branch
  up to the mainline.
- Both refuse rather than improvise: a dirty working tree, a detached HEAD or a
  rebase already under way all stop them. On conflict the rebase is aborted, so
  the working tree is left exactly as it was found, and the row says what it
  conflicted with. A rebase that breaks for some other reason — git with no
  committer identity, say — is reported as the failure it is, rather than
  sending you hunting for a conflict that is not there.

### Changed

- A refused push now says which of the four states it is in, and what to do
  about it. Being behind with nothing to push is no longer reported as "already
  up to date", which it never was. Divergence is told apart by its cause: when
  both sides moved, `b` settles it; when the branch was rebased onto the default
  branch, `b` would undo exactly that, so the row points at gitui instead.

## [0.3.0] - 2026-10-19

### Added

- `→` opens a tree of a repository's unpushed commits beside the list: commit,
  date, summary, and the changed files underneath. Commits touching eight files
  or fewer come open, larger ones stay shut and report how many they hold.
  `Space` folds a commit, `←` walks back out. Push, fetch and gitui keep working
  while the tree is open and act on the repository it belongs to.
- `→` on a file shows its diff. Three readings sit on top of each other, in
  order of how quickly they need to register: the whole line is green or red for
  added or removed; the words that actually changed within it are brightened and
  emboldened, so a one-word edit in a long line is not a hunt; and syntax
  colouring is applied to context lines, where the first two do not apply.
- `Enter` lists everything that can be done to a repository, each with the key
  that does it. Pressing the key runs the action and closes the list — a way to
  work before knowing the keys, and to learn them while doing so.

### Changed

- `Enter` no longer opens GitUI; `g` still does. Enter now opens the action
  list, which is where `g` is written down.

## [0.2.1] - 2026-10-19

### Added

- Published to crates.io, so `cargo install unpushed` works. The library target
  comes along with it but carries no stability promise — it exists to serve the
  binary and its tests, and says so.

### Fixed

- The apt repository now indexes every architecture found in its pool instead
  of a hard-coded pair. The `armhf` package shipped as a release asset in 0.2.0
  but never reached the indices, so `apt install` on a 32-bit Raspberry Pi found
  nothing. The publish step also fails now if an architecture has packages but
  no index entries.

## [0.2.0] - 2026-10-19

### Added

- Builds for `armv7-unknown-linux-musleabihf`, published as a tarball and as an
  `armhf` Debian package. Covers 32-bit Raspberry Pi OS from the Pi 2 onwards.
- `Enter` opens GitUI in the selected repository, matching the key used to drill
  into a repository in GitUI itself. `g` continues to work.
- A row that is being read, fetched or pushed shows a spinner, says what it is
  doing, and is dimmed. Pushing takes seconds, and until now the only sign of it
  was a status character that did not move.
- The list refreshes itself every few seconds, so changes made in another
  window appear without pressing a key. Background refreshes are silent: no
  spinner, no lock, busy rows skipped. `--refresh SECONDS` tunes the interval,
  `0` turns it off.

### Fixed

- `r` and `R` now re-read every repository, not only the visible ones. The
  default view hides repositories with nothing to do, so one that had since
  become dirty could never reappear. Pushing stays scoped to the visible rows.
- The cursor stays on the repository you selected when a refresh reorders the
  list around it, instead of sliding onto a different one.
- A repository without an `origin` remote no longer reports a fetch error. Its
  row showed `fetch: and the repository exists.` — the tail of git's four-line
  complaint, read as a sentence on its own. Error text now keeps git's first,
  informative line.
- A row no longer looks idle while a fetch is still running. Startup schedules a
  scan *and* a fetch for every repository; the scan finishes first, and a single
  activity field let it clear the fetch state too. Each kind of work is now
  tracked separately, and the row reports the most consequential one.

### Changed

- Every key that touches a repository is refused while work is already running
  on that row, not just a second push. A fetch during a push would move the refs
  out from under it. Bulk actions skip busy rows and report how many.
- The push confirmation accepts only `y`. `Enter` no longer confirms it: now
  that `Enter` is the main action key in the list, accepting it here would turn
  a habitual keypress into consent for a bulk push. `j` is gone too — it means
  "down" everywhere else.

## [0.1.0] - 2026-10-19

First release.

### Added

- Shell completions for bash, zsh and fish, and a man page, both generated from
  the command line definition.
- Terminal interface listing every git checkout one level below a directory,
  with branch, distance from the upstream, distance from the remote default
  branch, and working tree state.
- Push from the list: single repository (`p`), every visible one (`A`), or every
  marked one (`P`). Bulk pushes ask for confirmation and name their targets.
- Push fetches the repository first, refuses when the branch is behind
  `origin/<branch>`, and uses an explicit refspec so a wrong upstream cannot
  send commits to the wrong remote branch. A branch missing on the remote is
  created with its upstream set.
- Background fetch on start; rows are re-read as each fetch lands.
- Open GitUI in the selected repository (`g`), with full terminal handover.
- Filter by branch or repository name (`/`), mark rows (`Space`), toggle between
  "needs attention" and all repositories (`a`).
- Plain table output (`-T`), used automatically when stdout is not a terminal.
- Man page and shell completions for bash, zsh and fish.

[Unreleased]: https://github.com/pie-ai/unpushed/compare/v0.8.1...HEAD
[0.8.1]: https://github.com/pie-ai/unpushed/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/pie-ai/unpushed/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/pie-ai/unpushed/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/pie-ai/unpushed/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/pie-ai/unpushed/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/pie-ai/unpushed/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/pie-ai/unpushed/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/pie-ai/unpushed/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/pie-ai/unpushed/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/pie-ai/unpushed/releases/tag/v0.1.0
