//! The texts of the company's memory with what a model says of when each matters: who has them described, and which are nearest to
//! some words.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Build,
    CommandRunner,
    Env,
    Home,
    OneLine as _,
    Refusal,
    ScopedAnswer as _,
    Whole as _,
    daemon::Route,
};
use co_ledger::{
    Guide,
    decisions::{
        Decision,
        Hold,
        KeptLedger,
        Line as DecisionLine,
        Moment,
        Unit,
    },
    notes::{
        AnyOf,
        Line as NoteLine,
        Notes,
        Standing,
    },
};
use co_memory::{
    Backend,
    MemoryToml,
    Model as Encoding,
    SearchFiles,
    described::{
        By,
        Candidate,
        Descriptions,
        Near,
        PROMPT,
        Passages,
        Text,
        TextKind,
    },
};
use co_staff::agent::{
    Cents,
    Job,
    Model,
};
use co_store::{
    log::LogRow as _,
    roster::Session,
    stamp::UtcDay as _,
    store::ReadStore,
};
use co_watch::duty::{
    Duty,
    Tell,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::cmd::ledger::Staffed;

/// The folder of the passages' vectors, in the home's cache: this search's alone.
const VECTORS: &str = "co/described";
/// How many questions the model gets at once.
const BESIDE: usize = 4;
/// How long the model has for one.
const WITHIN: Duration = Duration::from_secs(150);
/// The most that one may cost.
const ONE: Cents = Cents(10);
/// The most dollars that the questions of a day may cost, above those for a whole store.
const A_DAY: f64 = 5.0;
/// How long the model of the search stays loaded after its last question.
const IDLE: Duration = Duration::from_secs(15 * 60);

/// The texts of the memory that stand, as `co recall` reads them.
pub struct Memories {
    /// The company's store.
    pub store: Arc<ReadStore>,
    /// The decisions.
    pub ledger: Arc<KeptLedger>,
    /// The settings, whose checkout holds the company's own texts.
    pub build: Build,
}

impl Memories {
    /// Each decision that is not over at `now`, each live note, and each part of the company's own texts.
    pub fn texts(&self, now: Timestamp) -> Result<Vec<Text>, Refusal> {
        let closed = self.build.closed_tasks()?;
        let ledger = self.ledger.read().map_err(Refusal::from)?.ledger;
        let moment = Moment::at(&*self.store, now.utc_day());
        let decisions = ledger
            .current()
            .filter(|decision| !matches!(ledger.hold(decision, &moment), Hold::Over(_)));
        let mut texts: Vec<Text> = decisions
            .map(|decision| Text {
                kept_by: decision.kept_by(&closed).cloned(),
                ..decision.remembered()
            })
            .collect();

        let (notes, unread) = Notes::readable(&NoteLine::log_text(&*self.store)?);
        for error in unread {
            tracing::warn!(%error, "a note did not read");
        }
        texts.extend(notes.live().map(Remembered::remembered));

        for guide in Guide::all(&self.build)? {
            let parts = match guide.file == Unit::DECISIONS_MD {
                true => Unit::of_decisions_md(&guide.text),
                false => Unit::of_guide(&guide),
            };
            texts.extend(parts.iter().map(Remembered::remembered));
        }
        Ok(texts)
    }

    /// What the members with these ids may all read.
    pub fn rights(&self, members: &[String]) -> Result<Rights, Refusal> {
        let sessions = members.iter().map(|id| Session {
            id: id.clone(),
            claude: None,
        });
        Ok(Rights {
            staffed: Staffed::of(&self.store, &self.build)?,
            readers: sessions.collect(),
        })
    }

    /// Those of [`Memories::texts`] that the member with the id `member` may read.
    pub fn readable_by(
        &self,
        member: &str,
        now: Timestamp,
    ) -> Result<Vec<Text>, Refusal> {
        let rights = self.rights(&[member.to_owned()])?;
        let mut texts = self.texts(now)?;
        texts.retain(|text| rights.may_read(text));
        Ok(texts)
    }

    /// The one of them with the id `id`; none where it is over, or where `member` may not read it.
    pub fn one(
        &self,
        id: &str,
        member: &str,
        now: Timestamp,
    ) -> Result<Option<Text>, Refusal> {
        let texts = self.readable_by(member, now)?;
        Ok(texts.into_iter().find(|text| text.id == id))
    }
}

/// What some members may all read.
pub struct Rights {
    staffed: Staffed,
    readers: Vec<Session>,
}

impl Rights {
    /// Whether each of them may read `text`.
    pub fn may_read(&self, text: &Text) -> bool {
        text.kept_by.as_ref().is_none_or(|task| {
            let mut readers = self.readers.iter();
            readers.all(|reader| self.staffed.shows(task.as_str(), reader))
        })
    }
}

/// What the memory holds as a [`Text`].
trait Remembered {
    /// It, for every member to read.
    fn remembered(&self) -> Text;
}

impl Remembered for Decision {
    fn remembered(&self) -> Text {
        let asked = self.question.as_ref();
        let asked = asked.map(|question| format!("Asked: {}\n", question.text));
        let keeps = self.keeps.as_ref();
        let keeps = keeps.map(|keeps| format!("\nKeeps for the owner: {keeps}"));
        Text {
            id: self.id.to_string(),
            kind: TextKind::Decision,
            words: format!(
                "{}\"{}\"\nSettles: {}{}",
                asked.unwrap_or_default(),
                self.words,
                self.settles,
                keeps.unwrap_or_default()
            ),
            moments: Vec::new(),
            from: Some(self.at),
            reach: match (&self.reach, &self.task) {
                (Some(reach), _) => reach.level().to_string(),
                (None, Some(task)) => format!("not said, recorded in {task}"),
                (None, None) => "not said".to_owned(),
            },
            until: match &self.reach {
                Some(reach) => reach.ends().to_string(),
                None => "not said".to_owned(),
            },
            kept_by: None,
        }
    }
}

impl Remembered for Standing {
    fn remembered(&self) -> Text {
        let topic = self.topic();
        let topic = topic.map(|topic| format!("{}: {}", topic.topic, topic.question));
        let event = self.event().map(|event| {
            let words = event.has.iter().chain(&event.command);
            let words: Vec<&str> =
                words.flat_map(AnyOf::forms).map(String::as_str).collect();
            words.join(" ")
        });
        let roles = &self.note.form.roles;
        Text {
            id: self.note.id.to_string(),
            kind: TextKind::Note,
            words: self.note.form.text.to_string(),
            moments: topic.into_iter().chain(event).collect(),
            from: Some(self.note.at),
            reach: match roles.is_empty() {
                true => "every member".to_owned(),
                false => format!("the roles {}", roles.join(", ")),
            },
            until: "somebody ends it".to_owned(),
            kept_by: None,
        }
    }
}

impl Remembered for Unit {
    fn remembered(&self) -> Text {
        let line = self.lines.first().map_or(1, |(line, _)| *line);
        let (id, kind) = match self.entry() {
            Some(entry) => (entry.to_owned(), TextKind::Decision),
            None => (format!("{}:{line}", self.file), TextKind::Rule),
        };
        Text {
            id,
            kind,
            words: self.text(),
            moments: Vec::new(),
            from: None,
            reach: "every member".to_owned(),
            until: "its text changes".to_owned(),
            kept_by: None,
        }
    }
}

/// The search by what the texts are for, whose model is loaded at a question and goes once nobody asks for a while.
pub struct Nearby {
    /// The texts.
    pub memories: Memories,
    /// The home, which holds the search's model.
    pub home: Home,
    /// The daemon's own folder, with the descriptions.
    pub state: PathBuf,
    /// The search, and when it was asked last.
    pub warm: Mutex<Option<(Near, Instant)>>,
}

impl Nearby {
    fn descriptions(&self) -> Result<Descriptions, Refusal> {
        let path = self.state.join(Descriptions::FILE);
        Descriptions::open(path.clone())
            .map_err(|error| Refusal::new(format!("{}: {error}", path.display())))
    }

    /// The `most` texts nearest to `words` at `now` of those that `may_read` lets through.
    pub fn to(
        &self,
        words: &str,
        most: usize,
        now: Timestamp,
        may_read: impl Fn(&Text) -> bool,
    ) -> Result<Nearest, Refusal> {
        let texts = self.memories.texts(now)?;
        let described = self.descriptions()?;
        let readable: Vec<Text> = texts
            .iter()
            .filter(|text| may_read(text))
            .cloned()
            .collect();
        let (of, lacking) = (readable.len(), described.lacking(&readable));
        let files = SearchFiles::of(
            Encoding::of(&self.memories.build)?,
            &self.home,
            &self.home.cache(VECTORS),
        );
        let failed = |error| Refusal::new(format!("the search of the memory: {error}"));
        let backend = match cfg!(target_os = "macos") {
            true => Backend::Metal,
            false => Backend::Cpu,
        };
        let mut warm = self.warm.lock().whole();
        let before = warm.take().map(|(near, _)| near);
        let passages = Passages::of(texts, &described);
        let near = Near::over(before, passages, &files, backend).map_err(failed)?;
        let found = near.to(words, most, may_read).map_err(failed);
        *warm = Some((near, Instant::now()));
        Ok(Nearest {
            texts: found?.into_iter().map(NearText::from).collect(),
            of,
            lacking,
        })
    }

    /// Lets go of the model where nobody asked for a while.
    fn rest(&self) {
        let mut warm = self.warm.lock().whole();
        if warm
            .as_ref()
            .is_some_and(|(_, asked)| asked.elapsed() > IDLE)
        {
            *warm = None;
        }
    }
}

/// `memory.near`: the texts of the memory nearest to some words, for the member who asks.
pub struct NearRoute;

/// A `memory.near` ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NearAsk {
    /// The words.
    pub words: String,
    /// The most texts.
    pub most: usize,
    /// Another member, by its name: only what it may read too is told.
    pub member: Option<String>,
}

/// The nearest texts, and how much of the memory has a description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nearest {
    /// The texts, the nearest first.
    pub texts: Vec<NearText>,
    /// How many the member may read.
    pub of: usize,
    /// How many of those no model described yet.
    pub lacking: usize,
}

/// One of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NearText {
    /// Its id, or its file and line.
    pub id: String,
    /// What it is.
    pub kind: TextKind,
    /// Its words, whole.
    pub words: String,
    /// For whom it holds.
    pub reach: String,
    /// What ends it.
    pub until: String,
    /// What of it is nearest.
    pub by: By,
    /// That passage.
    pub passage: String,
    /// Its cosine to the words.
    pub score: f32,
}

impl From<Candidate> for NearText {
    fn from(candidate: Candidate) -> NearText {
        let Candidate {
            text,
            by,
            passage,
            score,
        } = candidate;
        NearText {
            id: text.id,
            kind: text.kind,
            words: text.words,
            reach: text.reach,
            until: text.until,
            by,
            passage: passage.one_line(),
            score,
        }
    }
}

impl Route for NearRoute {
    const NAME: &'static str = "memory.near";
    type Ask = NearAsk;
    type Answer = Nearest;
    const WRITES: bool = false;
}

/// The duty that has each new or changed text described. The text holds from the moment it is recorded, whether the model answers
/// or not.
pub struct Describes {
    /// The texts, and where their descriptions are.
    pub nearby: Arc<Nearby>,
    /// What runs the model.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// Whether questions are left for the next pass.
    pub left: bool,
}

impl Duty for Describes {
    const NAME: &'static str = "memory-described";
    const EVERY: Duration = Duration::from_secs(10 * 60);
    const REST: Duration = Duration::from_secs(10);
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = Refusal;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.left.then_some(now)
    }

    fn follows(&self) -> Vec<PathBuf> {
        let root = self.nearby.memories.store.root();
        [DecisionLine::path(), NoteLine::path()]
            .map(|log| root.join(log))
            .into()
    }

    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.left = false;
        self.nearby.rest();
        if !MemoryToml::describes(&self.nearby.memories.build)? {
            return Ok(Vec::new());
        }
        let unsaved =
            |error| Refusal::new(format!("a description was not kept: {error}"));
        let texts = self.nearby.memories.texts(now)?;
        let mut described = self.nearby.descriptions()?;
        described.forget_all_but(&texts).map_err(unsaved)?;
        let questions = described.questions(&texts);
        let day = now.utc_day();
        if questions.is_empty() {
            return Ok(Vec::new());
        }
        if described.paid(day) >= A_DAY {
            tracing::warn!(
                left = questions.len(),
                "co memory: the descriptions of today cost all that they may"
            );
            return Ok(Vec::new());
        }
        let asked = &questions[..questions.len().min(BESIDE)];
        let (runner, home) = (&*self.runner, &self.nearby.home);
        let answers: Vec<_> = thread::scope(|scope| {
            let asks: Vec<_> = asked
                .iter()
                .map(|question| {
                    let job = Job::of_text(question.input(), Model::Search);
                    scope.spawn(move || {
                        job?.system(PROMPT.to_owned())
                            .within(WITHIN)
                            .at_most(ONE)
                            .answer(runner, home, &Env::current())
                    })
                })
                .collect();
            asks.into_iter().map(|ask| ask.joined()).collect()
        });
        let mut failed = None;
        for (question, answer) in asked.iter().zip(answers) {
            let spent = match &answer {
                Ok(answer) => Some(&answer.spent),
                Err(error) => error.spent(),
            };
            let dollars = spent.map_or(0.0, |spent| spent.tokens.usd);
            described.pay(day, dollars).map_err(unsaved)?;
            match answer {
                Ok(answer) => {
                    described
                        .answered(question, &answer.text)
                        .map_err(unsaved)?;
                }
                // A model that does not answer is no fault of a text.
                Err(error) => failed = Some(error),
            }
        }
        tracing::info!(
            asked = asked.len(),
            left = questions.len() - asked.len(),
            dollars = described.paid(day),
            "co memory: texts described"
        );
        match failed {
            Some(error) => Err(Refusal::new(format!(
                "the texts are not described: {error}"
            ))),
            None => {
                self.left = !described.questions(&texts).is_empty();
                Ok(Vec::new())
            }
        }
    }
}
