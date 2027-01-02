//! The texts of the company's memory with what a model says of when each matters: who has them described, and which are nearest to
//! some words.

use std::{
    env,
    fmt,
    fs,
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    thread,
    time::Duration,
};

use co_core::{
    Build,
    ClosedTasks,
    Command,
    CommandRunner,
    Env,
    Home,
    IfThere as _,
    Refusal,
    RunError,
    ScopedAnswer as _,
};
use co_ledger::{
    Guide,
    Projects,
    decisions::{
        Decision,
        Hold,
        KeptLedger,
        Ledger,
        Level,
        Line as DecisionLine,
        Moment,
        Over,
        Reach,
        Reader,
        Unit,
    },
    notes::{
        AnyOf,
        JUDGE,
        Line as NoteLine,
        Notes,
        Source,
        Standing,
    },
};
use co_memory::{
    Backend,
    MemoryToml,
    Model as Encoding,
    Search,
    SearchError,
    SearchFiles,
    described::{
        By,
        Candidate,
        Descriptions,
        Measure,
        Near,
        PROMPT,
        Passages,
        Says,
        Text,
        TextKind,
    },
};
use co_staff::agent::{
    AgentError,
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

use crate::cmd::ledger::Staffed;

/// The folder of the passages' vectors, in the daemon's own folder of the store: this search's alone.
const VECTORS: &str = "memory-vectors";
/// How many questions the model gets at once.
const BESIDE: usize = 4;
/// How long the model has for one.
const WITHIN: Duration = Duration::from_secs(150);
/// The most that one may cost.
const ONE: Cents = Cents(10);
/// The most dollars that the questions of a day may cost.
const A_DAY: f64 = 5.0;
/// How long the program has that makes the vectors: those of a whole store take minutes on a busy machine.
const ENCODES: Duration = Duration::from_secs(20 * 60);

/// The texts of the memory that stand, as `co recall` reads them.
pub struct Memories {
    /// The company's store.
    pub store: Arc<ReadStore>,
    /// The decisions.
    pub ledger: Arc<KeptLedger>,
    /// The settings, whose checkout holds the company's own texts.
    pub build: Build,
    /// The home, which holds the skills of every session beside the checkout's, and the search's model.
    pub home: Home,
}

impl Memories {
    /// Each decision that is not over at `now`, each live note, and each part of the company's own texts, and each section of its skills.
    pub fn texts(&self, now: Timestamp) -> Result<Vec<Text>, Refusal> {
        let closed = self.build.closed_tasks()?;
        let ledger = self.ledger.read().map_err(Refusal::from)?.ledger;
        let moment = Moment::at(&*self.store, now.utc_day());
        let decisions = ledger
            .current()
            .filter(|decision| !matches!(ledger.hold(decision, &moment), Hold::Over(_)));
        let anybody = Reader::anybody(closed.clone());
        let projects = Projects::if_there(&self.build).map_err(Refusal::of)?;
        let projects = projects.unwrap_or_default();
        let mut texts: Vec<Text> = decisions
            .map(|decision| {
                let kept_by = decision.kept_by(&closed);
                let members = kept_by.map(|task| Reader::members(task, closed.clone()));
                let reader = members.as_ref().unwrap_or(&anybody);
                Text {
                    kept_by: kept_by.cloned(),
                    ..Told {
                        decision,
                        question: reader.question(decision).and_then(Result::ok),
                        words: ledger.words(decision, reader),
                        projects: &projects,
                    }
                    .remembered()
                }
            })
            .collect();

        texts.extend(self.notes((&ledger, &closed), |_, _| true)?);

        let rulings = self.build.decisions_md();
        let rulings = fs::read_to_string(&rulings)
            .if_there()
            .map_err(|error| Refusal::new(format!("{}: {error}", rulings.display())))?;
        let rulings = Unit::of_decisions_md(&rulings.unwrap_or_default());
        let checkout = self.build.checkout();
        let rulings = rulings.iter().map(|one| one.in_file(&checkout));
        texts.extend(rulings);
        let guides = Guide::all(&self.build)?;
        let parts = guides.iter().flat_map(Unit::of_guide);
        texts.extend(parts.map(|part| part.in_file(&checkout)));
        texts.extend(self.skills());
        Ok(texts)
    }

    /// Each live note, but those whose source is a decision that is overturned at `now`. The judge writes of a decision that is over, and
    /// its note is ended in the log when that decision changes again: only a replacement takes it away here.
    pub fn standing_notes(&self, now: Timestamp) -> Result<Vec<Text>, Refusal> {
        let closed = self.build.closed_tasks()?;
        let ledger = self.ledger.read().map_err(Refusal::from)?.ledger;
        let moment = Moment::at(&*self.store, now.utc_day());
        self.notes((&ledger, &closed), |note, source| {
            match ledger.hold(source, &moment) {
                Hold::Over(Over::Replaced(_)) => false,
                Hold::Over(over) => note.note.by == JUDGE || !over.is_overturned(),
                Hold::Holds | Hold::Unsorted => true,
            }
        })
    }

    /// Each live note whose source is no decision of `ledger`, or one with which it `stands`. Where that decision stays with the members
    /// of one of the `closed` tasks, so does the note.
    fn notes(
        &self,
        (ledger, closed): (&Ledger, &ClosedTasks),
        stands: impl Fn(&Standing, &Decision) -> bool,
    ) -> Result<Vec<Text>, Refusal> {
        let notes = Notes::legible(&*self.store)?;
        let standing = notes.live().filter_map(|note| {
            let source = match &note.note.form.source {
                Source::Decision { id } => ledger.recorded(*id),
                _ => None,
            };
            let kept_by = source.and_then(|decision| decision.kept_by(closed));
            let is_shown = source.is_none_or(|decision| stands(note, decision));
            is_shown.then(|| Text {
                kept_by: kept_by.cloned(),
                ..note.remembered()
            })
        });
        Ok(standing.collect())
    }

    /// The sections of the skills in the checkout and of those in the home, which are named by their whole path.
    fn skills(&self) -> Vec<Text> {
        let checkout = self.build.checkout();
        let own = Home::at(&checkout).claude_skills();
        let every = self.home.claude_skills();
        let mut skills = Guide::skills(&checkout, &own);
        // They are one folder where the checkout is the home.
        if every.canonicalize().ok() != own.canonicalize().ok() {
            skills.extend(Guide::skills(Path::new(""), &every));
        }
        let sections = skills.iter().flat_map(Unit::of_skill);
        let texts = sections.map(|section| section.in_file(&checkout));
        texts.collect()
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

impl Rights {
    /// Whether `text` is for each of them: what holds for one task alone is for its members.
    pub fn is_for(&self, text: &Text) -> bool {
        text.task.as_ref().is_none_or(|task| {
            let mut readers = self.readers.iter();
            readers.all(|reader| self.staffed.is_on(task, &reader.id))
        })
    }
}

/// What the memory holds as a [`Text`].
trait Remembered {
    /// It, for every member to read.
    fn remembered(&self) -> Text;
}

/// A part of a file of the company's checkout, or of a skill that lies elsewhere.
trait OfFile {
    fn in_file(&self, checkout: &Path) -> Text;
}

impl OfFile for Unit {
    /// It as the memory has it, with its file below `checkout`, where that is no whole path.
    fn in_file(&self, checkout: &Path) -> Text {
        let file = checkout.join(&self.file);
        Text {
            file: Some(file.canonicalize().unwrap_or(file)),
            ..self.remembered()
        }
    }
}

/// A decision as those who read it may have it.
struct Told<'d> {
    decision: &'d Decision,
    /// What the owner was asked, where they may have it.
    question: Option<String>,
    /// The owner's words, with a mark in the place of what they may not have.
    words: String,
    /// The repositories of each project.
    projects: &'d Projects,
}

impl Remembered for Told<'_> {
    fn remembered(&self) -> Text {
        let decision = self.decision;
        let asked = self.question.as_ref();
        let asked = asked.map(|question| format!("Asked: {question}\n"));
        let keeps = decision.keeps.as_ref();
        let keeps = keeps.map(|keeps| format!("\nKeeps for the owner: {keeps}"));
        Text {
            id: decision.id.to_string(),
            kind: TextKind::Decision,
            words: format!(
                "{}\"{}\"\nSettles: {}{}",
                asked.unwrap_or_default(),
                self.words,
                decision.settles,
                keeps.unwrap_or_default()
            ),
            moments: Vec::new(),
            from: Some(decision.at),
            reach: match (&decision.reach, &decision.task) {
                (Some(reach), _) => reach.level().to_string(),
                (None, Some(task)) => format!("not said, recorded in {task}"),
                (None, None) => "not said".to_owned(),
            },
            until: match &decision.reach {
                Some(reach) => reach.ends().to_string(),
                None => "its end is not said".to_owned(),
            },
            kept_by: None,
            task: decision.reaches_only().map(str::to_owned),
            repositories: match decision.reach.as_ref().map(Reach::level) {
                Some(Level::Repository(repo)) => vec![repo.to_string()],
                Some(Level::Project(name)) => self.projects.globs_of(name).to_vec(),
                Some(Level::Task { .. } | Level::Company) | None => Vec::new(),
            },
            says: Some(Says {
                words: self.words.clone(),
                settles: decision.settles.clone(),
            }),
            file: None,
        }
    }
}

impl Remembered for Standing {
    fn remembered(&self) -> Text {
        let topics = self.topics().map(|topic| match topic.is_when() {
            true => topic.question.clone(),
            false => format!("{}: {}", topic.topic, topic.question),
        });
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
            moments: topics.chain(event).collect(),
            from: Some(self.note.at),
            reach: match roles.is_empty() {
                true => "every member".to_owned(),
                false => format!("the roles {}", roles.join(", ")),
            },
            until: "until somebody ends it".to_owned(),
            kept_by: None,
            task: None,
            repositories: {
                let named = self.note.form.repositories.iter();
                named.map(|repo| repo.to_lowercase()).collect()
            },
            says: None,
            file: None,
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
            until: "until its text changes".to_owned(),
            kept_by: None,
            task: None,
            repositories: Vec::new(),
            says: None,
            file: None,
        }
    }
}

/// The texts, their descriptions and the vectors of both, for who searches them. The search's model runs in the program that asks
/// and in the one that makes the vectors, and never in the daemon, whose memory it would double.
pub struct Nearby {
    /// The texts.
    pub memories: Memories,
    /// The daemon's own folder of the store, with the descriptions and the vectors.
    pub state: PathBuf,
}

impl Nearby {
    /// The descriptions as they are kept now.
    pub(crate) fn descriptions(&self) -> Result<Descriptions, Refusal> {
        let path = self.state.join(Descriptions::FILE);
        Descriptions::open(path.clone())
            .map_err(|error| Refusal::new(format!("{}: {error}", path.display())))
    }

    /// The texts nearest to what is `asked` at `now`, of those that the members with these ids may all read.
    pub fn to(
        &self,
        asked: &Asked,
        now: Timestamp,
        members: &[String],
    ) -> Result<Nearest, Refusal> {
        let rights = self.memories.rights(members)?;
        let mut texts = self.memories.texts(now)?;
        texts.retain(|text| rights.may_read(text));
        let described = self.descriptions()?;
        let (of, lacking) = (texts.len(), described.lacking(&texts));
        let files = Vectors::of(&self.memories.build, &self.memories.home, &self.state)?;
        let passages = Passages::of(texts, &described).only(&asked.by);
        let near = Near::beside(passages, &files.0, Backend::HERE);
        let found = near
            .and_then(|near| near.by(asked.measure, &asked.words, asked.most, |_| true));
        Ok(Nearest {
            texts: found.map_err(Vectors::failed)?,
            of,
            lacking,
        })
    }
}

/// What a search of the texts is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The words.
    pub words: String,
    /// The most texts.
    pub most: usize,
    /// Which passages of a text count.
    pub by: Vec<By>,
    /// How they are held against the words.
    pub measure: Measure,
}

/// The files of this search: its model, and the vectors in a folder that it has to itself.
pub struct Vectors(SearchFiles);

impl Vectors {
    /// Those in `state`, the daemon's own folder of the store, by the model that `build` names and `home` holds.
    pub fn of(build: &Build, home: &Home, state: &Path) -> Result<Vectors, Refusal> {
        let folder = state.join(VECTORS);
        Ok(Vectors(SearchFiles::of(
            Encoding::of(build)?,
            home,
            &folder,
        )))
    }

    /// Makes the vectors that `passages` lack, and throws away those of no passage.
    pub fn keep(&self, passages: &[String]) -> Result<(), Refusal> {
        Search::keep(passages, &self.0, Backend::HERE).map_err(Vectors::failed)
    }

    /// The search over `passages` by the vectors that are kept.
    pub(crate) fn beside(&self, passages: Passages) -> Result<Near, Refusal> {
        Near::beside(passages, &self.0, Backend::HERE).map_err(Vectors::failed)
    }

    fn failed(error: SearchError) -> Refusal {
        Refusal::new(format!("the search of the memory: {error}"))
    }
}

/// The nearest texts, and how much of the memory has a description.
#[derive(Clone, Debug, PartialEq)]
pub struct Nearest {
    /// The texts, the nearest first.
    pub texts: Vec<Candidate>,
    /// How many the member may read.
    pub of: usize,
    /// How many of those no model described yet.
    pub lacking: usize,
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
    /// The digest of the passages whose vectors were made last, and of their file.
    pub encoded: Option<u64>,
}

impl Describes {
    /// Has the vectors of all passages made by a program that ends, so that nobody who searches waits for them.
    fn encode(
        &mut self,
        texts: Vec<Text>,
        described: &Descriptions,
    ) -> Result<(), Refusal> {
        let Nearby { memories, state } = &*self.nearby;
        let files = Vectors::of(&memories.build, &memories.home, state)?.0;
        if !files.stands() {
            return Ok(());
        }
        let passages = Passages::of(texts, described).numbered();
        let passages: Vec<String> =
            passages.into_iter().map(|passage| passage.text).collect();
        let mut digest = DefaultHasher::new();
        passages.hash(&mut digest);
        let vectors = files.vectors(Backend::HERE);
        vectors.hash(&mut digest);
        let digest = digest.finish();
        if self.encoded == Some(digest) && vectors.is_file() {
            return Ok(());
        }
        let failed = |why: &dyn fmt::Display| {
            Refusal::new(format!("the vectors of the memory are not made: {why}"))
        };
        let co = env::current_exe().map_err(|error| failed(&error))?;
        let argv = [co.display().to_string(), "memory".into(), "encode".into()];
        let input = serde_json::to_string(&passages).map_err(|error| failed(&error))?;
        let command = Command::new(argv, ENCODES).env(Env::current()).input(input);
        let done = self.runner.run(&command).map_err(|error| failed(&error))?;
        if done.code != Some(0) {
            return Err(failed(&done.said()));
        }
        self.encoded = Some(digest);
        Ok(())
    }

    /// Asks the next questions about those of `texts` that have no description.
    fn describe(
        &mut self,
        texts: &[Text],
        described: &mut Descriptions,
        now: Timestamp,
    ) -> Result<(), Refusal> {
        let unsaved =
            |error| Refusal::new(format!("a description was not kept: {error}"));
        let day = now.utc_day();
        let questions = described.questions(texts, day);
        if questions.is_empty() {
            return Ok(());
        }
        if described.paid(day) >= A_DAY {
            tracing::warn!(
                left = questions.len(),
                "co memory: the descriptions of today cost all that they may"
            );
            return Ok(());
        }
        let asked = &questions[..questions.len().min(BESIDE)];
        let (runner, home) = (&*self.runner, &self.nearby.memories.home);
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
            let dollars = match &answer {
                Ok(answer) => answer.spent.tokens.usd,
                // One that was ended may have cost all that it might.
                Err(error) => f64::from(error.cents(ONE).0) / 100.0,
            };
            described.pay(day, dollars).map_err(unsaved)?;
            match answer {
                Ok(answer) => {
                    described
                        .answered(question, &answer.text, day)
                        .map_err(unsaved)?;
                }
                Err(error) => {
                    // What the model was paid for and did not answer is a try of its texts; a dead model is no fault of theirs.
                    let paid = error.spent().is_some_and(|spent| spent.tokens.usd > 0.0);
                    if matches!(error, AgentError::Run(RunError::Timeout { .. })) {
                        described.timed_out(question, day).map_err(unsaved)?;
                    } else if paid {
                        described.answered(question, "", day).map_err(unsaved)?;
                    }
                    failed = Some(error);
                }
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
                self.left = !described.questions(texts, day).is_empty();
                Ok(())
            }
        }
    }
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
        if !MemoryToml::describes(&self.nearby.memories.build)? {
            return Ok(Vec::new());
        }
        let texts = self.nearby.memories.texts(now)?;
        let mut described = self.nearby.descriptions()?;
        described.forget_all_but(&texts).map_err(|error| {
            Refusal::new(format!("the descriptions are not kept: {error}"))
        })?;
        let said = self.describe(&texts, &mut described, now);
        // A new store is searched by its own words while its questions run, and by the situations after the last one.
        if !self.left || self.encoded.is_none() {
            self.encode(texts, &described)?;
        }
        said.map(|()| Vec::new())
    }
}
