//! What a repository says about its free functions: which of its types are plain data, which functions stay free and why,
//! and which stood before the rule.

use crate::free::{Free, NotRust};
use co_core::Refuses;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

/// A repository's own list, `free-functions.toml` in its root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standing {
    /// Its types that hold plain data, such as an id: a function may take one first.
    #[serde(default)]
    pub plain: Vec<String>,
    /// The functions that stay free, each with its reason. One entry stands for one function.
    #[serde(default)]
    pub stays: Vec<Stays>,
    /// The functions that stood before the rule, by file. One stands once for each time it is named.
    #[serde(default)]
    pub standing: BTreeMap<String, Vec<String>>,
}

/// A function that stays free though it takes an object first: `<file>: <function>: <why>` in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Stays {
    file: String,
    name: String,
    why: String,
}

/// An entry of `stays` that does not read.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} in `stays` is not `<file>: <function>: <why>` with a reason of its own")]
pub struct NoReason(String);

impl Stays {
    /// What stands in the place of a reason that nobody wrote yet.
    const UNSAID: &str = "<why>";

    fn shown(&self, f: &mut fmt::Formatter<'_>, line: usize) -> fmt::Result {
        let Stays { file, name, why } = self;
        writeln!(f, "{file}:{line}: fn {name} stays free: {why}")
    }
}

impl FromStr for Stays {
    type Err = NoReason;

    fn from_str(text: &str) -> Result<Stays, NoReason> {
        let parts: Vec<&str> = text.splitn(3, ": ").map(str::trim).collect();
        match parts.as_slice() {
            [file, name, why] if !why.is_empty() && !why.contains(Stays::UNSAID) => Ok(Stays {
                file: (*file).to_owned(),
                name: (*name).to_owned(),
                why: (*why).to_owned(),
            }),
            _ => Err(NoReason(text.to_owned())),
        }
    }
}

impl TryFrom<String> for Stays {
    type Error = NoReason;

    fn try_from(text: String) -> Result<Stays, NoReason> {
        text.parse()
    }
}

impl fmt::Display for Stays {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.file, self.name, self.why)
    }
}

impl From<Stays> for String {
    fn from(stays: Stays) -> String {
        stays.to_string()
    }
}

/// What a repository's files say beside its list.
#[derive(Debug, Default)]
pub struct Judged {
    /// The functions that the list doesn't name, each with its file.
    pub new: Vec<(String, Free)>,
    /// The functions that the list lets stay free, each with its line.
    pub stays: Vec<(usize, Stays)>,
    /// The functions that the list names and no file holds any more, each with its file.
    pub gone: Vec<(String, String)>,
    /// The files that do not read as Rust; nothing is said of their functions.
    pub unread: Vec<Unread>,
}

/// A file of the repository that does not read as Rust.
#[derive(Debug, thiserror::Error)]
#[error("{file}, {source}")]
pub struct Unread {
    file: String,
    source: NotRust,
}

impl Refuses for Unread {}

impl Standing {
    /// The list's file, in the root of its repository.
    pub const FILE: &str = "free-functions.toml";

    /// The free functions of `text` that belong on a type, in `file`; none for a type that the repository calls plain.
    fn found(&self, file: &str, text: &str) -> Result<Vec<Free>, Unread> {
        let mut free = Free::of(text).map_err(|source| Unread {
            file: file.to_owned(),
            source,
        })?;
        free.retain(|free| !self.plain.contains(&free.on));
        Ok(free)
    }

    /// What `files`, each with its text, say beside the list.
    pub fn judge<'f>(&self, files: impl IntoIterator<Item = (&'f str, &'f str)>) -> Judged {
        let mut left = self.standing.clone();
        let mut stays = self.stays.clone();
        let mut judged = Judged::default();
        for (file, text) in files {
            let free = match self.found(file, text) {
                Ok(free) => free,
                Err(unread) => {
                    left.remove(file);
                    stays.retain(|stays| stays.file != file);
                    judged.unread.push(unread);
                    continue;
                }
            };
            for free in free {
                let named = |stays: &Stays| stays.file == file && stays.name == free.name;
                if let Some(at) = stays.iter().position(named) {
                    judged.stays.push((free.line, stays.remove(at)));
                    continue;
                }
                let names = left.get_mut(file);
                let at = names
                    .as_ref()
                    .and_then(|names| names.iter().position(|name| *name == free.name));
                match names.zip(at) {
                    Some((names, at)) => drop(names.remove(at)),
                    None => judged.new.push((file.to_owned(), free)),
                }
            }
        }
        let gone = left
            .into_iter()
            .flat_map(|(file, names)| names.into_iter().map(move |name| (file.clone(), name)));
        let unfound = stays.into_iter().map(|Stays { file, name, .. }| (file, name));
        judged.gone = gone.chain(unfound).collect();
        judged
    }

    /// The list without the functions that are gone from `files`. One that names none yet takes all that `files` hold; to
    /// any other a function comes by hand, with its reason.
    pub fn taken_anew<'f>(&self, files: impl IntoIterator<Item = (&'f str, &'f str)>) -> Result<Standing, Unread> {
        let Judged { new, gone, unread, .. } = self.judge(files);
        if let Some(unread) = unread.into_iter().next() {
            return Err(unread);
        }
        let mut anew = self.clone();
        if self.standing.is_empty() {
            for (file, free) in new {
                anew.standing.entry(file).or_default().push(free.name);
            }
        }
        for (file, name) in gone {
            let names = anew.standing.get_mut(&file);
            let stood = names.and_then(|names| names.iter().position(|one| *one == name).map(|at| names.remove(at)));
            if stood.is_none()
                && let Some(at) = anew.stays.iter().position(|one| one.file == file && one.name == name)
            {
                anew.stays.remove(at);
            }
        }
        anew.standing.retain(|_, names| !names.is_empty());
        Ok(anew)
    }
}

/// What to do with `free` of `file`: the way that the rule asks for, and the very line for one that it is wrong about.
struct Mend<'j> {
    file: &'j str,
    free: &'j Free,
}

impl fmt::Display for Mend<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Mend { file, free } = self;
        write!(
            f,
            "{free}: make it a method, or a trait's where the type is another crate's. Where that is wrong, put `\"{file}: {}: \
             {}\",` into `stays = [ ]` at the top of {}, with your reason in place of {}",
            free.name,
            Stays::UNSAID,
            Standing::FILE,
            Stays::UNSAID,
        )
    }
}

impl Judged {
    /// Whether the files say what the list says.
    pub fn passes(&self) -> bool {
        self.new.is_empty() && self.gone.is_empty() && self.unread.is_empty()
    }

    /// The same as GitHub shows it: a warning at the line of each thing to mend, but only a line of the log in a file
    /// that is not among `changed`, where a pull request names those it changes.
    pub fn on_github<'j>(&'j self, changed: Option<&'j BTreeSet<String>>) -> OnGitHub<'j> {
        OnGitHub {
            judged: self,
            changed,
            shown: "warning",
        }
    }

    /// The same where it is refused: an error at the line of each thing to mend, in whichever file.
    pub fn refused_on_github(&self) -> OnGitHub<'_> {
        OnGitHub {
            judged: self,
            changed: None,
            shown: "error",
        }
    }
}

/// What GitHub reads in a job's output.
pub struct OnGitHub<'j> {
    judged: &'j Judged,
    /// The files a pull request changes; none where every file counts.
    changed: Option<&'j BTreeSet<String>>,
    /// As what GitHub shows a thing to mend.
    shown: &'static str,
}

impl OnGitHub<'_> {
    /// `text` on the one line that a warning has.
    fn text(text: &str) -> String {
        text.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A")
    }

    /// `text` in a field of a warning, whose signs of its own GitHub reads otherwise.
    fn field(text: &str) -> String {
        OnGitHub::text(text).replace(':', "%3A").replace(',', "%2C")
    }

    fn show(&self, f: &mut fmt::Formatter<'_>, file: &str, line: usize, says: &str) -> fmt::Result {
        if self.changed.is_some_and(|changed| !changed.contains(file)) {
            return writeln!(f, "{file}:{line}: {says}");
        }
        let (file, says) = (OnGitHub::field(file), OnGitHub::text(says));
        writeln!(f, "::{} file={file},line={line}::{says}", self.shown)
    }
}

impl fmt::Display for OnGitHub<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Judged {
            new,
            stays,
            gone,
            unread,
        } = self.judged;
        for Unread { file, source } in unread {
            self.show(f, file, source.line, &format!("it does not read: {source}"))?;
        }
        for (file, free) in new {
            self.show(f, file, free.line, &Mend { file, free }.to_string())?;
        }
        for (file, name) in gone {
            let says = format!("fn {name} is free no more: take it out of {}", Standing::FILE);
            self.show(f, file, 1, &says)?;
        }
        stays.iter().try_for_each(|(line, stays)| stays.shown(f, *line))
    }
}

impl fmt::Display for Judged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for unread in &self.unread {
            writeln!(f, "{unread}")?;
        }
        for (file, free) in &self.new {
            writeln!(f, "{file}:{}: {}", free.line, Mend { file, free })?;
        }
        for (line, stays) in &self.stays {
            stays.shown(f, *line)?;
        }
        for (file, name) in &self.gone {
            writeln!(
                f,
                "{file}: fn {name} is free no more: take it out of {}",
                Standing::FILE
            )?;
        }
        Ok(())
    }
}
