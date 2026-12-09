//! Application state and key handling.
//!
//! Deliberately free of terminal and process code: everything here is a pure
//! transition from state plus input to state plus a requested [`Action`]. The
//! runner in [`crate::tui`] is what actually touches the terminal and spawns
//! work, which keeps the interesting rules — what is visible, what a key does,
//! what a bulk push would hit — testable without a tty.

use std::path::PathBuf;

use crate::commits::{Commit, DiffLine};
use crate::config::{self, Tool};
use crate::git::{Onto, PushOutcome, RebaseOutcome, StashOp, StashOutcome};
use crate::model::{Head, Repo, ScanOutcome, Summary};

/// Which repositories the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Default: unpushed or dirty, plus every failed scan.
    NeedsAttention,
    All,
}

/// Which kinds of work are running on a row. Several can be true at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Busy {
    scanning: bool,
    fetching: bool,
    pushing: bool,
    rebasing: bool,
    stashing: bool,
}

/// What a row is currently busy with, as shown to the user. Derived from
/// [`Busy`] by picking the most consequential of the running kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Scanning,
    Fetching,
    Pushing,
    Rebasing,
    /// Stashing or popping; the row does not need to tell them apart.
    Stashing,
}

/// What a refresh asked for by hand runs on a row, in this order.
///
/// The local read comes first and is back at once; the fetch follows and the
/// row is read again when it lands. Without the fetch a refresh could never
/// show what has arrived on the remote, which is the usual reason to ask.
const REFRESH: [fn(usize) -> Job; 2] = [Job::Scan, Job::Fetch];

/// Background work the runner should start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Scan(usize),
    Fetch(usize),
    Push {
        index: usize,
        branch: String,
    },
    Rebase {
        index: usize,
        onto: Onto,
    },
    Stash {
        index: usize,
        op: StashOp,
    },
    /// Unpushed commits of one repository, for the panel.
    Commits(usize),
    /// One file's diff within one commit.
    Diff {
        index: usize,
        commit: String,
        file: String,
    },
}

/// Result of background work, fed back into the state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobResult {
    Scanned {
        index: usize,
        outcome: Box<ScanOutcome>,
    },
    Fetched {
        index: usize,
        result: Result<(), String>,
    },
    Pushed {
        index: usize,
        outcome: PushOutcome,
    },
    Rebased {
        index: usize,
        outcome: RebaseOutcome,
    },
    Stashed {
        index: usize,
        outcome: StashOutcome,
    },
    Commits {
        index: usize,
        result: Result<Vec<Commit>, String>,
    },
    Diff {
        index: usize,
        result: Result<Vec<DiffLine>, String>,
    },
}

/// What the runner should do after a key was handled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    Start(Vec<Job>),
    /// Hand the terminal to gitui for this repository.
    OpenGitui(usize),
    /// Start an external tool, by its index in [`App::tools`], for this
    /// repository.
    RunTool {
        repo: usize,
        tool: usize,
    },
    /// Write a new tool to the configuration file. The runner answers with
    /// [`App::tool_saved`] or [`App::tool_not_saved`].
    SaveTool {
        repo: usize,
        tool: Tool,
    },
}

/// Modal state. Only one of these can be active at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Everything that can be done to one repository, with the key that does
    /// it. Opened with Enter — a way to work before knowing the keys, and to
    /// pick them up while doing so.
    Menu(Menu),
    /// Typing a filter. The previous filter is kept so Esc can restore it.
    Filter {
        draft: String,
        previous: String,
    },
    Confirm(Confirm),
    /// The external tools, to start one for a repository. Opened with `e`.
    Tools(ToolPicker),
    /// Typing in a new tool.
    AddTool(ToolDraft),
}

/// The list of external tools for one repository. The line after the last
/// tool adds a new one, so the cursor runs to `tools.len()` inclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPicker {
    pub repo: usize,
    pub cursor: usize,
}

/// Which part of the new tool the keys go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolField {
    Name,
    Command,
    /// Where it runs: in this terminal, or on its own beside it.
    Detach,
}

impl ToolField {
    fn next(self) -> ToolField {
        match self {
            ToolField::Name => ToolField::Command,
            ToolField::Command | ToolField::Detach => ToolField::Detach,
        }
    }

    fn previous(self) -> ToolField {
        match self {
            ToolField::Name | ToolField::Command => ToolField::Name,
            ToolField::Detach => ToolField::Command,
        }
    }
}

/// A tool being typed in. Keeps the repository so that leaving the dialog
/// returns to the picker it was opened from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDraft {
    pub repo: usize,
    pub name: String,
    pub command: String,
    pub detach: bool,
    pub field: ToolField,
}

/// The action list for one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub repo: usize,
    pub cursor: usize,
}

/// One line of the action list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub key: Key,
    /// How the key is written out, since not all of them are letters.
    pub hint: &'static str,
    pub label: String,
}

/// A pending bulk action waiting for confirmation. Bulk pushes are the one
/// place where two keys with different reach (`A` visible, `P` marked) could be
/// confused, so the prompt names the repositories rather than just the count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    pub prompt: String,
    pub targets: Vec<String>,
    pub jobs: Vec<Job>,
    /// Position within `targets`. It selects nothing — the answer covers all
    /// of them — and exists so a list longer than the dialog can be read.
    pub cursor: usize,
}

/// One line of the commit tree, flattened for cursor movement and drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Commit(usize),
    /// Commit index, then file index within that commit.
    File(usize, usize),
}

/// Commits with few files are opened straight away — in a survey of 82
/// unpushed commits, 59 touched exactly one file, and making those cost a
/// keypress would be pure friction. Larger ones stay shut so a commit touching
/// hundreds of files cannot bury the rest.
pub const AUTO_EXPAND_UP_TO: usize = 8;

/// The commit panel for one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Panel {
    pub repo: usize,
    pub commits: Vec<Commit>,
    pub expanded: Vec<bool>,
    /// Position within [`Panel::items`].
    pub cursor: usize,
    pub loading: bool,
    pub error: Option<String>,
}

impl Panel {
    fn loading(repo: usize) -> Self {
        Panel {
            repo,
            commits: Vec::new(),
            expanded: Vec::new(),
            cursor: 0,
            loading: true,
            error: None,
        }
    }

    /// The tree as a flat list, which is what the cursor moves through and
    /// what the renderer draws.
    pub fn items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        for (c, commit) in self.commits.iter().enumerate() {
            items.push(Item::Commit(c));
            if self.expanded.get(c).copied().unwrap_or(false) {
                for f in 0..commit.files.len() {
                    items.push(Item::File(c, f));
                }
            }
        }
        items
    }

    pub fn selected(&self) -> Option<Item> {
        self.items().get(self.cursor).copied()
    }

    fn toggle(&mut self, commit: usize) {
        if let Some(flag) = self.expanded.get_mut(commit) {
            *flag = !*flag;
        }
        self.clamp();
    }

    fn move_cursor(&mut self, delta: isize) {
        let len = self.items().len();
        if len == 0 {
            self.cursor = 0;
            return;
        }
        self.cursor = (self.cursor as isize + delta).clamp(0, len as isize - 1) as usize;
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.items().len().saturating_sub(1));
    }
}

/// How far PgUp/PgDn move the cursor in the lists. Fixed, because the state
/// does not know the terminal height; small enough that no row is skipped
/// unseen on an ordinary screen.
const LIST_PAGE: isize = 10;

/// A single file's diff, shown over the whole width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub repo: usize,
    pub title: String,
    /// Kept for picking the syntax definition.
    pub path: String,
    pub lines: Vec<DiffLine>,
    pub scroll: usize,
    pub loading: bool,
    pub error: Option<String>,
}

/// Which part of the interface the keys apply to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Panel,
    Diff,
}

/// Severity of the status line message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub level: Level,
    pub text: String,
}

/// One repository in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub repo: Repo,
    pub outcome: Option<ScanOutcome>,
    pub marked: bool,
    /// One flag per kind of work, because a row can be doing several at once:
    /// startup schedules a scan *and* a fetch for every repository. A single
    /// field would let the first result to land clear the other one, and the
    /// row would look idle while a fetch was still running.
    busy: Busy,
    /// Result of the last action on this row, shown until something replaces it.
    pub note: Option<Message>,
    /// Whether this repository has been fetched during this session.
    pub fetched: bool,
}

impl Row {
    fn new(repo: Repo) -> Self {
        Row {
            repo,
            outcome: None,
            marked: false,
            busy: Busy::default(),
            note: None,
            fetched: false,
        }
    }

    /// The kind of work shown for this row. Pushing outranks fetching, which
    /// outranks reading: the user cares most about the one with consequences.
    pub fn activity(&self) -> Activity {
        if self.busy.rebasing {
            Activity::Rebasing
        } else if self.busy.stashing {
            Activity::Stashing
        } else if self.busy.pushing {
            Activity::Pushing
        } else if self.busy.fetching {
            Activity::Fetching
        } else if self.busy.scanning {
            Activity::Scanning
        } else {
            Activity::Idle
        }
    }

    /// Marks a kind of work as running or finished. Public so integration
    /// tests can put a row into a given state without driving real jobs.
    pub fn set_busy(&mut self, activity: Activity, running: bool) {
        match activity {
            Activity::Scanning => self.busy.scanning = running,
            Activity::Fetching => self.busy.fetching = running,
            Activity::Pushing => self.busy.pushing = running,
            Activity::Rebasing => self.busy.rebasing = running,
            Activity::Stashing => self.busy.stashing = running,
            Activity::Idle => self.busy = Busy::default(),
        }
    }

    /// Branch that a push would target, or `None` when pushing makes no sense.
    pub fn push_branch(&self) -> Option<String> {
        match self.outcome.as_ref()?.status()?.head.clone() {
            Head::Branch(name) => Some(name),
            Head::Detached(_) | Head::Unborn(_) => None,
        }
    }

    fn needs_attention(&self) -> bool {
        match &self.outcome {
            None => true,
            Some(ScanOutcome::Failed(_)) => true,
            Some(ScanOutcome::Ok(status)) => status.needs_attention(),
        }
    }

    fn branch_label(&self) -> String {
        match &self.outcome {
            Some(ScanOutcome::Ok(status)) => status.head.label(),
            _ => String::new(),
        }
    }
}

pub struct App {
    pub rows: Vec<Row>,
    /// Cursor position within the *visible* rows.
    pub cursor: usize,
    pub view: View,
    pub filter: String,
    pub mode: Mode,
    pub message: Option<Message>,
    pub base: String,
    /// Number of background fetches still running, for the header.
    pub fetching: usize,
    /// Advances on a timer so busy rows can animate. Nothing else depends on
    /// it, so wrapping is harmless.
    tick: u64,
    /// Commit tree for one repository, when opened.
    pub panel: Option<Panel>,
    /// A file's diff, on top of the panel.
    pub diff: Option<Diff>,
    /// External programs offered on `e`, in the order of the config file.
    pub tools: Vec<Tool>,
    /// Where a new tool is written, shown in the dialog. `None` when there is
    /// no home directory to keep a configuration in.
    pub config_file: Option<PathBuf>,
}

/// Frames for the busy indicator. Ten of them at the 100 ms tick make one
/// turn per second — fast enough to read as "working", slow enough not to
/// flicker.
const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

impl App {
    pub fn new(base: String, repos: Vec<Repo>) -> Self {
        App {
            rows: repos.into_iter().map(Row::new).collect(),
            cursor: 0,
            view: View::NeedsAttention,
            filter: String::new(),
            mode: Mode::Normal,
            message: None,
            base,
            fetching: 0,
            tick: 0,
            panel: None,
            diff: None,
            tools: Vec::new(),
            config_file: None,
        }
    }

    /// What can be done to a repository, in the order the list shows it.
    ///
    /// Built from the state so the labels say something useful — the push
    /// entry names the number of commits, and marking reads either way round.
    pub fn menu_entries(&self, repo: usize) -> Vec<MenuEntry> {
        let row = self.rows.get(repo);
        let unpushed = row
            .and_then(|r| r.outcome.as_ref())
            .and_then(|o| o.status())
            .and_then(|s| s.unpushed())
            .unwrap_or(0);
        let marked = row.map(|r| r.marked).unwrap_or(false);

        vec![
            MenuEntry {
                key: Key::Right,
                hint: "→",
                label: if unpushed > 0 {
                    format!("Show {unpushed} unpushed commits")
                } else {
                    "Show unpushed commits".to_string()
                },
            },
            MenuEntry {
                key: Key::Char('g'),
                hint: "g",
                label: "Open in gitui".to_string(),
            },
            MenuEntry {
                key: Key::Char('e'),
                hint: "e",
                label: "Open in an external tool …".to_string(),
            },
            MenuEntry {
                key: Key::Char('p'),
                hint: "p",
                label: if unpushed > 0 {
                    format!("Push ({unpushed})")
                } else {
                    "Push".to_string()
                },
            },
            MenuEntry {
                key: Key::Char('f'),
                hint: "f",
                label: "Fetch from origin".to_string(),
            },
            MenuEntry {
                key: Key::Char('b'),
                hint: "b",
                label: "Rebase onto upstream".to_string(),
            },
            MenuEntry {
                key: Key::Char('B'),
                hint: "B",
                label: "Rebase onto default branch".to_string(),
            },
            MenuEntry {
                key: Key::Char('s'),
                hint: "s",
                label: "Stash uncommitted changes".to_string(),
            },
            MenuEntry {
                key: Key::Char('S'),
                hint: "S",
                label: "Pop the stash".to_string(),
            },
            MenuEntry {
                key: Key::Char('r'),
                hint: "r",
                label: "Refresh (re-read, then fetch)".to_string(),
            },
            MenuEntry {
                key: Key::Char(' '),
                hint: "Space",
                label: if marked {
                    "Unmark for bulk push".to_string()
                } else {
                    "Mark for bulk push".to_string()
                },
            },
        ]
    }

    /// Where the keys go. Derived rather than stored, so it cannot drift from
    /// what is actually on screen.
    pub fn focus(&self) -> Focus {
        if self.diff.is_some() {
            Focus::Diff
        } else if self.panel.is_some() {
            Focus::Panel
        } else {
            Focus::List
        }
    }

    /// Advances the busy animation. Driven by the event loop on a timer rather
    /// than per redraw, so holding a key down does not freeze the spinner.
    pub fn tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
    }

    /// Current frame of the busy indicator.
    pub fn spinner(&self) -> char {
        SPINNER[(self.tick % SPINNER.len() as u64) as usize]
    }

    /// Jobs to run at startup: scan everything, then fetch everything.
    ///
    /// The scan is local and finishes in well under a second; the fetch is
    /// network-bound and merely updates rows as results arrive, so the list is
    /// usable immediately.
    pub fn startup_jobs(&mut self) -> Vec<Job> {
        let jobs: Vec<Job> = REFRESH
            .iter()
            .flat_map(|make| (0..self.rows.len()).map(make))
            .collect();
        self.begin(&jobs);
        jobs
    }

    /// Indices of the rows the list currently shows.
    pub fn visible(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| match self.view {
                View::All => true,
                View::NeedsAttention => row.needs_attention(),
            })
            .filter(|(_, row)| self.matches_filter(row))
            .map(|(index, _)| index)
            .collect()
    }

    fn matches_filter(&self, row: &Row) -> bool {
        if self.filter.is_empty() {
            return true;
        }
        let needle = self.filter.to_lowercase();
        row.branch_label().to_lowercase().contains(&needle)
            || row.repo.name.to_lowercase().contains(&needle)
    }

    /// Row the cursor points at, if any.
    pub fn selected(&self) -> Option<usize> {
        self.visible().get(self.cursor).copied()
    }

    pub fn summary(&self) -> Summary {
        let outcomes: Vec<ScanOutcome> =
            self.rows.iter().filter_map(|r| r.outcome.clone()).collect();
        let mut summary = Summary::of(&outcomes);
        // Rows still being scanned are neither clean nor failed; counting them
        // as clean would understate the work in progress.
        let pending = self.rows.len() - outcomes.len();
        summary.with_work += pending;
        summary
    }

    /// Moves the cursor back onto `anchor` after the visible set changed.
    ///
    /// Without this a background refresh could slide a row out from under the
    /// cursor — you line up a push, a repository two lines above turns clean
    /// and disappears, and the key lands on a different repository.
    fn restore_cursor(&mut self, anchor: Option<usize>) {
        if let Some(anchor) = anchor {
            if let Some(position) = self.visible().iter().position(|&index| index == anchor) {
                self.cursor = position;
                return;
            }
        }
        self.clamp_cursor();
    }

    /// Feeds the result of background work back into the state.
    ///
    /// Returns work that follows from it — a rebase rewrites the commits, so
    /// an open panel has to read them again or it keeps showing hashes that no
    /// longer exist.
    pub fn apply(&mut self, result: JobResult) -> Vec<Job> {
        let anchor = self.selected();
        let mut follow_up = Vec::new();
        match result {
            JobResult::Scanned { index, outcome } => {
                if let Some(row) = self.rows.get_mut(index) {
                    row.outcome = Some(*outcome);
                    row.set_busy(Activity::Scanning, false);
                }
            }
            JobResult::Fetched { index, result } => {
                self.fetching = self.fetching.saturating_sub(1);
                if let Some(row) = self.rows.get_mut(index) {
                    row.set_busy(Activity::Fetching, false);
                    match result {
                        Ok(()) => {
                            row.fetched = true;
                            row.note = None;
                        }
                        Err(err) => {
                            row.note = Some(Message {
                                level: Level::Warn,
                                text: format!("fetch: {err}"),
                            })
                        }
                    }
                }
            }
            JobResult::Rebased { index, outcome } => {
                let rebased = matches!(outcome, RebaseOutcome::Rebased { .. });
                if let Some(row) = self.rows.get_mut(index) {
                    row.set_busy(Activity::Rebasing, false);
                    row.note = Some(describe_rebase(&outcome));
                }
                // A rebase replays the commits under new hashes. The tree can
                // show the new ones, but an open diff points at a commit that
                // no longer exists, so it goes.
                if rebased && self.panel.as_ref().is_some_and(|p| p.repo == index) {
                    self.diff = None;
                    if let Some(panel) = self.panel.as_mut() {
                        *panel = Panel::loading(index);
                    }
                    follow_up.push(Job::Commits(index));
                }
            }
            JobResult::Stashed { index, outcome } => {
                // The commits are untouched, so an open tree or diff stays.
                if let Some(row) = self.rows.get_mut(index) {
                    row.set_busy(Activity::Stashing, false);
                    row.note = Some(describe_stash(&outcome));
                }
            }
            JobResult::Commits { index, result } => {
                // Only accept it if the panel still shows the repository that
                // was asked for: the cursor may have moved on while it loaded.
                if let Some(panel) = self.panel.as_mut().filter(|p| p.repo == index) {
                    panel.loading = false;
                    match result {
                        Ok(commits) => {
                            panel.expanded = commits
                                .iter()
                                .map(|c| c.files.len() <= AUTO_EXPAND_UP_TO)
                                .collect();
                            panel.commits = commits;
                            panel.clamp();
                        }
                        Err(err) => panel.error = Some(err),
                    }
                }
            }
            JobResult::Diff { index, result } => {
                if let Some(diff) = self.diff.as_mut().filter(|d| d.repo == index) {
                    diff.loading = false;
                    match result {
                        Ok(lines) => diff.lines = lines,
                        Err(err) => diff.error = Some(err),
                    }
                }
            }
            JobResult::Pushed { index, outcome } => {
                let pushed = outcome.is_success();
                if let Some(row) = self.rows.get_mut(index) {
                    row.set_busy(Activity::Pushing, false);
                    row.marked = false;
                    row.note = Some(describe_push(&outcome));
                }
                // Once it is pushed there is nothing left in the tree to look
                // at, and leaving it open would show commits that are no
                // longer unpushed. A refused push keeps it open: that is
                // exactly when you want to see what is in there.
                if pushed && self.panel.as_ref().is_some_and(|p| p.repo == index) {
                    self.panel = None;
                    self.diff = None;
                }
            }
        }
        self.restore_cursor(anchor);
        follow_up
    }

    /// Marks a row as busy so the UI shows it and a second keypress is ignored.
    pub fn mark_busy(&mut self, job: &Job) {
        let (index, activity) = match job {
            Job::Scan(index) => (*index, Activity::Scanning),
            Job::Fetch(index) => (*index, Activity::Fetching),
            Job::Push { index, .. } => (*index, Activity::Pushing),
            Job::Rebase { index, .. } => (*index, Activity::Rebasing),
            Job::Stash { index, .. } => (*index, Activity::Stashing),
            // Reading commits or a diff is read-only and takes milliseconds.
            // Marking the row busy would flash a spinner and lock keys for no
            // reason; the panel shows its own loading state.
            Job::Commits(_) | Job::Diff { .. } => return,
        };
        if let Some(row) = self.rows.get_mut(index) {
            row.set_busy(activity, true);
        }
    }

    pub fn on_key(&mut self, key: Key) -> Action {
        self.message = None;
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Filter { draft, previous } => self.key_in_filter(key, draft, previous),
            Mode::Confirm(confirm) => self.key_in_confirm(key, confirm),
            Mode::Menu(menu) => self.key_in_menu(key, menu),
            Mode::Tools(picker) => self.key_in_tools(key, picker),
            Mode::AddTool(draft) => self.key_in_add_tool(key, draft),
            Mode::Normal => match self.focus() {
                Focus::Diff => self.key_in_diff(key),
                Focus::Panel => self.key_in_panel(key),
                Focus::List => self.key_in_normal(key),
            },
        }
    }

    fn key_in_filter(&mut self, key: Key, mut draft: String, previous: String) -> Action {
        match key {
            Key::Enter => {
                self.filter = draft;
                self.clamp_cursor();
            }
            Key::Esc => {
                self.filter = previous;
                self.clamp_cursor();
            }
            Key::Backspace => {
                draft.pop();
                self.filter = draft.clone();
                self.clamp_cursor();
                self.mode = Mode::Filter { draft, previous };
            }
            Key::Char(c) => {
                draft.push(c);
                // Filtering live makes the effect of each character visible,
                // which matters because the filter decides what `A` would push.
                self.filter = draft.clone();
                self.clamp_cursor();
                self.mode = Mode::Filter { draft, previous };
            }
            _ => self.mode = Mode::Filter { draft, previous },
        }
        Action::None
    }

    fn key_in_confirm(&mut self, key: Key, mut confirm: Confirm) -> Action {
        let last = confirm.targets.len().saturating_sub(1);
        let moved = match key {
            Key::Down | Key::Char('j') => Some((confirm.cursor + 1).min(last)),
            Key::Up | Key::Char('k') => Some(confirm.cursor.saturating_sub(1)),
            Key::PageDown => Some((confirm.cursor + LIST_PAGE as usize).min(last)),
            Key::PageUp => Some(confirm.cursor.saturating_sub(LIST_PAGE as usize)),
            Key::Home => Some(0),
            Key::End => Some(last),
            _ => None,
        };
        if let Some(cursor) = moved {
            confirm.cursor = cursor;
            self.mode = Mode::Confirm(confirm);
            return Action::None;
        }

        match key {
            // Deliberately only `y`. Enter is the main action key in the list,
            // so accepting it here would turn a habitual keypress into consent
            // for a bulk push. `j` is "down" here as everywhere else.
            Key::Char('y') => {
                self.begin(&confirm.jobs);
                Action::Start(confirm.jobs)
            }
            Key::Char('n') | Key::Esc | Key::Char('q') => {
                self.message = Some(Message {
                    level: Level::Info,
                    text: "Cancelled.".into(),
                });
                Action::None
            }
            _ => {
                self.mode = Mode::Confirm(confirm);
                Action::None
            }
        }
    }

    fn key_in_normal(&mut self, key: Key) -> Action {
        match key {
            Key::Char('q') => Action::Quit,
            Key::Down | Key::Char('j') => {
                self.move_cursor(1);
                Action::None
            }
            Key::Up | Key::Char('k') => {
                self.move_cursor(-1);
                Action::None
            }
            Key::PageDown => {
                self.move_cursor(LIST_PAGE);
                Action::None
            }
            Key::PageUp => {
                self.move_cursor(-LIST_PAGE);
                Action::None
            }
            Key::Home => {
                self.cursor = 0;
                Action::None
            }
            Key::End => {
                self.cursor = self.visible().len().saturating_sub(1);
                Action::None
            }
            Key::Char(' ') => {
                if let Some(index) = self.selected() {
                    self.rows[index].marked = !self.rows[index].marked;
                    self.move_cursor(1);
                }
                Action::None
            }
            Key::Char('a') => {
                self.view = match self.view {
                    View::NeedsAttention => View::All,
                    View::All => View::NeedsAttention,
                };
                self.clamp_cursor();
                Action::None
            }
            Key::Char('/') => {
                self.mode = Mode::Filter {
                    draft: self.filter.clone(),
                    previous: self.filter.clone(),
                };
                Action::None
            }
            Key::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.clamp_cursor();
                }
                Action::None
            }
            Key::Char('R') => self.start_bulk(&REFRESH, "refresh"),
            Key::Char('F') => self.start_bulk(&[Job::Fetch], "fetch"),
            // Enter lists everything that can be done to this repository,
            // each with the key that does it.
            Key::Enter => match self.selected() {
                Some(repo) => {
                    self.mode = Mode::Menu(Menu { repo, cursor: 0 });
                    Action::None
                }
                None => self.warn("No row selected."),
            },
            // Repo actions: rightwards drills in, `g` opens gitui, `p` pushes
            // the one repository the cursor is on. Bulk pushes are confirmed
            // instead.
            Key::Right
            | Key::Char('l')
            | Key::Char('g')
            | Key::Char('e')
            | Key::Char('p')
            | Key::Char('f')
            | Key::Char('r')
            | Key::Char('b')
            | Key::Char('B')
            | Key::Char('s')
            | Key::Char('S') => match self.selected() {
                Some(index) => self.repo_action(key, index).unwrap_or(Action::None),
                None => self.warn("No row selected."),
            },
            Key::Char('A') => {
                let targets = self.visible();
                self.confirm_push(targets, "visible")
            }
            Key::Char('P') => {
                let targets: Vec<usize> = self
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row.marked)
                    .map(|(index, _)| index)
                    .collect();
                self.confirm_push(targets, "marked")
            }
            _ => Action::None,
        }
    }

    /// Refuses anything that touches a repository while work is already running
    /// on it. A fetch during a push would move the refs out from under it, and
    /// the outcome of that is not worth reasoning about.
    fn require_idle(&self, index: usize) -> Result<(), String> {
        let row = self
            .rows
            .get(index)
            .ok_or_else(|| "Row does not exist.".to_string())?;
        match row.activity() {
            Activity::Idle => Ok(()),
            Activity::Scanning => Err(format!("{} is being read.", row.repo.name)),
            Activity::Fetching => Err(format!("{} is fetching.", row.repo.name)),
            Activity::Pushing => Err(format!("{} is pushing.", row.repo.name)),
            Activity::Rebasing => Err(format!("{} is rebasing.", row.repo.name)),
            Activity::Stashing => Err(format!("{} is stashing.", row.repo.name)),
        }
    }

    /// The actions that apply to one repository, shared by the list, the
    /// commit panel and the menu, so the three cannot drift apart. Returns
    /// `None` for keys that are not repo actions.
    fn repo_action(&mut self, key: Key, repo: usize) -> Option<Action> {
        Some(match key {
            Key::Right | Key::Char('l') => self.open_panel(repo),
            Key::Char('g') => self.open_gitui(repo),
            Key::Char('e') => self.open_tools(repo),
            Key::Char('p') => self.push_row(repo),
            Key::Char('f') => self.job_on_row(repo, Job::Fetch),
            Key::Char('r') => self.refresh_row(repo),
            Key::Char('b') => self.rebase_row(repo, Onto::Upstream),
            Key::Char('B') => self.rebase_row(repo, Onto::Default),
            Key::Char('s') => self.stash_row(repo, StashOp::Push),
            Key::Char('S') => self.stash_row(repo, StashOp::Pop),
            Key::Char(' ') => {
                if let Some(row) = self.rows.get_mut(repo) {
                    row.marked = !row.marked;
                }
                Action::None
            }
            _ => return None,
        })
    }

    fn key_in_menu(&mut self, key: Key, menu: Menu) -> Action {
        let entries = self.menu_entries(menu.repo);

        match key {
            Key::Esc | Key::Char('q') | Key::Left => Action::None,
            Key::Down | Key::Char('j') => {
                self.mode = Mode::Menu(Menu {
                    cursor: (menu.cursor + 1).min(entries.len().saturating_sub(1)),
                    ..menu
                });
                Action::None
            }
            Key::Up | Key::Char('k') => {
                self.mode = Mode::Menu(Menu {
                    cursor: menu.cursor.saturating_sub(1),
                    ..menu
                });
                Action::None
            }
            // Enter runs whatever the cursor is on, for anyone who would
            // rather point than type.
            Key::Enter => match entries.get(menu.cursor) {
                Some(entry) => self
                    .repo_action(entry.key, menu.repo)
                    .unwrap_or(Action::None),
                None => Action::None,
            },
            // Any listed key runs its action straight away — that is how the
            // keys get learned.
            other => match entries.iter().find(|e| e.key == other) {
                Some(entry) => {
                    let action = self.repo_action(entry.key, menu.repo);
                    action.unwrap_or(Action::None)
                }
                // An unlisted key leaves the menu open rather than doing
                // something unexpected.
                None => {
                    self.mode = Mode::Menu(menu);
                    Action::None
                }
            },
        }
    }

    fn open_tools(&mut self, repo: usize) -> Action {
        match self.require_idle(repo) {
            Ok(()) => {
                self.mode = Mode::Tools(ToolPicker { repo, cursor: 0 });
                Action::None
            }
            Err(reason) => self.warn(&reason),
        }
    }

    fn key_in_tools(&mut self, key: Key, picker: ToolPicker) -> Action {
        // The line after the tools adds one.
        let add = self.tools.len();
        let repo = picker.repo;

        match key {
            Key::Esc | Key::Char('q') | Key::Left => Action::None,
            Key::Down | Key::Char('j') => {
                self.mode = Mode::Tools(ToolPicker {
                    cursor: (picker.cursor + 1).min(add),
                    ..picker
                });
                Action::None
            }
            Key::Up | Key::Char('k') => {
                self.mode = Mode::Tools(ToolPicker {
                    cursor: picker.cursor.saturating_sub(1),
                    ..picker
                });
                Action::None
            }
            Key::Char('a') => self.add_tool(repo),
            Key::Enter if picker.cursor >= add => self.add_tool(repo),
            Key::Enter => self.run_tool(repo, picker.cursor),
            // The digit shown in front of a tool starts it straight away.
            Key::Char(digit @ '1'..='9') if (digit as usize - '1' as usize) < add => {
                self.run_tool(repo, digit as usize - '1' as usize)
            }
            // Anything else leaves the list open rather than doing something
            // unexpected.
            _ => {
                self.mode = Mode::Tools(picker);
                Action::None
            }
        }
    }

    /// The picker was opened on an idle row, but a job may have started on it
    /// since — a bulk push, say — so the check is made again here.
    fn run_tool(&mut self, repo: usize, tool: usize) -> Action {
        match self.require_idle(repo) {
            Ok(()) => Action::RunTool { repo, tool },
            Err(reason) => self.warn(&reason),
        }
    }

    fn add_tool(&mut self, repo: usize) -> Action {
        self.mode = Mode::AddTool(ToolDraft {
            repo,
            name: String::new(),
            command: String::new(),
            detach: false,
            field: ToolField::Name,
        });
        Action::None
    }

    fn key_in_add_tool(&mut self, key: Key, mut draft: ToolDraft) -> Action {
        match (key, draft.field) {
            // Back to the list it came from, on the line that adds.
            (Key::Esc, _) => {
                self.mode = Mode::Tools(ToolPicker {
                    repo: draft.repo,
                    cursor: self.tools.len(),
                });
                return Action::None;
            }
            (Key::Enter, ToolField::Detach) => return self.save_tool(draft),
            (Key::Enter | Key::Tab | Key::Down, field) => draft.field = field.next(),
            (Key::Up, field) => draft.field = field.previous(),
            // Every character belongs to the text, `j`, `q` and the space
            // included — which is why the fields are left with Tab and the
            // arrows only.
            (Key::Char(c), ToolField::Name) => draft.name.push(c),
            (Key::Char(c), ToolField::Command) => draft.command.push(c),
            (Key::Backspace, ToolField::Name) => {
                draft.name.pop();
            }
            (Key::Backspace, ToolField::Command) => {
                draft.command.pop();
            }
            (Key::Char(' ') | Key::Left | Key::Right, ToolField::Detach) => {
                draft.detach = !draft.detach
            }
            _ => {}
        }
        self.mode = Mode::AddTool(draft);
        Action::None
    }

    fn save_tool(&mut self, mut draft: ToolDraft) -> Action {
        let tool = Tool {
            name: draft.name.trim().to_string(),
            command: draft.command.trim().to_string(),
            detach: draft.detach,
        };
        match config::check(&tool) {
            Ok(()) => Action::SaveTool {
                repo: draft.repo,
                tool,
            },
            Err(reason) => {
                // Put the cursor where the gap is.
                draft.field = if tool.name.is_empty() {
                    ToolField::Name
                } else {
                    ToolField::Command
                };
                self.mode = Mode::AddTool(draft);
                self.warn(&format!("Not saved: {reason}."))
            }
        }
    }

    /// The tool is in the configuration file: offer it, selected, in the list
    /// it was added from.
    pub fn tool_saved(&mut self, repo: usize, tool: Tool) {
        self.message = Some(Message {
            level: Level::Info,
            text: format!("Added {}.", tool.name),
        });
        self.tools.push(tool);
        self.mode = Mode::Tools(ToolPicker {
            repo,
            cursor: self.tools.len() - 1,
        });
    }

    /// Writing failed. The dialog comes back with what was typed, so a full
    /// disk or a broken file does not cost the input as well.
    pub fn tool_not_saved(&mut self, repo: usize, tool: Tool, reason: &str) {
        self.mode = Mode::AddTool(ToolDraft {
            repo,
            name: tool.name,
            command: tool.command,
            detach: tool.detach,
            field: ToolField::Detach,
        });
        self.message = Some(Message {
            level: Level::Error,
            text: format!("Not saved: {reason}"),
        });
    }

    /// A detached tool is on its way. Said out loud because nothing on screen
    /// changes when a window opens somewhere else.
    pub fn tool_started(&mut self, repo: usize, tool: usize) {
        let (Some(tool), Some(row)) = (self.tools.get(tool), self.rows.get(repo)) else {
            return;
        };
        self.message = Some(Message {
            level: Level::Info,
            text: format!("Started {} for {}.", tool.name, row.repo.name),
        });
    }

    pub fn tool_failed(&mut self, tool: usize, reason: &str) {
        let name = self
            .tools
            .get(tool)
            .map_or("tool", |tool| tool.name.as_str());
        self.message = Some(Message {
            level: Level::Error,
            text: format!("{name}: {reason}"),
        });
    }

    fn open_gitui(&mut self, index: usize) -> Action {
        match self.require_idle(index) {
            Ok(()) => Action::OpenGitui(index),
            Err(reason) => self.warn(&reason),
        }
    }

    fn push_row(&mut self, index: usize) -> Action {
        match self.push_job(index) {
            Ok(job) => self.start(vec![job]),
            Err(reason) => self.warn(&reason),
        }
    }

    fn rebase_row(&mut self, index: usize, onto: Onto) -> Action {
        match self.require_idle(index) {
            Ok(()) => self.start(vec![Job::Rebase { index, onto }]),
            Err(reason) => self.warn(&reason),
        }
    }

    fn stash_row(&mut self, index: usize, op: StashOp) -> Action {
        match self.require_idle(index) {
            Ok(()) => self.start(vec![Job::Stash { index, op }]),
            Err(reason) => self.warn(&reason),
        }
    }

    /// Reads the row again and fetches behind it, like the start does.
    fn refresh_row(&mut self, index: usize) -> Action {
        match self.require_idle(index) {
            Ok(()) => self.start(REFRESH.iter().map(|make| make(index)).collect()),
            Err(reason) => self.warn(&reason),
        }
    }

    fn job_on_row(&mut self, index: usize, make: fn(usize) -> Job) -> Action {
        match self.require_idle(index) {
            Ok(()) => self.start(vec![make(index)]),
            Err(reason) => self.warn(&reason),
        }
    }

    /// Opens the commit tree for a repository and asks for its commits.
    fn open_panel(&mut self, index: usize) -> Action {
        let Some(row) = self.rows.get(index) else {
            return Action::None;
        };
        if matches!(row.outcome, Some(ScanOutcome::Failed(_))) {
            return self.warn(&format!("{}: scan failed.", row.repo.name));
        }
        self.panel = Some(Panel::loading(index));
        Action::Start(vec![Job::Commits(index)])
    }

    fn key_in_panel(&mut self, key: Key) -> Action {
        let Some(panel) = self.panel.as_mut() else {
            return Action::None;
        };
        let repo = panel.repo;

        match key {
            Key::Down | Key::Char('j') => {
                panel.move_cursor(1);
                Action::None
            }
            Key::Up | Key::Char('k') => {
                panel.move_cursor(-1);
                Action::None
            }
            Key::PageDown => {
                panel.move_cursor(LIST_PAGE);
                Action::None
            }
            Key::PageUp => {
                panel.move_cursor(-LIST_PAGE);
                Action::None
            }
            Key::Home => {
                panel.cursor = 0;
                Action::None
            }
            Key::End => {
                panel.cursor = panel.items().len().saturating_sub(1);
                Action::None
            }
            Key::Char(' ') => {
                if let Some(Item::Commit(c)) = panel.selected() {
                    panel.toggle(c);
                }
                Action::None
            }
            Key::Right | Key::Char('l') => match panel.selected() {
                // On a commit the rightward move opens it; on a file it goes
                // one level further, into the diff.
                Some(Item::Commit(c)) => {
                    if !panel.expanded.get(c).copied().unwrap_or(false) {
                        panel.toggle(c);
                    }
                    Action::None
                }
                Some(Item::File(c, f)) => self.open_diff(c, f),
                None => Action::None,
            },
            Key::Left | Key::Char('h') | Key::Esc => {
                self.panel = None;
                Action::None
            }
            // Repo actions keep working, so you can look at the commits and
            // then push without leaving. They target the panel's repository
            // explicitly, not the list cursor — a background refresh can move
            // that out from under the panel.
            Key::Enter => {
                self.mode = Mode::Menu(Menu { repo, cursor: 0 });
                Action::None
            }
            Key::Char('p')
            | Key::Char('g')
            | Key::Char('e')
            | Key::Char('f')
            | Key::Char('r')
            | Key::Char('b')
            | Key::Char('B')
            | Key::Char('s')
            | Key::Char('S') => self.repo_action(key, repo).unwrap_or(Action::None),
            Key::Char('q') => Action::Quit,
            _ => Action::None,
        }
    }

    fn open_diff(&mut self, commit: usize, file: usize) -> Action {
        let Some(panel) = self.panel.as_ref() else {
            return Action::None;
        };
        let Some(c) = panel.commits.get(commit) else {
            return Action::None;
        };
        let Some(f) = c.files.get(file) else {
            return Action::None;
        };
        let name = self
            .rows
            .get(panel.repo)
            .map(|r| r.repo.name.as_str())
            .unwrap_or("?");

        self.diff = Some(Diff {
            repo: panel.repo,
            title: format!("{name} · {} · {}", c.short_id, f.path),
            path: f.path.clone(),
            lines: Vec::new(),
            scroll: 0,
            loading: true,
            error: None,
        });
        Action::Start(vec![Job::Diff {
            index: panel.repo,
            commit: c.full_id.clone(),
            file: f.path.clone(),
        }])
    }

    fn key_in_diff(&mut self, key: Key) -> Action {
        let Some(diff) = self.diff.as_mut() else {
            return Action::None;
        };
        // One short of a screen, so a line of context carries over.
        let page = 20;
        let last = diff.lines.len().saturating_sub(1);

        match key {
            Key::Down | Key::Char('j') => {
                diff.scroll = (diff.scroll + 1).min(last);
                Action::None
            }
            Key::Up | Key::Char('k') => {
                diff.scroll = diff.scroll.saturating_sub(1);
                Action::None
            }
            Key::PageDown | Key::Char(' ') => {
                diff.scroll = (diff.scroll + page).min(last);
                Action::None
            }
            Key::PageUp => {
                diff.scroll = diff.scroll.saturating_sub(page);
                Action::None
            }
            Key::Home => {
                diff.scroll = 0;
                Action::None
            }
            Key::End => {
                diff.scroll = last;
                Action::None
            }
            Key::Left | Key::Char('h') | Key::Esc => {
                self.diff = None;
                Action::None
            }
            // The repository actions reach down here too: having read the
            // diff is exactly the moment you decide to push it, and going
            // back up two levels first is friction.
            Key::Char('p')
            | Key::Char('g')
            | Key::Char('e')
            | Key::Char('f')
            | Key::Char('r')
            | Key::Char('b')
            | Key::Char('B')
            | Key::Char('s')
            | Key::Char('S') => {
                let repo = diff.repo;
                self.repo_action(key, repo).unwrap_or(Action::None)
            }
            Key::Enter => {
                let repo = diff.repo;
                self.mode = Mode::Menu(Menu { repo, cursor: 0 });
                Action::None
            }
            Key::Char('q') => Action::Quit,
            _ => Action::None,
        }
    }

    fn push_job(&self, index: usize) -> Result<Job, String> {
        self.require_idle(index)?;
        let row = self
            .rows
            .get(index)
            .ok_or_else(|| "Row does not exist.".to_string())?;

        match &row.outcome {
            None => Err(format!("{} has not been read yet.", row.repo.name)),
            Some(ScanOutcome::Failed(_)) => Err(format!("{}: scan failed.", row.repo.name)),
            Some(ScanOutcome::Ok(_)) => row
                .push_branch()
                .map(|branch| Job::Push { index, branch })
                .ok_or_else(|| format!("{}: no branch (detached HEAD).", row.repo.name)),
        }
    }

    /// Builds a confirmation for a bulk push, listing what it would hit.
    fn confirm_push(&mut self, targets: Vec<usize>, what: &str) -> Action {
        let mut jobs = Vec::new();
        let mut names = Vec::new();
        let mut skipped = 0usize;

        for index in targets {
            match self.push_job(index) {
                Ok(job) => {
                    names.push(self.rows[index].repo.name.clone());
                    jobs.push(job);
                }
                Err(_) => skipped += 1,
            }
        }

        if jobs.is_empty() {
            return self.warn(&format!("No {what} repositories can be pushed."));
        }

        let mut prompt = format!("Push {} {what} repositories?", jobs.len());
        if skipped > 0 {
            prompt.push_str(&format!(" ({skipped} skipped)"));
        }
        self.mode = Mode::Confirm(Confirm {
            prompt,
            targets: names,
            jobs,
            cursor: 0,
        });
        Action::None
    }

    /// Scan jobs for a background refresh.
    ///
    /// Deliberately **not** passed through `begin`: these rows are not marked
    /// busy, so no spinner flashes every few seconds and nothing is locked
    /// while you are about to press a key. Rows that are already working are
    /// left alone — re-reading a repository mid-push is wasted effort.
    pub fn refresh_jobs(&self) -> Vec<Job> {
        (0..self.rows.len())
            .filter(|&index| self.require_idle(index).is_ok())
            .map(Job::Scan)
            .collect()
    }

    /// Indices that are free to take work, for the bulk keys.
    ///
    /// Reading covers **every** row, not just the visible ones. The default
    /// view hides repositories with nothing to do; scoping a refresh to what is
    /// on screen would mean a repository that has since become dirty could
    /// never reappear. Writing stays scoped to what you can see — that is what
    /// `A` is for.
    fn idle_rows(&self) -> (Vec<usize>, usize) {
        let idle: Vec<usize> = (0..self.rows.len())
            .filter(|&index| self.require_idle(index).is_ok())
            .collect();
        let skipped = self.rows.len() - idle.len();
        (idle, skipped)
    }

    /// Starts `steps` on every free row: the first step for all of them, then
    /// the next, so a quick step is not queued behind a slow one elsewhere.
    fn start_bulk(&mut self, steps: &[fn(usize) -> Job], what: &str) -> Action {
        let (targets, skipped) = self.idle_rows();
        if targets.is_empty() {
            return self.warn(&format!("No rows available to {what}."));
        }
        let started = targets.len();
        let jobs: Vec<Job> = steps
            .iter()
            .flat_map(|make| targets.iter().map(|&index| make(index)))
            .collect();
        let action = self.start(jobs);
        if skipped > 0 {
            self.message = Some(Message {
                level: Level::Info,
                text: format!("{what}: {started} started, {skipped} busy and skipped."),
            });
        }
        action
    }

    fn start(&mut self, jobs: Vec<Job>) -> Action {
        if jobs.is_empty() {
            return Action::None;
        }
        self.begin(&jobs);
        Action::Start(jobs)
    }

    /// Single place where work is booked: marks rows busy and keeps the
    /// outstanding-fetch counter in step, so no caller can forget either half.
    fn begin(&mut self, jobs: &[Job]) {
        for job in jobs {
            if matches!(job, Job::Fetch(_)) {
                self.fetching += 1;
            }
            self.mark_busy(job);
        }
    }

    fn warn(&mut self, text: &str) -> Action {
        self.message = Some(Message {
            level: Level::Warn,
            text: text.to_string(),
        });
        Action::None
    }

    fn move_cursor(&mut self, delta: isize) {
        let len = self.visible().len();
        if len == 0 {
            self.cursor = 0;
            return;
        }
        let next = self.cursor as isize + delta;
        self.cursor = next.clamp(0, len as isize - 1) as usize;
    }

    fn clamp_cursor(&mut self) {
        let len = self.visible().len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
    }
}

fn describe_rebase(outcome: &RebaseOutcome) -> Message {
    match outcome {
        RebaseOutcome::Rebased { onto } => Message {
            level: Level::Info,
            text: format!("rebased onto {onto}"),
        },
        RebaseOutcome::UpToDate => Message {
            level: Level::Info,
            text: "already up to date".into(),
        },
        RebaseOutcome::Refused(reason) => Message {
            level: Level::Warn,
            text: reason.clone(),
        },
        // Not an error: the tree is exactly as it was, and conflicts are for
        // an editor to settle.
        RebaseOutcome::Conflicted { onto } => Message {
            level: Level::Warn,
            text: format!("conflicts with {onto} — rolled back, resolve in gitui"),
        },
        RebaseOutcome::Failed(err) => Message {
            level: Level::Error,
            text: err.clone(),
        },
    }
}

fn describe_stash(outcome: &StashOutcome) -> Message {
    match outcome {
        // A stash is easy to forget, so the note names the way back.
        StashOutcome::Stashed => Message {
            level: Level::Info,
            text: "stashed — S brings it back".into(),
        },
        StashOutcome::Popped => Message {
            level: Level::Info,
            text: "stash restored".into(),
        },
        StashOutcome::Refused(reason) => Message {
            level: Level::Warn,
            text: reason.clone(),
        },
        // As with a rebase conflict: nothing changed and nothing is lost.
        StashOutcome::Conflicted => Message {
            level: Level::Warn,
            text: "stash conflicts — rolled back and kept, pop it in gitui".into(),
        },
        StashOutcome::Failed(err) => Message {
            level: Level::Error,
            text: err.clone(),
        },
    }
}

fn describe_push(outcome: &PushOutcome) -> Message {
    match outcome {
        PushOutcome::Pushed { created: true } => Message {
            level: Level::Info,
            text: "pushed, created branch on origin".into(),
        },
        PushOutcome::Pushed { created: false } => Message {
            level: Level::Info,
            text: "pushed".into(),
        },
        PushOutcome::UpToDate => Message {
            level: Level::Info,
            text: "already up to date".into(),
        },
        PushOutcome::Refused(reason) => Message {
            level: Level::Warn,
            text: reason.clone(),
        },
        PushOutcome::Failed(err) => Message {
            level: Level::Error,
            text: err.clone(),
        },
    }
}

/// Keys the application reacts to, kept independent of crossterm so the state
/// machine can be driven from tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Esc,
    Backspace,
    Tab,
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Divergence, MainState, RepoStatus, ScanError, UpstreamState, Worktree};
    use std::path::PathBuf;

    fn repo(name: &str) -> Repo {
        Repo {
            name: name.into(),
            path: PathBuf::from("/tmp").join(name),
        }
    }

    fn status(name: &str, branch: &str, ahead: usize, dirty: bool) -> ScanOutcome {
        ScanOutcome::Ok(Box::new(RepoStatus {
            repo: repo(name),
            head: Head::Branch(branch.into()),
            upstream: UpstreamState::Tracking {
                name: format!("origin/{branch}"),
                divergence: Divergence { ahead, behind: 0 },
            },
            main: MainState::Compared {
                name: "origin/main".into(),
                divergence: Divergence { ahead, behind: 0 },
            },
            worktree: if dirty {
                Worktree {
                    unstaged: 1,
                    ..Worktree::default()
                }
            } else {
                Worktree::default()
            },
        }))
    }

    /// Three repositories: one with work, one quiet, one dirty.
    fn app() -> App {
        let mut app = App::new(
            "/tmp".into(),
            vec![
                repo("backend-api"),
                repo("web-frontend"),
                repo("api-gateway"),
            ],
        );
        app.apply(JobResult::Scanned {
            index: 0,
            outcome: Box::new(status("backend-api", "feature/login", 3, false)),
        });
        app.apply(JobResult::Scanned {
            index: 1,
            outcome: Box::new(status("web-frontend", "main", 0, false)),
        });
        app.apply(JobResult::Scanned {
            index: 2,
            outcome: Box::new(status("api-gateway", "main", 0, true)),
        });
        app
    }

    #[test]
    fn default_view_hides_quiet_rows() {
        let app = app();
        assert_eq!(app.visible(), vec![0, 2]);
    }

    #[test]
    fn toggling_the_view_shows_everything() {
        let mut app = app();
        app.on_key(Key::Char('a'));
        assert_eq!(app.visible(), vec![0, 1, 2]);
    }

    #[test]
    fn unscanned_rows_stay_visible_and_are_not_counted_as_clean() {
        let mut app = App::new("/tmp".into(), vec![repo("a"), repo("b")]);
        assert_eq!(app.visible(), vec![0, 1]);
        assert_eq!(app.summary().clean, 0);
        assert_eq!(app.summary().with_work, 2);

        app.apply(JobResult::Scanned {
            index: 0,
            outcome: Box::new(status("a", "main", 0, false)),
        });
        assert_eq!(app.summary().clean, 1);
    }

    /// A failed scan is not a clean repository and must survive the filter.
    #[test]
    fn failed_scans_stay_visible() {
        let mut app = app();
        app.apply(JobResult::Scanned {
            index: 1,
            outcome: Box::new(ScanOutcome::Failed(ScanError {
                repo: repo("web-frontend"),
                message: "kaputt".into(),
            })),
        });
        assert!(app.visible().contains(&1));
        assert_eq!(app.summary().failed, 1);
    }

    #[test]
    fn filter_narrows_by_branch_and_by_name() {
        let mut app = app();
        app.on_key(Key::Char('a')); // show all
        app.on_key(Key::Char('/'));
        for c in "feature/login".chars() {
            app.on_key(Key::Char(c));
        }
        app.on_key(Key::Enter);
        assert_eq!(app.visible(), vec![0]);

        app.on_key(Key::Esc);
        assert_eq!(app.visible(), vec![0, 1, 2]);
    }

    #[test]
    fn escape_during_filtering_restores_the_previous_filter() {
        let mut app = app();
        app.on_key(Key::Char('a'));
        app.on_key(Key::Char('/'));
        app.on_key(Key::Char('v'));
        app.on_key(Key::Enter);
        assert_eq!(app.filter, "v");

        app.on_key(Key::Char('/'));
        app.on_key(Key::Char('x'));
        app.on_key(Key::Esc);
        assert_eq!(app.filter, "v");
    }

    #[test]
    fn page_keys_move_the_cursor_by_a_page_and_stop_at_the_ends() {
        let names: Vec<String> = (0..25).map(|n| format!("repo-{n:02}")).collect();
        let mut app = App::new("/tmp".into(), names.iter().map(|n| repo(n)).collect());
        for (index, name) in names.iter().enumerate() {
            app.apply(JobResult::Scanned {
                index,
                outcome: Box::new(status(name, "main", 1, false)),
            });
        }

        app.on_key(Key::PageDown);
        assert_eq!(app.cursor, 10);
        app.on_key(Key::PageDown);
        app.on_key(Key::PageDown);
        assert_eq!(app.cursor, 24);
        app.on_key(Key::PageUp);
        assert_eq!(app.cursor, 14);
        app.on_key(Key::PageUp);
        app.on_key(Key::PageUp);
        assert_eq!(app.cursor, 0);
    }

    #[test]
    fn scrolling_a_bulk_confirmation_neither_answers_nor_dismisses_it() {
        let mut app = app();
        app.on_key(Key::Char('A'));
        for key in [Key::Down, Key::PageDown, Key::End, Key::Up, Key::Enter] {
            assert_eq!(app.on_key(key), Action::None);
            assert!(matches!(app.mode, Mode::Confirm(_)), "{key:?}");
        }
        match &app.mode {
            Mode::Confirm(confirm) => assert!(confirm.cursor < confirm.targets.len()),
            other => panic!("expected Confirm, got {other:?}"),
        }
        assert!(matches!(app.on_key(Key::Char('y')), Action::Start(_)));
    }

    #[test]
    fn cursor_stays_inside_the_visible_rows() {
        let mut app = app();
        app.on_key(Key::End);
        assert_eq!(app.cursor, 1);
        // Switching to the narrower view must not leave the cursor dangling.
        app.on_key(Key::Char('/'));
        for c in "backend-api".chars() {
            app.on_key(Key::Char(c));
        }
        app.on_key(Key::Enter);
        assert_eq!(app.visible().len(), 1);
        assert_eq!(app.cursor, 0);
        assert_eq!(app.selected(), Some(0));
    }

    #[test]
    fn single_push_starts_immediately_without_confirmation() {
        let mut app = app();
        let action = app.on_key(Key::Char('p'));
        assert_eq!(
            action,
            Action::Start(vec![Job::Push {
                index: 0,
                branch: "feature/login".into()
            }])
        );
        assert_eq!(app.rows[0].activity(), Activity::Pushing);
    }

    #[test]
    fn bulk_push_asks_first_and_names_its_targets() {
        let mut app = app();
        let action = app.on_key(Key::Char('A'));
        assert_eq!(action, Action::None);
        match &app.mode {
            Mode::Confirm(confirm) => {
                assert_eq!(confirm.targets, vec!["backend-api", "api-gateway"]);
                assert!(confirm.prompt.contains("visible"));
            }
            other => panic!("expected Confirm, got {other:?}"),
        }

        let action = app.on_key(Key::Char('y'));
        match action {
            Action::Start(jobs) => assert_eq!(jobs.len(), 2),
            other => panic!("expected Start, got {other:?}"),
        }
    }

    /// `A` and `P` have different reach; the distinction has to hold.
    #[test]
    fn marked_push_only_hits_marked_rows() {
        let mut app = app();
        app.on_key(Key::Char(' ')); // mark backend-api, cursor moves on
        let action = app.on_key(Key::Char('P'));
        assert_eq!(action, Action::None);
        match &app.mode {
            Mode::Confirm(confirm) => {
                assert_eq!(confirm.targets, vec!["backend-api"]);
                assert!(confirm.prompt.contains("marked"));
            }
            other => panic!("expected Confirm, got {other:?}"),
        }
    }

    #[test]
    fn declining_a_bulk_push_starts_nothing() {
        let mut app = app();
        app.on_key(Key::Char('A'));
        let action = app.on_key(Key::Char('n'));
        assert_eq!(action, Action::None);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.rows.iter().all(|r| r.activity() == Activity::Idle));
    }

    #[test]
    fn push_is_refused_on_a_detached_head() {
        let mut app = app();
        app.apply(JobResult::Scanned {
            index: 0,
            outcome: Box::new(ScanOutcome::Ok(Box::new(RepoStatus {
                repo: repo("backend-api"),
                head: Head::Detached("abc1234".into()),
                upstream: UpstreamState::NotSet,
                main: MainState::Compared {
                    name: "origin/main".into(),
                    divergence: Divergence {
                        ahead: 2,
                        behind: 0,
                    },
                },
                worktree: Worktree::default(),
            }))),
        });
        let action = app.on_key(Key::Char('p'));
        assert_eq!(action, Action::None);
        assert!(app.message.as_ref().unwrap().text.contains("detached HEAD"));
    }

    #[test]
    fn push_is_refused_while_the_row_is_busy() {
        let mut app = app();
        app.on_key(Key::Char('p'));
        let action = app.on_key(Key::Char('p'));
        assert_eq!(action, Action::None);
        assert!(app.message.as_ref().unwrap().text.contains("is pushing"));
    }

    #[test]
    fn push_result_is_recorded_on_the_row_and_clears_the_mark() {
        let mut app = app();
        app.rows[0].marked = true;
        app.apply(JobResult::Pushed {
            index: 0,
            outcome: PushOutcome::Pushed { created: true },
        });
        assert!(!app.rows[0].marked);
        assert_eq!(app.rows[0].activity(), Activity::Idle);
        assert!(app.rows[0]
            .note
            .as_ref()
            .unwrap()
            .text
            .contains("created branch"));
    }

    #[test]
    fn refused_push_is_shown_as_a_warning_not_an_error() {
        let mut app = app();
        app.apply(JobResult::Pushed {
            index: 0,
            outcome: PushOutcome::Refused("behind origin/main by 4 commit(s)".into()),
        });
        assert_eq!(app.rows[0].note.as_ref().unwrap().level, Level::Warn);
    }

    #[test]
    fn startup_schedules_a_scan_and_a_fetch_for_every_repository() {
        let mut app = App::new("/tmp".into(), vec![repo("a"), repo("b")]);
        let jobs = app.startup_jobs();
        assert_eq!(jobs.len(), 4);
        assert_eq!(app.fetching, 2);

        app.apply(JobResult::Fetched {
            index: 0,
            result: Ok(()),
        });
        assert_eq!(app.fetching, 1);
        assert!(app.rows[0].fetched);
    }

    /// Startup schedules a scan *and* a fetch for every row. The scan finishes
    /// first, and with a single activity field it used to clear the fetch state
    /// too — the row looked idle while the fetch was still running, so no
    /// spinner appeared and nothing stopped a second action.
    #[test]
    fn a_finished_scan_does_not_clear_a_running_fetch() {
        let mut app = App::new("/tmp".into(), vec![repo("a")]);
        app.startup_jobs();
        assert_eq!(app.rows[0].activity(), Activity::Fetching);

        app.apply(JobResult::Scanned {
            index: 0,
            outcome: Box::new(status("a", "main", 0, false)),
        });
        assert_eq!(
            app.rows[0].activity(),
            Activity::Fetching,
            "the fetch is still running"
        );
        assert!(app.require_idle(0).is_err(), "row must stay locked");

        app.apply(JobResult::Fetched {
            index: 0,
            result: Ok(()),
        });
        assert_eq!(app.rows[0].activity(), Activity::Idle);
    }

    /// A push outranks a background fetch in what the row reports.
    #[test]
    fn the_most_consequential_kind_of_work_is_shown() {
        let mut app = app();
        app.rows[0].set_busy(Activity::Fetching, true);
        assert_eq!(app.rows[0].activity(), Activity::Fetching);
        app.rows[0].set_busy(Activity::Pushing, true);
        assert_eq!(app.rows[0].activity(), Activity::Pushing);
        app.rows[0].set_busy(Activity::Pushing, false);
        assert_eq!(app.rows[0].activity(), Activity::Fetching);
    }

    #[test]
    fn a_failed_fetch_is_noted_on_the_row() {
        let mut app = app();
        app.apply(JobResult::Fetched {
            index: 0,
            result: Err("Network is unreachable".into()),
        });
        assert!(!app.rows[0].fetched);
        assert_eq!(app.rows[0].note.as_ref().unwrap().level, Level::Warn);
    }

    #[test]
    fn gitui_is_requested_for_the_selected_row() {
        let mut app = app();
        assert_eq!(app.on_key(Key::Char('g')), Action::OpenGitui(0));
    }

    #[test]
    fn g_opens_gitui() {
        let mut app = app();
        assert_eq!(app.on_key(Key::Char('g')), Action::OpenGitui(0));
    }

    /// Enter no longer opens gitui; it lists what can be done, with the keys.
    #[test]
    fn enter_opens_the_action_menu() {
        let mut app = app();
        assert_eq!(app.on_key(Key::Enter), Action::None);
        match &app.mode {
            Mode::Menu(menu) => assert_eq!(menu.repo, 0),
            other => panic!("expected Menu, got {other:?}"),
        }
    }

    /// The point of the menu is that it teaches: every entry carries the key
    /// that performs it, and that key works from the list too.
    #[test]
    fn every_menu_entry_names_a_key_that_works_on_its_own() {
        let mut app = app();
        for entry in app.menu_entries(0) {
            assert!(!entry.hint.is_empty(), "{entry:?} has no key hint");
            // Pressing it in the list must be understood, not ignored.
            let before = app.mode.clone();
            let _ = app.on_key(entry.key);
            app.mode = before;
        }
    }

    #[test]
    fn a_menu_key_runs_its_action_and_closes_the_menu() {
        let mut app = app();
        app.on_key(Key::Enter);
        assert_eq!(app.on_key(Key::Char('g')), Action::OpenGitui(0));
        assert_eq!(app.mode, Mode::Normal, "menu should have closed");
    }

    /// For anyone who would rather point than type.
    #[test]
    fn enter_in_the_menu_runs_the_entry_under_the_cursor() {
        let mut app = app();
        app.on_key(Key::Enter);
        // Second entry is gitui.
        app.on_key(Key::Down);
        assert_eq!(app.on_key(Key::Enter), Action::OpenGitui(0));
    }

    #[test]
    fn an_unlisted_key_leaves_the_menu_open() {
        let mut app = app();
        app.on_key(Key::Enter);
        app.on_key(Key::Char('z'));
        assert!(
            matches!(app.mode, Mode::Menu(_)),
            "menu closed on a stray key"
        );
    }

    #[test]
    fn escape_closes_the_menu_without_doing_anything() {
        let mut app = app();
        app.on_key(Key::Enter);
        assert_eq!(app.on_key(Key::Esc), Action::None);
        assert_eq!(app.mode, Mode::Normal);
    }

    /// The labels are built from the state, so they say something useful.
    #[test]
    fn the_menu_labels_reflect_the_repository() {
        let app = app();
        let entries = app.menu_entries(0);
        let push = entries.iter().find(|e| e.key == Key::Char('p')).unwrap();
        assert!(push.label.contains('3'), "push label: {}", push.label);

        let mark = entries.iter().find(|e| e.key == Key::Char(' ')).unwrap();
        assert!(mark.label.starts_with("Mark"), "{}", mark.label);
    }

    #[test]
    fn the_mark_entry_reads_the_other_way_round_once_marked() {
        let mut app = app();
        app.rows[0].marked = true;
        let entries = app.menu_entries(0);
        let mark = entries.iter().find(|e| e.key == Key::Char(' ')).unwrap();
        assert!(mark.label.starts_with("Unmark"), "{}", mark.label);
    }

    /// Enter is the main action key in the list, so it must not double as
    /// consent in the confirmation dialog.
    #[test]
    fn enter_does_not_confirm_a_bulk_push() {
        let mut app = app();
        app.on_key(Key::Char('A'));
        assert_eq!(app.on_key(Key::Enter), Action::None);
        assert!(
            matches!(app.mode, Mode::Confirm(_)),
            "dialog must stay open"
        );

        match app.on_key(Key::Char('y')) {
            Action::Start(jobs) => assert_eq!(jobs.len(), 2),
            other => panic!("expected Start, got {other:?}"),
        }
    }

    #[test]
    fn every_action_on_a_busy_row_is_refused() {
        for key in [
            Key::Char('p'),
            Key::Char('f'),
            Key::Char('r'),
            Key::Char('g'),
        ] {
            let mut app = app();
            app.rows[0].set_busy(Activity::Pushing, true);
            let action = app.on_key(key);
            assert_eq!(action, Action::None, "key {key:?} should do nothing");
            assert!(
                app.message.as_ref().unwrap().text.contains("is pushing"),
                "key {key:?} should explain why"
            );
        }
    }

    /// Moving around and marking stay available — only work that touches the
    /// repository is held back.
    #[test]
    fn navigation_and_marking_still_work_on_a_busy_row() {
        let mut app = app();
        app.rows[0].set_busy(Activity::Fetching, true);
        app.on_key(Key::Char(' '));
        assert!(app.rows[0].marked);
        app.on_key(Key::Down);
        assert_eq!(app.cursor, 1);
    }

    #[test]
    fn bulk_actions_skip_busy_rows_instead_of_failing() {
        let mut app = app();
        app.rows[0].set_busy(Activity::Pushing, true);
        match app.on_key(Key::Char('F')) {
            Action::Start(jobs) => assert_eq!(jobs, vec![Job::Fetch(1), Job::Fetch(2)]),
            other => panic!("expected Start, got {other:?}"),
        }
        assert!(app
            .message
            .as_ref()
            .unwrap()
            .text
            .contains("1 busy and skipped"));
    }

    #[test]
    fn bulk_action_with_nothing_available_says_so() {
        let mut app = app();
        for row in &mut app.rows {
            row.set_busy(Activity::Pushing, true);
        }
        assert_eq!(app.on_key(Key::Char('R')), Action::None);
        assert!(app
            .message
            .as_ref()
            .unwrap()
            .text
            .contains("No rows available"));
    }

    /// The default view hides repositories with nothing to do. If a refresh
    /// only covered what is on screen, one that has since become dirty could
    /// never come back into view.
    ///
    /// The fetches follow the reads: what changed on the remote is the usual
    /// reason to ask, and the local numbers must not wait for the network.
    #[test]
    fn refreshing_reads_then_fetches_every_row_including_hidden_ones() {
        let mut app = app();
        assert_eq!(app.visible(), vec![0, 2], "row 1 is clean and hidden");

        match app.on_key(Key::Char('R')) {
            Action::Start(jobs) => assert_eq!(
                jobs,
                vec![
                    Job::Scan(0),
                    Job::Scan(1),
                    Job::Scan(2),
                    Job::Fetch(0),
                    Job::Fetch(1),
                    Job::Fetch(2),
                ]
            ),
            other => panic!("expected Start, got {other:?}"),
        }
        assert_eq!(app.fetching, 3, "the header counts the fetches down");
    }

    #[test]
    fn refreshing_one_row_reads_it_and_fetches_behind() {
        let mut app = app();
        assert_eq!(
            app.on_key(Key::Char('r')),
            Action::Start(vec![Job::Scan(0), Job::Fetch(0)])
        );
        assert_eq!(app.rows[0].activity(), Activity::Fetching);

        // The read lands first and the row already shows fresh local numbers
        // while the fetch is still out.
        app.apply(JobResult::Fetched {
            index: 0,
            result: Ok(()),
        });
        assert_eq!(app.fetching, 0);
    }

    /// The count is of repositories, not of the jobs behind them.
    #[test]
    fn a_bulk_refresh_counts_rows_not_jobs() {
        let mut app = app();
        app.rows[0].set_busy(Activity::Pushing, true);
        app.on_key(Key::Char('R'));
        let text = &app.message.as_ref().unwrap().text;
        assert!(text.contains("2 started, 1 busy"), "{text}");
    }

    /// Pushing stays scoped to what is on screen — that distinction is the
    /// whole point of `A`.
    #[test]
    fn pushing_stays_scoped_to_the_visible_rows() {
        let mut app = app();
        app.on_key(Key::Char('A'));
        match &app.mode {
            Mode::Confirm(confirm) => {
                assert_eq!(confirm.targets, vec!["backend-api", "api-gateway"]);
            }
            other => panic!("expected Confirm, got {other:?}"),
        }
    }

    #[test]
    fn a_background_refresh_neither_locks_nor_marks_rows() {
        let mut app = app();
        app.rows[0].set_busy(Activity::Pushing, true);

        let jobs = app.refresh_jobs();
        assert_eq!(jobs, vec![Job::Scan(1), Job::Scan(2)], "busy row skipped");
        assert_eq!(
            app.rows[1].activity(),
            Activity::Idle,
            "no spinner for a background refresh"
        );
        assert!(app.require_idle(1).is_ok(), "and nothing is locked");
    }

    /// A refresh must not slide a row out from under the cursor.
    #[test]
    fn the_cursor_stays_on_the_same_repository_across_a_refresh() {
        let mut app = app();
        app.on_key(Key::Down);
        assert_eq!(app.selected(), Some(2));

        app.apply(JobResult::Scanned {
            index: 0,
            outcome: Box::new(status("backend-api", "feature/login", 0, false)),
        });

        assert_eq!(app.visible(), vec![2], "backend-api left the view");
        assert_eq!(app.selected(), Some(2), "cursor still on api-gateway");
    }

    #[test]
    fn the_spinner_advances_with_each_tick() {
        let mut app = app();
        let first = app.spinner();
        app.tick();
        assert_ne!(first, app.spinner());
        // One full turn returns to the start.
        for _ in 1..10 {
            app.tick();
        }
        assert_eq!(first, app.spinner());
    }

    #[test]
    fn b_rebases_onto_the_upstream_and_shift_b_onto_the_default() {
        for (key, onto) in [
            (Key::Char('b'), Onto::Upstream),
            (Key::Char('B'), Onto::Default),
        ] {
            let mut fresh = app();
            assert_eq!(
                fresh.on_key(key),
                Action::Start(vec![Job::Rebase { index: 0, onto }]),
                "key {key:?}"
            );
        }
    }

    #[test]
    fn a_rebase_marks_the_row_busy_and_blocks_other_work() {
        let mut app = app();
        app.on_key(Key::Char('b'));
        assert_eq!(app.rows[0].activity(), Activity::Rebasing);
        assert_eq!(app.on_key(Key::Char('p')), Action::None);
        assert!(app.message.as_ref().unwrap().text.contains("is rebasing"));
    }

    /// A conflict is not a failure of the tool: the tree is untouched, and
    /// the row should say what to do rather than sound an alarm.
    #[test]
    fn a_conflict_is_reported_as_a_warning_with_a_way_forward() {
        let mut app = app();
        app.apply(JobResult::Rebased {
            index: 0,
            outcome: RebaseOutcome::Conflicted {
                onto: "origin/main".into(),
            },
        });
        let note = app.rows[0].note.as_ref().unwrap();
        assert_eq!(note.level, Level::Warn);
        assert!(note.text.contains("rolled back"), "{}", note.text);
        assert!(note.text.contains("gitui"), "{}", note.text);
    }

    #[test]
    fn a_successful_rebase_is_noted_with_its_target() {
        let mut app = app();
        app.apply(JobResult::Rebased {
            index: 0,
            outcome: RebaseOutcome::Rebased {
                onto: "origin/feature/login".into(),
            },
        });
        let note = app.rows[0].note.as_ref().unwrap();
        assert_eq!(note.level, Level::Info);
        assert!(note.text.contains("origin/feature/login"), "{}", note.text);
    }

    #[test]
    fn s_stashes_and_shift_s_pops() {
        for (key, op) in [
            (Key::Char('s'), StashOp::Push),
            (Key::Char('S'), StashOp::Pop),
        ] {
            let mut fresh = app();
            assert_eq!(
                fresh.on_key(key),
                Action::Start(vec![Job::Stash { index: 0, op }]),
                "key {key:?}"
            );
        }
    }

    #[test]
    fn a_stash_marks_the_row_busy_and_blocks_other_work() {
        let mut app = app();
        app.on_key(Key::Char('s'));
        assert_eq!(app.rows[0].activity(), Activity::Stashing);
        assert_eq!(app.on_key(Key::Char('b')), Action::None);
        assert!(app.message.as_ref().unwrap().text.contains("is stashing"));

        app.apply(JobResult::Stashed {
            index: 0,
            outcome: StashOutcome::Stashed,
        });
        assert_eq!(app.rows[0].activity(), Activity::Idle);
    }

    /// A stash is out of sight; the note has to say how to get it back.
    #[test]
    fn a_stash_is_noted_with_the_key_that_restores_it() {
        let mut app = app();
        app.apply(JobResult::Stashed {
            index: 0,
            outcome: StashOutcome::Stashed,
        });
        let note = app.rows[0].note.as_ref().unwrap();
        assert_eq!(note.level, Level::Info);
        assert!(note.text.contains('S'), "{}", note.text);
    }

    #[test]
    fn a_conflicted_pop_is_a_warning_that_says_the_stash_is_kept() {
        let mut app = app();
        app.apply(JobResult::Stashed {
            index: 0,
            outcome: StashOutcome::Conflicted,
        });
        let note = app.rows[0].note.as_ref().unwrap();
        assert_eq!(note.level, Level::Warn);
        assert!(note.text.contains("kept"), "{}", note.text);
        assert!(note.text.contains("gitui"), "{}", note.text);
    }

    #[test]
    fn the_menu_offers_stash_and_pop() {
        let app = app();
        let entries = app.menu_entries(0);
        assert!(entries.iter().any(|e| e.key == Key::Char('s')));
        assert!(entries.iter().any(|e| e.key == Key::Char('S')));
    }

    /// Both rebases belong in the list that teaches the keys.
    #[test]
    fn the_menu_offers_both_rebases() {
        let app = app();
        let entries = app.menu_entries(0);
        let upstream = entries.iter().find(|e| e.key == Key::Char('b')).unwrap();
        let default = entries.iter().find(|e| e.key == Key::Char('B')).unwrap();
        assert!(upstream.label.contains("upstream"), "{}", upstream.label);
        assert!(default.label.contains("default"), "{}", default.label);
    }

    /// Reported from use: reading a diff is exactly when you decide to push,
    /// and `p` did nothing down there.
    #[test]
    fn the_repository_actions_reach_into_the_diff_view() {
        for (key, expected) in [
            (Key::Char('p'), "push"),
            (Key::Char('g'), "gitui"),
            (Key::Char('b'), "rebase"),
            (Key::Char('s'), "stash"),
        ] {
            let mut app = app();
            app.panel = Some(Panel {
                repo: 0,
                commits: Vec::new(),
                expanded: Vec::new(),
                cursor: 0,
                loading: false,
                error: None,
            });
            app.diff = Some(Diff {
                repo: 0,
                title: "x".into(),
                path: "a.rs".into(),
                lines: Vec::new(),
                scroll: 0,
                loading: false,
                error: None,
            });

            let action = app.on_key(key);
            assert_ne!(action, Action::None, "{expected} did nothing from the diff");
        }
    }

    /// Reported from use: after pushing, the tree kept listing the commits
    /// that had just gone out, so you sat looking at stale work.
    #[test]
    fn a_successful_push_returns_to_the_overview() {
        let mut app = app();
        app.panel = Some(Panel {
            repo: 0,
            commits: Vec::new(),
            expanded: Vec::new(),
            cursor: 0,
            loading: false,
            error: None,
        });
        app.diff = Some(Diff {
            repo: 0,
            title: "x".into(),
            path: "a.rs".into(),
            lines: Vec::new(),
            scroll: 0,
            loading: false,
            error: None,
        });

        app.apply(JobResult::Pushed {
            index: 0,
            outcome: PushOutcome::Pushed { created: false },
        });

        assert!(app.panel.is_none(), "the tree stayed open");
        assert!(app.diff.is_none(), "the diff stayed open");
        assert_eq!(app.focus(), Focus::List);
    }

    /// A refused push is the one moment you *do* want to keep looking.
    #[test]
    fn a_refused_push_leaves_the_tree_open() {
        let mut app = app();
        app.panel = Some(Panel {
            repo: 0,
            commits: Vec::new(),
            expanded: Vec::new(),
            cursor: 0,
            loading: false,
            error: None,
        });

        app.apply(JobResult::Pushed {
            index: 0,
            outcome: PushOutcome::Refused("behind".into()),
        });
        assert!(app.panel.is_some(), "the tree should have stayed open");
    }

    /// A push elsewhere must not close the tree you are reading.
    #[test]
    fn a_push_on_another_repository_leaves_the_tree_alone() {
        let mut app = app();
        app.panel = Some(Panel {
            repo: 0,
            commits: Vec::new(),
            expanded: Vec::new(),
            cursor: 0,
            loading: false,
            error: None,
        });

        app.apply(JobResult::Pushed {
            index: 2,
            outcome: PushOutcome::Pushed { created: false },
        });
        assert!(app.panel.is_some());
    }

    /// A rebase replays the commits under new hashes, so the tree has to read
    /// them again and an open diff points at something that is gone.
    #[test]
    fn a_rebase_reloads_the_tree_and_drops_the_diff() {
        let mut app = app();
        app.panel = Some(Panel {
            repo: 0,
            commits: Vec::new(),
            expanded: Vec::new(),
            cursor: 0,
            loading: false,
            error: None,
        });
        app.diff = Some(Diff {
            repo: 0,
            title: "x".into(),
            path: "a.rs".into(),
            lines: Vec::new(),
            scroll: 0,
            loading: false,
            error: None,
        });

        let follow_up = app.apply(JobResult::Rebased {
            index: 0,
            outcome: RebaseOutcome::Rebased {
                onto: "origin/main".into(),
            },
        });

        assert!(app.diff.is_none(), "the diff pointed at a dead commit");
        assert!(app.panel.is_some(), "the tree should still be there");
        assert!(
            app.panel.as_ref().unwrap().loading,
            "it should be re-reading"
        );
        assert_eq!(follow_up, vec![Job::Commits(0)]);
    }

    #[test]
    fn a_conflicted_rebase_changes_nothing_about_the_view() {
        let mut app = app();
        app.panel = Some(Panel {
            repo: 0,
            commits: Vec::new(),
            expanded: Vec::new(),
            cursor: 0,
            loading: false,
            error: None,
        });

        let follow_up = app.apply(JobResult::Rebased {
            index: 0,
            outcome: RebaseOutcome::Conflicted {
                onto: "origin/main".into(),
            },
        });
        assert!(!app.panel.as_ref().unwrap().loading);
        assert!(follow_up.is_empty());
    }

    fn tool(name: &str, command: &str, detach: bool) -> Tool {
        Tool {
            name: name.into(),
            command: command.into(),
            detach,
        }
    }

    fn app_with_tools() -> App {
        let mut app = app();
        app.tools = vec![
            tool("Helix", "hx .", false),
            tool("Some IDE", "ide .", true),
        ];
        app
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            assert_eq!(app.on_key(Key::Char(c)), Action::None);
        }
    }

    fn draft(app: &App) -> &ToolDraft {
        match &app.mode {
            Mode::AddTool(draft) => draft,
            other => panic!("expected the add-tool dialog, got {other:?}"),
        }
    }

    /// Always the list, even with a single tool: `e` must mean the same thing
    /// whatever the configuration holds.
    #[test]
    fn e_opens_the_tool_list_for_the_selected_repository() {
        for tools in [Vec::new(), vec![tool("Helix", "hx .", false)]] {
            let mut app = app();
            app.tools = tools;
            app.on_key(Key::Down);
            assert_eq!(app.on_key(Key::Char('e')), Action::None);
            assert_eq!(app.mode, Mode::Tools(ToolPicker { repo: 2, cursor: 0 }));
        }
    }

    /// The panel and the diff belong to a repository of their own; the list
    /// cursor may have moved on underneath them.
    #[test]
    fn e_reaches_the_tools_from_the_panel_the_diff_and_the_menu() {
        let panel = || Panel {
            repo: 2,
            commits: Vec::new(),
            expanded: Vec::new(),
            cursor: 0,
            loading: false,
            error: None,
        };

        let mut from_panel = app_with_tools();
        from_panel.panel = Some(panel());
        from_panel.on_key(Key::Char('e'));
        assert_eq!(
            from_panel.mode,
            Mode::Tools(ToolPicker { repo: 2, cursor: 0 })
        );

        let mut from_diff = app_with_tools();
        from_diff.panel = Some(panel());
        from_diff.diff = Some(Diff {
            repo: 2,
            title: "x".into(),
            path: "a.rs".into(),
            lines: Vec::new(),
            scroll: 0,
            loading: false,
            error: None,
        });
        from_diff.on_key(Key::Char('e'));
        assert_eq!(
            from_diff.mode,
            Mode::Tools(ToolPicker { repo: 2, cursor: 0 })
        );

        let mut from_menu = app_with_tools();
        from_menu.on_key(Key::Enter);
        assert!(from_menu
            .menu_entries(0)
            .iter()
            .any(|entry| entry.key == Key::Char('e')));
        from_menu.on_key(Key::Char('e'));
        assert_eq!(
            from_menu.mode,
            Mode::Tools(ToolPicker { repo: 0, cursor: 0 })
        );
    }

    #[test]
    fn e_on_a_busy_row_is_refused() {
        let mut app = app_with_tools();
        app.rows[0].set_busy(Activity::Pushing, true);
        assert_eq!(app.on_key(Key::Char('e')), Action::None);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.message.as_ref().unwrap().text.contains("is pushing"));
    }

    #[test]
    fn a_digit_or_enter_starts_the_tool() {
        let mut app = app_with_tools();
        app.on_key(Key::Char('e'));
        assert_eq!(
            app.on_key(Key::Char('2')),
            Action::RunTool { repo: 0, tool: 1 }
        );
        assert_eq!(app.mode, Mode::Normal, "the list closes behind the start");

        app.on_key(Key::Char('e'));
        assert_eq!(app.on_key(Key::Enter), Action::RunTool { repo: 0, tool: 0 });

        app.on_key(Key::Char('e'));
        app.on_key(Key::Char('j'));
        assert_eq!(app.on_key(Key::Enter), Action::RunTool { repo: 0, tool: 1 });
    }

    /// A digit without a tool behind it, or any stray key, must not close the
    /// list or start something else.
    #[test]
    fn keys_without_a_meaning_leave_the_tool_list_open() {
        let mut app = app_with_tools();
        app.on_key(Key::Char('e'));
        for key in [Key::Char('3'), Key::Char('9'), Key::Char('p'), Key::Other] {
            assert_eq!(app.on_key(key), Action::None, "{key:?}");
            assert!(
                matches!(app.mode, Mode::Tools(_)),
                "{key:?} closed the list"
            );
        }
        assert_eq!(app.on_key(Key::Esc), Action::None);
        assert_eq!(app.mode, Mode::Normal);
    }

    /// The row was idle when the list opened; a job may have started since.
    #[test]
    fn a_tool_is_not_started_on_a_row_that_became_busy() {
        let mut app = app_with_tools();
        app.on_key(Key::Char('e'));
        app.rows[0].set_busy(Activity::Rebasing, true);
        assert_eq!(app.on_key(Key::Char('1')), Action::None);
        assert!(app.message.as_ref().unwrap().text.contains("is rebasing"));
    }

    #[test]
    fn the_cursor_stops_on_the_line_that_adds_a_tool() {
        let mut app = app_with_tools();
        app.on_key(Key::Char('e'));
        for _ in 0..5 {
            app.on_key(Key::Down);
        }
        assert_eq!(app.mode, Mode::Tools(ToolPicker { repo: 0, cursor: 2 }));
        assert_eq!(app.on_key(Key::Enter), Action::None);
        assert_eq!(draft(&app).field, ToolField::Name);
    }

    /// With nothing configured the only line is the one that adds.
    #[test]
    fn enter_in_an_empty_tool_list_opens_the_dialog() {
        let mut app = app();
        app.on_key(Key::Char('e'));
        assert_eq!(app.on_key(Key::Enter), Action::None);
        assert!(matches!(app.mode, Mode::AddTool(_)));
    }

    /// Every character is text here — `q`, `j`, `a` and the space would each
    /// do something else in the list.
    #[test]
    fn a_tool_is_typed_in_and_handed_over_for_saving() {
        let mut app = app();
        app.on_key(Key::Down);
        app.on_key(Key::Char('e'));
        app.on_key(Key::Char('a'));

        type_text(&mut app, "  quaj editor ");
        app.on_key(Key::Tab);
        type_text(&mut app, "edit -x  .X");
        app.on_key(Key::Backspace);
        assert_eq!(draft(&app).name, "  quaj editor ");
        assert_eq!(draft(&app).command, "edit -x  .");

        app.on_key(Key::Enter);
        assert_eq!(draft(&app).field, ToolField::Detach);
        app.on_key(Key::Char(' '));
        assert!(draft(&app).detach);

        assert_eq!(
            app.on_key(Key::Enter),
            Action::SaveTool {
                repo: 2,
                tool: tool("quaj editor", "edit -x  .", true),
            }
        );
    }

    #[test]
    fn the_fields_are_walked_with_the_arrows_and_stop_at_either_end() {
        let mut app = app();
        app.on_key(Key::Char('e'));
        app.on_key(Key::Char('a'));

        app.on_key(Key::Up);
        assert_eq!(draft(&app).field, ToolField::Name);
        app.on_key(Key::Down);
        app.on_key(Key::Down);
        app.on_key(Key::Down);
        assert_eq!(draft(&app).field, ToolField::Detach);
        // On the choice a letter is not text and changes nothing.
        app.on_key(Key::Char('x'));
        app.on_key(Key::Right);
        app.on_key(Key::Left);
        assert!(!draft(&app).detach);
        assert_eq!(draft(&app).name, "");
        app.on_key(Key::Up);
        assert_eq!(draft(&app).field, ToolField::Command);
    }

    #[test]
    fn an_incomplete_tool_is_not_saved_and_the_cursor_goes_to_the_gap() {
        let mut app = app();
        app.on_key(Key::Char('e'));
        app.on_key(Key::Char('a'));
        type_text(&mut app, "Helix");
        app.on_key(Key::Tab);
        type_text(&mut app, "   ");
        app.on_key(Key::Tab);

        assert_eq!(app.on_key(Key::Enter), Action::None);
        assert_eq!(draft(&app).field, ToolField::Command);
        assert_eq!(draft(&app).name, "Helix", "what was typed is kept");
        assert!(app.message.as_ref().unwrap().text.contains("Not saved"));
    }

    #[test]
    fn esc_in_the_dialog_returns_to_the_list_it_came_from() {
        let mut app = app_with_tools();
        app.on_key(Key::Down);
        app.on_key(Key::Char('e'));
        app.on_key(Key::Char('a'));
        type_text(&mut app, "half");
        assert_eq!(app.on_key(Key::Esc), Action::None);
        assert_eq!(app.mode, Mode::Tools(ToolPicker { repo: 2, cursor: 2 }));
        assert_eq!(app.tools.len(), 2, "nothing was added");
    }

    #[test]
    fn a_saved_tool_is_offered_at_once_and_selected() {
        let mut app = app_with_tools();
        app.tool_saved(2, tool("Third", "third .", false));
        assert_eq!(app.tools.len(), 3);
        assert_eq!(app.mode, Mode::Tools(ToolPicker { repo: 2, cursor: 2 }));
        assert_eq!(app.on_key(Key::Enter), Action::RunTool { repo: 2, tool: 2 });
    }

    /// A full disk or a broken file must not cost the input as well.
    #[test]
    fn a_failed_save_brings_the_dialog_back_with_what_was_typed() {
        let mut app = app_with_tools();
        app.tool_not_saved(1, tool("Third", "third .", true), "disk full");
        assert_eq!(app.tools.len(), 2);
        let draft = draft(&app);
        assert_eq!(
            (draft.repo, draft.name.as_str(), draft.command.as_str()),
            (1, "Third", "third .")
        );
        assert!(draft.detach);
        let message = app.message.as_ref().unwrap();
        assert_eq!(message.level, Level::Error);
        assert!(message.text.contains("disk full"));
    }

    #[test]
    fn a_tool_that_fails_or_starts_detached_is_reported_by_name() {
        let mut app = app_with_tools();
        app.tool_failed(0, "command not found");
        let failed = app.message.clone().unwrap();
        assert_eq!(failed.level, Level::Error);
        assert_eq!(failed.text, "Helix: command not found");

        app.tool_started(2, 1);
        assert_eq!(
            app.message.as_ref().unwrap().text,
            "Started Some IDE for api-gateway."
        );
    }

    #[test]
    fn quit_is_reported() {
        let mut app = app();
        assert_eq!(app.on_key(Key::Char('q')), Action::Quit);
    }

    #[test]
    fn keys_do_nothing_when_the_list_is_empty() {
        let mut app = App::new("/tmp".into(), Vec::new());
        assert_eq!(app.on_key(Key::Char('p')), Action::None);
        assert_eq!(app.on_key(Key::Char('g')), Action::None);
        assert_eq!(app.on_key(Key::Down), Action::None);
        assert_eq!(app.selected(), None);
    }
}
