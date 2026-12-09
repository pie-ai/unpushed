//! The user's configuration file: the external tools offered on `e`.
//!
//! ```toml
//! [[tool]]
//! name    = "Helix"
//! command = "hx ."
//!
//! [[tool]]
//! name    = "Some IDE"
//! command = "ide ."
//! detach  = true
//! ```
//!
//! Reading is strict and writing is additive. A file that does not parse is an
//! error rather than an empty list — a typo must not look like "no tools" —
//! and adding a tool appends text instead of rewriting the file, so comments
//! and layout stay as the user left them.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// A program that can be started for a repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// What the picker shows.
    pub name: String,
    /// A shell command line, run with the repository as working directory.
    pub command: String,
    /// Start it and stay in the interface, for programs with their own
    /// window. Off by default: handing the terminal over works for either
    /// kind, while a terminal program started detached has no screen at all.
    #[serde(default)]
    pub detach: bool,
}

/// Unknown keys are refused at every level: a misspelt `[[tools]]` or
/// `detatch` would otherwise be dropped without a word.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, rename = "tool")]
    tools: Vec<Tool>,
}

/// Where the configuration lives, or `None` when there is no home to put it
/// in. Follows the XDG base directory convention on every platform, macOS
/// included — that is where command line tools are looked for.
pub fn path() -> Option<PathBuf> {
    path_from(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

fn path_from(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    // The specification asks for relative values to be ignored.
    let base = xdg
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| {
            home.filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })?;
    Some(base.join("unpushed").join("config.toml"))
}

/// Reads the tools. A missing file is simply no tools.
pub fn load(path: &Path) -> Result<Vec<Tool>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };
    parse(&text).map_err(|err| format!("{}: {err}", path.display()))
}

fn parse(text: &str) -> Result<Vec<Tool>, String> {
    let file: File = toml::from_str(text).map_err(|err| err.to_string().trim_end().to_string())?;
    for tool in &file.tools {
        check(tool)?;
    }
    Ok(file.tools)
}

/// What every tool has to satisfy, whether it was typed into the dialog or
/// into the file.
pub fn check(tool: &Tool) -> Result<(), String> {
    if tool.name.trim().is_empty() {
        return Err("a tool needs a name".to_string());
    }
    if tool.command.trim().is_empty() {
        return Err(format!("tool {:?} has no command", tool.name));
    }
    Ok(())
}

/// Adds a tool to the end of the file, creating file and directory as needed.
///
/// Refuses when the file as it stands does not parse: appending to it would
/// bury the mistake under a block that looks fine.
pub fn append(path: &Path, tool: &Tool) -> Result<(), String> {
    check(tool)?;

    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };
    parse(&existing).map_err(|err| format!("{} — fix it first: {err}", path.display()))?;

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    }

    // One blank line between what is there and the new block, whatever the
    // file ends in.
    let mut block = String::new();
    if !existing.is_empty() {
        if !existing.ends_with('\n') {
            block.push('\n');
        }
        block.push('\n');
    }
    block.push_str(&render(tool));

    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(block.as_bytes()))
        .map_err(|err| format!("cannot write {}: {err}", path.display()))
}

fn render(tool: &Tool) -> String {
    let mut block = format!(
        "[[tool]]\nname = {}\ncommand = {}\n",
        quoted(&tool.name),
        quoted(&tool.command)
    );
    if tool.detach {
        block.push_str("detach = true\n");
    }
    block
}

/// A TOML string for any text, with the quoting left to the library so that
/// a command full of quotes and backslashes comes back as it went in.
fn quoted(text: &str) -> String {
    toml::Value::String(text.to_string()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, command: &str, detach: bool) -> Tool {
        Tool {
            name: name.into(),
            command: command.into(),
            detach,
        }
    }

    /// A fresh directory per test, removed again when the test is done.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("unpushed-config-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("unpushed").join("config.toml")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn xdg_wins_over_home_and_a_relative_value_is_ignored() {
        let home = Some(OsString::from("/home/someone"));
        assert_eq!(
            path_from(Some("/etc/xdg".into()), home.clone()),
            Some(PathBuf::from("/etc/xdg/unpushed/config.toml"))
        );
        assert_eq!(
            path_from(Some("relative".into()), home.clone()),
            Some(PathBuf::from("/home/someone/.config/unpushed/config.toml"))
        );
        assert_eq!(
            path_from(None, home),
            Some(PathBuf::from("/home/someone/.config/unpushed/config.toml"))
        );
        assert_eq!(path_from(None, None), None);
    }

    #[test]
    fn a_missing_file_is_no_tools() {
        let scratch = Scratch::new("missing");
        assert_eq!(load(&scratch.file()), Ok(Vec::new()));
    }

    #[test]
    fn tools_are_read_in_file_order_and_stay_attached_unless_told() {
        let tools = parse(
            "[[tool]]\nname = \"Helix\"\ncommand = \"hx .\"\n\n\
             [[tool]]\nname = \"Some IDE\"\ncommand = \"ide .\"\ndetach = true\n",
        )
        .unwrap();
        assert_eq!(
            tools,
            vec![
                tool("Helix", "hx .", false),
                tool("Some IDE", "ide .", true)
            ]
        );
    }

    /// The reason reading is strict: each of these would otherwise come back
    /// as an empty or half-right list.
    #[test]
    fn a_file_that_is_wrong_is_an_error_not_an_empty_list() {
        for (text, why) in [
            ("[[tool]\nname = \"x\"\n", "broken syntax"),
            (
                "[[tools]]\nname = \"x\"\ncommand = \"y\"\n",
                "misspelt table",
            ),
            (
                "[[tool]]\nname = \"x\"\ncommand = \"y\"\ndetatch = true\n",
                "misspelt key",
            ),
            ("[[tool]]\nname = \"x\"\n", "no command"),
            (
                "[[tool]]\nname = \"x\"\ncommand = \"  \"\n",
                "blank command",
            ),
            ("[[tool]]\nname = \"\"\ncommand = \"y\"\n", "blank name"),
        ] {
            assert!(parse(text).is_err(), "{why} was accepted");
        }
    }

    #[test]
    fn a_read_error_names_the_file() {
        let scratch = Scratch::new("named");
        fs::create_dir_all(scratch.file().parent().unwrap()).unwrap();
        fs::write(scratch.file(), "[[tool]\n").unwrap();
        let err = load(&scratch.file()).unwrap_err();
        assert!(err.contains("config.toml"), "{err}");
    }

    #[test]
    fn appending_creates_the_directory_and_the_file() {
        let scratch = Scratch::new("create");
        append(&scratch.file(), &tool("Helix", "hx .", false)).unwrap();
        append(&scratch.file(), &tool("Some IDE", "ide .", true)).unwrap();

        assert_eq!(
            load(&scratch.file()).unwrap(),
            vec![
                tool("Helix", "hx .", false),
                tool("Some IDE", "ide .", true)
            ]
        );
        let text = fs::read_to_string(scratch.file()).unwrap();
        assert!(!text.starts_with('\n'), "{text:?}");
        assert_eq!(text.matches("detach").count(), 1, "{text}");
    }

    /// Appending text rather than rewriting is what keeps these.
    #[test]
    fn appending_keeps_what_the_user_wrote() {
        let scratch = Scratch::new("keep");
        fs::create_dir_all(scratch.file().parent().unwrap()).unwrap();
        // No trailing newline, as an editor may well leave it.
        let before =
            "# my editors\n[[tool]]\nname    = \"Helix\"   # the usual\ncommand = \"hx .\"";
        fs::write(scratch.file(), before).unwrap();

        append(&scratch.file(), &tool("Other", "other .", false)).unwrap();

        let after = fs::read_to_string(scratch.file()).unwrap();
        assert!(after.starts_with(before), "{after}");
        assert_eq!(load(&scratch.file()).unwrap().len(), 2);
    }

    #[test]
    fn awkward_text_comes_back_as_it_went_in() {
        let scratch = Scratch::new("quoting");
        let awkward = tool(
            "Quote \"it\" — 'both'",
            r#"sh -c 'printf "%s\n" "$UNPUSHED_REPO"' # C:\path"#,
            true,
        );
        append(&scratch.file(), &awkward).unwrap();
        assert_eq!(load(&scratch.file()).unwrap(), vec![awkward]);
    }

    #[test]
    fn appending_to_a_broken_file_is_refused_and_leaves_it_alone() {
        let scratch = Scratch::new("broken");
        fs::create_dir_all(scratch.file().parent().unwrap()).unwrap();
        fs::write(scratch.file(), "[[tool]\n").unwrap();

        let err = append(&scratch.file(), &tool("Helix", "hx .", false)).unwrap_err();
        assert!(err.contains("fix it first"), "{err}");
        assert_eq!(fs::read_to_string(scratch.file()).unwrap(), "[[tool]\n");
    }

    #[test]
    fn a_tool_without_name_or_command_is_not_written() {
        let scratch = Scratch::new("blank");
        assert!(append(&scratch.file(), &tool(" ", "hx .", false)).is_err());
        assert!(append(&scratch.file(), &tool("Helix", "", false)).is_err());
        assert!(!scratch.file().exists());
    }
}
