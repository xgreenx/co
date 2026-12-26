//! What a repository says about its free functions: which of its types are plain data, and which functions stood before
//! the rule.

use crate::free::{Free, NotRust};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// A repository's own list, `free-functions.toml` in its root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standing {
    /// Its types that hold plain data, such as an id: a function may take one first.
    #[serde(default)]
    pub plain: Vec<String>,
    /// The functions that stood before the rule, by file. One stands once for each time it is named.
    #[serde(default)]
    pub standing: BTreeMap<String, Vec<String>>,
}

/// What a repository's files say beside its list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Judged {
    /// The functions that the list doesn't name, each with its file.
    pub new: Vec<(String, Free)>,
    /// The functions that a comment lets stay free, each with its file.
    pub stays: Vec<(String, Free)>,
    /// The functions that the list names and no file holds any more, each with its file.
    pub gone: Vec<(String, String)>,
}

/// A file of the repository that does not read as Rust.
#[derive(Debug, thiserror::Error)]
#[error("{file}, {source}")]
pub struct Unread {
    file: String,
    source: NotRust,
}

impl Standing {
    /// The free functions of `files` that belong on a type, by file; none for a type that the repository calls plain.
    fn found<'f>(
        &self,
        files: impl IntoIterator<Item = (&'f str, &'f str)>,
    ) -> Result<BTreeMap<&'f str, Vec<Free>>, Unread> {
        let read = files.into_iter().map(|(file, text)| {
            let mut free = Free::of(text).map_err(|source| Unread {
                file: file.to_owned(),
                source,
            })?;
            free.retain(|free| !self.plain.contains(&free.on));
            Ok((file, free))
        });
        read.collect()
    }

    /// What `files`, each with its text, say beside the list.
    pub fn judge<'f>(&self, files: impl IntoIterator<Item = (&'f str, &'f str)>) -> Result<Judged, Unread> {
        let mut left = self.standing.clone();
        let mut judged = Judged::default();
        for (file, free) in self.found(files)? {
            for free in free {
                if free.stays.is_some() {
                    judged.stays.push((file.to_owned(), free));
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
        judged.gone = gone.collect();
        Ok(judged)
    }

    /// The list with every function that `files` hold now, and the same plain types.
    pub fn taken_anew<'f>(&self, files: impl IntoIterator<Item = (&'f str, &'f str)>) -> Result<Standing, Unread> {
        let mut found = self.found(files)?;
        found
            .values_mut()
            .for_each(|free| free.retain(|free| free.stays.is_none()));
        let found = found.into_iter().filter(|(_, free)| !free.is_empty());
        Ok(Standing {
            plain: self.plain.clone(),
            standing: found
                .map(|(file, free)| (file.to_owned(), free.into_iter().map(|free| free.name).collect()))
                .collect(),
        })
    }
}

impl fmt::Display for Judged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (file, free) in &self.new {
            writeln!(
                f,
                "{file}:{free}: make it a method, or a trait's where the type is another crate's; or write `// stays free: <why>` above it"
            )?;
        }
        for (file, free) in &self.stays {
            writeln!(f, "{file}:{free}")?;
        }
        for (file, name) in &self.gone {
            writeln!(f, "{file}: fn {name} is free no more: take it out of the list")?;
        }
        Ok(())
    }
}
