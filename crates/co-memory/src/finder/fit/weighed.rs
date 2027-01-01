//! What a judge weighed for each reader lately: its no holds for a while.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fs::File,
    io::{
        self,
        BufRead as _,
        BufReader,
        Read as _,
        Seek as _,
        SeekFrom,
    },
    iter,
    path::Path,
    sync::Mutex,
    time::Duration,
};

use co_core::Whole as _;
use co_session::session::{
    SessionId,
    Thread,
};
use co_shlex::Lexer;
use jiff::Timestamp;
use serde::Deserialize;

use super::{
    super::{
        About,
        CALL,
        Step,
    },
    Graded,
    writer::ENOUGH,
};
use crate::described::Key;

/// For how many calls of its reader it holds.
const HOLDS: usize = 20;
/// The most that a text was worth which stays out at every kind of step: hardly one of them is worth showing soon after.
const FAR: u8 = 1;
/// How long it is known at the most.
const KNOWN: Duration = Duration::from_secs(60 * 60);
/// The tools whose kind of step is the folder and the ending of their file.
const FILES: [&str; 4] = ["Edit", "Write", "NotebookEdit", "Read"];

/// What one look had weighed.
#[derive(Debug)]
struct Weighing {
    at: Timestamp,
    /// How long the transcript was at its step.
    length: u64,
    kinds: BTreeSet<String>,
    texts: Vec<Graded>,
}

/// What was weighed for one reader.
#[derive(Debug, Default)]
struct Lately {
    /// When its last prompt came: what was weighed for a step before it holds no more, also where that look ends later.
    prompt: Option<Timestamp>,
    /// Its looks, in the order of their steps.
    looks: Vec<Weighing>,
}

/// What was weighed for each reader, in the daemon's memory alone: after its start a text may be weighed once more.
#[derive(Debug, Default)]
pub struct Weighed(Mutex<HashMap<(SessionId, Thread), Lately>>);

#[derive(Default, Deserialize)]
struct Given {
    command: Option<String>,
    file_path: Option<String>,
    notebook_path: Option<String>,
}

impl About {
    /// What kind of step it is: of a command its programs with their subcommands, of a file its folder and ending. Words that end a
    /// turn are each a kind of their own.
    fn kinds(&self) -> BTreeSet<String> {
        let (tool, input) = match self {
            About::Call { tool, input, .. } => (tool.as_str(), input),
            About::Prompt(_) => return ["a prompt".to_owned()].into(),
            About::Words(words) | About::Review(words) => {
                return [format!("says {words}")].into();
            }
        };
        let given: Given = serde_json::from_str(input).unwrap_or_default();
        if FILES.contains(&tool) {
            let path = given.file_path.or(given.notebook_path).unwrap_or_default();
            let path = Path::new(&path);
            let folder = path.parent().unwrap_or(Path::new("")).display();
            let ending = path.extension().unwrap_or_default().display();
            return [format!("{tool} {folder} {ending}")].into();
        }
        let kinds = given.command.map(|command| command.programs());
        match kinds {
            Some(kinds) if !kinds.is_empty() => kinds,
            _ => [tool.to_owned()].into(),
        }
    }
}

/// A command line.
trait CommandLine {
    fn without_documents(&self) -> String;
    fn programs(&self) -> BTreeSet<String>;
}

impl CommandLine for str {
    /// It without the texts that it gives its programs as `<<END`.
    fn without_documents(&self) -> String {
        let mut kept = String::new();
        let mut ends: Option<String> = None;
        for line in self.lines() {
            if let Some(end) = &ends {
                if line.trim_start_matches('\t') == end {
                    ends = None;
                }
                continue;
            }
            let (own, document) = match line.split_once("<<") {
                // `<<<` gives a word, no document.
                Some((own, rest)) if !rest.starts_with('<') => (own, Some(rest)),
                _ => (line, None),
            };
            let end = document.map(|rest| {
                let rest = rest.trim_start_matches(['-', ' ', '\'', '"', '\\']);
                let end = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_');
                end.collect::<String>()
            });
            ends = end.filter(|end| !end.is_empty());
            kept.push_str(own);
            kept.push('\n');
        }
        kept
    }

    /// Each program that it starts, with the two words behind it where they read as subcommands.
    fn programs(&self) -> BTreeSet<String> {
        let text = self.without_documents();
        let words = Lexer::punctuated(&text, ";&|\n", " \t\r").map_while(Result::ok);
        let words: Vec<String> = words.collect();
        // A single `&` stands in `2>&1` far more often than between two commands.
        let parts = words.split(|word| {
            word != "&" && !word.is_empty() && word.chars().all(|c| ";&|\n".contains(c))
        });
        let is_set = |word: &&String| {
            let name = word.split_once('=').map(|(name, _)| name);
            name.is_some_and(|name| {
                !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
            })
        };
        let is_sub = |word: &&String| {
            word.starts_with(|c: char| c.is_ascii_lowercase())
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        };
        let named = parts.filter_map(|part| {
            let mut words = part.iter().skip_while(is_set);
            let program = Path::new(words.next()?).file_name()?;
            let program = program.display().to_string();
            let subs = words.take(2).filter(is_sub).cloned();
            let all: Vec<String> = [program].into_iter().chain(subs).collect();
            Some(all.join(" "))
        });
        named.collect()
    }
}

impl Step {
    /// Where each call of its reader ends in its transcript that began since this was `length` long; none where that is another transcript.
    fn calls_since(&self, length: u64) -> io::Result<Option<Vec<u64>>> {
        let Some(path) = self.transcript.as_ref().filter(|_| self.length >= length)
        else {
            return Ok(None);
        };
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(length))?;
        let mut end = length;
        let mut calls = Vec::new();
        for line in BufReader::new(file.take(self.length - length)).split(b'\n') {
            let line = line?;
            end += line.len() as u64 + 1;
            let began = String::from_utf8_lossy(&line).matches(CALL).count();
            calls.extend(iter::repeat_n(end, began));
        }
        Ok(Some(calls))
    }
}

impl Weighed {
    /// Notes that `step` came, before any look for it: a prompt ends the rest of all that was weighed for the steps before it.
    pub fn came(&self, step: &Step) {
        if matches!(step.about, About::Prompt(_)) {
            let reader = (step.conversation.clone(), step.thread.clone());
            let mut readers = self.0.lock().whole();
            let lately = readers.entry(reader).or_default();
            lately.prompt = lately.prompt.max(Some(step.at));
            drop(readers);
        }
    }

    /// The judge weighed `texts` for `step`.
    pub fn add(&self, step: &Step, texts: Vec<Graded>) {
        let mut readers = self.0.lock().whole();
        readers.retain(|_, Lately { prompt, looks }| {
            looks.retain(|look| look.at + KNOWN > step.at);
            !looks.is_empty() || prompt.is_some_and(|prompt| prompt + KNOWN > step.at)
        });
        if !texts.is_empty() {
            let reader = (step.conversation.clone(), step.thread.clone());
            let Lately { looks, .. } = readers.entry(reader).or_default();
            looks.push(Weighing {
                at: step.at,
                length: step.length,
                kinds: step.about.kinds(),
                texts,
            });
            // Of two that ran at once the older one may end last.
            looks.sort_by_key(|look| look.at);
        }
        drop(readers);
    }

    /// The texts that need no weighing for `step`, by the newest grade that each got within the last calls of its reader: it was [`FAR`]
    /// from the work, or it was weighed for every kind of step that this one is. One that is nearer may settle a step of another kind.
    /// One that was worth [`ENOUGH`] never rests: its reader may not have got it.
    ///
    /// A grade is for the work that the reader was at. So none rests that was weighed before its last prompt, which [`Weighed::came`]
    /// notes, and at the words that end a turn or a review none that was weighed at a call. Each comes with the digest of its words.
    pub fn still(&self, step: &Step) -> BTreeMap<String, Key> {
        let reader = (step.conversation.clone(), step.thread.clone());
        let mut readers = self.0.lock().whole();
        let Some(Lately { prompt, looks }) = readers.get_mut(&reader) else {
            return BTreeMap::new();
        };
        looks.retain(|look| prompt.is_none_or(|prompt| look.at >= prompt));
        let oldest = looks.iter().map(|look| look.length).min();
        let oldest = oldest.unwrap_or(step.length);
        let calls = step.calls_since(oldest).ok().flatten();
        looks.retain(|look| {
            let since = |calls: &Vec<u64>| {
                calls.iter().filter(|call| **call > look.length).count()
            };
            look.length <= step.length
                && calls.as_ref().map(since).is_some_and(|calls| calls < HOLDS)
        });
        let is_call = matches!(step.about, About::Call { .. });
        let kinds = step.about.kinds();
        let texts = looks.iter().flat_map(|look| &look.texts);
        let newest: BTreeMap<&String, &Graded> =
            texts.map(|text| (&text.id, text)).collect();
        let held = newest.into_iter().filter(|(id, text)| {
            let for_kind = |kind| {
                let mut same = looks.iter().filter(|look| look.kinds.contains(kind));
                same.any(|look| look.texts.iter().any(|one| one.id == **id))
            };
            match text.worth {
                Some(..=FAR) if is_call => true,
                Some(ENOUGH..) => false,
                _ => kinds.iter().all(for_kind),
            }
        });
        let held = held
            .map(|(id, text)| (id.clone(), text.key.clone()))
            .collect();
        drop(readers);
        held
    }
}
