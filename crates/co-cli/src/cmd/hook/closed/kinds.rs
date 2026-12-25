//! What kinds of files a closed folder holds, by the endings of their names, and which kinds alone a search reads.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use co_usage::shell::Ran;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::braced;

/// The searchers whose options [`kept_to`] reads.
const READ: [&str; 2] = ["egrep", "grep"];
/// Their short options that take no value and change nothing about which files are read.
const PLAIN: &str = "EFGHILPRachilnoqrsvwx";
/// Their short options that take a number.
const COUNTS: &str = "ABCm";
/// The same among the long ones.
const PLAIN_LONG: [&str; 12] = [
    "--color",
    "--count",
    "--extended-regexp",
    "--files-with-matches",
    "--fixed-strings",
    "--ignore-case",
    "--line-number",
    "--no-filename",
    "--no-messages",
    "--only-matching",
    "--recursive",
    "--word-regexp",
];

/// The most folders of one closed place whose files are told: a search looks at each of them again.
const MOST: usize = 200;

/// The endings of all files in a folder and below it.
#[derive(Serialize, Deserialize)]
pub(crate) struct Kinds {
    /// The folder and each one below it, by its way from there, with when a name in it changed last.
    folders: BTreeMap<PathBuf, Timestamp>,
    /// In small letters; a name without a dot adds none.
    endings: BTreeSet<String>,
}

impl Kinds {
    /// Those of `folder`; none where a link stands in it, where one of its folders doesn't read, or past [`MOST`].
    pub(crate) fn of(folder: &Path) -> Option<Kinds> {
        let (mut folders, mut endings) = (BTreeMap::new(), BTreeSet::new());
        let mut left = vec![PathBuf::new()];
        while let Some(within) = left.pop() {
            // Asked for first: what comes while the names are read makes it another folder.
            let changed = changed(&folder.join(&within))?;
            for file in fs::read_dir(folder.join(&within)).ok()? {
                let file = file.ok()?;
                let kind = file.file_type().ok()?;
                if kind.is_dir() {
                    left.push(within.join(file.file_name()));
                } else if !kind.is_file() {
                    return None;
                } else if let Some((_, ending)) = file.file_name().to_str()?.rsplit_once('.') {
                    endings.insert(ending.to_lowercase());
                }
            }
            folders.insert(within, changed);
            if folders.len() + left.len() > MOST {
                return None;
            }
        }
        Some(Kinds { folders, endings })
    }

    /// Whether `folder`, whose kinds these are, surely holds no file with one of `endings`.
    pub(crate) fn lack(&self, folder: &Path, endings: &[String]) -> bool {
        let mut folders = self.folders.iter();
        !endings.iter().any(|ending| self.endings.contains(ending))
            && folders.all(|(within, then)| changed(&folder.join(within)) == Some(*then))
    }
}

/// When a name in `folder` changed last, which nobody can set back; none where no folder stands there.
fn changed(folder: &Path) -> Option<Timestamp> {
    let stands = fs::symlink_metadata(folder).ok().filter(fs::Metadata::is_dir)?;
    Timestamp::new(stands.ctime(), i32::try_from(stands.ctime_nsec()).ok()?).ok()
}

/// The endings, in small letters, that each file has which `ran` reads: those of its `--include`s, where each is
/// written as `*.ending` and no other option may add a file. None for any other search.
pub(crate) fn kept_to(ran: &Ran) -> Option<Vec<String>> {
    if !READ.contains(&ran.program.as_str()) || !ran.set.is_empty() {
        return None;
    }
    let mut endings = Vec::new();
    let mut args = ran.args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        // A variable may hold an option.
        if arg.starts_with(['$', '`']) {
            return None;
        }
        if arg.starts_with("--") {
            let (option, value) = arg
                .split_once('=')
                .map_or((arg, None), |(name, value)| (name, Some(value)));
            match option {
                "--include" => {
                    for pattern in braced(value.or_else(|| args.next())?) {
                        endings.push(ending(&pattern)?);
                    }
                }
                "--exclude-dir" | "--regexp" => _ = value.or_else(|| args.next())?,
                _ if PLAIN_LONG.contains(&option) => {}
                _ => return None,
            }
            continue;
        }
        let Some(letters) = arg.strip_prefix('-') else {
            continue;
        };
        let options = letters.trim_start_matches(|c: char| PLAIN.contains(c) || c.is_ascii_digit());
        let mut valued = options.chars();
        let Some(letter) = valued.next() else {
            continue;
        };
        let value = match valued.as_str() {
            "" => args.next()?,
            value => value,
        };
        let is_count = COUNTS.contains(letter) && value.bytes().all(|byte| byte.is_ascii_digit());
        if letter != 'e' && !is_count {
            return None;
        }
    }
    (!endings.is_empty()).then_some(endings)
}

/// The ending that `pattern` keeps to; none where it is more than a star, a dot and an ending.
fn ending(pattern: &str) -> Option<String> {
    let ending = pattern.strip_prefix("*.")?;
    let plain = !ending.is_empty() && ending.bytes().all(|byte| byte.is_ascii_alphanumeric());
    plain.then(|| ending.to_lowercase())
}
