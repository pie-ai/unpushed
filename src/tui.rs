//! Terminal setup, the event loop, and the worker pool behind it.
//!
//! Input is polled on the main thread rather than read by a dedicated thread.
//! That matters for one feature in particular: handing the terminal to gitui.
//! A background reader would keep competing for stdin while gitui is running,
//! swallowing the user's keystrokes.

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::DefaultTerminal;

use crate::app::{Action, App, Job, JobResult, Key};
use crate::config::{self, Tool};
use crate::git;
use crate::model::Repo;
use crate::scan;
use crate::ui;

/// How long the loop waits for input before redrawing. Short enough that
/// results arriving from background work appear promptly.
const TICK: Duration = Duration::from_millis(100);

/// `tools` are the external programs offered on `e`, and `config_file` is
/// where a tool added from the interface is written.
pub fn run(
    base: String,
    repos: Vec<Repo>,
    threads: usize,
    refresh_secs: u64,
    tools: Vec<Tool>,
    config_file: Option<PathBuf>,
) -> io::Result<()> {
    let repos = Arc::new(repos);
    let mut app = App::new(base, (*repos).clone());
    app.tools = tools;
    app.config_file = config_file;

    let (results_tx, results_rx) = channel::<JobResult>();
    let pool = Pool::new(threads, Arc::clone(&repos), results_tx);

    for job in app.startup_jobs() {
        pool.submit(job);
    }

    let mut terminal = ratatui::init();
    let refresh = (refresh_secs > 0).then(|| Duration::from_secs(refresh_secs));
    let outcome = event_loop(&mut terminal, &mut app, &pool, &results_rx, &repos, refresh);
    ratatui::restore();
    outcome
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    pool: &Pool,
    results: &Receiver<JobResult>,
    repos: &[Repo],
    refresh: Option<Duration>,
) -> io::Result<()> {
    let mut last_tick = Instant::now();
    let mut last_refresh = Instant::now();

    loop {
        while let Ok(result) = results.try_recv() {
            for job in app.apply(result) {
                pool.submit(job);
            }
        }

        // Driven by elapsed time, not by loop iterations: a held-down key makes
        // `poll` return immediately every time, which would otherwise spin the
        // animation far too fast — or, with the tick inside the poll timeout
        // branch, freeze it entirely.
        if last_tick.elapsed() >= TICK {
            app.tick();
            last_tick = Instant::now();
        }

        // Background refresh. The interval is the pause between two rounds,
        // counted from the moment the previous one has finished — not from
        // when it started. Counted from the start, a round that takes about
        // as long as the interval would be followed by the next one at once
        // and keep the workers busy without a break; one that takes longer
        // would have its repositories scanned twice at the same time.
        if let Some(every) = refresh {
            if !pool.is_idle() {
                last_refresh = Instant::now();
            } else if last_refresh.elapsed() >= every {
                for job in app.refresh_jobs() {
                    pool.submit(job);
                }
                last_refresh = Instant::now();
            }
        }

        terminal.draw(|frame| ui::draw(frame, app))?;

        if !event::poll(TICK)? {
            continue;
        }

        let Event::Key(key) = event::read()? else {
            continue;
        };
        // Key events fire on press and release on some terminals; acting on
        // both would double every keystroke.
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if is_interrupt(&key) {
            return Ok(());
        }

        match app.on_key(translate(key)) {
            Action::None => {}
            Action::Quit => return Ok(()),
            Action::Start(jobs) => {
                for job in jobs {
                    pool.submit(job);
                }
            }
            Action::OpenGitui(index) => {
                let Some(repo) = repos.get(index) else {
                    continue;
                };

                match hand_over(terminal, || git::gitui(&repo.path))? {
                    Ok(()) => pool.submit(Job::Scan(index)),
                    Err(err) => {
                        let _ = app.apply(JobResult::Fetched {
                            index,
                            result: Err(err),
                        });
                    }
                }
            }
            Action::RunTool { repo: index, tool } => {
                let (Some(repo), Some(spec)) = (repos.get(index), app.tools.get(tool).cloned())
                else {
                    continue;
                };

                if spec.detach {
                    match git::run_tool(&repo.path, &spec.command, true) {
                        Ok(()) => app.tool_started(index, tool),
                        Err(err) => app.tool_failed(tool, &err),
                    }
                } else {
                    let result =
                        hand_over(terminal, || git::run_tool(&repo.path, &spec.command, false))?;
                    if let Err(err) = result {
                        app.tool_failed(tool, &err);
                    }
                    // It had the repository to itself for a while; whatever
                    // it reported, the row is read again.
                    pool.submit(Job::Scan(index));
                }
            }
            Action::SaveTool { repo, tool } => {
                let written = match &app.config_file {
                    Some(path) => config::append(path, &tool),
                    None => Err("no home directory to keep a configuration in".to_string()),
                };
                match written {
                    Ok(()) => app.tool_saved(repo, tool),
                    Err(err) => app.tool_not_saved(repo, tool, &err),
                }
            }
        }
    }
}

/// Lends the terminal to another program for as long as `run` takes.
///
/// A full handover: leave the alternate screen and raw mode so the program
/// owns the terminal, then take it back and redraw.
fn hand_over<T>(terminal: &mut DefaultTerminal, run: impl FnOnce() -> T) -> io::Result<T> {
    ratatui::restore();
    let result = run();
    // try_init rather than init: a failure to take the terminal back travels
    // up to the caller, which restores and reports it, instead of panicking
    // out of the middle of the loop.
    *terminal = ratatui::try_init()?;
    terminal.clear()?;
    Ok(result)
}

fn is_interrupt(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('d'))
}

fn translate(key: KeyEvent) -> Key {
    match key.code {
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Tab => Key::Tab,
        _ => Key::Other,
    }
}

/// A fixed set of worker threads pulling from a shared queue.
///
/// A plain `Arc<Mutex<Receiver>>` would not do: a worker blocked in `recv`
/// holds the lock, so the other workers cannot take any job. The queue plus
/// condvar lets every worker wait without owning the lock.
struct Pool {
    inner: Arc<Shared>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

struct Shared {
    queue: Mutex<VecDeque<Job>>,
    available: Condvar,
    stopping: AtomicBool,
    /// Scans submitted and not yet finished, queued or running.
    scans: AtomicUsize,
}

impl Pool {
    fn new(threads: usize, repos: Arc<Vec<Repo>>, results: Sender<JobResult>) -> Self {
        let inner = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            available: Condvar::new(),
            stopping: AtomicBool::new(false),
            scans: AtomicUsize::new(0),
        });

        let workers = (0..threads.max(1))
            .map(|_| {
                let inner = Arc::clone(&inner);
                let repos = Arc::clone(&repos);
                let results = results.clone();
                std::thread::spawn(move || worker(inner, repos, results))
            })
            .collect();

        Pool { inner, workers }
    }

    /// Whether a background refresh may start: nothing is waiting to be
    /// picked up and no scan is still running.
    ///
    /// Only scans are counted as running. A fetch or push waiting on a slow
    /// remote occupies one worker and reads nothing, so it does not hold back
    /// the refresh of the other rows.
    fn is_idle(&self) -> bool {
        self.inner.queue.lock().unwrap().is_empty() && self.inner.scans.load(Ordering::Acquire) == 0
    }

    fn submit(&self, job: Job) {
        if matches!(job, Job::Scan(_)) {
            self.inner.scans.fetch_add(1, Ordering::AcqRel);
        }
        self.inner.queue.lock().unwrap().push_back(job);
        self.inner.available.notify_one();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.inner.stopping.store(true, Ordering::Release);
        self.inner.available.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn worker(inner: Arc<Shared>, repos: Arc<Vec<Repo>>, results: Sender<JobResult>) {
    loop {
        let job = {
            let mut queue = inner.queue.lock().unwrap();
            loop {
                if inner.stopping.load(Ordering::Acquire) {
                    return;
                }
                if let Some(job) = queue.pop_front() {
                    break job;
                }
                queue = inner.available.wait(queue).unwrap();
            }
        };

        let scan = matches!(job, Job::Scan(_));
        let outcome = execute(job, &repos);
        if scan {
            inner.scans.fetch_sub(1, Ordering::AcqRel);
        }
        for result in outcome {
            if results.send(result).is_err() {
                return;
            }
        }
    }
}

/// Runs one job. Returns several results where one piece of work changes more
/// than one thing — fetching and pushing both move refs, so the row has to be
/// re-read afterwards or the table would keep showing pre-fetch numbers.
fn execute(job: Job, repos: &[Repo]) -> Vec<JobResult> {
    let Some(repo) = repos.get(index_of(&job)) else {
        return Vec::new();
    };

    match job {
        Job::Scan(index) => vec![JobResult::Scanned {
            index,
            outcome: Box::new(scan::scan_one(repo)),
        }],
        Job::Fetch(index) => {
            let result = git::fetch(&repo.path);
            let refreshed = result.is_ok();
            let mut results = vec![JobResult::Fetched { index, result }];
            if refreshed {
                results.push(JobResult::Scanned {
                    index,
                    outcome: Box::new(scan::scan_one(repo)),
                });
            }
            results
        }
        Job::Rebase { index, onto } => {
            let outcome = crate::git::rebase(&repo.path, onto);
            let rebased = outcome.is_success();
            let mut results = vec![JobResult::Rebased { index, outcome }];
            // A rebase moves HEAD, so the row's numbers are stale the moment
            // it finishes.
            if rebased {
                results.push(JobResult::Scanned {
                    index,
                    outcome: Box::new(scan::scan_one(repo)),
                });
            }
            results
        }
        Job::Stash { index, op } => {
            let outcome = match op {
                git::StashOp::Push => git::stash(&repo.path),
                git::StashOp::Pop => git::stash_pop(&repo.path),
            };
            let changed = outcome.is_success();
            let mut results = vec![JobResult::Stashed { index, outcome }];
            // Either way the dirty state is different now.
            if changed {
                results.push(JobResult::Scanned {
                    index,
                    outcome: Box::new(scan::scan_one(repo)),
                });
            }
            results
        }
        Job::Commits(index) => vec![JobResult::Commits {
            index,
            result: crate::commits::unpushed(&repo.path).map_err(|e| e.message().to_string()),
        }],
        Job::Diff {
            index,
            commit,
            file,
        } => vec![JobResult::Diff {
            index,
            result: crate::commits::file_diff(&repo.path, &commit, &file)
                .map_err(|e| e.message().to_string()),
        }],
        Job::Push { index, branch } => {
            let outcome = git::push(&repo.path, &branch);
            let pushed = outcome.is_success();
            let mut results = vec![JobResult::Pushed { index, outcome }];
            if pushed {
                results.push(JobResult::Scanned {
                    index,
                    outcome: Box::new(scan::scan_one(repo)),
                });
            }
            results
        }
    }
}

fn index_of(job: &Job) -> usize {
    match job {
        Job::Scan(index)
        | Job::Fetch(index)
        | Job::Push { index, .. }
        | Job::Rebase { index, .. }
        | Job::Stash { index, .. }
        | Job::Commits(index)
        | Job::Diff { index, .. } => *index,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn keys_are_translated() {
        assert_eq!(translate(key(KeyCode::Char('p'))), Key::Char('p'));
        assert_eq!(translate(key(KeyCode::Up)), Key::Up);
        assert_eq!(translate(key(KeyCode::Esc)), Key::Esc);
        assert_eq!(translate(key(KeyCode::Right)), Key::Right);
        assert_eq!(translate(key(KeyCode::Left)), Key::Left);
        assert_eq!(translate(key(KeyCode::PageDown)), Key::PageDown);
        assert_eq!(translate(key(KeyCode::Tab)), Key::Tab);
        assert_eq!(translate(key(KeyCode::Insert)), Key::Other);
    }

    #[test]
    fn ctrl_c_and_ctrl_d_interrupt() {
        assert!(is_interrupt(&KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL
        )));
        assert!(is_interrupt(&KeyEvent::new(
            KeyCode::Char('d'),
            KeyModifiers::CONTROL
        )));
        assert!(!is_interrupt(&key(KeyCode::Char('c'))));
    }

    /// Every worker must be able to take a job while the others are busy.
    #[test]
    fn workers_pull_jobs_concurrently() {
        use std::path::PathBuf;

        let repos = Arc::new(vec![
            Repo {
                name: "a".into(),
                path: PathBuf::from("/definitely/not/a/repo/a"),
            },
            Repo {
                name: "b".into(),
                path: PathBuf::from("/definitely/not/a/repo/b"),
            },
        ]);
        let (tx, rx) = channel();
        let pool = Pool::new(4, repos, tx);

        pool.submit(Job::Scan(0));
        pool.submit(Job::Scan(1));

        // Both jobs must come back; the scans fail (the paths do not exist),
        // which is exactly the outcome the model is meant to carry.
        for _ in 0..2 {
            let result = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(result, JobResult::Scanned { .. }));
        }
    }

    /// A scan that is still running must hold back the next background
    /// refresh, even though the queue is already empty again.
    #[test]
    fn the_pool_is_busy_until_its_scans_have_finished() {
        use std::path::PathBuf;

        let repos = Arc::new(vec![Repo {
            name: "a".into(),
            path: PathBuf::from("/definitely/not/a/repo/a"),
        }]);
        let (tx, rx) = channel();
        let pool = Pool::new(2, repos, tx);
        assert!(pool.is_idle());

        pool.submit(Job::Scan(0));
        assert!(!pool.is_idle(), "a submitted scan counts from the start");

        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(pool.is_idle(), "the result is only sent once it is done");
    }

    #[test]
    fn out_of_range_jobs_are_ignored() {
        let repos: Vec<Repo> = Vec::new();
        assert!(execute(Job::Scan(7), &repos).is_empty());
        assert!(execute(Job::Fetch(7), &repos).is_empty());
        assert!(execute(
            Job::Push {
                index: 7,
                branch: "main".into()
            },
            &repos
        )
        .is_empty());
    }

    /// A fetch that failed must not pretend the row was refreshed.
    #[test]
    fn a_failed_fetch_produces_no_rescan() {
        use std::path::PathBuf;
        let repos = vec![Repo {
            name: "nope".into(),
            path: PathBuf::from("/definitely/not/a/repo"),
        }];
        let results = execute(Job::Fetch(0), &repos);
        assert_eq!(results.len(), 1);
        assert!(matches!(results[0], JobResult::Fetched { .. }));
    }

    #[test]
    fn dropping_the_pool_stops_the_workers() {
        let repos = Arc::new(Vec::new());
        let (tx, _rx) = channel();
        let pool = Pool::new(2, repos, tx);
        drop(pool); // joins; hangs if shutdown is not observed
    }
}
