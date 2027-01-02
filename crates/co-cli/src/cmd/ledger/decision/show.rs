//! `co decision show`: one decision whole, the owner's words beside the line that sums them up.

use std::fmt;

use clap::Args;
use co_core::{
    Config,
    DecisionId,
    DifferenceId,
    Refusal,
    company::OWNER,
    daemon::{
        Daemon,
        ask,
    },
};
use co_ledger::decisions::{
    Decision,
    DifferenceState,
    EntryId,
    Fits,
    Hold,
    Ledger,
    Message,
    Moment,
    OrderWords,
    Proof,
    Reader,
    Scales,
    Texts,
};
use co_messages::question::StatesRoute;
use co_store::{
    WordLack,
    store::ReadStore,
};

use super::{
    WordTold,
    second::CaseTold,
};
use crate::cmd::{
    daemon::chat::Chat,
    ledger::Office,
    msg::ANSWER,
    word::Quoted,
};

/// `co decision show`.
#[derive(Debug, Args)]
pub struct DecisionShow {
    /// P-….
    pub id: DecisionId,
    /// With the word on it: where each sentence goes, and what will be otherwise. Whoever answers for a row by themselves reads
    /// it after their answer.
    #[arg(long)]
    pub said: bool,
}

/// A decision as it prints whole.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Whole<'d> {
    /// The decision.
    pub decision: &'d Decision,
    /// The texts behind it, as its reader may have them.
    pub texts: &'d Texts,
    /// The message behind it, where the log keeps it.
    pub message: Option<&'d EntryId>,
    /// How sure it is that the owner typed the words.
    pub proof: Proof,
    /// What the conversation says of the message now; none leaves that out.
    pub today: Option<Today>,
    /// Whether it holds; none leaves that line out.
    pub hold: Option<&'d Hold>,
}

/// What the conversation says of a kept message now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Today {
    /// The same.
    Same,
    /// Something else.
    Differs,
    /// Nothing: it is gone, or does not read.
    Gone,
}

impl Today {
    /// That of `message`, each text cut by today's patterns for credentials.
    fn of(office: &Office<'_>, message: &Message) -> Result<Today, Refusal> {
        let approvals = Config::load(office.build)?.approvals;
        let now = Chat::says_now(&office.home.claude_projects(), message);
        let now = now.unwrap_or_else(|error| {
            tracing::warn!(%error, "co decision show: the conversation of a message");
            None
        });
        Ok(match now {
            Some(now) if message.says(&now, &approvals) => Today::Same,
            Some(_) => Today::Differs,
            None => Today::Gone,
        })
    }
}

impl fmt::Display for Today {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Today::Same => ", and the same there today",
            Today::Differs => ", and the conversation says something else today",
            Today::Gone => "; the conversation is gone or does not read",
        })
    }
}

impl DecisionShow {
    /// The texts of each difference from it that an older decision is said to settle, for a second person, and what that one said.
    fn cases(
        &self,
        ledger: &Ledger,
        office: &Office<'_>,
        reader: &Reader<'_>,
        daemon: Result<&dyn Daemon, Refusal>,
    ) -> Result<String, Refusal> {
        let moment = Moment::at(office.store, office.today());
        let projects = OrderWords::<Ledger, ReadStore>::projects(office.build);
        let scales = Scales {
            ledger,
            moment: &moment,
            projects: &projects,
        };
        let by_older = ledger.differences(self.id).filter(|one| {
            one.by.is_some() && ledger.shows_difference(one, office.store, reader)
        });
        let waiting = ledger.unconfirmed_differences();
        let (waiting, others): (Vec<_>, Vec<_>) =
            by_older.partition(|one| waiting.contains(&one.id));
        let mut told: Vec<String> = others
            .iter()
            .filter_map(|one| {
                let Fits { by, doubt, .. } = ledger.fits_of(one.id)?;
                Some(match doubt {
                    None => format!("{}: {by} confirmed it.\n", one.id),
                    Some(doubt) => format!("{}: {by} doubts it: {doubt}\n", one.id),
                })
            })
            .collect();
        if waiting.is_empty() {
            return Ok(told.concat());
        }
        let ids: Vec<DifferenceId> =
            ledger.differences(self.id).map(|one| one.id).collect();
        let states = daemon
            .and_then(|daemon| Ok(ask::<StatesRoute>(daemon, &ids, ANSWER)?))
            .inspect_err(|error| tracing::warn!(%error, "how the differences stand"));
        let states = states.ok();
        let refused = states.as_ref().map(|told| {
            let refused = ledger.refused(self.id, told).into_iter();
            let shown =
                refused.map(|one| ledger.difference_for(one, office.store, reader));
            shown.collect::<Vec<String>>()
        });
        told.extend(waiting.iter().filter_map(|one| {
            let state = states.as_ref().map(|told| told.of(one.id));
            if let Some(state) = state.filter(|state| *state != DifferenceState::NotAsked)
            {
                return Some(format!(
                    "{}: no second person is asked, as {state}.\n",
                    one.id
                ));
            }
            let case = ledger.case(one.id, &scales, reader)?;
            let told = CaseTold {
                case: &case,
                refused: refused.as_deref(),
            };
            Some(format!("\n{told}"))
        }));
        Ok(told.concat())
    }

    /// What the separate reader found on each row that builds it, and what was said of that, with the commands that answer one which waits
    /// for a second person.
    fn found(&self, ledger: &Ledger, office: &Office<'_>, reader: &Reader<'_>) -> String {
        let read = ledger.readings(|read| read.order == self.id).into_iter();
        let read = read.map(|read| {
            let waits = read.findings.iter().filter(|one| {
                let lack = ledger.lack_of(one, &read.row, None);
                matches!(lack, Some(WordLack::Unseconded(_)))
                    && ledger.shows_finding(one, office.store, reader)
            });
            let waits = waits.map(|one| {
                let id = one.id;
                format!(
                    "{id} waits for a second person: `co decision confirm {id}`, or `co decision confirm {id} --doubt \"<why>\"`, which \
                     asks {OWNER}\n"
                )
            });
            let waits: String = waits.collect();
            ledger.reading_for(read, office.store, reader) + &waits
        });
        read.collect()
    }

    /// The decision whole, and whether it holds at this moment.
    pub fn run(
        self,
        office: &Office<'_>,
        daemon: Result<&dyn Daemon, Refusal>,
    ) -> Result<String, Refusal> {
        let ledger = Ledger::of(office.store)?;
        let decision = ledger.recorded(self.id).ok_or_else(|| {
            Refusal::new(format!("{} is no decision of the ledger", self.id))
        })?;
        if let Some(task) = decision.reaches_only() {
            office.shown(&self.id.to_string(), &task.parse()?)?;
        }
        let hold = ledger.hold(decision, &Moment::at(office.store, office.today()));
        let reader =
            Reader::member(office.store, office.session, office.build.closed_tasks()?);
        let message = ledger.message_of(decision);
        let whole = Whole {
            decision,
            texts: &ledger.texts(decision, office.store, &reader),
            message: message.map(|message| &message.id),
            proof: ledger.proof(decision),
            today: message
                .map(|message| Today::of(office, message))
                .transpose()?,
            hold: Some(&hold),
        };
        let words: Vec<String> = ledger
            .words_on(self.id)
            .map(|word| WordTold::of(word, &ledger, office.store, &reader).to_string())
            .collect();
        let found = self.found(&ledger, office, &reader);
        let said = match (words.is_empty() && found.is_empty(), self.said) {
            (true, _) => String::new(),
            (false, false) => format!(
                "A word on it was given: `co decision show {} --said` prints it.\n",
                self.id
            ),
            (false, true) => {
                words.concat() + &self.cases(&ledger, office, &reader, daemon)? + &found
            }
        };
        Ok(format!("{whole}{said}"))
    }
}

impl fmt::Display for Whole<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let decision = self.decision;
        let task = decision.task.as_deref().unwrap_or("no task");
        writeln!(
            f,
            "{} {}, {task}, {}",
            decision.id,
            decision.said.short(),
            decision.source
        )?;
        let Texts {
            question,
            question_kept_by,
            words,
            text,
            kept_by,
            // The mark stands in the texts themselves.
            is_cut: _,
        } = self.texts;
        if let Some(question) = question {
            writeln!(f, "Asked by us:")?;
            write!(f, "{}", Quoted(question))?;
        }
        if let Some(task) = question_kept_by {
            writeln!(f, "What was asked stays with the members of {task}.")?;
        }
        writeln!(f, "{OWNER}'s words:")?;
        write!(f, "{}", Quoted(words))?;
        if let Some(word) = &decision.word {
            writeln!(f, "{} from the page, in whole:", word.id)?;
        } else if let Some(message) = self.message {
            writeln!(f, "The message {message}, in whole:")?;
        }
        let behind = decision.word.is_some() || self.message.is_some();
        match kept_by {
            Some(_) => writeln!(f, "{}", self.texts)?,
            None if behind => write!(f, "{}", Quoted(text))?,
            None if text != words => {
                writeln!(f, "The line that copies them, in whole:")?;
                write!(f, "{}", Quoted(text))?;
            }
            None => {}
        }
        match self.today {
            Some(today) => writeln!(f, "These words are {}{today}.", self.proof)?,
            None => writeln!(f, "These words are {}.", self.proof)?,
        }
        writeln!(f, "Settles: {}", decision.settles)?;
        for point in decision.points() {
            writeln!(f, "Point {point}")?;
        }
        if let Some(keeps) = &decision.keeps {
            writeln!(f, "Keeps for {OWNER}: {keeps}")?;
        }
        if let Some(reach) = &decision.reach {
            writeln!(f, "For: {}", reach.level())?;
            writeln!(f, "Ends: {}", reach.ends())?;
        }
        match self.hold {
            Some(Hold::Holds) => writeln!(f, "It holds."),
            Some(Hold::Over(why)) => writeln!(f, "It is over: {why}."),
            Some(Hold::Unsorted) => writeln!(f, "Nobody has sorted it yet."),
            None => Ok(()),
        }
    }
}
