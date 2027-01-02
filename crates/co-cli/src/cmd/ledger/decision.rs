//! `co decision`: the owner's words on record, for whom each holds and what ends it,
//! and the notes and members a new one
//! touches.

mod asked;
mod confirm;
mod flags;
mod listed;
mod none;
mod second;
mod show;
mod sort;
mod tie;
mod word;

use std::{
    collections::BTreeSet,
    fmt,
    path::PathBuf,
    slice,
    str::FromStr,
};

use clap::{
    ArgGroup,
    Args,
    Subcommand,
};
use co_core::{
    At,
    DecisionId,
    MANAGER,
    NoteId,
    OneLine as _,
    PullRequestRef,
    Refusal,
    TaskId,
    WordId,
    company::OWNER,
    daemon::{
        Daemon,
        ask,
    },
    pasted,
};
use co_github::Carry;
use co_ledger::{
    Projects,
    Signature,
    decisions::{
        self,
        Cuts as _,
        Decision,
        Draft,
        EntryId,
        Kept,
        Ledger,
        Level,
        Message,
        Moment,
        OwnRows,
        OwnerAsked,
        Part,
        Proof,
        Reader,
        Said,
        Saying,
        Sentence,
        Spoken,
        Texts,
        Wanted,
        Work,
    },
    notes::Notes,
};
use co_messages::{
    awaited::PutRoute,
    envelope::Outgoing,
    word::ShowRoute,
};
use co_review::{
    company::{
        Company,
        Pin,
    },
    holds::Untold,
    new_features::{
        Idle,
        Named,
        NewFeatures,
        Stands,
        Touches,
    },
    plan::{
        HandFile,
        Planned,
    },
    split::SplitAnswer,
    worded::{
        PlanChange,
        WordAnswer,
    },
};
use co_store::{
    order::Subtask,
    roster::{
        Directory,
        Roster,
    },
    store::{
        ReadStore,
        StoreError,
        Write,
    },
    task::{
        TaskFile,
        Tasks as _,
    },
};
use jiff::Timestamp;

pub use asked::Asked;
pub use confirm::{
    DecisionConfirm,
    ToConfirm,
    ToConfirmError,
};
pub use flags::{
    FlagError,
    ForRows,
    ReachFlags,
    Replaces,
    Until,
    Whom,
};
pub use listed::DecisionList;
pub use none::{
    Called,
    DecisionNone,
};
pub use show::DecisionShow;
pub use sort::DecisionSort;
pub use tie::DecisionTie;
pub use word::{
    DecisionWord,
    OtherwiseFlags,
    WordFlags,
};
pub(crate) use word::{
    PutDifferences,
    WordTold,
};

use show::Whole;

use super::{
    Office,
    Pen,
    RECORDS,
};
use crate::cmd::msg::{
    ANSWER,
    BodyFile,
};

/// `co decision`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum DecisionCommand {
    /// Manager: record the owner's decision word for word. It also goes to memory. Others use
    /// `co memory propose --kind decision`.
    Add(Box<DecisionAdd>),
    /// Correct when the owner said a recorded decision; its own row stays as written.
    Fix(DecisionFix),
    /// Manager or the task's lead: say what a recorded decision asks to be built; the last word counts.
    Work(DecisionWork),
    /// Manager, or the lead of the order's task or of the row's: give each sentence of an order a place, and say for a row what
    /// will be otherwise than the words. Without a flag it asks the owner again what did not reach them.
    Word(DecisionWord),
    /// The second person, the task's lead for a manager's word or a manager for the lead's: confirm that a decision
    /// asks for nothing to be built, that a line of the owner's words holds no decision, or that an older decision settles what an
    /// order is done otherwise in; `--doubt` asks the owner.
    Confirm(DecisionConfirm),
    /// Manager: say why a line of the owner's words in a task's intake holds no decision: `question`, `confirms P-…` or
    /// `rule <where>`. The line leaves `co next` once a second person confirms it.
    None(DecisionNone),
    /// Manager: say for whom recorded decisions hold and what ends them; the last word counts.
    Sort(DecisionSort),
    /// Manager: end a decision whose event happened, or that fell away.
    End(DecisionEnd),
    /// The decisions that hold for a task, one of its rows, a repository, a project or the company, a line each.
    List(DecisionList),
    /// One decision whole: the owner's words, what it settles, for whom, until when, and whether it holds.
    Show(DecisionShow),
    /// Manager: find the message in your chat behind each decision that was recorded from a copy of the owner's words, and read
    /// those that say more than their copy.
    Tie(DecisionTie),
}

/// `co decision add`. While one of `--for`, `--rows`, `--ends`, `--replaces` and what the words ask to be built is
/// missing it records nothing, and prints what each asks and the decisions nearest to it.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("words_from").required(true).args(["words", "words_file", "word", "message"])))]
pub struct DecisionAdd {
    /// When the owner said it: 2026-11-26 or 2026-11-26T23:40Z. A --word knows its own time.
    #[arg(long, required_unless_present_any = ["word", "message"], conflicts_with_all = ["word", "message"])]
    pub said: Option<Said>,
    /// file:line; a .tasks/ line must quote the words. A --word is its own source.
    #[arg(long, required_unless_present_any = ["word", "message"], conflicts_with_all = ["word", "message"])]
    pub source: Option<decisions::Source>,
    /// What was decided, in one line, in the words a re-ask would use. Who gives it says that the words settle something.
    #[arg(long)]
    pub settles: Option<String>,
    /// The task that records it; without it, the one its --features open.
    #[arg(long)]
    pub task: Option<TaskId>,
    /// For whom it holds, and until when.
    #[command(flatten)]
    pub reach: ReachFlags,
    /// The decision it replaces, P-…, or none.
    #[arg(long, alias = "supersedes")]
    pub replaces: Option<Replaces>,
    /// What stays the owner's to decide where it holds, such as `each deploy to production`: `co ask --kept-by P-…` then
    /// puts a question about it straight on the owner's list.
    #[arg(long)]
    pub keeps: Option<String>,
    /// The features of a `spec.md` that the words touch and whose sentences stay: `Talk, T-0002/Files`; or none, where
    /// they ask for nothing to be built.
    #[arg(long)]
    pub feature: Option<Touches>,
    /// A TOML file of the features the words ask for, each with the task or subtask that builds it. Without it and
    /// --feature the command prints what the file holds.
    #[arg(long)]
    pub features: Option<PathBuf>,
    /// The part of the owner's words that a feature answers, `Talk=say it once`, as he said them on the line --source
    /// cites; once for each feature.
    #[arg(long, value_name = "FEATURE=WORDS")]
    pub asked: Vec<Part>,
    /// With --features: why no other split of the plan their rows go to delivers sooner in solid quality. Without it
    /// the next write of that plan owes the answer.
    #[arg(long, requires = "features")]
    pub split_file: Option<BodyFile>,
    /// The owner's words, verbatim.
    #[arg(long)]
    pub words: Option<String>,
    /// The owner's words, verbatim, from a file; - reads standard input.
    #[arg(long)]
    pub words_file: Option<BodyFile>,
    /// The owner's word from the page, W-…: what the owner typed in it, as this Mac's own log holds it.
    #[arg(long)]
    pub word: Option<WordId>,
    /// The words of the owner's message in your chat that this is about, as they stand there: `co` keeps the whole message
    /// from there, with its time, and writes its line into the task's intake.
    #[arg(long, value_name = "HIS WORDS")]
    pub message: Option<String>,
    /// What the owner was asked in the chat, where the words alone say too little. Readers see it before the words.
    #[arg(long, value_name = "QUESTION", conflicts_with = "item")]
    pub on: Option<String>,
    /// The number of the item on the owner's list that the words answer, answered already or not: it is copied as it was put.
    #[arg(long, value_name = "N")]
    pub item: Option<u32>,
    /// What of the message or the question is not for every member: words on a task whose texts stay with its members, as
    /// `T-0001=<words>`, or `none` once you have read all of it.
    #[arg(long, value_name = "TASK=WORDS")]
    pub keep: Vec<Keep>,
    /// Where each sentence goes, and what will be otherwise.
    #[command(flatten)]
    pub says: WordFlags,
}

/// What of a text is not for every member, as somebody who read all of it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keep {
    /// Nothing.
    Nothing,
    /// These words.
    Words(KeptWords),
}

impl FromStr for Keep {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Keep, Refusal> {
        match text {
            "none" => Ok(Keep::Nothing),
            words => words.parse().map(Keep::Words),
        }
    }
}

impl fmt::Display for Keep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Keep::Nothing => f.write_str("none"),
            Keep::Words(KeptWords { task, words }) => write!(f, "{task}={words}"),
        }
    }
}

/// Words of a message on a task whose texts stay with its members, as `T-0001=<words>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptWords {
    task: TaskId,
    words: String,
}

impl FromStr for KeptWords {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<KeptWords, Refusal> {
        let (task, words) = text.split_once('=').ok_or_else(|| {
            Refusal::new(format!("{text:?} names no task: write `T-0001=<words>`"))
        })?;
        let task = task.parse().map_err(Refusal::of)?;
        let words = words.to_owned();
        Ok(KeptWords { task, words })
    }
}

/// The owner's words a decision is recorded with, and where they stand.
#[derive(Clone)]
struct Given {
    said: Said,
    /// The line that holds them; none for a message, whose line this writes.
    source: Option<decisions::Source>,
    words: String,
    /// The message of the manager's chat that they are.
    message: Option<Message>,
    /// What the owner was asked.
    question: Option<OwnerAsked>,
    /// The word from the page that holds them.
    word: Option<Spoken>,
}

/// `co decision fix`.
#[derive(Debug, Args)]
pub struct DecisionFix {
    /// P-….
    pub id: DecisionId,
    /// When the owner said it: 2026-11-26 or 2026-11-26T23:40Z.
    #[arg(long)]
    pub said: Said,
}

/// `co decision work`.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("work").required(true).multiple(true).args(["feature", "features"])))]
pub struct DecisionWork {
    /// P-….
    pub id: DecisionId,
    /// The features of a `spec.md` that its words touch and whose sentences stay: `Talk, T-0002/Files`; or none, where
    /// they ask for nothing to be built.
    #[arg(long)]
    pub feature: Option<Touches>,
    /// A TOML file of the features the words ask for, each with the task or subtask that builds it, as
    /// `co decision add` prints it.
    #[arg(long)]
    pub features: Option<PathBuf>,
    /// The part of the owner's words that a feature answers, `Talk=say it once`, as he said them on the line its
    /// source cites; once for each feature.
    #[arg(long, value_name = "FEATURE=WORDS")]
    pub asked: Vec<Part>,
    /// With --features: why no other split of the plan their rows go to delivers sooner in solid quality. Without it
    /// the next write of that plan owes the answer.
    #[arg(long, requires = "features")]
    pub split_file: Option<BodyFile>,
    /// Where each sentence goes, and what will be otherwise.
    #[command(flatten)]
    pub says: WordFlags,
}

/// `co decision end`.
#[derive(Debug, Args)]
pub struct DecisionEnd {
    /// P-….
    pub id: DecisionId,
    /// Why it is over, in one line.
    #[arg(long)]
    pub why: String,
}

/// What `co decision add` answers.
#[derive(Debug)]
pub enum Added {
    /// Nothing is recorded: an answer is missing.
    Asked(Asked),
    /// It is recorded.
    Recorded(Box<Recorded>),
}

/// What `co decision work` wrote.
#[derive(Debug)]
pub struct Worked {
    /// The decision, as it reads now.
    pub decision: Decision,
    /// The task its new features went to, with the files written there.
    pub planned: Option<(TaskId, Vec<Planned>)>,
    /// The features it names that stand and that no open row builds.
    pub idle: Vec<Idle>,
    /// The owner's sentences on its line that no point takes up.
    pub untaken: Untaken,
    /// The word on it that came with it; none where it owes none.
    pub word: Option<WordTold>,
    /// The other orders behind its new rows that lack a word, a line each.
    pub beside: String,
}

impl fmt::Display for Worked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = self.decision.id;
        writeln!(f, "{id}: recorded")?;
        for point in self.decision.points() {
            writeln!(f, "{point}")?;
        }
        match &self.word {
            Some(word) => word.fmt(f)?,
            None => self.untaken.fmt(f)?,
        }
        f.write_str(&self.beside)?;
        Unbuilt(id, &self.idle).fmt(f)
    }
}

/// The owner's sentences on a decision's line that no point takes up, where it asks for features; none where it asks
/// for nothing.
#[derive(Debug, Default)]
pub struct Untaken(Vec<String>);

impl Untaken {
    /// Those of `said`, the whole line `decision` cites, beside the points of the other decisions of `ledger` from it.
    fn of(ledger: &Ledger, decision: &Decision, said: &str) -> Untaken {
        match &decision.wanted {
            Some(Wanted::Features(_)) => Untaken(
                ledger
                    .untaken(decision, said)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            ),
            Some(Wanted::Nothing | Wanted::Unsaid) | None => Untaken::default(),
        }
    }
}

impl fmt::Display for Untaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Untaken(sentences) = self;
        if sentences.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "No point takes up these words of {OWNER}: give each to a feature with --asked, or to a feature of its own."
        )?;
        for sentence in sentences {
            writeln!(f, "> {sentence}")?;
        }
        Ok(())
    }
}

/// The features a decision names that no open row builds, a line each: the row that built it, or the command that gives
/// it one.
struct Unbuilt<'u>(DecisionId, &'u [Idle]);

impl fmt::Display for Unbuilt<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unbuilt(id, idle) = self;
        for Idle { feature, stands } in *idle {
            match stands {
                Stands::Missing => writeln!(
                    f,
                    "`{feature}`: no row builds it. `co decision work {id} --features <file>` gives it one."
                ),
                Stands::Done(None) => {
                    writeln!(f, "`{feature}`: it stands since before the task's rows.")
                }
                Stands::Done(Some((row, None))) => {
                    writeln!(f, "`{feature}`: {row} built it.")
                }
                Stands::Done(Some((row, Some(at)))) => {
                    writeln!(f, "`{feature}`: {row} built it, done since {at}.")
                }
            }?;
        }
        Ok(())
    }
}

/// A decision `co decision add` recorded, and what it did to the notes.
#[derive(Debug)]
pub struct Recorded {
    /// The texts behind it, as whoever records it reads them.
    pub texts: Texts,
    /// How sure it is that the owner typed its words.
    pub proof: Proof,
    /// The decision.
    pub decision: Decision,
    /// An open row under the decision it replaces, for each member who has one and none that it holds for itself: no
    /// list of new decisions tells them.
    pub released: Vec<Released>,
    /// The shown notes that rest on the decision it replaces, which went back to their reader.
    pub rechecked: Vec<NoteId>,
    /// The other live notes nearest to it by their words, best first, each with its text on one line.
    pub near: Vec<(NoteId, String)>,
    /// The task its new features went to, with the files written there.
    pub planned: Option<(TaskId, Vec<Planned>)>,
    /// The features it names that stand and that no open row builds.
    pub idle: Vec<Idle>,
    /// The session of its task's lead, who hears that it asks for nothing to be built; none where it asks for some, or
    /// the lead recorded it.
    pub lead: Option<String>,
    /// The owner's sentences on its line that no point takes up.
    pub untaken: Untaken,
    /// The word on it that came with it; none where it owes none.
    pub word: Option<WordTold>,
    /// The sentences that it says ask for nothing to be built, as the lead may have them.
    pub without_work: Vec<String>,
    /// The other orders behind its new rows that lack a word, a line each.
    pub beside: String,
}

/// An open row that a replaced decision held for, and the new one does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Released {
    /// The row.
    pub row: Subtask,
    /// Where its member reads a word about it.
    pub address: String,
}

impl fmt::Display for Recorded {
    /// The decision whole, so its words stand beside the line that sums them up, then a line for each note.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let decision = &self.decision;
        write!(
            f,
            "{}",
            Whole {
                decision,
                texts: &self.texts,
                message: decision.message.as_ref(),
                proof: self.proof,
                today: None,
                hold: None
            }
        )?;
        for id in &self.rechecked {
            writeln!(
                f,
                "{id} rested on what this replaces: its reader judges it again"
            )?;
        }
        if !self.near.is_empty() {
            writeln!(
                f,
                "Notes nearest to it. Does each still hold? If not: co note recheck N-… or co note end N-…, with --because."
            )?;
        }
        for (id, text) in &self.near {
            writeln!(f, "{id} {text}")?;
        }
        match &self.word {
            Some(word) => word.fmt(f)?,
            None => self.untaken.fmt(f)?,
        }
        f.write_str(&self.beside)?;
        Unbuilt(decision.id, &self.idle).fmt(f)
    }
}

/// The plan that a write of new features changed, before and after it, with its task.
fn rows_of(planned: Option<&(TaskId, Vec<Planned>)>) -> Option<PlanChange<'_>> {
    let (task, planned) = planned?;
    let plan = planned.iter().find(|one| one.file == HandFile::Plan)?;
    Some(PlanChange {
        task,
        before: &plan.before,
        after: &plan.after,
    })
}

impl DecisionAdd {
    /// The owner's words, as given or as `daemon` holds the word they stand in.
    fn given(
        &self,
        office: &Pen<'_>,
        daemon: &dyn Daemon,
        typed: impl FnOnce(&str) -> Result<Message, Refusal>,
    ) -> Result<Given, Refusal> {
        let approvals = &office.config.approvals;
        let question = match (&self.on, self.item) {
            (Some(text), _) => Some(OwnerAsked {
                item: None,
                task: None,
                text: approvals.cut(text.trim()),
                kept: Vec::new(),
            }),
            (None, Some(n)) => {
                let put = ask::<PutRoute>(daemon, &n, ANSWER)?;
                Some(OwnerAsked {
                    item: Some(n),
                    task: put.task,
                    text: approvals.cut(&put.text),
                    kept: Vec::new(),
                })
            }
            (None, None) => None,
        };
        let given = self.words_given(office, daemon, typed)?;
        self.keeping(Given { question, ..given })
    }

    /// Each sentence that the owner typed where `given` stands, by its number.
    fn sentences(
        &self,
        given: &Given,
        write: &Write<'_>,
    ) -> Result<Vec<String>, Refusal> {
        let typed = match (&given.message, &given.source) {
            (Some(message), _) => message.own(),
            (None, Some(source)) => source.said(write, &given.words)?,
            (None, None) => given.words.clone(),
        };
        let sentences = Sentence::all(&typed).into_iter();
        Ok(sentences
            .map(|one| format!("{}. {}", one.number, one.text.one_line()))
            .collect())
    }

    /// `given` with each part that `--keep` names marked in the message or the question that holds it.
    fn keeping(&self, mut given: Given) -> Result<Given, Refusal> {
        let words = self.keep.iter().filter_map(|keep| match keep {
            Keep::Nothing => None,
            Keep::Words(words) => Some(words),
        });
        for KeptWords { task, words } in words {
            let marks = |text: &str, kept: &mut Vec<Kept>| {
                let found = Kept::of(task, words, text);
                kept.extend(found.clone());
                found.is_some()
            };
            let message = given.message.as_mut();
            let message = message.is_some_and(|one| marks(&one.text, &mut one.kept));
            let question = given.question.as_mut();
            let question = question.is_some_and(|one| marks(&one.text, &mut one.kept));
            if !message && !question {
                return Err(Refusal::new(format!(
                    "neither the message nor the question holds {words:?}: copy the words as they stand there"
                )));
            }
        }
        Ok(given)
    }

    /// The owner's words, without the question.
    fn words_given(
        &self,
        office: &Pen<'_>,
        daemon: &dyn Daemon,
        typed: impl FnOnce(&str) -> Result<Message, Refusal>,
    ) -> Result<Given, Refusal> {
        if let Some(named) = &self.message {
            let read = typed(named)?;
            let message = Message {
                text: office.config.approvals.cut(&read.text),
                ..read
            };
            let words = match *named == message.id.to_string() {
                true => Self::of_all(&message)?,
                false => named.clone(),
            };
            return Ok(Given {
                said: message.at.into(),
                source: None,
                words,
                message: Some(message),
                question: None,
                word: None,
            });
        }
        if let Some(id) = &self.word {
            let word = ask::<ShowRoute>(daemon, id, ANSWER)?;
            return Ok(Given {
                said: word.at.into(),
                source: Some(word.id.into()),
                message: None,
                question: None,
                words: word.quote()?.to_owned(),
                word: Some(Spoken {
                    id: word.id,
                    sentence: word.sentence,
                    way: word.way,
                }),
            });
        }
        let words = match (&self.words, &self.words_file) {
            (Some(words), _) => words.clone(),
            (None, Some(file)) => file.read()?,
            (None, None) => {
                return Err(Refusal::new(
                    "a decision needs --message, --words, --words-file or --word",
                ))
            }
        };
        match (self.said, &self.source) {
            (Some(said), Some(source)) => Ok(Given {
                said,
                source: Some(source.clone()),
                message: None,
                question: None,
                words,
                word: None,
            }),
            (None, _) | (_, None) => Err(Refusal::new(
                "a decision needs --said and --source, --message or --word",
            )),
        }
    }

    /// The words of a decision on all of `message`. Refused where it links several requests, since a yes to one of them would
    /// count for each.
    fn of_all(message: &Message) -> Result<String, Refusal> {
        let words = message.own();
        let linked: BTreeSet<String> = PullRequestRef::linked(&words)
            .map(|pr| pr.to_string())
            .collect();
        match linked.len() > 1 {
            true => Err(Refusal::new(format!(
                "{} links {} requests: give --message the words about one of them",
                message.id,
                linked.len()
            ))),
            false => Ok(words),
        }
    }

    /// Whether --message names `message` by its id.
    fn names_all(&self, message: &Message) -> bool {
        self.message.as_ref() == Some(&message.id.to_string())
    }

    /// The message and the question, where they hold more than the words that --message names and nobody said yet, with --keep,
    /// what of them is not for every member: whoever records them reads them whole first.
    fn to_read(&self, given: &Given, before: &Ledger) -> Option<String> {
        if !self.keep.is_empty() {
            return None;
        }
        let message = given.message.as_ref().filter(|message| {
            let is_named = !self.names_all(message)
                && message.text.one_line() == given.words.one_line();
            !is_named && before.keep(message).is_some()
        });
        let question = given.question.as_ref().filter(|_| self.item.is_some());
        let texts = [
            question.map(|one| one.text.as_str()),
            message.map(|one| one.text.as_str()),
        ];
        let texts: Vec<&str> = texts.into_iter().flatten().collect();
        (!texts.is_empty()).then(|| texts.join("\n\n"))
    }

    /// The line of `intake`, that of `task`, which quotes `words`, said at `at` when `asked`: the one that stands there already,
    /// else a new one at the end.
    fn line_of(
        &self,
        (write, task): (&mut Write<'_>, &TaskId),
        (at, words): (At, &str),
        intake: String,
        asked: Option<&str>,
    ) -> Result<decisions::Source, Refusal> {
        let said: Said = at.into();
        // The same words may be another answer, so the minute counts where the line has one.
        let minute = |at: At| Timestamp::from(at).as_second() / 60;
        let held = Saying::all(&intake).into_iter().find(|saying| {
            saying.said.day() == said.day()
                && saying
                    .said
                    .moment()
                    .is_none_or(|moment| minute(moment) == minute(at))
                && saying.words.one_line() == words.one_line()
        });
        let number = match held {
            Some(saying) => saying.number,
            None => {
                let about = match (asked, self.item) {
                    // A bracket of its own would end the line's.
                    (Some(asked), _) => {
                        Some(asked.one_line().replace('(', "[").replace(')', "]"))
                    }
                    (None, Some(n)) => Some(format!("item {n}")),
                    (None, None) => None,
                };
                let about = about.map(|about| format!(" ({about})"));
                let line = format!(
                    "- **{OWNER}, {said}, chat**{}: \"{}\"\n",
                    about.unwrap_or_default(),
                    words.one_line()
                );
                let mut text = intake;
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                let number = text.lines().count() + 1;
                text += &line;
                write.replace(
                    task.as_str(),
                    TaskFile::Intake,
                    |_| Ok::<_, StoreError>(text),
                    TaskFile::Intake.name(),
                )?;
                number
            }
        };
        decisions::Source::intake(task.as_str(), number)
            .ok_or_else(|| Refusal::new("a line of an intake counts from 1"))
    }

    /// Records the decision under the store lock, the caller checked as the manager first, and sends each shown note
    /// that rests on the decision it replaces back to its reader; the others nearest to it are named. A line of the
    /// notes log that does not read is logged and keeps no decision out. While an answer is missing it records nothing
    /// and asks. The features it names are written with the work that builds them, in the same write; `pin` gives the
    /// commit a task opened for them is pinned to.
    pub fn run(
        self,
        office: &Pen<'_>,
        daemon: &dyn Daemon,
        typed: impl FnOnce(&str) -> Result<Message, Refusal>,
        pin: impl FnOnce() -> Result<Pin, Refusal>,
    ) -> Result<Added, Refusal> {
        let given = self.given(office, daemon, typed)?;
        let closed = office.build.closed_tasks().map_err(Refusal::of)?;
        let new = self
            .features
            .as_deref()
            .map(NewFeatures::read)
            .transpose()?;
        let split = self.split_file.as_ref().map(BodyFile::read).transpose()?;
        let split = split
            .as_deref()
            .map_or(SplitAnswer::Owed, SplitAnswer::Given);
        let opens = new.as_ref().is_some_and(NewFeatures::opens);
        let reach = match opens && self.task.is_none() {
            // The task that records it has no number yet.
            true => None,
            false => self.reach.reach(self.task.as_ref())?,
        };
        let projects = Projects::of(office.build)?;
        let pin = opens.then(pin).transpose()?;
        let mut company = office.company();
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let mut given = given.clone();
            let before = Ledger::of(write)?;
            let message = given.message.take();
            let message = message.map(|read| before.kept(read, &office.config.approvals));
            given.message = message.transpose()?;
            let read = self.to_read(&given, &before);
            let built = self.feature.is_some() || new.is_some();
            let answered = !self.reach.lacks() && self.replaces.is_some() && built && read.is_none();
            let Some(settles) = self.settles.as_ref().filter(|_| answered) else {
                let sentences = match office.config.routing.asks_word {
                    true => self.sentences(&given, write)?,
                    false => Vec::new(),
                };
                return Ok(Added::Asked(self.asks((&given.words, read), sentences, &before, office)?));
            };
            let stays = self.feature.as_ref().map_or(&[][..], |Touches(stays)| stays);
            let added = new.as_ref().map(|new| (new, pin.as_ref()));
            let Named { features, task, idle } = company.name_features(write, self.task.as_ref(), stays, added)?;
            let own = self.task.as_ref().or(task.as_ref().filter(|_| opens));
            let reach = match reach.clone() {
                Some(reach) => Some(reach),
                None => self.reach.reach(own)?,
            };
            let unmarked = |kept: TaskId| {
                Refusal::new(format!(
                    "the message or the question speaks of {kept}, whose texts stay with its members: give those words to --keep \"{kept}=<words>\""
                ))
            };
            let anybody = Reader::anybody(closed.clone());
            // A decision for a closed task alone is read by its members alone.
            let of_own = reach.as_ref().is_some_and(
                |reach| matches!(reach.level(), Level::Task { task, .. } if Some(task) == own),
            );
            let reads = match own.filter(|_| of_own) {
                Some(own) => Reader::members(own, closed.clone()),
                None => Reader::anybody(closed.clone()),
            };
            if let Some(message) = &given.message {
                anybody.reads(&message.text, &message.kept).map_err(unmarked)?;
            }
            if let Some(question) = &given.question {
                anybody.reads(&question.text, &question.kept).map_err(unmarked)?;
            }
            // What of the message the readers of this decision have, for the parts that its features answer.
            let mut of_message = None;
            let source = match (&given.source, &given.message) {
                (Some(source), _) => source.clone(),
                (None, Some(message)) => {
                    let own = own.ok_or_else(|| {
                        Refusal::new("a message is written into the intake of a task: name it with --task")
                    })?;
                    let stays = before.stays_with(message, &reads);
                    let is_whole = self.names_all(message);
                    let shown = match &stays {
                        Some(task) if is_whole => {
                            return Err(Refusal::new(format!(
                                "the message stays with the members of {task}: name with --message the words of it that are for all who read \
                                 this decision"
                            )))
                        }
                        Some(_) => given.words.clone(),
                        None => pasted::without(&reads.reads(&message.text, &message.kept).map_err(unmarked)?),
                    };
                    if is_whole {
                        given.words = shown.clone();
                    } else if message.words_for(&given.words, &reads).one_line() != given.words.one_line() {
                        return Err(Refusal::new(
                            "the words of this decision hold some that --keep names, and every reader of it gets them: name with \
                             --message those around them",
                        ));
                    }
                    let asked = given.question.as_ref().filter(|asked| asked.item.is_none());
                    let asked = asked.map(|asked| reads.reads(&asked.text, &asked.kept));
                    let asked = asked.transpose().map_err(unmarked)?;
                    let cited = before.on_message(&message.id).filter(|one| one.task.as_deref() == Some(own.as_str()));
                    let intake = write.text(own.as_str(), TaskFile::Intake)?;
                    let cited = cited.map(|one| &one.source).find(|source| source.quotes(&intake, &given.words));
                    let source = match cited {
                        Some(cited) => cited.clone(),
                        None => self.line_of((write, own), (message.at, &shown), intake, asked.as_deref())?,
                    };
                    of_message = Some(shown);
                    source
                }
                (None, None) => return Err(Refusal::new("a decision needs --source, --word or --message")),
            };
            let draft = Draft {
                said: given.said,
                words: given.words.clone(),
                settles: settles.clone(),
                task: own.map(ToString::to_string),
                source: source.clone(),
                supersedes: self.replaces.and_then(Replaces::decision),
                reach,
                keeps: self.keeps.clone(),
                wanted: Some(features.into()),
                word: given.word.clone(),
                message: given.message.as_ref().map(|message| message.id.clone()),
                question: given.question.clone(),
                owes_word: office.config.routing.asks_word,
            };
            let said = match of_message {
                Some(shown) => shown,
                None => source.said(&*write, &given.words)?,
            };
            let checked = draft.checked(&office.config.approvals, &*write)?.by(office.caller()?);
            let checked = checked.answering(&said, &self.asked)?;
            let ledger = Ledger::of(write)?;
            let (decision, line) = ledger.add(checked, office.now)?;
            let untaken = Untaken::of(&ledger, &decision, &said);
            let kept = given.message.as_ref().and_then(|message| ledger.keep(message));
            write.add_rows(&Vec::from_iter(kept.into_iter().chain([line])), "decision")?;
            office.end_marked(write, &before)?;
            office.hide_cited(write, given.message.iter().map(|message| &message.id))?;
            let notes = Notes::legible(write)?;
            let mut rechecked = Vec::new();
            if let Some(old) = decision.supersedes {
                let by = office.caller()?;
                let signature = Signature {
                    by: &by,
                    at: office.now,
                };
                let replaced = (old, decision.id);
                let (lines, back) =
                    notes.decision_replaced(replaced, signature, &office.config.approvals)?;
                rechecked = back;
                write.add_rows(&lines, "notes a decision touches")?;
            }
            // None that this write ended or sent back: only live ones are near.
            let near = Notes::legible(write)?
                .near(&format!("{} {}", decision.settles, decision.words))
                .iter()
                .map(|near| &near.note.note)
                .take(RECORDS)
                .map(|note| (note.id, note.form.text.to_string().one_line()))
                .collect();
            let replaced = decision.supersedes.and_then(|old| ledger.recorded(old));
            // What this one marks is gone from the pages of the others on its message too.
            let beside = given.message.iter().flat_map(|message| before.on_message(&message.id));
            office.print_pages(write, [Some(&decision), replaced].into_iter().flatten().chain(beside))?;
            let planned = match (task, &new) {
                (Some(task), Some(new)) => {
                    let planned = company.write_features(write, &task, (new, split, WordAnswer::Beside), Some(decision.id))?;
                    Some((task, planned))
                }
                _ => None,
            };
            if !decision.owes_word {
                office.says_nothing(&self.says)?;
            }
            let word = decision
                .owes_word
                .then(|| office.word_with(write, decision.id, &self.says, rows_of(planned.as_ref())))
                .transpose()?;
            // Read last: it may name a task or a row that this write adds.
            if let Some(reach) = &decision.reach {
                reach.check(&*write, &projects)?;
            }
            let after = Ledger::of(write)?;
            let released = replaced
                .map(|old| office.released(old, &decision, &projects))
                .transpose()?;
            let lead = match &decision.wanted {
                Some(Wanted::Nothing) => office.other_lead(decision.task.as_deref())?,
                _ => None,
            };
            let lead_of = match decision.task.as_deref().map(str::parse).transpose() {
                Ok(Some(task)) => Some(task),
                _ => None,
            };
            let of_lead = match &lead_of {
                Some(task) => Reader::members(task, closed.clone()),
                None => Reader::anybody(closed.clone()),
            };
            let typed = after.typed_for(&decision, &*write, &of_lead);
            let without_work = word.iter().flat_map(|word| word.without_work(&typed)).collect();
            let reads = office.reads()?;
            let word = word.map(|word| WordTold::of(&word, &after, &*write, &reads));
            let beside = match rows_of(planned.as_ref()) {
                Some(rows) if office.config.routing.asks_word => rows.unsaid_beside(decision.id, &after, write),
                _ => String::new(),
            };
            Ok(Added::Recorded(Box::new(Recorded {
                without_work,
                beside,
                texts: after.texts(&decision, &*write, &Reader::owner()),
                proof: after.proof(&decision),
                released: released.unwrap_or_default(),
                decision,
                rechecked,
                near,
                planned,
                idle,
                lead,
                untaken,
                word,
            })))
        })
    }
}

impl DecisionFix {
    /// Records the corrected time under the store lock, the caller checked as the manager first; prints the
    /// decision's line as every read now prints it.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let ledger = Ledger::of(write)?;
            let (decision, line) = ledger.correct(self.id, self.said, office.now)?;
            write.add_rows(&[line], "decision fixed")?;
            office.print_pages(write, [&decision])?;
            Ok(format!("{}\n", decision.line()))
        })
    }
}

impl DecisionWork {
    /// Records under the store lock what the decision asks to be built, and writes its new features with their work in
    /// the same write; `pin` gives the commit a task opened for them is pinned to. The caller is a manager, or leads the
    /// task that recorded it.
    pub fn run(
        self,
        office: &Pen<'_>,
        pin: impl FnOnce() -> Result<Pin, Refusal>,
    ) -> Result<Worked, Refusal> {
        let new = self
            .features
            .as_deref()
            .map(NewFeatures::read)
            .transpose()?;
        let split = self.split_file.as_ref().map(BodyFile::read).transpose()?;
        let split = split
            .as_deref()
            .map_or(SplitAnswer::Owed, SplitAnswer::Given);
        let pin = new
            .as_ref()
            .filter(|new| new.opens())
            .map(|_| pin())
            .transpose()?;
        let mut company = office.company();
        office.store.write(|write| {
            let ledger = Ledger::of(write)?;
            let own = ledger
                .recorded(self.id)
                .and_then(|decision| decision.task.clone());
            let own: Option<TaskId> = own
                .map(|task| task.parse())
                .transpose()
                .map_err(Refusal::of)?;
            office.leads(own.as_ref())?;
            let stays = self
                .feature
                .as_ref()
                .map_or(&[][..], |Touches(stays)| stays);
            let added = new.as_ref().map(|new| (new, pin.as_ref()));
            let Named {
                features,
                task,
                idle,
            } = company.name_features(write, own.as_ref(), stays, added)?;
            let by = office.caller()?;
            let signature = Signature {
                by: &by,
                at: office.now,
            };
            let recorded = ledger.recorded(self.id).ok_or_else(|| {
                Refusal::new(format!("{} is no decision of the ledger", self.id))
            })?;
            let said = recorded.source.said(&*write, &recorded.words)?;
            let wanted = (features.into(), self.asked.as_slice());
            let (decision, line) = ledger.want(self.id, wanted, &said, signature)?;
            let untaken = Untaken::of(&ledger, &decision, &said);
            write.add_rows(&[line], "what a decision asks to be built")?;
            let planned = match (task, &new) {
                (Some(task), Some(new)) => {
                    let planned = company.write_features(
                        write,
                        &task,
                        (new, split, WordAnswer::Beside),
                        Some(self.id),
                    )?;
                    Some((task, planned))
                }
                _ => None,
            };
            if !decision.owes_word {
                office.says_nothing(&self.says)?;
            }
            let word = decision
                .owes_word
                .then(|| {
                    office.word_with(
                        write,
                        self.id,
                        &self.says,
                        rows_of(planned.as_ref()),
                    )
                })
                .transpose()?;
            let after = Ledger::of(write)?;
            let reads = office.reads()?;
            let word = word.map(|word| WordTold::of(&word, &after, &*write, &reads));
            let beside = match rows_of(planned.as_ref()) {
                Some(rows) if office.config.routing.asks_word => {
                    rows.unsaid_beside(self.id, &after, write)
                }
                _ => String::new(),
            };
            Ok(Worked {
                beside,
                decision,
                planned,
                idle,
                untaken,
                word,
            })
        })
    }
}

impl DecisionEnd {
    /// Ends the decision under the store lock, the caller checked as the manager first; prints that it is over.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let ledger = Ledger::of(write)?;
            let approvals = &office.config.approvals;
            let by = office.caller()?;
            let signature = Signature {
                by: &by,
                at: office.now,
            };
            let line = ledger.end(self.id, &self.why, signature, approvals)?;
            write.add_rows(&[line], "decision ended")?;
            let why = format!("{} is over: {}", self.id, self.why);
            let notes = Notes::legible(write)?;
            let lines = notes.end_judged(self.id, &why, signature, approvals)?;
            write.add_rows(&lines, "notes a decision touches")?;
            office.print_pages(write, ledger.recorded(self.id))?;
            Ok(format!("{} is over: {}\n", self.id, self.why))
        })
    }
}

impl Pen<'_> {
    /// The moment at which decisions are asked whether they hold.
    fn moment(&self) -> Moment<'_, ReadStore> {
        Moment::at(self.office.store, self.today())
    }

    /// Puts the marks of each of `messages` into the lines that its decisions cite, for who reads the intake that holds them: a
    /// line that was written before a mark has the words still.
    fn hide_cited<'m>(
        &self,
        write: &mut Write<'_>,
        messages: impl IntoIterator<Item = &'m EntryId>,
    ) -> Result<(), Refusal> {
        let closed = self.build.closed_tasks().map_err(Refusal::of)?;
        let ledger = Ledger::of(write)?;
        for id in messages {
            for decision in ledger.on_message(id) {
                let of = decision.source.task();
                let of = of.and_then(|task| task.parse::<TaskId>().ok());
                let Some((task, message)) = of.zip(ledger.message_of(decision)) else {
                    continue;
                };
                let intake = write.text(task.as_str(), TaskFile::Intake)?;
                let cites = |saying: &Saying| {
                    decisions::Source::intake(task.as_str(), saying.number).as_ref()
                        == Some(&decision.source)
                };
                let Some(saying) = Saying::all(&intake).into_iter().find(cites) else {
                    continue;
                };
                let reader = Reader::members(&task, closed.clone());
                let shown = message.line_for(&saying.words, &reader);
                if shown == saying.words.one_line() {
                    continue;
                }
                let line = match saying.line.contains(&saying.words) {
                    true => saying.line.replacen(&saying.words, &shown, 1),
                    // The line writes its quotes in another way than they were said.
                    false => message.line_for(&saying.line, &reader),
                };
                let lines = intake.split_inclusive('\n').zip(1..);
                let text: String = lines
                    .map(|(held, number)| match number == saying.number {
                        true => held.replacen(&saying.line, &line, 1),
                        false => held.to_owned(),
                    })
                    .collect();
                write.replace(
                    task.as_str(),
                    TaskFile::Intake,
                    |_| Ok::<_, StoreError>(text),
                    TaskFile::Intake.name(),
                )?;
            }
        }
        Ok(())
    }

    /// Ends each note the judge made of words that `before` held and that this write marked as a closed task's.
    fn end_marked(&self, write: &mut Write<'_>, before: &Ledger) -> Result<(), Refusal> {
        let after = Ledger::of(write)?;
        let by = self.caller()?;
        let signature = Signature {
            by: &by,
            at: self.now,
        };
        let notes = Notes::legible(write)?;
        let mut lines = Vec::new();
        for (old, _) in before.history() {
            if after
                .recorded(old.id)
                .is_some_and(|new| new.words != old.words)
            {
                let why = format!("a part of {} stays with a task's members", old.id);
                let approvals = &self.config.approvals;
                lines.extend(notes.end_judged(old.id, &why, signature, approvals)?);
            }
        }
        write.add_rows(&lines, "notes a decision touches")?;
        Ok(())
    }

    /// The company as its caller acts on the store.
    fn company(&self) -> Company<'_> {
        Company {
            config: self.config,
            build: self.build,
            store: self.store,
            session: self.session.clone(),
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Untold),
            lints: Box::new(Untold),
            tests: Box::new(Untold),
            questions: Box::new(Untold),
            stages: Box::new(Untold),
            moves: Box::new(Untold),
            conversation: Box::new(Untold),
        }
    }

    /// Refuses a caller who is no manager and does not lead `task`, which recorded a decision.
    fn leads(&self, task: Option<&TaskId>) -> Result<(), Refusal> {
        if let Some(task) = task {
            let task = self.store.load(task.as_str())?;
            let roster = Roster::of(&**self.store)?;
            let gone = self.gone()?;
            if task
                .member_of(self.session)
                .is_some_and(|member| task.decided_by(member, &roster, &gone))
            {
                return Ok(());
            }
        }
        self.managers("what a decision asks to be built belongs to its task's lead and")
    }

    /// Prints the page of each task that recorded one of `decisions` or that one is for, as `write` leaves the ledger.
    fn print_pages<'d>(
        &self,
        write: &mut Write<'_>,
        decisions: impl IntoIterator<Item = &'d Decision>,
    ) -> Result<(), Refusal> {
        let company = self.company();
        let mut tasks = BTreeSet::new();
        for decision in decisions {
            tasks.extend(decision.task.as_deref());
            if let Some(Level::Task { task, .. }) =
                decision.reach.as_ref().map(|reach| reach.level())
            {
                tasks.insert(task.as_str());
            }
        }
        for task in tasks {
            company.print_decisions(write, task)?;
        }
        Ok(())
    }
}

impl Office<'_> {
    /// The session of the lead of `task`, where that is not the caller.
    fn other_lead(&self, task: Option<&str>) -> Result<Option<String>, Refusal> {
        let Some(task) = task else {
            return Ok(None);
        };
        let task = self.store.load(task)?;
        let lead = task
            .lead(&self.gone()?)
            .filter(|lead| Some(*lead) != task.member_of(self.session));
        Ok(lead.map(str::to_owned))
    }

    /// The sessions of the managers but the caller, those of an open task among them.
    fn other_managers(&self) -> Result<Vec<String>, Refusal> {
        let directory = Directory::load(self.store)?;
        let me = directory.member(self.session);
        let managers = directory.holders(MANAGER).into_iter();
        Ok(managers
            .filter(|manager| Some(*manager) != me)
            .map(str::to_owned)
            .collect())
    }

    /// An open row under `old` of each member for whom `new` does not hold, by all their open tasks, but the caller.
    /// An `old` wider than a task has none.
    fn released(
        &self,
        old: &Decision,
        new: &Decision,
        projects: &Projects,
    ) -> Result<Vec<Released>, Refusal> {
        let level = |decision: &Decision| {
            decision.reach.as_ref().map(|reach| reach.level().clone())
        };
        let Some(before @ Level::Task { task: id, .. }) = &level(old) else {
            return Ok(Vec::new());
        };
        let plan = self.store.plan(id.as_str())?;
        let task = self.store.load(id.as_str())?;
        let writer = task.member_of(self.session);
        let under = task.names.iter().filter(|(member, name)| {
            let mut own = OwnRows::default();
            own.add(id, plan.every(), name);
            Some(member.as_str()) != writer && own.under(before)
        });
        let mut under: Vec<String> = under.map(|(member, _)| member.clone()).collect();
        let Some(now) = level(new).filter(|_| !under.is_empty()) else {
            return Ok(Vec::new());
        };
        let listing = self.store.tasks()?;
        let mut open = Vec::new();
        for task in listing.iter().filter(|task| task.open()) {
            if under.iter().any(|member| task.names.contains_key(member)) {
                let id: TaskId = task.id.parse().map_err(Refusal::of)?;
                open.push((id, task, self.store.plan(&task.id)?));
            }
        }
        let of = |member: &String| {
            let name = task.names.get(member)?;
            let rows = plan.every().iter();
            let mut rows = rows.filter(|row| {
                let mut own = OwnRows::default();
                own.add(id, slice::from_ref(row), name);
                own.under(before)
            });
            let row = Subtask {
                task: id.clone(),
                row: rows.next()?.id().to_owned(),
            };
            Some((member.clone(), row))
        };
        under.retain(|member| {
            let on = || {
                open.iter().filter_map(|(id, task, plan)| {
                    Some((id, *task, plan, task.names.get(member)?))
                })
            };
            let mut own = OwnRows::default();
            on().for_each(|(id, _, plan, name)| own.add(id, plan.every(), name));
            let work = Work::of(on().map(|(_, task, ..)| task), projects);
            !own.under(&now) && !work.within(&now)
        });
        let directory = Directory::load(self.store)?;
        let released = under.iter().filter_map(of).map(|(member, row)| {
            let address = self.reads_of(&directory, &member, &row)?;
            Ok(Released { row, address })
        });
        released.collect()
    }
}

impl Recorded {
    /// What the caller tells beside the next message of each: the released members that the decision their row stood
    /// under is over, and the lead that this one asks for nothing to be built, with the commands that confirm it and
    /// that say otherwise.
    pub fn notices(&self) -> Vec<Outgoing> {
        let Decision {
            id,
            settles,
            supersedes,
            ..
        } = &self.decision;
        let released = supersedes.iter().flat_map(|old| {
            self.released.iter().map(move |Released { row, address }| {
                let text = format!(
                    "{old} held for {row} and is over: {OWNER} replaced it by {id}, which holds for others: \
                     `co decision show {id}`."
                );
                Outgoing::notice(address, text)
            })
        });
        let lead = self.lead.iter().map(|lead| {
            let places = self.without_work.iter();
            let places: String = places.map(|place| format!("\n{place}")).collect();
            let text = format!(
                "{id} is recorded as asking for nothing to be built: {settles}. Confirm it: `co decision confirm {id}`. \
                 Where it asks for something: `co decision work {id} --features <file>`{places}"
            );
            Outgoing::notice(lead, text)
        });
        released.chain(lead).collect()
    }
}
