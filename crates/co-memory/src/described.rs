//! When each text of the company's memory matters: a model says it of one text at a time, in the situations of somebody at work.
//! The text itself is never changed, and its description can be thrown away and made again.

mod near;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    path::PathBuf,
};

use co_core::{
    At,
    IfThere as _,
    Replace as _,
    TaskId,
};
use co_sys::OwnFolder as _;
use jiff::civil::Date;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

pub use near::{
    By,
    Candidate,
    Measure,
    Near,
    Passages,
};

/// What the model is told, before the texts.
pub const PROMPT: &str = include_str!("described/prompt.md");
/// The most texts of one question.
pub const TOGETHER: usize = 10;
/// The characters of a text that the model gets.
const GIVEN: usize = 5_000;
/// How often the model is asked about one text before it is left without a description.
const TRIES: u32 = 3;
/// The most situations of one text.
const SITUATIONS: usize = 4;

/// What a text of the memory is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextKind {
    /// A decision of the owner's.
    Decision,
    /// A member's note.
    Note,
    /// A part of one of the company's own texts.
    Rule,
}

co_core::named!(TextKind);

/// A text of the memory that stands now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    /// Its id, or its file and line.
    pub id: String,
    /// What it is.
    pub kind: TextKind,
    /// Its words, whole.
    pub words: String,
    /// When it matters by what its writer said, such as the question a note answers.
    pub moments: Vec<String>,
    /// Since when it is there; none for a part of a file.
    pub from: Option<At>,
    /// For whom it holds.
    pub reach: String,
    /// What ends it, as `until the task closes`.
    pub until: String,
    /// The task whose members alone may read it; none for one that every member may.
    pub kept_by: Option<TaskId>,
    /// The one task that it holds for; none for one that reaches further.
    pub task: Option<String>,
    /// The repositories that it holds for, as `owner/name` globs; empty for one that holds in any, or where nobody said.
    #[serde(default)]
    pub repositories: Vec<String>,
    /// What a decision says, which its `words` hold beside what the owner was asked; none for another text.
    pub says: Option<Says>,
    /// The file that it is a part of; none for one of the store.
    #[serde(skip)]
    pub file: Option<PathBuf>,
}

/// What a decision of the owner's says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Says {
    /// The owner's own words.
    pub words: String,
    /// What they settle, in a sentence.
    pub settles: String,
}

/// The digest of a text's words.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Key(String);

/// The digest of the prompt that a description was made with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Version(String);

/// The SHA-256 of `text` in hex.
fn digest(text: &str) -> String {
    let sum = Sha256::digest(text.as_bytes());
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Text {
    /// The key of its description: another wording is another text.
    pub fn key(&self) -> Key {
        Key(digest(&self.words))
    }

    /// Its short form: what a decision settles, and all words of another text.
    pub fn short(&self) -> &str {
        self.says.as_ref().map_or(&self.words, |says| &says.settles)
    }
}

impl Version {
    /// That of [`PROMPT`].
    pub fn now() -> Version {
        Version(digest(PROMPT))
    }
}

/// How long a text guides, as the model reads it: a hint, since what holds the store alone says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Holds {
    /// It guides later work too.
    Standing,
    /// It allowed or asked for a single act.
    Once,
    /// It only tells what happened.
    Past,
}

/// Who could know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Known {
    /// Nobody from outside.
    Ours,
    /// A skilled engineer.
    Craft,
}

/// When a text matters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    /// How long it guides.
    pub holds: Holds,
    /// Who could know it.
    pub known: Known,
    /// The kind of work, in a few words.
    pub work: String,
    /// The situations in which it matters, the most telling first; empty where it has none narrower than any work.
    pub when: Vec<String>,
    /// It in one sentence, for a list; never shown in place of its words.
    pub gist: String,
}

/// One question to the model, about at most [`TOGETHER`] texts that the same members may read: no word of a text that others may not
/// read reaches the description of another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question<'t>(Vec<&'t Text>);

/// A line of the model's answer.
#[derive(Deserialize)]
struct Answered {
    n: usize,
    #[serde(flatten)]
    description: Description,
}

impl Question<'_> {
    /// What the model reads after [`PROMPT`].
    pub fn input(&self) -> String {
        let entries = (1..).zip(&self.0).map(|(n, text)| {
            let words: String = text.words.chars().take(GIVEN).collect();
            format!(
                "<entry n=\"{n}\">\nKind: {}\nHolds: {}, {}\n\n{words}\n</entry>",
                text.kind, text.reach, text.until
            )
        });
        entries.collect::<Vec<_>>().join("\n\n")
    }

    /// The description that `answer` gives of each text; none of one that it leaves out or garbles.
    fn read(&self, answer: &str) -> Vec<(Key, Option<Description>)> {
        let lines = answer.lines();
        let answered =
            lines.filter_map(|line| serde_json::from_str::<Answered>(line.trim()).ok());
        let mut given: BTreeMap<usize, Description> = answered
            .map(|Answered { n, mut description }| {
                let when = &mut description.when;
                when.retain(|situation| !situation.trim().is_empty());
                when.truncate(SITUATIONS);
                (n, description)
            })
            .collect();
        let texts = (1..).zip(&self.0);
        texts
            .map(|(n, text)| (text.key(), given.remove(&n)))
            .collect()
    }
}

/// A description and the prompt that it was made with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Made {
    version: Version,
    description: Description,
}

/// How often the model answered without a description of a text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Failed {
    version: Version,
    times: u32,
    /// The UTC day after which it counts no more: that of a question that ran out of time, which a slow model may be to blame for.
    #[serde(default)]
    day: Option<Date>,
}

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Held {
    made: BTreeMap<Key, Made>,
    failed: BTreeMap<Key, Failed>,
    /// What the questions of the last day with one cost.
    #[serde(default)]
    paid: Option<Paid>,
}

/// What the questions of a day cost.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Paid {
    /// The UTC day.
    day: Date,
    dollars: f64,
}

/// The descriptions in their file, which this user alone reads.
#[derive(Debug)]
pub struct Descriptions {
    path: PathBuf,
    held: Held,
}

impl Descriptions {
    /// The file's name in the daemon's state folder.
    pub const FILE: &str = "memory-described.json";

    /// Those at `path`; none where no file is there.
    pub fn open(path: PathBuf) -> io::Result<Descriptions> {
        let held = match fs::read(&path).if_there()? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
            None => Held::default(),
        };
        Ok(Descriptions { path, held })
    }

    /// That of `text`, by an earlier prompt too until the next one is there; none until the model described it.
    pub fn of(&self, text: &Text) -> Option<&Description> {
        self.held
            .made
            .get(&text.key())
            .map(|made| &made.description)
    }

    /// How often the model failed `key` by the prompt of now, as it counts on `day`.
    fn failures(&self, key: &Key, now: &Version, day: Date) -> u32 {
        let failed = self.held.failed.get(key);
        failed
            .filter(|failed| failed.version == *now)
            .filter(|failed| failed.day.is_none_or(|on| on == day))
            .map_or(0, |failed| failed.times)
    }

    /// The questions about those of `texts` that no description by the prompt of now is there of, each wording once. One that the
    /// model failed is asked about alone, behind the others, and after [`TRIES`] no more until its words or the prompt change, or,
    /// where a question ran out of time, until the day after `day`.
    pub fn questions<'t>(&self, texts: &'t [Text], day: Date) -> Vec<Question<'t>> {
        let now = Version::now();
        let mut seen = BTreeSet::new();
        let mut together: BTreeMap<Option<&str>, Vec<&Text>> = BTreeMap::new();
        let mut alone = Vec::new();
        for text in texts {
            let key = text.key();
            let made = self.held.made.get(&key);
            if made.is_some_and(|made| made.version == now) {
                continue;
            }
            let failures = self.failures(&key, &now, day);
            if failures >= TRIES || !seen.insert(key) {
                continue;
            }
            match failures {
                0 => together
                    .entry(text.kept_by.as_ref().map(TaskId::as_str))
                    .or_default()
                    .push(text),
                _ => alone.push(Question(vec![text])),
            }
        }
        let together = together.values().flat_map(|texts| texts.chunks(TOGETHER));
        together
            .map(|texts| Question(texts.to_vec()))
            .chain(alone)
            .collect()
    }

    /// Keeps what `answer` says to `question` on `day`, and which texts it says nothing of.
    pub fn answered(
        &mut self,
        question: &Question<'_>,
        answer: &str,
        day: Date,
    ) -> io::Result<()> {
        for (key, description) in question.read(answer) {
            match description {
                Some(description) => {
                    self.held.failed.remove(&key);
                    let version = Version::now();
                    self.held.made.insert(
                        key,
                        Made {
                            version,
                            description,
                        },
                    );
                }
                None => self.fail(key, day, false),
            }
        }
        self.save()
    }

    /// Keeps that `question` ran out of time on `day`.
    pub fn timed_out(&mut self, question: &Question<'_>, day: Date) -> io::Result<()> {
        for text in &question.0 {
            self.fail(text.key(), day, true);
        }
        self.save()
    }

    /// Counts one more failure of `key` on `day`. Where one of them was `late`, all of them end with the day.
    fn fail(&mut self, key: Key, day: Date, late: bool) {
        let version = Version::now();
        let times = self.failures(&key, &version, day) + 1;
        let before = self.held.failed.remove(&key);
        let was_late = before.is_some_and(|failed| failed.day == Some(day));
        let day = (late || was_late).then_some(day);
        self.held.failed.insert(
            key,
            Failed {
                version,
                times,
                day,
            },
        );
    }

    /// Throws away what is kept of each text that is none of `texts`.
    pub fn forget_all_but(&mut self, texts: &[Text]) -> io::Result<()> {
        let stand: BTreeSet<Key> = texts.iter().map(Text::key).collect();
        let Held { made, failed, .. } = &mut self.held;
        let before = made.len() + failed.len();
        made.retain(|key, _| stand.contains(key));
        failed.retain(|key, _| stand.contains(key));
        match made.len() + failed.len() == before {
            true => Ok(()),
            false => self.save(),
        }
    }

    /// What the questions of `day` cost so far, in dollars.
    pub fn paid(&self, day: Date) -> f64 {
        let paid = self.held.paid.filter(|paid| paid.day == day);
        paid.map_or(0.0, |paid| paid.dollars)
    }

    /// Adds `dollars` to what those of `day` cost.
    pub fn pay(&mut self, day: Date, dollars: f64) -> io::Result<()> {
        let dollars = self.paid(day) + dollars;
        self.held.paid = Some(Paid { day, dollars });
        self.save()
    }

    /// How many of `texts` have no description.
    pub fn lacking(&self, texts: &[Text]) -> usize {
        texts.iter().filter(|text| self.of(text).is_none()).count()
    }

    fn save(&self) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            folder.make_own()?;
        }
        self.path.replace_with(&serde_json::to_vec(&self.held)?)
    }
}
