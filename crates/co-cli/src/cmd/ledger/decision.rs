//! `co decision`: the owner's words on record, for whom each holds and what ends it,
//! and the notes and members a new one
//! touches.

mod asked;
mod flags;
mod listed;
mod show;
mod sort;

use std::collections::BTreeSet;
use std::fmt;

use clap::{ArgGroup, Args, Subcommand};
use co_core::company::OWNER;
use co_core::daemon::{Daemon, ask};
use co_core::{DecisionId, NoteId, Plan, Refusal, TaskId, WordId};
use co_github::Carry;
use co_ledger::Signature;
use co_ledger::decisions::{self, Decision, Draft, Held, Ledger, Level, Said, Spoken, WORDS_DECIDE};
use co_ledger::notes::{self, Move, Moving, Notes, Source, State};
use co_messages::envelope::{Kind, Outgoing, SendRoute};
use co_messages::word::ShowRoute;
use co_review::company::Company;
use co_review::holds::Untold;
use co_store::store::Write;
use co_store::task::{TaskFile, Tasks as _};

pub use asked::Asked;
pub use flags::{FlagError, ForRows, ReachFlags, Replaces, Until, Whom};
pub use listed::DecisionList;
pub use show::DecisionShow;
pub use sort::DecisionSort;

use show::Whole;

use super::{LedgerError, Office, RECORDS};
use crate::cmd::msg::{ANSWER, BodyFile};

/// The words a question starts with.
const ASKING: [&str; 30] = [
    "who", "whom", "whose", "what", "when", "where", "which", "why", "how", "whether", "should", "shall", "can",
    "could", "does", "do", "did", "is", "are", "was", "were", "may", "might", "will", "would", "must", "has", "have",
    "had", "am",
];

/// `co decision`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum DecisionCommand {
    /// Manager: record the owner's decision word for word. It also goes to memory. Others use
    /// `co memory propose --kind decision`.
    Add(DecisionAdd),
    /// Correct when the owner said a recorded decision; its own row stays as written.
    Fix(DecisionFix),
    /// Manager: say for whom recorded decisions hold and what ends them; the last word counts.
    Sort(DecisionSort),
    /// Manager: end a decision whose event happened, or that fell away.
    End(DecisionEnd),
    /// The decisions that hold for a task, one of its rows, a repository, a project or the company, a line each.
    List(DecisionList),
    /// One decision whole: the owner's words, what it settles, for whom, until when, and whether it holds.
    Show(DecisionShow),
}

/// `co decision add`. While one of `--for`, `--rows`, `--ends` and `--replaces` is
/// missing it records nothing, and prints
/// what each asks and the decisions nearest to it.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("words_from").required(true).args(["words", "words_file", "word"])))]
pub struct DecisionAdd {
    /// When the owner said it: 2026-11-26 or 2026-11-26T23:40Z. A --word knows its own time.
    #[arg(long, required_unless_present = "word", conflicts_with = "word")]
    pub said: Option<Said>,
    /// file:line; a .tasks/ line must quote the words. A --word is its own source.
    #[arg(long, required_unless_present = "word", conflicts_with = "word")]
    pub source: Option<decisions::Source>,
    /// What was decided, in one line, in the words a re-ask would use.
    #[arg(long)]
    pub settles: String,
    /// The task that records it.
    #[arg(long)]
    pub task: Option<TaskId>,
    /// For whom it holds, and until when.
    #[command(flatten)]
    pub reach: ReachFlags,
    /// The decision it replaces, P-…, or none.
    #[arg(long, alias = "supersedes")]
    pub replaces: Option<Replaces>,
    /// The owner's words, verbatim.
    #[arg(long)]
    pub words: Option<String>,
    /// The owner's words, verbatim, from a file; - reads standard input.
    #[arg(long)]
    pub words_file: Option<BodyFile>,
    /// The owner's word from the page, W-…: what the owner typed in it, as this Mac's own log holds it.
    #[arg(long)]
    pub word: Option<WordId>,
}

/// The owner's words a decision is recorded with, and where they stand.
struct Given {
    said: Said,
    source: decisions::Source,
    words: String,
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

/// A decision `co decision add` recorded, and what it did to the notes.
#[derive(Debug)]
pub struct Recorded {
    /// The decision.
    pub decision: Decision,
    /// The members it is for, by session, who are told.
    pub heard: Vec<String>,
    /// The shown notes that rest on the decision it replaces, which went back to their reader.
    pub rechecked: Vec<NoteId>,
    /// The other shown notes nearest to it by their words, best first, each with its text on one line.
    pub near: Vec<(NoteId, String)>,
}

impl fmt::Display for Recorded {
    /// The decision whole, so its words stand beside the line that sums them up, then a line for each note.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let decision = &self.decision;
        write!(f, "{}", Whole { decision, hold: None })?;
        for id in &self.rechecked {
            writeln!(f, "{id} rested on what this replaces: its reader judges it again")?;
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
        Ok(())
    }
}

impl DecisionAdd {
    /// The owner's words, as given or as `daemon` holds the word they stand in.
    fn given(&self, daemon: &dyn Daemon) -> Result<Given, Refusal> {
        if let Some(id) = &self.word {
            let word = ask::<ShowRoute>(daemon, id, ANSWER)?;
            return Ok(Given {
                said: word.at.into(),
                source: word.id.into(),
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
            (None, None) => return Err(Refusal::new("a decision needs --words, --words-file or --word")),
        };
        match (self.said, &self.source) {
            (Some(said), Some(source)) => Ok(Given {
                said,
                source: source.clone(),
                words,
                word: None,
            }),
            (None, _) | (_, None) => Err(Refusal::new("a decision needs --said and --source, or --word")),
        }
    }

    /// Records the decision under the store lock, the caller checked as the manager first, and sends each shown note
    /// that rests on the decision it replaces back to its reader; the others nearest to it are named. A line of the
    /// notes log that does not read is logged and keeps no decision out. While an answer is missing it records nothing
    /// and asks.
    pub fn run(self, office: &Office<'_>, daemon: &dyn Daemon) -> Result<Added, LedgerError> {
        let given = self.given(daemon)?;
        self.settles.as_str().decided()?;
        let reach = self.reach.reach(self.task.as_ref())?;
        let projects = office.build.projects()?;
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            if let Some(reach) = &reach {
                reach.check(&*write, &projects)?;
            }
            let answered = reach.is_some() && self.replaces.is_some();
            let draft = Draft {
                said: given.said,
                words: given.words.clone(),
                settles: self.settles.clone(),
                task: self.task.as_ref().map(ToString::to_string),
                source: given.source.clone(),
                supersedes: self.replaces.and_then(Replaces::decision),
                reach,
                word: given.word.clone(),
            };
            let checked = draft.checked(&office.config.approvals, &*write)?;
            let ledger = write.read_log(decisions::LOG.folder)?.parse::<Ledger>()?;
            if !answered {
                return Ok(Added::Asked(self.asks(&given.words, &ledger, office)?));
            }
            let (decision, line) = ledger.add(checked, office.now)?;
            write.add_lines(decisions::LOG.folder, &[line], "decision")?;
            let (notes, unread) = Notes::readable(&write.read_log(notes::LOG.folder)?);
            for error in unread {
                tracing::warn!(%error, "co decision add: a line of the notes log does not read");
            }
            let mut rechecked = Vec::new();
            if let Some(old) = decision.supersedes {
                let (by, why) = (office.caller()?, format!("{} replaces {old}", decision.id));
                let signature = Signature {
                    by: &by,
                    at: office.now,
                };
                let mut lines = Vec::new();
                for standing in notes.resting_on(&Source::Decision { id: old }) {
                    if standing.state == State::Live {
                        let id = standing.note.id;
                        let moving = Moving {
                            to: Move::Waiting,
                            because: &why,
                        };
                        lines.push(notes.move_to(id, moving, signature, &office.config.approvals)?.1);
                        rechecked.push(id);
                    }
                }
                write.add_lines(notes::LOG.folder, &lines, "notes a decision touches")?;
            }
            let near = notes
                .near(&format!("{} {}", decision.settles, decision.words))
                .iter()
                .map(|near| &near.note.note)
                .filter(|note| !rechecked.contains(&note.id))
                .take(RECORDS)
                .map(|note| {
                    (
                        note.id,
                        note.form
                            .text
                            .to_string()
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                })
                .collect();
            let replaced = decision.supersedes.and_then(|old| ledger.recorded(old));
            office.print_pages(write, [Some(&decision), replaced].into_iter().flatten())?;
            Ok(Added::Recorded(Box::new(Recorded {
                heard: office.hearers(&decision)?,
                decision,
                rechecked,
                near,
            })))
        })
    }
}

impl DecisionFix {
    /// Records the corrected time under the store lock, the caller checked as the manager first; prints the
    /// decision's line as every read now prints it.
    pub fn run(self, office: &Office<'_>) -> Result<String, LedgerError> {
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let ledger = write.read_log(decisions::LOG.folder)?.parse::<Ledger>()?;
            let (decision, line) = ledger.correct(self.id, self.said, office.now)?;
            write.add_lines(decisions::LOG.folder, &[line], "decision fixed")?;
            office.print_pages(write, [&decision])?;
            Ok(format!("{}\n", decision.line()))
        })
    }
}

impl DecisionEnd {
    /// Ends the decision under the store lock, the caller checked as the manager first; prints that it is over.
    pub fn run(self, office: &Office<'_>) -> Result<String, LedgerError> {
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let ledger = write.read_log(decisions::LOG.folder)?.parse::<Ledger>()?;
            let approvals = &office.config.approvals;
            let line = {
                let by = office.caller()?;
                ledger.end(
                    self.id,
                    &self.why,
                    Signature {
                        by: &by,
                        at: office.now,
                    },
                    approvals,
                )?
            };
            write.add_lines(decisions::LOG.folder, &[line], "decision ended")?;
            office.print_pages(write, ledger.recorded(self.id))?;
            Ok(format!("{} is over: {}\n", self.id, self.why))
        })
    }
}

/// A line that settles something.
trait Settles {
    /// Refused when the line only asks: it ends in a question mark, or opens with a question's word and neither closes
    /// with a full stop nor gives its answer after a colon. `When …, …` states a condition.
    fn decided(self) -> Result<(), Refusal>;
}

impl Settles for &str {
    fn decided(self) -> Result<(), Refusal> {
        let line = self.trim();
        let first = line.split_whitespace().next().unwrap_or_default().to_lowercase();
        let opens = ASKING.contains(&first.as_str());
        let answers = line.ends_with('.') || line.contains(": ") || first == "when" && line.contains(", ");
        match line.ends_with('?') || opens && !answers {
            true => Err(Refusal::new(format!(
                "this line only asks: write what {OWNER} decided, as a sentence with its full stop"
            ))),
            false => Ok(()),
        }
    }
}

impl Office<'_> {
    /// Prints the page of each task that recorded one of `decisions` or that one is for, as `write` leaves the ledger.
    fn print_pages<'d>(
        &self,
        write: &mut Write<'_>,
        decisions: impl IntoIterator<Item = &'d Decision>,
    ) -> Result<(), LedgerError> {
        let company = Company {
            config: self.config,
            build: self.build,
            store: self.store,
            session: self.session.clone(),
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Untold),
        };
        let mut tasks = BTreeSet::new();
        for decision in decisions {
            tasks.extend(decision.task.as_deref());
            if let Some(Level::Task { task, .. }) = decision.reach.as_ref().map(|reach| reach.level()) {
                tasks.insert(task.as_str());
            }
        }
        for task in tasks {
            company.print_decisions(write, task)?;
        }
        Ok(())
    }

    /// The members `decision` is for, but the caller: the owners of its rows, or for the whole task each owner of an
    /// open row. A wider one is for nobody by name.
    fn hearers(&self, decision: &Decision) -> Result<Vec<String>, LedgerError> {
        let Some(Level::Task { task, rows }) = decision.reach.as_ref().map(|reach| reach.level()) else {
            return Ok(Vec::new());
        };
        let plan = Plan::from(self.store.text(task.as_str(), TaskFile::Plan)?.as_str());
        let its: Vec<_> = plan
            .rows()
            .into_iter()
            .filter(|row| match rows.is_empty() {
                true => row.open(),
                false => rows.iter().any(|name| name.names(row)),
            })
            .collect();
        let task = self.store.load(task.as_str())?;
        let writer = task.member_of(self.session);
        let owners = task
            .names
            .iter()
            .filter(|(member, name)| Some(member.as_str()) != writer && its.iter().any(|row| row.owned_by(name)));
        Ok(owners.map(|(member, _)| member.clone()).collect())
    }
}

impl Recorded {
    /// Sends `member`, a session, a notice of the decision, in the caller's name: the message and who got it.
    pub fn tell(&self, member: &str, company: &crate::Company<'_>) -> Result<String, Refusal> {
        let outgoing = Outgoing {
            address: member.to_owned(),
            text: self.notice(),
            kind: Kind::Notice,
            no_deadline: false,
            merge: None,
        };
        let sent = ask::<SendRoute>(company.daemon()?, &outgoing, ANSWER)?;
        let names: Vec<&str> = sent.to.iter().map(|to| to.name.as_str()).collect();
        Ok(format!("{} with {}", names.join(", "), sent.id))
    }

    /// What a member it is for reads: what it settles, never the owner's words, and where the others stand.
    fn notice(&self) -> String {
        let decision = &self.decision;
        let line = match &decision.reach {
            Some(reach) => Held { decision, reach }.line(),
            None => decision.line(),
        };
        let of = match decision.reach.as_ref().map(|reach| reach.level()) {
            Some(Level::Task { task, .. }) => task.as_str(),
            _ => decision.task.as_deref().unwrap_or_default(),
        };
        format!(
            "{OWNER} decided, for {of}. {}\n{line}\nAll that hold there: `co decision list {of}`.",
            *WORDS_DECIDE
        )
    }
}
