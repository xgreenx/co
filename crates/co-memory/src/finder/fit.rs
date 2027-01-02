//! The program of a look: several ways to find a memory run side by side, and their best come into one list. A stronger model keeps
//! of it what bears on the step, or nothing; where the settings name none, the first few are handed over as they are.

mod purse;
mod reader;
mod repositories;
mod say;
mod sentences;
mod situations;
mod started;
mod state;
mod weighed;
mod writer;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Clock,
    Repo,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

pub use purse::Purse;
pub use say::Sentence;
use state::STEPS;
pub use state::WorkState;
pub use weighed::Weighed;
use writer::Judged;

use super::{
    About,
    Step,
};
use crate::described::{
    Holds,
    Key,
    Measure,
    Text,
};

/// The most candidates that the writer reads: with longer lists it keeps the right one less often and takes several times as long.
const READ: usize = 6;
/// How many are handed over where nobody judges them.
const UNJUDGED: usize = 3;
/// The part of a look's time that is the writer's at the least.
const WRITES: f64 = 0.4;
/// What is left of a look's time for its program to end a late question and to print.
const PRINTS: Duration = Duration::from_secs(2);
/// What is left of a way's time for it to end a late question and to tell what the others of it found.
const TELLS: Duration = Duration::from_secs(1);

/// A way to find a memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    /// By the situations that stand beside each text, held against what the worker is doing.
    Situations,
    /// By the same situations, held against what a small model says in sentences that the worker is doing and comes to next.
    Sentences,
    /// By a small model that reads the short form of every text.
    Reader,
}

/// How a part of a look ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum End {
    /// It gave its answer, which may be that nothing fits.
    Answered,
    /// It had no answer when its time was over.
    Late,
    /// It gave none, or one that nobody can read.
    Failed,
}

/// Why a part of a look failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cause {
    /// The search of the situations did not open or did not answer.
    Search,
    /// The model's program did not start.
    Start,
    /// It ended without a result.
    Silent,
    /// Nobody is signed in, or the sign-in is refused.
    SignIn,
    /// No model has the name that the settings give.
    Model,
    /// The question cost all that it may.
    Money,
    /// The account's limit is reached.
    Limit,
    /// The vendor's service failed.
    Service,
    /// The model's program told another error.
    Error,
    /// The answer has another form than was asked for.
    Unread,
    /// The way's own code panicked.
    Panic,
}

/// How a part of a look was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// Its time was over.
    Late,
    /// It failed.
    Failed(Cause),
}

/// What a part of a look did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// How it ended.
    pub end: End,
    /// Why it failed; none where it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<Cause>,
    /// What it cost, as far as it told.
    pub dollars: f64,
    /// How long it took.
    pub milliseconds: u64,
    /// The ids that it named, the best first. A late or failed way may name what it found without the answer that is lost.
    pub named: Vec<String>,
}

/// What each part of a look did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Each way that was on.
    pub ways: Vec<(Way, Part)>,
    /// The writer; none where the settings name none, and where no way named anything.
    pub writer: Option<Part>,
    /// The ids that the writer left out, since what the worker was started with says the same and the step keeps to it.
    #[serde(default)]
    pub told: Vec<String>,
    /// The grade from 0 to 3 that the writer gave each text that it read, by its id; none where it passed over one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grades: Vec<(String, Option<u8>)>,
    /// The ids that a way named and that rested from an earlier look, so that the writer did not read them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rested: Vec<String>,
    /// How many texts no way was given, since they hold for repositories that the work is not in.
    #[serde(default)]
    pub elsewhere: usize,
    /// What became of the judge's sentence on each memory that is shown, by its id. The daemon fills it in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sentences: Vec<(String, Sentence)>,
}

impl Part {
    /// One that was `lost`, or that answered, for `dollars` after the time `took`.
    fn of(lost: Option<Lost>, dollars: f64, took: Duration, named: Vec<String>) -> Part {
        let (end, cause) = match lost {
            None => (End::Answered, None),
            Some(Lost::Late) => (End::Late, None),
            Some(Lost::Failed(cause)) => (End::Failed, Some(cause)),
        };
        Part {
            end,
            cause,
            dollars,
            milliseconds: took.as_millis() as u64,
            named,
        }
    }
}

impl Report {
    /// What the look cost.
    pub fn dollars(&self) -> f64 {
        let ways = self.ways.iter().map(|(_, part)| part);
        ways.chain(&self.writer).map(|part| part.dollars).sum()
    }

    /// Whether the look says nothing of what fits: no way gave an answer, or the writer gave none.
    pub fn is_failed(&self) -> bool {
        let fails = |part: &Part| part.end != End::Answered;
        match &self.writer {
            Some(writer) => fails(writer),
            None => {
                let mut ways = self.ways.iter();
                !self.ways.is_empty() && ways.all(|(_, part)| fails(part))
            }
        }
    }
}

/// A memory that bears on the step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bears {
    /// Its id.
    pub id: String,
    /// The digest of the text that the program read under this id: another one may stand there by now.
    pub key: Key,
    /// The words of it that say so, as the model copied them; empty where nobody judged. Nobody is shown these: see [`Quoted`].
    pub words: String,
    /// What the judge says of it for this step; empty where nobody judged. Nobody is shown it but where [`Bears::sentence`] finds
    /// it [`Sentence::Said`].
    #[serde(default)]
    pub say: String,
}

/// A text that the writer weighed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graded {
    /// Its id.
    pub id: String,
    /// The digest of the words that were weighed: another text may have its id by now.
    pub key: Key,
    /// What it was worth for the step, from 0 to 3; none where the writer passed over it.
    pub worth: Option<u8>,
}

/// What the program prints.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fitting {
    /// What bears on the step, the best first.
    pub bears: Vec<Bears>,
    /// What the writer weighed; none where it gave no answer.
    pub weighed: Vec<Graded>,
    /// The most dollars that the look might have cost.
    pub most: f64,
    /// What each part did.
    pub report: Report,
}

/// A text that the worker may read, and when it matters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Readable {
    /// The text.
    pub text: Text,
    /// Its situations; empty while no model described it.
    pub when: Vec<String>,
    /// It in one sentence; empty until then too.
    pub gist: String,
    /// How long it guides, as far as a model said.
    #[serde(default)]
    pub holds: Option<Holds>,
}

/// What the program reads on its standard input: all that it knows of the company.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// What the step is.
    pub about: About,
    /// The state of the work around it.
    pub state: WorkState,
    /// The texts that the worker may read, in the order of their age.
    pub texts: Vec<Readable>,
    /// The ways that are on.
    pub ways: BTreeSet<Way>,
    /// The model that judges what they find; none where nobody does.
    pub writer: Option<String>,
    /// The ids of the texts that its reader has or is about to get: none of them comes up again.
    pub without: BTreeSet<String>,
    /// The ids of those that rest for it by [`Weighed::still`], which do not come up either.
    #[serde(default)]
    pub rests: BTreeSet<String>,
    /// The daemon's own folder of the store, which holds the vectors of the situations.
    pub folder: PathBuf,
    /// The log that gets a line for what each of its questions to a model spent.
    pub jobs: PathBuf,
    /// When the program is ended.
    pub ends: Timestamp,
}

/// Which model answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mind {
    /// A small and fast one.
    Quick,
    /// The stronger one of this name.
    Strong(String),
}

impl Mind {
    /// The most that one question may cost, in hundredths of a dollar. One that is cut off counts as this much.
    pub fn most(&self) -> u32 {
        match self {
            Mind::Quick => 10,
            Mind::Strong(_) => 20,
        }
    }
}

impl Way {
    /// The most questions that it asks.
    fn questions(self) -> usize {
        match self {
            Way::Situations => 1,
            Way::Sentences => sentences::QUESTIONS,
            Way::Reader => reader::PARTS,
        }
    }

    /// The most that it may cost, in dollars.
    fn most(self) -> f64 {
        self.questions() as f64 * f64::from(Mind::Quick.most()) / 100.0
    }
}

/// A question to a model without a tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Which model.
    pub mind: Mind,
    /// The part that is the same from look to look, which the model's cache holds. Words of the company's texts stand in it.
    pub long: String,
    /// The part of this look.
    pub asks: String,
    /// The JSON schema of the answer; none for a model that answers at once, in plain words.
    pub schema: Option<&'static str>,
    /// How long it may take.
    pub within: Duration,
}

/// What a model answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Answered {
    /// The answer: a JSON document where the question has a schema.
    pub text: String,
    /// What it cost.
    pub dollars: f64,
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unanswered {
    /// How it was lost.
    pub lost: Lost,
    /// What it cost all the same, as far as it told.
    pub dollars: f64,
}

/// What a look asks outside itself.
pub trait Helpers: Send + Sync {
    /// Asks a model.
    fn ask(&self, question: &Question) -> Result<Answered, Unanswered>;

    /// For each of `lines` the places in `texts` of the `most` that are nearest to it by its measure, the nearest first, with how near
    /// each is. A text is held against it by its situations and by what its writer said of when it matters.
    fn nearest(
        &self,
        texts: &[Readable],
        lines: &[(Measure, String)],
        most: usize,
    ) -> Result<Vec<Vec<(usize, f32)>>, Unanswered>;

    /// The repository that the file or folder at `path` is in, where `~/`, `$HOME/` and `${HOME}/` begin the home; none
    /// where nothing tells.
    fn repository(&self, path: &str) -> Option<Repo>;
}

/// What a part found, with what it cost.
pub(crate) struct Named {
    /// Places in the look's texts, the best first.
    places: Vec<usize>,
    dollars: f64,
    /// How an answer of its models was lost: it names what it found without that one. None where all answered.
    lost: Option<Lost>,
}

impl Unanswered {
    /// An answer for `dollars` that nobody can read.
    fn unread(dollars: f64) -> Unanswered {
        Unanswered {
            lost: Lost::Failed(Cause::Unread),
            dollars,
        }
    }
}

impl Text {
    /// It as one that nobody held against the step.
    fn unjudged(&self) -> Bears {
        Bears {
            id: self.id.clone(),
            key: self.key(),
            words: String::new(),
            say: String::new(),
        }
    }
}

impl Step {
    /// The state of the work at it, whose worker has the `role`.
    pub fn state(&self, role: Option<String>) -> WorkState {
        WorkState {
            role,
            thread: self.thread.clone(),
            transcript: self.transcript.clone(),
            length: self.length,
            at: self.at,
        }
    }
}

impl Look {
    /// The most that it may cost, in dollars.
    pub fn most(&self) -> f64 {
        let finds: f64 = self.ways.iter().map(|way| way.most()).sum();
        let writer = self.writer.clone().map(Mind::Strong);
        finds + writer.map_or(0.0, |mind| f64::from(mind.most()) / 100.0)
    }

    /// What bears on the step. A way that fails or is late costs its own part alone.
    pub fn fitting(mut self, helpers: Arc<dyn Helpers>, clock: &dyn Clock) -> Fitting {
        let began = Instant::now();
        let left = Duration::try_from(self.ends.duration_since(clock.now()));
        let whole = left.unwrap_or_default().saturating_sub(PRINTS);
        let finds = match self.writer {
            Some(_) => whole.mul_f64(1.0 - WRITES),
            None => whole,
        };
        let most = self.most();
        let last = self.state.last(STEPS);
        let elsewhere = self.leaves_elsewhere(&*helpers, &last);
        let now: Arc<str> = self.state.told(&self.about, last).into();
        let look = Arc::new(self);
        let ways = look.each_way(&helpers, &now, finds);
        let mut places =
            Look::by_turns(ways.iter().map(|(_, _, places)| places.as_slice()));
        let mut rested = Vec::new();
        places.retain(|place| {
            let Some(Readable { text, .. }) = look.texts.get(*place) else {
                return false;
            };
            let has = look.without.contains(&text.id);
            let rests = !has && look.rests.contains(&text.id);
            rested.extend(rests.then(|| text.id.clone()));
            !has && !rests
        });
        // The report names the others too.
        places.truncate(READ);
        let mut report = Report {
            ways: ways.into_iter().map(|(way, part, _)| (way, part)).collect(),
            rested,
            elsewhere,
            ..Report::default()
        };
        let writer = look.writer.clone().filter(|_| !places.is_empty());
        let Some(writer) = writer else {
            let first = places.iter().take(UNJUDGED);
            let texts = first.filter_map(|place| look.texts.get(*place));
            return Fitting {
                bears: texts.map(|one| one.text.unjudged()).collect(),
                weighed: Vec::new(),
                most,
                report,
            };
        };
        let asked = Instant::now();
        let kept = look.kept(
            (&*helpers, writer),
            &places,
            &now,
            whole.saturating_sub(began.elapsed()),
        );
        let (judged, lost) = match kept {
            Ok(judged) => (judged, None),
            Err(Unanswered { lost, dollars }) => {
                let nothing = Judged {
                    dollars,
                    ..Judged::default()
                };
                (nothing, Some(lost))
            }
        };
        let Judged {
            bears,
            weighed,
            told,
            dollars,
        } = judged;
        report.told = told;
        let grades = weighed.iter().map(|one| (one.id.clone(), one.worth));
        report.grades = grades.collect();
        let named = bears.iter().map(|one| one.id.clone()).collect();
        report.writer = Some(Part::of(lost, dollars, asked.elapsed(), named));
        Fitting {
            bears,
            weighed,
            most,
            report,
        }
    }

    /// What each way that is on finds `within` that time, with the places that it names. One that is late is left behind: it ends
    /// with the program.
    fn each_way(
        self: &Arc<Self>,
        helpers: &Arc<dyn Helpers>,
        now: &Arc<str>,
        within: Duration,
    ) -> Vec<(Way, Part, Vec<usize>)> {
        let began = Instant::now();
        let asked = self.ways.iter().map(|way| {
            let (tell, told) = mpsc::channel();
            let (way, look) = (*way, Arc::clone(self));
            let (helpers, now) = (Arc::clone(helpers), Arc::clone(now));
            let within = within.saturating_sub(TELLS);
            thread::spawn(move || {
                let found = match way {
                    Way::Situations => look.by_situations(&*helpers, &now, within),
                    Way::Sentences => look.by_sentences(&*helpers, within),
                    Way::Reader => look.by_reading(&*helpers, &now, within),
                };
                // Nobody hears one that is late.
                tell.send((found, began.elapsed())).ok();
            });
            (way, told)
        });
        // All of them run before the first one is waited for.
        let asked: Vec<_> = asked.collect();
        let heard = asked.into_iter().map(|(way, told)| {
            let heard = told.recv_timeout(within.saturating_sub(began.elapsed()));
            let (found, took) = heard.unwrap_or_else(|error| {
                let lost = match error {
                    mpsc::RecvTimeoutError::Timeout => Lost::Late,
                    mpsc::RecvTimeoutError::Disconnected => Lost::Failed(Cause::Panic),
                };
                let dollars = way.most();
                (Err(Unanswered { lost, dollars }), began.elapsed())
            });
            let (places, lost, dollars) = match found {
                Ok(Named {
                    places,
                    dollars,
                    lost,
                }) => (places, lost, dollars),
                Err(Unanswered { lost, dollars }) => (Vec::new(), Some(lost), dollars),
            };
            let ids = places.iter().filter_map(|place| self.texts.get(*place));
            let named = ids.map(|one| one.text.id.clone()).collect();
            let part = Part::of(lost, dollars, took, named);
            (way, part, places)
        });
        heard.collect()
    }

    /// What stands in `lists`, the best of each first and then the next of each, every one once: a list that ends leaves its turns to
    /// the others.
    fn by_turns<'l>(lists: impl Iterator<Item = &'l [usize]>) -> Vec<usize> {
        let lists: Vec<&[usize]> = lists.collect();
        let longest = lists.iter().map(|list| list.len()).max().unwrap_or(0);
        let turns = (0..longest).flat_map(|turn| {
            lists.iter().filter_map(move |list| list.get(turn).copied())
        });
        let mut seen = BTreeSet::new();
        turns.filter(|place| seen.insert(*place)).collect()
    }
}

/// Words that a model copied from a text.
pub trait Quoted {
    /// The whole line of this text in which the copied `words` stand, one after the other, whatever stands between them but letters
    /// and digits; of words over several lines, all of these. None where they don't stand there, and for fewer than three
    /// words of a longer text, which prove nothing.
    fn line_of(&self, words: &str) -> Option<&str>;
}

/// Each word of `text` in small letters, with where it starts and ends.
fn words_of(text: &str) -> Vec<(String, usize, usize)> {
    let mut words: Vec<(String, usize, usize)> = Vec::new();
    for (at, letter) in text.char_indices() {
        if !(letter.is_alphanumeric() || letter == '_') {
            continue;
        }
        let end = at + letter.len_utf8();
        match words.last_mut() {
            Some((word, _, until)) if *until == at => {
                word.extend(letter.to_lowercase());
                *until = end;
            }
            _ => words.push((letter.to_lowercase().collect(), at, end)),
        }
    }
    words
}

impl Quoted for str {
    fn line_of(&self, words: &str) -> Option<&str> {
        /// The fewest words that say where they are from.
        const FEWEST: usize = 3;
        let copied = words_of(words);
        let held = words_of(self);
        if copied.is_empty() || (copied.len() < FEWEST && copied.len() != held.len()) {
            return None;
        }
        let found = held.windows(copied.len()).find(|window| {
            let mut pairs = window.iter().zip(&copied);
            pairs.all(|((word, ..), (same, ..))| word == same)
        })?;
        let (from, to) = (found.first()?.1, found.last()?.2);
        let start = self[..from].rfind('\n').map_or(0, |at| at + 1);
        let end = self[to..].find('\n').map_or(self.len(), |at| to + at);
        Some(self[start..end].trim())
    }
}
