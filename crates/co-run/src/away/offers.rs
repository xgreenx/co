//! What the compiler offers to rewrite by itself, as a run on another machine tells it. The run asks for its messages as
//! data; the log gets the text that a reader knows, and what is safe to rewrite becomes a patch.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    AsSeen as _,
    CommandRunner,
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
use crate::{
    entry::What,
    package::Manifest,
};

/// Has cargo tell each message as a line of data.
const AS_DATA: &str = "--message-format=json";
/// Has a crate's finds hide none of a crate that does not need it.
const GOES_ON: &str = "--keep-going";
/// How such a line begins.
const DATA: &str = "{\"reason\":";
/// By this option a command names its package.
const PACKAGE: &str = "--manifest-path";
/// What a package is described in.
const MANIFEST: &str = "Cargo.toml";
/// How many bytes of the lines that offer something are kept: code that is compiled there can print such lines too.
const MOST: usize = 8_000_000;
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
    /// Whether the run was asked for its messages as data. Else such lines are what its owner wants to read.
    asked: bool,
    /// How many bytes the lines had that offered something.
    kept: usize,
    /// In the order they were told, some twice: a file is compiled for its crate and for its tests.
    safe: Vec<Suggestion>,
}

impl Offers {
    /// Those of the run `what`, before it said anything.
    pub fn of(what: &What) -> Offers {
        Offers {
            asked: what.in_turn.is_none() && Offers::asks(&what.command),
            ..Offers::default()
        }
    }

    /// The words of `command` that cargo reads itself.
    fn own(command: &[String]) -> &[String] {
        command
            .split(|word| word == "--")
            .next()
            .unwrap_or_default()
    }

    /// Whether `command` is Clippy's and its owner does not say how its messages come.
    fn asks(command: &[String]) -> bool {
        let own = Offers::own(command);
        own.starts_with(&["cargo", "clippy"].map(str::to_owned))
            && !own.iter().any(|word| word.starts_with("--message-format"))
    }

    /// Has `command` tell what it offers, where it [asks](Offers::asks).
    pub(crate) fn asked_of(command: &mut Vec<String>) {
        if !Offers::asks(command) {
            return;
        }
        let goes_on = Offers::own(command).iter().any(|word| word == GOES_ON);
        let words = [Some(AS_DATA), (!goes_on).then_some(GOES_ON)];
        command.splice(2..2, words.into_iter().flatten().map(str::to_owned));
    }

    /// Those of `remarks`, each the compiler's as data.
    fn told<'r>(remarks: impl IntoIterator<Item = &'r String>) -> Offers {
        let mut offers = Offers::default();
        for remark in remarks {
            match serde_json::from_str(remark) {
                Ok(remark) => _ = offers.collect(&remark),
                Err(why) => tracing::warn!(%why, "co run: a rewrite did not read"),
            }
        }
        offers
    }

    /// The patch that puts what `told` offers into the files of `what`'s commit: the compiler's remarks, by the folder of the
    /// workspace from which they name files. None where it is lost, or where nothing was offered.
    pub fn patch_of(
        told: &BTreeMap<PathBuf, BTreeSet<String>>,
        what: &What,
        runner: &dyn CommandRunner,
    ) -> Option<String> {
        let commit = what.commit.as_ref().filter(|_| !told.is_empty())?;
        let clone = &what.clone;
        let git = Git::of(clone, runner);
        let patches = git.plain_files(commit).and_then(|files| {
            let patches = told.iter().map(|(top, remarks)| {
                Offers::told(remarks).over(&git, &files, top, &BTreeSet::new())
            });
            patches.collect::<Result<Vec<_>, _>>()
        });
        let patches = Offers::kept(patches)?;
        let patch: String = patches.into_iter().flatten().collect();
        (!patch.is_empty()).then_some(patch)
    }

    /// What was made of them; none where it is lost, which costs the run nothing else.
    fn kept<T>(made: Result<T, Stays>) -> Option<T> {
        made.inspect_err(
            |why| tracing::warn!(%why, "co run: what the compiler offers to rewrite is lost"),
        )
        .ok()
    }

    /// The lines that the log gets for `line` of the run's output.
    pub(crate) fn read(&mut self, line: &str) -> Vec<String> {
        let told =
            (self.asked && line.starts_with(DATA)).then(|| serde_json::from_str(line));
        let Some(Ok(Told { message })) = told else {
            return vec![line.shown()];
        };
        let Some(message) = message else {
            return Vec::new();
        };
        if self.kept < MOST && self.collect(&message) {
            self.kept += line.len();
        }
        let text = message.rendered.unwrap_or(message.message);
        text.lines().map(|line| line.shown()).collect()
    }

    /// Keeps what `message` offers that is right as it is. False where that is nothing.
    fn collect(&mut self, message: &Diagnostic) -> bool {
        let every = HashSet::new();
        let safe =
            rustfix::collect_suggestions(message, &every, Filter::MachineApplicableOnly);
        let offers = safe.is_some();
        self.safe.extend(safe);
        offers
    }

    /// The folder of the package that `what` is about, from the top of its repository; none where it lies beyond that.
    fn package(what: &What) -> Option<PathBuf> {
        let command = &what.command;
        let mut words = Offers::own(command).iter();
        let named = words.find_map(|word| match word.strip_prefix(PACKAGE)? {
            "" => Some(None),
            value => value.strip_prefix('=').map(Some),
        });
        let named = match named {
            Some(None) => words.next().map(String::as_str),
            named => named.flatten(),
        };
        let place = match named {
            Some(manifest) => what.folder.join(Path::new(manifest).parent()?),
            None => what.folder.clone(),
        };
        let mut folder = PathBuf::new();
        for part in place.components() {
            match part {
                Component::Normal(name) => folder.push(name),
                Component::CurDir => {}
                Component::ParentDir if folder.pop() => {}
                _ => return None,
            }
        }
        Some(folder)
    }

    /// The top of the workspace of the package in `folder`, from which the compiler names each file: `files` are those of the
    /// commit. None where no package is there.
    fn top<'f>(
        git: &Git<'_>,
        files: &BTreeMap<String, String>,
        folder: &'f Path,
    ) -> Result<Option<&'f Path>, Stays> {
        let packages: Vec<(&Path, &str)> = folder
            .ancestors()
            .filter_map(|folder| {
                let id = files.get(folder.join(MANIFEST).to_str()?)?;
                Some((folder, id.as_str()))
            })
            .collect();
        let Some((nearest, _)) = packages.first() else {
            return Ok(None);
        };
        let texts = git.held(packages.iter().map(|(_, id)| *id))?;
        let mut all = packages.iter().zip(texts);
        let root = all.find(|((top, _), text)| {
            let text = String::from_utf8_lossy(text);
            let below = nearest.strip_prefix(top).unwrap_or(nearest);
            Manifest::read(&text).is_some_and(|own| own.holds(below))
        });
        Ok(Some(root.map_or(*nearest, |((top, _), _)| *top)))
    }

    /// The patch for `what`, which failed, over the files of `commit`; `differs` names those that the run read otherwise. None
    /// where it is lost, which costs the run nothing else.
    pub(crate) fn patch_if_kept(
        &self,
        git: &Git<'_>,
        (commit, differs): (&Sha, &Result<BTreeSet<String>, Stays>),
        what: &What,
    ) -> Option<String> {
        let patch = differs
            .as_ref()
            .map_err(Stays::clone)
            .and_then(|differs| self.patch(git, (commit, differs), what));
        Offers::kept(patch).flatten()
    }

    /// The patch that puts them into the files of `commit`, for which `what` ran; none where nothing was offered.
    fn patch(
        &self,
        git: &Git<'_>,
        (commit, differs): (&Sha, &BTreeSet<String>),
        what: &What,
    ) -> Result<Option<String>, Stays> {
        if self.safe.is_empty() {
            return Ok(None);
        }
        let files = git.plain_files(commit)?;
        let Some(folder) = Offers::package(what) else {
            return Ok(None);
        };
        match Offers::top(git, &files, &folder)? {
            Some(top) => self.over(git, &files, top, differs),
            None => Ok(None),
        }
    }

    /// The patch that puts them into `files`, those of a commit, of the workspace at `top`; none where that changes nothing.
    /// One that lies over another stays out, the same one told again too. So does one in a file that `differs` names: the
    /// compiler read another text of it, where other bytes stand at its places and other code uses its names.
    fn over(
        &self,
        git: &Git<'_>,
        files: &BTreeMap<String, String>,
        top: &Path,
        differs: &BTreeSet<String>,
    ) -> Result<Option<String>, Stays> {
        let mut offered: BTreeMap<&str, Vec<&Suggestion>> = BTreeMap::new();
        for one in &self.safe {
            let Some(name) = Offers::file(one) else {
                continue;
            };
            let path = top.join(name);
            let held = path.to_str().and_then(|path| files.get_key_value(path));
            if let Some((path, _)) = held.filter(|(path, _)| !differs.contains(*path)) {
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

    /// The one Rust file that `offered` rewrites, by its path from the top of its workspace.
    fn file(offered: &Suggestion) -> Option<&str> {
        let mut names = offered
            .solutions
            .iter()
            .flat_map(|solution| &solution.replacements)
            .map(|replacement| replacement.snippet.file_name.as_str());
        let name = names.next()?;
        let ending = Path::new(name).extension();
        let is_plain = ending.is_some_and(|ending| ending == "rs")
            && !name.contains(char::is_whitespace);
        (is_plain && names.all(|other| other == name)).then_some(name)
    }
}
