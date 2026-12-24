# unpushed

Overview of unpushed commits across many git checkouts.

GitUI and friends work on one repository at a time. `unpushed` sits a level
above: point it at the directory that holds your checkouts and it shows, for all
of them at once, what is not pushed yet and what is dirty — and lets you push
from the list.

```
2 need work · 44 clean · 0 failed   (47 repos, 2 visible)
/home/you/src

      Repo          Branch         Upstream     Main
   ↑  backend-api   feature/login  no upstream  ↑3
   ⚠  shared-lib    main           —            on default  ⚠ 2 modified

j/k select · Space mark · p push · A visible · P marked · g gitui · f/F fetch · …
```

Outside a repository, only **one level** is searched. Point it at the
directory that *holds* the checkouts, not at the root of a tree.

Inside a repository it is different — think of a "meta" repository whose
sub-projects are cloned into it. Start `unpushed` anywhere inside such a
repository and the list is the same: the repository itself comes first, under
its directory name, so its own commits can be pushed too, followed by every
checkout git does not track, **at any depth** of its working tree. Two limits
keep that cheap: the search stops at a checkout, so repositories inside a
listed checkout are not listed; and a directory git ignores is looked into only
one level deep — it is either a checkout itself or holds checkouts directly
below it. "Ignored" means whatever git ignores there, including your global
excludes. The nearest enclosing repository counts, so inside one of the
sub-projects only that one is listed. Third-party clones in ignored build
directories are rows as well; clean ones stay out of the default view.

## Install

**Homebrew** (macOS *and* Linux):

```bash
brew tap pie-ai/unpushed
brew install unpushed
```

**Debian / Ubuntu**:

```bash
curl -fsSL https://pie-ai.github.io/unpushed/key.gpg \
  | sudo tee /etc/apt/keyrings/unpushed.asc > /dev/null
echo "deb [signed-by=/etc/apt/keyrings/unpushed.asc] https://pie-ai.github.io/unpushed stable main" \
  | sudo tee /etc/apt/sources.list.d/unpushed.list
sudo apt update && sudo apt install unpushed
```

**Arch Linux** — from the AUR:

```bash
yay -S unpushed-bin     # or paru, or makepkg -si
```

**Fedora, RHEL, openSUSE**:

```bash
sudo curl -fsSLo /etc/yum.repos.d/unpushed.repo \
  https://pie-ai.github.io/unpushed/unpushed.repo
sudo dnf install unpushed
```

**Alpine**:

```sh
sudo curl -fsSLo /etc/apk/keys/unpushed.rsa.pub \
  https://pie-ai.github.io/unpushed/alpine-key.rsa.pub
echo "https://pie-ai.github.io/unpushed/apk" | sudo tee -a /etc/apk/repositories
sudo apk update && sudo apk add unpushed
```

**Prebuilt binaries** for Linux (x86_64, aarch64, armv7) and macOS (Apple
silicon, Intel) are attached to every
[release](https://github.com/pie-ai/unpushed/releases). They are statically
linked and have no runtime dependencies.

On a Raspberry Pi, apt picks `arm64` on a 64-bit OS and `armhf` on a 32-bit one.
The `armhf` build targets ARMv7, so it covers the Pi 2 and later; the Pi 1 and
Zero are ARMv6 and are not supported.

**BSD** — NetBSD, FreeBSD and OpenBSD build and pass the full test suite from
source; install Rust and git from your package manager, then:

```sh
cargo install unpushed
```

There are no prebuilt BSD binaries, and no package in pkgsrc or ports. The
[BSD workflow](.github/workflows/bsd.yml) runs the suite on all three before
every release — see the table under *Development* for the versions covered.

**Cargo** — needs Rust 1.88 or newer:

```bash
cargo install unpushed
```

Or straight from the repository, for an unreleased state:

```bash
cargo install --git https://github.com/pie-ai/unpushed
```

## Usage

```bash
unpushed                  # current directory
unpushed ~/src/checkouts  # explicit directory
unpushed ~/src/meta       # a repository: itself plus the checkouts inside it
unpushed -T               # plain table instead of the interface
```

| Flag | Meaning |
|------|---------|
| `-T`, `--table` | print a table instead of the interface |
| `-a`, `--all` | also show repositories with nothing to do (table only) |
| `-j`, `--threads N` | parallel jobs (default 8) |
| `-R`, `--refresh SECONDS` | background refresh interval, `0` turns it off (default 60) |
| `-t`, `--timing` | print discovery and scan duration (table only) |
| `-V`, `--version` | print version; `--version` also prints the repository URL |
| `-h`, `--help` | usage |

Without a terminal on stdout the table is printed automatically, so the command
works in a pipe. Its exit status is non-zero when a repository could not be
scanned.

### Keys

| Key | Action |
|-----|--------|
| `j`/`k`, `↑`/`↓` | move the selection |
| `PgUp`/`PgDn`, `Home`/`End` | page through the list, jump to its ends |
| `→`, `l` | open the commit tree; again on a file opens its diff |
| `←`, `h`, `Esc` | back one level |
| `Enter` | list everything that can be done here, with its key |
| `g` | open GitUI in the repository |
| `e` | open the repository in an external tool — an editor, an IDE |
| `Space` | mark a row |
| `p` | push the selected repository |
| `b` | rebase onto the upstream — what clears a refused push |
| `B` | rebase onto the remote's default branch |
| `s` | stash the uncommitted changes — what clears a refused rebase |
| `S` | pop the stash |
| `A` | push every **visible** repository (asks first) |
| `P` | push every **marked** repository (asks first) |
| `f` / `F` | fetch (selected / all visible) |
| `r` / `R` | refresh: re-read, then fetch in the background (selected / all) |
| `/` | filter by branch or name |
| `a` | show all repositories, not just those needing attention |
| `q` | quit |

`Enter` opens a list of everything that can be done to the repository under the
cursor, each with the key that does it. Pressing that key runs the action and
closes the list — a way to work before knowing the keys, and to pick them up
while doing so.

`g` requires [gitui](https://github.com/gitui-org/gitui) on your `PATH`; without
it the row simply reports that it is missing. Quitting gitui returns you to the
list with the same row selected, ready for `p`.

While a repository is being fetched, read or pushed, its row shows a spinner and
says what it is doing, and every key that would touch that repository is refused
until it settles — a fetch in the middle of a push would move the refs out from
under it. Moving the cursor and marking rows stay available, as do all other
repositories.

## Looking at what you are about to push

`→` opens a tree of the commits this repository has not pushed, beside the
list. Commits touching a handful of files come open; larger ones stay shut and
say how many they hold, so one sprawling commit cannot bury the rest. `Space`
folds a commit open or shut, `→` on a file shows its diff with syntax
highlighting, and `←` walks back out.

The commit count in the tree is measured against the same reference as the
`↑` in the list — the branch's upstream when it has one — so the two can never
disagree. Push, fetch and gitui keep working while the tree is open and act on
the repository it belongs to, so you can read the commits and then push without
going back.

## What it does on start, and while it runs

The local scan finishes in well under a second — 47 checkouts take around 200 ms
across eight threads once the filesystem cache is warm. A fetch for every
repository then runs in the background and each row is re-read as its fetch
lands, so the numbers update underneath you rather than being stale until you
ask.

From then on the list keeps itself current: once a minute every repository is
read again, so a file you change in another window shows up on its own; `r` and
`R` read at once when you do not want to wait. A read looks at every tracked
file, which is why it is not done more often by default — `--refresh 5` brings
the list closer to live at the price of that work every five seconds. The
refresh is deliberately invisible: it shows no spinner and locks nothing, because a row must never be busy at the moment
you reach for a key. Repositories that are already working are skipped, and the
cursor stays on the repository you had selected even when the list reorders
around it. `--refresh 0` turns it off.

Like `git status`, a read refreshes the stat data in the repository's index
when it has gone stale — after a checkout was copied or restored, say — so the
files are compared by content once rather than on every round. Nothing else in
the repository is written by reading it.

`r` and `R` are the same thing asked for by hand, plus the remote: the local
read is back at once and a fetch follows, so what has arrived on the remote
shows up without a second key. `R` covers **every** repository, including those
the current view hides. Pushing (`A`) stays scoped to what you can see: read everything, write
only what is in front of you.

## Pushing

Push is deliberate about three things:

- **It fetches the repository first.** The behind-check is only meaningful
  against fresh refs, and the background fetch may not have reached this
  repository yet.
- **It refuses when the branch is behind `origin/<branch>`** and says so, rather
  than forcing. Being behind the *default* branch does not block anything — that
  is normal for a topic branch, and blocking on it would defeat the purpose.
- **It uses an explicit refspec** (`refs/heads/B:refs/heads/B`), so a missing or
  wrong upstream cannot send commits to the wrong remote branch. A branch that
  does not exist on the remote is created, with the upstream set.

## Rebasing

Push refuses when the branch is behind its upstream. `b` is the way out: it
fetches, rebases onto `origin/<branch>`, and the push then goes through.

`B` rebases onto the remote's default branch instead — bringing a topic branch
up to the mainline. Afterwards the branch has diverged from its own upstream,
and reconciling that needs a force push, which this tool does not do; the row
says so and points at gitui.

Both refuse rather than improvise: a dirty working tree, a detached HEAD or a
rebase already under way all stop them. On conflict the rebase is aborted, so
the working tree is left exactly as it was found — the row says what it
conflicted with and leaves the resolving to an editor.

Interactive prompts are suppressed (`GIT_TERMINAL_PROMPT=0`,
`ssh -o BatchMode=yes`): several pushes run at once, and a background job cannot
answer a passphrase prompt. Authentication failures are reported on the row.

## Stashing

A rebase refuses over uncommitted changes, so `s` puts them on the stash and
`S` pops them again afterwards: `s`, `b`, `S`. Only changes to tracked files
are stashed; untracked files do not stop a rebase and stay where they are.

`S` follows the same rule as the rebase — the tree changes cleanly or not at
all. It refuses when there are uncommitted changes, and if the stash no longer
applies cleanly the attempt is rolled back and the stash is kept, to be popped
and resolved in gitui.

## External tools

`e` lists the programs you have set up and starts one for the repository under
the cursor: the digit in front of a tool starts it straight away, `Enter` starts
the one the cursor is on. It works from the list, the commit tree, the diff and
the `Enter` menu.

`a` in that list adds a tool — a name, a command, and whether it runs in this
terminal or in a window of its own. Tools are kept in
`~/.config/unpushed/config.toml` (or under `$XDG_CONFIG_HOME`), which is also
where you change or remove them:

```toml
[[tool]]
name    = "Helix"
command = "hx ."

[[tool]]
name    = "VS Code"
command = "code ."
detach  = true
```

- **`command`** is a shell command line, run with the repository as working
  directory. The repository's path is also in `$UNPUSHED_REPO`.
- **`detach`** is for programs that open their own window: the tool is started
  and the list stays where it is. Without it the tool gets the terminal, as
  gitui does, and the row is read again when it exits.

Adding a tool appends to the file and leaves the rest of it — comments
included — as you wrote it. A file that does not parse stops the interface from
starting and says where the mistake is, rather than quietly showing no tools.

## Reading the table

Markers: `↑` unpushed · `↓` behind · `⇅` both · `⚠` only local changes ·
`·` nothing to do · `!` scan failed.

Two distinctions the output keeps apart, because conflating them is the mistake
this tool exists to avoid:

- **`no upstream` vs. `—`** — a branch with no upstream was never pushed; a `—`
  under *Upstream* means it is in sync with one.
- **Unpushed vs. ahead of the default branch** — "unpushed" is measured against
  the upstream when there is one. A branch can be far ahead of `origin/main` and
  still be fully pushed.

A repository whose scan failed is never counted as clean and never hidden by the
default view.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

All three run in CI. Tested on every push against glibc (x86_64), musl (x86_64) and macOS
(arm64). The musl run matters because the published Linux binaries are
statically linked against it — what Debian and Raspberry Pi users install.

The BSDs are checked on demand and before each release, under emulation:

| | Rust | Result |
|---|---|---|
| NetBSD 11.0 | 1.96.1 (pkgsrc `rust-bin`) | all tests pass |
| FreeBSD 14.3 | 1.99.0 (ports `rust`) | all tests pass |
| OpenBSD 7.9 | 1.94.1 (`rust`) | all tests pass |

No platform-specific code was needed for any of them.

The scan and push tests build real repositories with `git` in a temporary
directory, including a local bare remote, so pushing is exercised for real
without a network. `tests/render.rs` draws the widgets into ratatui's test
backend and asserts on the resulting text.

`src/cli.rs` is the single source for the parser, the help text, the man page
and the shell completions; `build.rs` generates the latter two into `man/` and
`completions/`.

Reading uses `git2` with default features off and libgit2 linked statically;
fetch and push run as `git` subprocesses, where the SSH agent and credential
helpers behave exactly as they do in your shell.

## License

MIT or Apache-2.0, at your option. See [LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE) and
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).
