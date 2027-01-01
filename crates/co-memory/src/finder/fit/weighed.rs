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

/// What was weighed for each reader, in the daemon's memory alone: after its start a text may be weighed once more.
#[derive(Debug, Default)]
pub struct Weighed(Mutex<HashMap<(SessionId, Thread), Vec<Weighing>>>);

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
    /// How many calls of its reader began since its transcript was `length` long; none where that is another transcript.
    fn calls_since(&self, length: u64) -> io::Result<Option<usize>> {
        let Some(path) = self.transcript.as_ref().filter(|_| self.length >= length)
        else {
            return Ok(None);
        };
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(length))?;
        let lines = BufReader::new(file.take(self.length - length)).split(b'\n');
        let calls = lines.map(|line| {
            let line = line?;
            Ok(String::from_utf8_lossy(&line).matches(CALL).count())
        });
        calls.sum::<io::Result<usize>>().map(Some)
    }
}

impl Weighed {
    /// The judge weighed `texts` for `step`.
    pub fn add(&self, step: &Step, texts: Vec<Graded>) {
        let mut readers = self.0.lock().whole();
        readers.retain(|_, looks| {
            looks.retain(|look| look.at + KNOWN > step.at);
            !looks.is_empty()
        });
        if !texts.is_empty() {
            let reader = (step.conversation.clone(), step.thread.clone());
            readers.entry(reader).or_default().push(Weighing {
                at: step.at,
                length: step.length,
                kinds: step.about.kinds(),
                texts,
            });
        }
        drop(readers);
    }

    /// The texts that need no weighing for `step`, by the newest grade that each got within the last calls of its reader: it was [`FAR`]
    /// from the work, or it was weighed for every kind of step that this one is. One that is nearer may settle a step of another kind.
    /// One that was worth [`ENOUGH`] never rests: its reader may not have got it, and has it in view otherwise.
    pub fn still(&self, step: &Step) -> BTreeSet<String> {
        let reader = (step.conversation.clone(), step.thread.clone());
        let mut readers = self.0.lock().whole();
        let Some(looks) = readers.get_mut(&reader) else {
            return BTreeSet::new();
        };
        looks.retain(|look| {
            let calls = step.calls_since(look.length).ok().flatten();
            calls.is_some_and(|calls| calls < HOLDS)
        });
        let kinds = step.about.kinds();
        let texts = looks.iter().flat_map(|look| &look.texts);
        let newest: BTreeMap<&String, Option<u8>> =
            texts.map(|text| (&text.id, text.worth)).collect();
        let held = newest.into_iter().filter(|(id, worth)| {
            let for_kind = |kind| {
                let mut same = looks.iter().filter(|look| look.kinds.contains(kind));
                same.any(|look| look.texts.iter().any(|one| one.id == **id))
            };
            match worth {
                Some(..=FAR) => true,
                Some(ENOUGH..) => false,
                _ => kinds.iter().all(for_kind),
            }
        });
        let held = held.map(|(id, _)| id.clone()).collect();
        drop(readers);
        held
    }
}
