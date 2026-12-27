//! The files that `gh release create` and `upload` send, as gh takes them from the words of the call.

use std::{
    fs::{
        self,
        File,
    },
    io::Read,
    path::Path,
    sync::LazyLock,
};

use regex::Regex;

use super::{
    GhCall,
    Shim,
};
use crate::python::Pattern;

/// How much of a file is read to tell a program or an archive, which holds a zero byte there.
const START: u64 = 8192;

/// The characters that make a word a pattern of files for gh.
const WILD: [char; 4] = ['*', '?', '[', '\\'];

/// One piece of such a pattern: a set of characters, an escaped one, or any other.
static PIECE: LazyLock<Regex> =
    LazyLock::new(|| Pattern::new(r"(?s)\[\^?(?:\\.|[^\\\]])+\]|\\.|.").plain(false));

/// A file of a release: `file` or `file#label`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Upload(String);

/// What a word of a release holds as a file.
pub(crate) enum Content {
    /// The word names no file.
    NoFile,
    /// A text.
    Text(String),
    /// Anything else, which no search reads.
    NoText,
}

impl Upload {
    /// Whether `call` sends files.
    pub(crate) fn in_call(call: GhCall<'_>) -> bool {
        call.command() == Some("release")
            && matches!(call.verb(), Some("create" | "new" | "upload"))
    }

    /// The words of `call` that may be files, a tag and a flag's value among them, each pattern as the files it
    /// matches; none for a call that sends no file.
    pub(crate) fn all(call: GhCall<'_>, cwd: &Path) -> Vec<Upload> {
        if !Upload::in_call(call) {
            return Vec::new();
        }
        let args = call.args();
        // Behind a bare `--` a word with a dash is a file too.
        let (flagged, files) = args.split_at(
            args.iter()
                .position(|arg| arg == "--")
                .unwrap_or(args.len()),
        );
        let words = flagged
            .iter()
            .filter(|arg| !arg.starts_with('-'))
            .chain(files.iter().skip(1));
        words.flat_map(|word| Upload::of(word, cwd)).collect()
    }

    /// The files `word` matches, or the word itself: gh reads no pattern in a word with a label.
    fn of(word: &str, cwd: &Path) -> Vec<Upload> {
        let mut found = Vec::new();
        if word.contains(WILD) && !word.contains('#') {
            found.push(String::new());
            for (at, part) in word.split('/').enumerate() {
                if at > 0 {
                    found.iter_mut().for_each(|path| path.push('/'));
                }
                found = found
                    .iter()
                    .flat_map(|path| Upload::matches(path, part, cwd))
                    .collect();
            }
            found.retain(|path| cwd.join(path).exists());
        }
        if found.is_empty() {
            found.push(word.to_owned());
        }
        found.into_iter().map(Upload).collect()
    }

    /// The paths that `part` gives in the folder `path`. A set of characters counts as any one, which reads a file too
    /// many at worst.
    fn matches(path: &str, part: &str, cwd: &Path) -> Vec<String> {
        if !part.contains(WILD) {
            return vec![format!("{path}{part}")];
        }
        let pieces = PIECE.find_iter(part).map(|piece| match piece.as_str() {
            "*" => ".*".to_owned(),
            "?" => ".".to_owned(),
            set if set.len() > 1 && set.starts_with('[') => ".".to_owned(),
            escaped if escaped.len() > 1 && escaped.starts_with('\\') => {
                regex::escape(&escaped[1..])
            }
            other => regex::escape(other),
        });
        let Ok(names) = Regex::new(&format!("(?s)^{}$", pieces.collect::<String>()))
        else {
            return Vec::new();
        };
        let folder = if path.is_empty() {
            cwd.to_owned()
        } else {
            cwd.join(path)
        };
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let files = entries.filter_map(|entry| entry.file_name().into_string().ok());
        files
            .filter(|name| names.is_match(name))
            .map(|name| format!("{path}{name}"))
            .collect()
    }

    /// The file's path. A `#` in the first place is a part of it.
    fn file(&self) -> &str {
        match self.0.find('#') {
            Some(at) if at > 0 => &self.0[..at],
            _ => &self.0,
        }
    }

    /// The word whole.
    pub(crate) fn word(&self) -> &str {
        &self.0
    }

    /// What strangers read of it beside its content: the file's name, and the label after it.
    pub(crate) fn name(&self) -> &str {
        let path = self.file().rfind('/').map_or(0, |slash| slash + 1);
        &self.0[path..]
    }

    /// What it holds.
    pub(crate) fn content(&self, shim: &Shim<'_>) -> Content {
        let Some(path) = shim.regular(self.file()) else {
            let other = fs::metadata(Path::new(shim.cwd).join(self.file()));
            return if other.is_ok_and(|other| !other.is_dir()) {
                Content::NoText
            } else {
                Content::NoFile
            };
        };
        let mut start = Vec::new();
        let read =
            File::open(&path).and_then(|file| file.take(START).read_to_end(&mut start));
        if read.is_ok() && start.contains(&0) {
            return Content::NoText;
        }
        match fs::read_to_string(path) {
            Ok(text) => Content::Text(text),
            Err(_) => Content::NoText,
        }
    }
}
