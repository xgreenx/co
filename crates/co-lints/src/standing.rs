//! The functions of a repository that stood before the rule, beside those that its files hold.

use crate::free::{Free, NotRust};
use co_core::Refuses;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A repository's own list, `free-functions.toml` in its root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standing {
    /// The functions that stood before the rule, by file. One stands once for each time it is named.
    #[serde(default)]
    pub standing: BTreeMap<String, Vec<String>>,
}

/// What a repository's files say beside its list.
#[derive(Debug, Default)]
pub struct Judged {
    /// The functions that the list doesn't name, each with its file.
    pub new: Vec<(String, Free)>,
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

    /// What `files`, each with its text, say beside the list.
    pub fn judge<'f>(&self, files: impl IntoIterator<Item = (&'f str, &'f str)>) -> Judged {
        let mut left = self.standing.clone();
        let mut judged = Judged::default();
        for (file, text) in files {
            let free = match Free::of(text) {
                Ok(free) => free,
                Err(source) => {
                    left.remove(file);
                    judged.unread.push(Unread {
                        file: file.to_owned(),
                        source,
                    });
                    continue;
                }
            };
            for free in free {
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
        judged.gone = gone.collect();
        judged
    }

    /// The list without the functions that are gone from `files`; one that names none yet takes all that they hold.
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
            if let Some(names) = anew.standing.get_mut(&file)
                && let Some(at) = names.iter().position(|one| *one == name)
            {
                names.remove(at);
            }
        }
        anew.standing.retain(|_, names| !names.is_empty());
        Ok(anew)
    }
}

/// What to do with a function that belongs on a type.
const MEND: &str = "make it a method, or a trait's where the type is another crate's";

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
        let Judged { new, gone, unread } = self.judged;
        for Unread { file, source } in unread {
            self.show(f, file, source.line, &format!("it does not read: {source}"))?;
        }
        for (file, free) in new {
            self.show(f, file, free.line, &format!("{free}: {MEND}"))?;
        }
        for (file, name) in gone {
            let says = format!("fn {name} is free no more: take it out of {}", Standing::FILE);
            self.show(f, file, 1, &says)?;
        }
        Ok(())
    }
}

impl fmt::Display for Judged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for unread in &self.unread {
            writeln!(f, "{unread}")?;
        }
        for (file, free) in &self.new {
            writeln!(f, "{file}:{}: {free}: {MEND}", free.line)?;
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
