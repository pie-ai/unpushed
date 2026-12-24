//! Finding checkouts below a base directory.
//!
//! Exactly one level is searched: every direct child directory is tested for a
//! `.git` entry. There is deliberately no general recursion. In the surveyed
//! layout 79% of repositories sit inside another repository, so stopping at
//! the first `.git` would miss them — and descending through everything would
//! mean walking 93k directories.
//!
//! The one exception is the repository the base directory itself lies in, at
//! whatever depth. Such a "meta" repository keeps its checkouts inside its own
//! working tree, so it is listed first, followed by every checkout in it that
//! git does not track, at any depth. They come from one `git status` walk:
//! libgit2 reports a checkout inside an untracked directory as ignored, the
//! same as an ignored directory, and does not descend into either. An ignored
//! directory is then searched one level deep; a nested checkout is a row
//! itself, and whatever lies inside it is not looked at.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use git2::{Repository, StatusOptions};

use crate::model::Repo;

/// Collects the checkouts directly below `base`, sorted by name.
///
/// When `base` lies inside a repository, that repository comes first, followed
/// by the checkouts directly below `base` and the repository root and by every
/// checkout git reports as ignored, at any depth (see [`ignored_checkouts`]).
/// The result is therefore the same from anywhere inside the repository.
///
/// Entries that cannot be read are skipped rather than failing the whole scan;
/// only an unreadable `base` is reported as an error.
pub fn discover(base: &Path) -> io::Result<Vec<Repo>> {
    let mut repos = children(base)?;

    let Some(root) = enclosing(base) else {
        repos.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(repos);
    };

    repos.extend(children(&root.path).unwrap_or_default());
    repos.extend(root.nested);

    // The same checkout is reachable through `base`, the root and an ignored
    // directory, and through a symlinked path as well, so compare what the
    // paths resolve to.
    let root_key = resolved(&root.path);
    let mut seen = HashSet::from([root_key.clone()]);
    repos.retain(|repo| seen.insert(resolved(&repo.path)));

    // Two ignored directories may hold a checkout of the same name; the path
    // below the root tells them apart.
    let mut count: HashMap<String, usize> = HashMap::new();
    for repo in &repos {
        *count.entry(repo.name.clone()).or_default() += 1;
    }
    for repo in &mut repos {
        if count[&repo.name] < 2 && repo.name != root.name {
            continue;
        }
        if let Some(relative) = resolved(&repo.path)
            .strip_prefix(&root_key)
            .ok()
            .and_then(|p| p.to_str())
        {
            repo.name = relative.to_string();
        }
    }

    repos.sort_by(|a, b| a.name.cmp(&b.name));
    repos.insert(
        0,
        Repo {
            name: root.name,
            path: root.path,
        },
    );
    Ok(repos)
}

/// The repository `base` lies in, with the checkouts its ignored directories
/// hold.
struct Enclosing {
    name: String,
    path: PathBuf,
    nested: Vec<Repo>,
}

/// Looks for a repository at `base` or above it, the way git does. Anything
/// that keeps it from being opened or named means "none": the direct children
/// of `base` are still listed, and a broken checkout among them still shows up
/// as a failed scan.
fn enclosing(base: &Path) -> Option<Enclosing> {
    let git = Repository::discover(base).ok()?;
    let path = git.workdir()?.to_path_buf();
    let name = resolved(&path).file_name()?.to_str()?.to_string();
    let nested = ignored_checkouts(&git, &path);
    Some(Enclosing { name, path, nested })
}

/// Checkouts among the ignored entries of `git`: an entry that is a checkout
/// itself, or else the checkouts directly below it. Besides ignored
/// directories, libgit2 reports a checkout found inside an untracked directory
/// as ignored, so those are found at any depth as well.
fn ignored_checkouts(git: &Repository, root: &Path) -> Vec<Repo> {
    let mut options = StatusOptions::new();
    options
        .include_ignored(true)
        // An ignored directory is reported as one entry; what is inside is
        // looked at here, one level deep, instead of being listed by git.
        .recurse_ignored_dirs(false)
        // Untracked directories are walked because an ignored directory or a
        // checkout may sit inside one; the untracked entries themselves are
        // skipped.
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .exclude_submodules(true);

    let Ok(statuses) = git.statuses(Some(&mut options)) else {
        return Vec::new();
    };

    let mut repos = Vec::new();
    for entry in statuses.iter() {
        if !entry.status().is_ignored() {
            continue;
        }
        let Ok(relative) = entry.path() else {
            continue;
        };
        let path = root.join(relative.trim_end_matches('/'));
        if !path.is_dir() {
            continue;
        }
        if is_git_checkout(&path) {
            repos.extend(named(path));
        } else {
            repos.extend(children(&path).unwrap_or_default());
        }
    }
    repos
}

/// The checkouts directly below `dir`, in no particular order.
fn children(dir: &Path) -> io::Result<Vec<Repo>> {
    let mut repos = Vec::new();

    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();

        // `file_type` does not follow symlinks, so a symlinked checkout would
        // be missed by it. Fall back to `metadata`, which does.
        let is_dir = match entry.file_type() {
            Ok(ft) if ft.is_dir() => true,
            Ok(ft) if ft.is_symlink() => path.metadata().map(|m| m.is_dir()).unwrap_or(false),
            _ => false,
        };
        if !is_dir || !is_git_checkout(&path) {
            continue;
        }
        repos.extend(named(path));
    }

    Ok(repos)
}

/// A row for `path`, labelled with its directory name. Names that are not
/// UTF-8 cannot be shown and are skipped.
fn named(path: PathBuf) -> Option<Repo> {
    let name = path.file_name()?.to_str()?.to_string();
    Some(Repo { name, path })
}

fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// A checkout has a `.git` entry — a directory normally, or a file when it is
/// a worktree or a submodule.
fn is_git_checkout(path: &Path) -> bool {
    path.join(".git").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let base = std::env::temp_dir().join(format!(
                "unpushed-test-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(&base).unwrap();
            TempDir(base)
        }

        fn checkout(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.join(".git")).unwrap();
            path
        }

        fn plain_dir(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(&path).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn finds_checkouts_and_ignores_plain_directories() {
        let tmp = TempDir::new("basic");
        tmp.checkout("backend-api");
        tmp.checkout("shared-lib");
        tmp.plain_dir("not-a-repo");

        let found = discover(&tmp.0).unwrap();
        let names: Vec<_> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["backend-api", "shared-lib"]);
    }

    #[test]
    fn does_not_recurse() {
        let tmp = TempDir::new("nested");
        let parent = tmp.checkout("workspace");
        std::fs::create_dir_all(parent.join("projects/backend-api/.git")).unwrap();

        let found = discover(&tmp.0).unwrap();
        let names: Vec<_> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["workspace"]);
    }

    /// The nested checkouts become visible by pointing the tool one level
    /// deeper — this is the intended way to reach them.
    #[test]
    fn nested_checkouts_are_found_from_their_own_parent() {
        let tmp = TempDir::new("nested-parent");
        let parent = tmp.checkout("workspace");
        let projects = parent.join("projects");
        std::fs::create_dir_all(projects.join("backend-api/.git")).unwrap();
        std::fs::create_dir_all(projects.join("shared-lib/.git")).unwrap();

        let found = discover(&projects).unwrap();
        let names: Vec<_> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["backend-api", "shared-lib"]);
    }

    /// Worktrees and submodules carry a `.git` file instead of a directory.
    #[test]
    fn accepts_git_as_a_file() {
        let tmp = TempDir::new("gitfile");
        let path = tmp.plain_dir("worktree");
        std::fs::write(path.join(".git"), "gitdir: /elsewhere/.git/worktrees/wt").unwrap();

        let found = discover(&tmp.0).unwrap();
        assert_eq!(found.len(), 1);
    }

    /// A real repository, as the search for an enclosing one opens it.
    fn git(dir: &Path, args: &[&str]) {
        std::fs::create_dir_all(dir).unwrap();
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A meta repository that ignores `ignored`, each a directory pattern.
    fn meta(tmp: &TempDir, ignored: &[&str]) -> PathBuf {
        let root = tmp.0.join("meta");
        git(&root, &["init", "-q"]);
        std::fs::write(root.join(".gitignore"), ignored.join("\n") + "\n").unwrap();
        root
    }

    fn names(base: &Path) -> Vec<String> {
        discover(base)
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect()
    }

    #[test]
    fn a_meta_repository_comes_first_with_the_checkouts_it_ignores() {
        let tmp = TempDir::new("meta");
        let root = meta(&tmp, &["projects/"]);
        git(&root.join("projects/web"), &["init", "-q"]);
        git(&root.join("projects/api"), &["init", "-q"]);

        let found = discover(&root).unwrap();
        let names: Vec<_> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["meta", "api", "web"]);
        assert!(found[1].path.ends_with("projects/api"));
    }

    /// The list does not depend on where inside the repository one stands.
    #[test]
    fn the_enclosing_repository_is_found_from_any_depth() {
        let tmp = TempDir::new("meta-depth");
        let root = meta(&tmp, &["projects/"]);
        git(&root.join("projects/api"), &["init", "-q"]);
        git(&root.join("projects/web"), &["init", "-q"]);
        let deep = root.join("docs/x/y");
        std::fs::create_dir_all(&deep).unwrap();

        let expected = vec!["meta", "api", "web"];
        assert_eq!(names(&root.join(".")), expected);
        assert_eq!(names(&root.join("projects")), expected);
        assert_eq!(names(&deep), expected);
    }

    /// The nearest repository wins, as it does for git itself.
    #[test]
    fn inside_a_nested_checkout_only_that_checkout_is_listed() {
        let tmp = TempDir::new("meta-inner");
        let root = meta(&tmp, &["projects/"]);
        let src = root.join("projects/api/src");
        git(&root.join("projects/api"), &["init", "-q"]);
        git(&root.join("projects/web"), &["init", "-q"]);
        std::fs::create_dir_all(&src).unwrap();

        assert_eq!(names(&src), vec!["api"]);
    }

    /// `projects/*` ignores the checkouts rather than their directory.
    #[test]
    fn an_ignored_directory_that_is_a_checkout_is_listed() {
        let tmp = TempDir::new("meta-self");
        let root = meta(&tmp, &["projects/*", "scratch/"]);
        git(&root.join("projects/api"), &["init", "-q"]);
        git(&root.join("scratch"), &["init", "-q"]);

        assert_eq!(names(&root), vec!["meta", "api", "scratch"]);
    }

    #[test]
    fn ignored_directories_are_searched_one_level_deep() {
        let tmp = TempDir::new("meta-deep");
        let root = meta(&tmp, &["projects/"]);
        git(&root.join("projects/api"), &["init", "-q"]);
        git(&root.join("projects/group/hidden"), &["init", "-q"]);

        assert_eq!(names(&root), vec!["meta", "api"]);
    }

    /// An ignored directory further down is found whether what leads to it
    /// is tracked or not.
    #[test]
    fn ignored_directories_below_the_top_level_are_searched() {
        let tmp = TempDir::new("meta-below");
        let root = meta(&tmp, &["checkouts/"]);
        std::fs::create_dir_all(root.join("tracked")).unwrap();
        std::fs::write(root.join("tracked/file"), "x\n").unwrap();
        git(&root, &["add", "tracked/file"]);
        git(&root.join("tracked/checkouts/api"), &["init", "-q"]);
        git(&root.join("untracked/checkouts/web"), &["init", "-q"]);

        assert_eq!(names(&root), vec!["meta", "api", "web"]);
    }

    /// libgit2 reports a checkout inside an untracked directory as ignored, so
    /// untracked checkouts are found at any depth, below tracked directories too.
    #[test]
    fn untracked_checkouts_are_found_at_any_depth() {
        let tmp = TempDir::new("meta-untracked");
        let root = meta(&tmp, &["vendor/"]);
        std::fs::create_dir_all(root.join("tracked")).unwrap();
        std::fs::write(root.join("tracked/file"), "x\n").unwrap();
        git(&root, &["add", "tracked/file"]);
        git(&root.join("a/b/c/deep"), &["init", "-q"]);
        git(&root.join("tracked/x/inner"), &["init", "-q"]);

        let expected = vec!["meta", "deep", "inner"];
        assert_eq!(names(&root), expected);
        assert_eq!(names(&root.join("a/b")), expected);
    }

    /// The walk does not enter a checkout it has found.
    #[test]
    fn checkouts_inside_a_found_checkout_are_not_listed() {
        let tmp = TempDir::new("meta-stop");
        let root = meta(&tmp, &["vendor/"]);
        git(&root.join("work/outer"), &["init", "-q"]);
        git(&root.join("work/outer/sub/inner"), &["init", "-q"]);

        assert_eq!(names(&root), vec!["meta", "outer"]);
    }

    #[test]
    fn a_checkout_that_is_not_ignored_is_listed_once() {
        let tmp = TempDir::new("meta-mixed");
        let root = meta(&tmp, &["projects/"]);
        git(&root.join("direct"), &["init", "-q"]);
        git(&root.join("projects/api"), &["init", "-q"]);

        assert_eq!(names(&root), vec!["meta", "api", "direct"]);
        assert_eq!(names(&root.join("projects")), vec!["meta", "api", "direct"]);
    }

    #[test]
    fn equal_names_are_told_apart_by_their_path() {
        let tmp = TempDir::new("meta-names");
        let root = meta(&tmp, &["projects/", "archive/"]);
        git(&root.join("projects/api"), &["init", "-q"]);
        git(&root.join("archive/api"), &["init", "-q"]);
        git(&root.join("projects/meta"), &["init", "-q"]);

        assert_eq!(
            names(&root),
            vec!["meta", "archive/api", "projects/api", "projects/meta"]
        );
    }

    #[test]
    fn a_repository_without_nested_checkouts_is_a_single_row() {
        let tmp = TempDir::new("meta-single");
        let root = meta(&tmp, &["target/"]);
        std::fs::create_dir_all(root.join("target/debug")).unwrap();

        assert_eq!(names(&root), vec!["meta"]);
    }

    /// An empty `.git` is no repository to open, so nothing encloses the base
    /// and its children are listed as before.
    #[test]
    fn a_base_with_a_broken_git_directory_lists_its_children() {
        let tmp = TempDir::new("meta-broken");
        let base = tmp.checkout("workspace");
        std::fs::create_dir_all(base.join("api/.git")).unwrap();

        assert_eq!(names(&base), vec!["api"]);
    }

    #[test]
    fn missing_base_is_an_error() {
        let tmp = TempDir::new("missing");
        assert!(discover(&tmp.0.join("nope")).is_err());
    }

    #[test]
    fn empty_base_yields_nothing() {
        let tmp = TempDir::new("empty");
        assert!(discover(&tmp.0).unwrap().is_empty());
    }
}
