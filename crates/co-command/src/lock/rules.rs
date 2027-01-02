//! What Claude Code's own rules say of the lock's paths.

use std::{
    collections::BTreeSet,
    fmt,
    fs::FileType,
    path::Path,
};

use co_core::{
    Home,
    IfThere as _,
};
use regex::Regex;
use serde::Deserialize;

use super::{
    Lock,
    LockedPath,
};

/// The end of a rule for a folder and all that is in it.
const FOLDER: &str = "/**";

/// `permissions` of Claude Code's settings, the key read here.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ToolRules {
    /// What it lets the tools do.
    #[serde(default)]
    pub permissions: Permissions,
}

/// The part of `permissions` that denies.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Permissions {
    /// Its rules, each as it is spelled.
    #[serde(default)]
    pub deny: Vec<String>,
}

/// The tools that a rule with a path is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// It closes the path to each tool that reads a file, and to those that write one.
    Read,
    /// It closes the path to each tool that writes a file.
    Edit,
    /// Claude Code goes by `Edit` for such a path.
    Write,
}

impl Tool {
    const ALL: [Tool; 3] = [Tool::Read, Tool::Edit, Tool::Write];
}

impl fmt::Display for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// One rule that denies a path, as far as the lock's table can spell it.
struct Denied {
    tool: Tool,
    path: LockedPath,
    /// What it and each path below it matches.
    reach: Regex,
    /// Whether it is for what is in a folder, and so for no file of that name.
    inside: bool,
}

impl Denied {
    /// The rule that `text` spells; none for one of another tool, or with a path that the table has no word for: one from
    /// the settings' own folder, or with a `**` right below the home or the root.
    fn of(text: &str, home: &Path) -> Option<Denied> {
        let (tool, path) = Tool::ALL.into_iter().find_map(|tool| {
            let path = text.strip_prefix(&format!("{tool}("))?.strip_suffix(')')?;
            Some((tool, path))
        })?;
        // One `/` starts at the settings' folder, two at the root.
        let path = match path.strip_prefix('/') {
            Some(rest) => rest.starts_with('/').then_some(rest)?,
            None => path,
        };
        let (path, inside) = match path.strip_suffix(FOLDER) {
            Some(folder) => (folder, true),
            None => (path, false),
        };
        let path: LockedPath = path.parse().ok()?;
        Some(Denied {
            tool,
            reach: path.reach(home)?,
            path,
            inside,
        })
    }

    /// Whether it closes `place` in `home`, which stands on the disk as `stands` says.
    fn closes(&self, place: &LockedPath, stands: Option<FileType>, home: &Path) -> bool {
        let file = stands.is_some_and(|stands| !stands.is_dir());
        self.reach.is_match(&place.spelled(home).to_string_lossy())
            && !(self.inside && file && self.path == *place)
    }
}

/// A path of the lock's table without a rule of Claude Code's, or a `Write` rule without its `Edit`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unruled {
    /// A path without its rule.
    Place {
        /// The path.
        place: LockedPath,
        /// The tool whose rule is missing.
        tool: Tool,
        /// Whether a folder stands there; none where nothing does, or this process may not look.
        folder: Option<bool>,
    },
    /// A rule for the tool that writes, and none for the one that edits.
    Idle(LockedPath),
}

impl fmt::Display for Unruled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unruled::Place {
                place,
                tool,
                folder,
            } => {
                // One `/` starts at the settings' folder, two at the root.
                let root = if place.0.starts_with('/') { "/" } else { "" };
                let line = |end: &str| format!("`\"{tool}({root}{place}{end})\"`");
                let lines = match folder {
                    Some(true) => line(FOLDER),
                    Some(false) => line(""),
                    None => format!(
                        "{} for a file or {} for a folder",
                        line(""),
                        line(FOLDER)
                    ),
                };
                let list = match tool {
                    Tool::Read => "places",
                    Tool::Edit | Tool::Write => "kept",
                };
                write!(
                    f,
                    "{place} is in `{list}` of the lock and has no rule of Claude Code's: add {lines} to `permissions.deny`"
                )
            }
            Unruled::Idle(path) => write!(
                f,
                "{path} has a `Write` rule and no `Edit` rule: Claude Code goes by `Edit` for each tool that writes a file"
            ),
        }
    }
}

/// A `Read` rule that no place of the lock is known to cover: it holds Claude Code's own tools alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unplaced {
    /// The path of one that no place covers.
    Open(LockedPath),
    /// One with a path that the lock's table has no word for, as it is spelled.
    Unspelled(String),
}

impl fmt::Display for Unplaced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unplaced::Open(path) => write!(
                f,
                "{path} has a `Read` rule and is in no `places` of the lock: a command reads it. Add it there, unless a program that a command starts needs it"
            ),
            Unplaced::Unspelled(rule) => write!(
                f,
                "`{rule}` has a path that `places` of the lock can't spell, so whether a command reads it is not known: name what it closes by paths from `~/` or `//`, with no `**` right below either"
            ),
        }
    }
}

impl ToolRules {
    /// The rules that deny a path, as far as the lock's table can spell them.
    fn denied(&self, home: &Path) -> impl Iterator<Item = Denied> {
        let rules = self.permissions.deny.iter();
        rules.filter_map(move |text| Denied::of(text, home))
    }

    /// The `Read` rules here that no place of `lock` in `home` covers, and those whose path the lock's table can't spell.
    pub fn unplaced(&self, lock: &Lock, home: &Home) -> BTreeSet<Unplaced> {
        let home = home.path();
        let is_open = |path: &LockedPath| {
            let spelled = path.spelled(home);
            !lock.places.iter().any(|place| place.closes(&spelled, home))
        };
        let rules = self.permissions.deny.iter();
        rules
            .filter(|text| text.starts_with("Read("))
            .filter_map(|text| match Denied::of(text, home) {
                Some(rule) => is_open(&rule.path).then_some(Unplaced::Open(rule.path)),
                None => Some(Unplaced::Unspelled(text.clone())),
            })
            .collect()
    }

    /// The paths of `lock` in `home` that have no rule here: a closed path needs a rule for `Read`, a kept one for `Edit` or `Read`.
    pub fn unruled(&self, lock: &Lock, home: &Home) -> Vec<Unruled> {
        let home = home.path();
        let denied: Vec<Denied> = self.denied(home).collect();
        let stands = |place: &LockedPath| {
            let found = match place.0.contains('*') {
                true => None,
                // This process may not look into each place.
                false => place.spelled(home).metadata().if_there().ok().flatten(),
            };
            found.map(|found| found.file_type())
        };
        let closed = |place: &LockedPath, stands: Option<FileType>, tools: &[Tool]| {
            let mut rules = denied.iter().filter(|rule| tools.contains(&rule.tool));
            rules.any(|rule| rule.closes(place, stands, home))
        };
        let open = |places: &[LockedPath], tool: Tool, tools: &[Tool]| -> Vec<Unruled> {
            let places = places.iter().map(|place| (place, stands(place)));
            let open = places.filter(|(place, stands)| !closed(place, *stands, tools));
            open.map(|(place, stands)| Unruled::Place {
                place: place.clone(),
                tool,
                folder: stands.map(|stands| stands.is_dir()),
            })
            .collect()
        };
        let writers = [Tool::Read, Tool::Edit];
        let idle = denied.iter().filter(|rule| {
            rule.tool == Tool::Write && !closed(&rule.path, stands(&rule.path), &writers)
        });
        let mut left = open(&lock.places, Tool::Read, &[Tool::Read]);
        left.extend(open(&lock.kept, Tool::Edit, &writers));
        left.extend(idle.map(|rule| Unruled::Idle(rule.path.clone())));
        left
    }
}
