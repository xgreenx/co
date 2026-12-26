//! Files read in a process of their own: a text that nests deep enough ends the process that parses it, and nothing in
//! that process can stop this.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io::{
        self,
        Read,
        Write,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Globs,
    RunError,
    System,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    change::{
        Added,
        Edited,
    },
    find::{
        Found,
        LintName,
    },
    free::Free,
    lints::{
        FREE_FUNCTION,
        Lint,
        OverTree,
    },
    tree::Tree,
};

/// A file's path, and its text before and after a change.
type Texts = (String, Option<String>, Option<String>);

/// How a Rust file's name ends.
const RUST: &str = ".rs";
/// How long one process may read.
const READ: Duration = Duration::from_secs(30);

/// What one file says on the two sides of a change; a side without the file has no functions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sides {
    /// The free functions before; none where that text does not read.
    pub(crate) before: Option<Vec<Free>>,
    /// Those after, or why that text does not read.
    pub(crate) after: Result<Vec<Free>, String>,
    /// What the lints that read one file at a time find in it.
    #[serde(default)]
    pub(crate) found: Vec<Found>,
    /// Why one of them can't read it.
    #[serde(default)]
    pub(crate) unread: Option<String>,
}

/// What such a process is handed.
#[derive(Debug, Serialize, Deserialize)]
pub struct Handed {
    /// The lints that run.
    pub lints: BTreeSet<LintName>,
    /// Each file that the change touches.
    pub files: Vec<Texts>,
    /// The repository at the head, each file's text by its path, for the lints that compare the change with it; none for
    /// those that read each file by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<BTreeMap<String, String>>,
    /// The patterns of the files where the repository's programs start; none where nobody named them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<String>>,
}

/// Why nothing was read of a change.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The process did not start, or ended with an error of its own.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The files were not handed over, or a line of the answer does not read.
    #[error("the reader of Rust files: {0}")]
    Json(#[from] serde_json::Error),
    /// It ended well and told of fewer files than it was given.
    #[error("the reader of Rust files told of {told} of {given} files")]
    Short {
        /// How many it told of.
        told: usize,
        /// How many it was given.
        given: usize,
    },
}

/// A process that answers its standard input with [`Sides::answer`].
pub trait Answers: Send + Sync {
    /// Starts it on `files` and waits for its end.
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError>;
}

/// The program of such a process, and its words.
#[derive(Clone, Debug)]
pub struct Program(pub Vec<String>);

impl Answers for Program {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        System::default().run(&Command::new(self.0.iter().cloned(), READ).input(files))
    }
}

/// Reads files by such processes.
#[derive(Clone)]
pub struct Reader(pub Arc<dyn Answers>);

impl Sides {
    /// Reads what is [`Handed`] on `input`, and writes the [`Sides`] of each on a line of
    /// `output` before it reads the next: whoever waits knows at which file it ended. Beside a repository it writes the
    /// [`Found`] places on one line.
    pub fn answer(input: impl Read, mut output: impl Write) -> io::Result<()> {
        let Handed {
            lints,
            files,
            tree,
            entries,
        } = serde_json::from_reader(input)?;
        if let Some(tree) = tree {
            let entries = entries
                .map(Globs::new)
                .transpose()
                .map_err(io::Error::other)?;
            let changed: Vec<Edited<'_>> = files.iter().map(Edited::of).collect();
            let tree = Tree {
                changed: &changed,
                files: &tree,
                entries: entries.as_ref(),
            };
            let finds = lints.iter().flat_map(|lint| Lint::in_tree(lint, &tree));
            let finds: Vec<Found> = finds.collect();
            serde_json::to_writer(&mut output, &finds)?;
            return output.flush();
        }
        let on = |lint: &&Lint| lints.contains(lint.name);
        let functions = lints.contains(FREE_FUNCTION);
        for texts in &files {
            let edited = Edited::of(texts);
            let free = |text: Option<&str>| {
                text.filter(|_| functions && edited.path.ends_with(RUST))
                    .map_or_else(|| Ok(Vec::new()), Free::of)
            };
            let (found, unread) = Lint::in_file(Lint::ALL.iter().filter(on), &edited);
            let sides = Sides {
                before: free(edited.before).ok(),
                after: free(edited.after).map_err(|error| error.to_string()),
                found,
                unread,
            };
            serde_json::to_writer(&mut output, &sides)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
        Ok(())
    }
}

impl Edited<'_> {
    fn of((path, before, after): &Texts) -> Edited<'_> {
        Edited {
            path,
            before: before.as_deref(),
            after: after.as_deref(),
        }
    }

    fn texts(&self) -> Texts {
        let owned = |text: Option<&str>| text.map(str::to_owned);
        (self.path.to_owned(), owned(self.before), owned(self.after))
    }
}

impl Reader {
    /// What the lints of `over` find in the repository `tree`, of which the change touches `changed`.
    pub fn over_tree(
        &self,
        over: &OverTree,
        changed: &[Edited<'_>],
        tree: BTreeMap<String, String>,
    ) -> Result<Vec<Found>, ReadError> {
        let handed = Handed {
            lints: over.lints.clone(),
            files: changed.iter().map(Edited::texts).collect(),
            tree: Some(tree),
            entries: over.entries.as_ref().map(|entries| entries.globs.clone()),
        };
        let done = self.0.answer(serde_json::to_vec(&handed)?)?.checked()?;
        Ok(serde_json::from_slice(&done.stdout)?)
    }

    /// What the change of `files` adds by the `lints` that run. A file that ends the process counts as one that does not read, and another
    /// process reads those after it. Those left when the time is over do not read either.
    pub fn added(
        &self,
        files: &[Edited<'_>],
        lints: BTreeSet<LintName>,
    ) -> Result<Added, ReadError> {
        let mut read: Vec<Option<Sides>> = Vec::with_capacity(files.len());
        while let Some(left) = files.get(read.len()..).filter(|left| !left.is_empty()) {
            let handed = Handed {
                lints: lints.clone(),
                files: left.iter().map(Edited::texts).collect(),
                tree: None,
                entries: None,
            };
            let done = match self.0.answer(serde_json::to_vec(&handed)?) {
                Err(RunError::Timeout { .. }) => {
                    read.resize(files.len(), None);
                    break;
                }
                done => done?,
            };
            // A line cut short is no answer.
            let lines = done.stdout.split_inclusive(|byte| *byte == b'\n');
            let whole = lines.filter(|line| line.ends_with(b"\n")).take(left.len());
            let told: Vec<Sides> = whole
                .map(serde_json::from_slice)
                .collect::<Result<_, _>>()?;
            let (told_of, given) = (told.len(), left.len());
            read.extend(told.into_iter().map(Some));
            if told_of < given {
                if done.signal.is_none() {
                    done.checked()?;
                    return Err(ReadError::Short {
                        told: told_of,
                        given,
                    });
                }
                read.push(None);
            }
        }
        Ok(Added {
            read: lints,
            ..Added::by(files.iter().map(|file| file.path).zip(read))
        })
    }
}
