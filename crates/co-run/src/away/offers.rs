//! What the compiler offers to rewrite by itself, as a run on another machine tells it. The run asks for its messages as
//! data; the log gets the text that a reader knows, and what is safe to rewrite becomes a patch.

use std::{
    collections::{
        BTreeMap,
        HashSet,
    },
    path::{
        Component,
        Path,
    },
};

use co_core::{
    AsSeen as _,
    Sha,
};
use rustfix::{
    CodeFix,
    Filter,
    Suggestion,
    diagnostics::Diagnostic,
};
use serde::Deserialize;
use similar::TextDiff;

use super::{
    Stays,
    git::Git,
};

/// Has cargo tell each message as a line of data.
const AS_DATA: &str = "--message-format=json";
/// Has a crate's finds hide none of a crate that does not need it.
const GOES_ON: &str = "--keep-going";
/// How such a line begins.
const DATA: &str = "{\"reason\":";
/// The first word of the line with which each file of a patch begins. Every other line of one begins with ` `, `+`, `-`,
/// `@` or `\`.
pub(crate) const FILE: &str = "diff --git ";

/// A line of data; one without a message tells of a file that was built.
#[derive(Deserialize)]
struct Told {
    message: Option<Diagnostic>,
}

/// The rewrites that a run's compiler calls right as they are.
#[derive(Debug, Default)]
pub struct Offers {
    /// In the order they were told, each once: a file is compiled for its crate and for its tests.
    safe: Vec<Suggestion>,
    known: HashSet<Suggestion>,
}

impl Offers {
    /// Has `command` tell what it offers, where it is Clippy's and its owner does not read its messages.
    pub(crate) fn asked_of(command: &mut Vec<String>) {
        let own = command.iter().take_while(|word| *word != "--").count();
        let Some(own) = command.get(..own) else {
            return;
        };
        if !own.starts_with(&["cargo", "clippy"].map(str::to_owned))
            || own.iter().any(|word| word.starts_with("--message-format"))
        {
            return;
        }
        let goes_on = own.iter().any(|word| word == GOES_ON);
        let words = [Some(AS_DATA), (!goes_on).then_some(GOES_ON)];
        command.splice(2..2, words.into_iter().flatten().map(str::to_owned));
    }

    /// The lines that the log gets for `line` of the run's output.
    pub(crate) fn read(&mut self, line: &str) -> Vec<String> {
        let told = line.starts_with(DATA).then(|| serde_json::from_str(line));
        let Some(Ok(Told { message })) = told else {
            return vec![line.shown()];
        };
        let Some(message) = message else {
            return Vec::new();
        };
        let mut offered = Vec::new();
        Offers::collect(&message, &mut offered);
        for one in offered {
            if self.known.insert(one.clone()) {
                self.safe.push(one);
            }
        }
        let text = message.rendered.unwrap_or(message.message);
        text.lines().map(|line| line.shown()).collect()
    }

    /// What `message` offers that is right as it is.
    fn collect(message: &Diagnostic, offered: &mut Vec<Suggestion>) {
        let every = HashSet::new();
        let one =
            rustfix::collect_suggestions(message, &every, Filter::MachineApplicableOnly);
        offered.extend(one);
    }

    /// The patch that puts them into the files of `commit`, for a run in `folder` of the repository; none where nothing
    /// was offered. One that lies over another stays out.
    pub(crate) fn patch(
        &self,
        git: &Git<'_>,
        commit: &Sha,
        folder: &Path,
    ) -> Result<Option<String>, Stays> {
        if self.safe.is_empty() {
            return Ok(None);
        }
        let files = git.files(commit)?;
        let mut offered: BTreeMap<&str, Vec<&Suggestion>> = BTreeMap::new();
        for one in &self.safe {
            let Some(name) = Offers::file(one) else {
                continue;
            };
            // The compiler names a file from the top of its workspace, which is the run's folder or one above.
            let held = folder.ancestors().find_map(|top| {
                let path = top.join(name);
                files.get_key_value(path.to_str()?)
            });
            if let Some((path, _)) = held {
                offered.entry(path).or_default().push(one);
            }
        }
        let texts = git.held(offered.keys().map(|path| files[*path].as_str()))?;
        let mut patch = String::new();
        for ((path, offered), text) in offered.into_iter().zip(texts) {
            let Ok(text) = String::from_utf8(text) else {
                continue;
            };
            let mut mended = CodeFix::new(&text);
            for one in offered {
                if let Err(error) = mended.apply(one) {
                    tracing::debug!(path, %error, "co run: an offer of the compiler stays out");
                }
            }
            let Ok(mended) = mended.finish() else {
                continue;
            };
            if mended != text {
                let difference = TextDiff::from_lines(&text, &mended);
                let mut difference = difference.unified_diff();
                let difference =
                    difference.header(&format!("a/{path}"), &format!("b/{path}"));
                patch.push_str(&format!("{FILE}a/{path} b/{path}\n{difference}"));
            }
        }
        Ok((!patch.is_empty()).then_some(patch))
    }

    /// The one Rust file that `offered` rewrites, by a plain path below its workspace.
    fn file(offered: &Suggestion) -> Option<&str> {
        let mut names = offered
            .solutions
            .iter()
            .flat_map(|solution| &solution.replacements)
            .map(|replacement| replacement.snippet.file_name.as_str());
        let name = names.next()?;
        let path = Path::new(name);
        let is_plain = path.extension().is_some_and(|ending| ending == "rs")
            && !name.contains(char::is_whitespace)
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
        (is_plain && names.all(|other| other == name)).then_some(name)
    }
}
