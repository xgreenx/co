//! `question.ask`, `question.change`, `question.differ`, `question.states`, `question.answer`, `question.raised` and
//! `question.mine`: the daemon's answers on the questions of a task. A question, what becomes of it and the messages that say so are one write. Who asks, who may
//! answer and whom an answer goes to are read from the task and the staff at that moment, never taken from the caller.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    At,
    Build,
    DecisionId,
    EveryLine as _,
    MANAGER,
    MemberName,
    OneLine as _,
    QuestionId,
    Refusal,
    Refuses,
    Routing,
    TEAM_LEAD,
    TaskId,
    TooLong,
    WordId,
    company::{
        OWNER,
        OWNER_WORD,
    },
    details::{
        Choice,
        Draft,
        Say,
    },
};
use co_ledger::decisions::KeptLedger;
use co_store::{
    Plan,
    called::called,
    raised::TaskQuestions,
    roster::{
        Directory,
        Session,
    },
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use thiserror::Error;

use crate::{
    answer::{
        self,
        Answer,
    },
    members::Reach,
    messages::{
        WatcherNotice,
        mailroom::Mailroom,
        questions::{
            Asked,
            Ended,
            How,
            Open,
            Passed,
            Question,
        },
        record::{
            AwaitedDone,
            AwaitedJoined,
            Ending,
            MessageId,
            Record,
            Sent,
            Wake,
        },
    },
    question::{
        About,
        AnswerRoute,
        Answered,
        Answering,
        AskRoute,
        Asking,
        Mine,
        MineRoute,
        Placed,
        RaisedRoute,
        Reply,
        Waiting,
        Waits,
        Whom,
    },
    send::{
        Dispatched,
        Sending,
    },
};

mod change;
mod differ;
mod heard;
mod item;
mod owner;
mod straight;

pub(crate) use heard::Heard;
use heard::Unheard;
use owner::ToOwner;
pub use owner::{
    Decides,
    Deciding,
    OwnersAnswer,
};
use straight::Answerer;

/// How long a team lead or the manager has a question before it stands on top of its holder's and its asker's moves.
const LATE: SignedDuration = SignedDuration::from_mins(30);

/// The answers on a task's questions.
#[derive(Clone)]
pub struct Questioning {
    /// The log, the staff and the check of each text.
    pub sending: Sending,
    /// The tasks.
    pub store: Arc<ReadStore>,
    /// The company's settings, whose projects tell where a decision holds.
    pub build: Build,
    /// What puts the owner's answers on record as decisions.
    pub deciding: Arc<Deciding>,
    /// The decisions as last read.
    pub ledger: Arc<KeptLedger>,
}

/// Why nothing becomes of a question.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum QuestionError {
    /// No question has the id.
    #[error("no question {0} was asked")]
    Unknown(QuestionId),
    /// It ended before.
    #[error("{id} has ended: {} {how} at {at}", called(.by))]
    Ended {
        /// The question.
        id: QuestionId,
        /// Who ended it.
        by: String,
        /// What that member did.
        how: &'static str,
        /// When.
        at: At,
    },
    /// Another role answers it.
    #[error(
        "{id} is with the {}: only another member of that role or a {} answers it",
        called(.to),
        called(MANAGER)
    )]
    Elsewhere {
        /// The question.
        id: QuestionId,
        /// The role.
        to: String,
    },
    /// Somebody else asked it.
    #[error("{0} is another member's question: only its asker takes it back")]
    NotYours(QuestionId),
    /// It was passed on while the caller answered it.
    #[error("{id} went to the {} a moment ago: read it again", called(.to))]
    Moved {
        /// The question.
        id: QuestionId,
        /// The role that has it now.
        to: String,
    },
    /// The owner has it.
    #[error(
        "{0} is with the owner: the owner's answer ends it, its asker or a {manager} takes it back, and a decision the owner took elsewhere ends it with `co answer {0} --decision P-…`",
        manager = called(MANAGER)
    )]
    Owners(QuestionId),
    /// What only the owner needs came with a question that goes to a member.
    #[error(
        "{0} goes to the {to}, who needs the advice alone: only a {manager} puts a question to the owner",
        to = called(.1),
        manager = called(MANAGER)
    )]
    NotToOwner(QuestionId, String),
    /// An item of the owner's list asks a question, which its removal would leave with nobody.
    #[error(
        "item {0} asks {1}: the owner's answer takes it off, and so do its asker or a {manager} with `co answer {1} --take-back` and a decision the owner took elsewhere with `co answer {1} --decision P-…`",
        manager = called(MANAGER)
    )]
    Asks(u32, QuestionId),
    /// An edit gives an item that asks a question another end, or another task, than its question has.
    #[error(
        "item {0} asks {1}, which {2} would leave open: take it back with `co answer {1} --take-back`, and add it anew with `co wait add`"
    )]
    Strays(u32, QuestionId, &'static str),
    /// The owner's words went to somebody else.
    #[error("only the asker of {0} or a {manager} ends it with the owner's words", manager = called(MANAGER))]
    NotToYou(QuestionId),
    /// The word was not written to the question's item.
    #[error("{word} is nothing that the owner wrote to {id}")]
    OtherWord {
        /// The word.
        word: WordId,
        /// The question.
        id: QuestionId,
    },
    /// Somebody else than a manager names the owner's decision.
    #[error(
        "only a {} ends a question with a decision of the owner's",
        called(MANAGER)
    )]
    ManagersDecide,
    /// The decision does not answer the question.
    #[error("{decision} does not answer {id}: {why}")]
    NoAnswer {
        /// The decision.
        decision: DecisionId,
        /// The question.
        id: QuestionId,
        /// Why.
        why: String,
    },
    /// What only the owner needs came with a question that goes to a member.
    #[error(
        "this question goes to a member: leave out `--step`, `--by` and `--undo`. It goes to the owner with a topic of the owner's, with `--kept-by P-…`, or with an answer that ends a decision"
    )]
    Members,
    /// Somebody who has no part in the task would hold it.
    #[error(
        "only a member of {0} holds it with a question; `co ask` asks one that holds nothing"
    )]
    Stranger(TaskId),
    /// The decision keeps nothing for the owner where the question is asked.
    #[error("{id} does not keep this question for the owner: {why}")]
    NotKept {
        /// The decision.
        id: DecisionId,
        /// Why.
        why: String,
    },
    /// The decision that a choice replaces is none that it can.
    #[error("no choice can replace {id}: {why}")]
    NotReplaced {
        /// The decision.
        id: DecisionId,
        /// Why.
        why: String,
    },
    /// A member gives the answer that ends a decision of the owner's.
    #[error(
        "that answer to {id} ends {ends}, which only the owner does: pass it on with `co answer {id} --up \"<your advice>\"`"
    )]
    Ends {
        /// The question.
        id: QuestionId,
        /// The decision.
        ends: DecisionId,
    },
    /// Nobody is there to answer.
    #[error("nobody is there to answer it: no member is a {}", called(MANAGER))]
    Nobody,
    /// Its asker did not name who is to be left out.
    #[error("{id} does not name {whom}, so there is nobody to strike")]
    NotNamed {
        /// The question.
        id: QuestionId,
        /// Who is to be left out.
        whom: Whom,
    },
    /// The task is over.
    #[error("{0} is closed: it takes no question")]
    Closed(TaskId),
    /// The plan has no such row.
    #[error("the plan of {task} has no row {row}")]
    NoRow {
        /// The task.
        task: TaskId,
        /// The row.
        row: String,
    },
    /// Who should get the answer is nobody.
    #[error("{0} is nobody now")]
    Reaches(Whom),
    /// It is asked of an epic, not of one of its subtasks.
    #[error("{task} is an epic, and a question belongs to one of its subtasks: name {}", Subtasks { task, rows })]
    Epic {
        /// The task.
        task: TaskId,
        /// Its open rows; none where the asker is not to see them.
        rows: Vec<String>,
    },
    /// The item's task keeps its texts.
    #[error(
        "the answer to item {item} stays with the members of {task}, and {member} is none"
    )]
    Kept {
        /// The item.
        item: u32,
        /// Its task.
        task: TaskId,
        /// Who would hear the answer.
        member: String,
    },
}

impl Refuses for QuestionError {}

/// The open rows of a task as a command names them, one of which is meant.
struct Subtasks<'a> {
    task: &'a TaskId,
    rows: &'a [String],
}

impl fmt::Display for Subtasks<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rows.is_empty() {
            return write!(f, "one, as `{}/ROW`", self.task);
        }
        let named: Vec<String> = self
            .rows
            .iter()
            .map(|row| format!("`{}/{row}`", self.task))
            .collect();
        f.write_str(&named.join(" or "))
    }
}

/// A task as the daemon finds it, with the members it can reach.
pub(crate) struct Scene {
    task: Task,
    plan: Arc<Plan>,
    reach: Reach,
}

impl Scene {
    fn directory(&self) -> &Directory {
        &self.reach.directory
    }

    /// Refused where `about` names no row of the plan, or the whole of a task with open ones: what is asked belongs to
    /// one of them.
    fn one_subtask(&self, about: &About) -> Result<(), QuestionError> {
        let About { task, row } = about;
        if let Some(row) = row {
            let known = self.plan.rows().iter().any(|one| row.names(one));
            return known.then_some(()).ok_or_else(|| QuestionError::NoRow {
                task: task.clone(),
                row: row.to_string(),
            });
        }
        let rows: Vec<String> = self
            .plan
            .open_rows()
            .iter()
            .map(|row| row.id().to_owned())
            .collect();
        match rows.is_empty() {
            true => Ok(()),
            false => Err(QuestionError::Epic {
                task: task.clone(),
                rows,
            }),
        }
    }

    /// The members at work who have `role` in the task, or on the staff where none of those works.
    fn holding(&self, role: &str) -> Vec<String> {
        let works = |member: &String| self.directory().resting(member).is_none();
        let here: Vec<String> = self.here(role).filter(works).collect();
        match here.is_empty() {
            true => self.standing(role).filter(works).collect(),
            false => here,
        }
    }

    /// The members who have `role` in the task, those at rest too.
    fn here(&self, role: &str) -> impl Iterator<Item = String> {
        let members = self.task.members.iter();
        members
            .filter(move |(member, held)| {
                *held == role && !self.directory().former.contains_key(*member)
            })
            .map(|(member, _)| member.clone())
    }

    /// The members who have `role` on the staff, those at rest too.
    fn standing(&self, role: &str) -> impl Iterator<Item = String> {
        let directory = self.directory();
        let holders = directory.holders(role).into_iter();
        holders
            .filter(|member| directory.staff.contains_key(*member))
            .map(str::to_owned)
    }

    /// Whether `member` has `open` to answer, which its own asker never does: one of `got`, whom its ask went to, though they
    /// marked or answered that ask, rest or another came back since, and whoever has its role now.
    fn has(&self, open: &Open, got: &[String], member: &str) -> bool {
        let got = got.iter().any(|one| self.directory().heir(one) == member);
        (got || self.holding(&open.to).iter().any(|holder| holder == member))
            && !self.asked(open, member)
    }

    /// Whether `open` is `member`'s own question.
    fn asked(&self, open: &Open, member: &str) -> bool {
        self.directory().heir(&open.question.asker) == member
    }

    /// The members `whom` is now.
    fn members(&self, whom: &Whom) -> Vec<String> {
        match whom {
            Whom::Member(name) => {
                self.directory().resolve(name.as_str()).unwrap_or_default()
            }
            Whom::Role(role) => self.holding(role),
            Whom::Row(name) => {
                let rows = self.plan.rows();
                let row = rows.iter().find(|row| name.names(row));
                let names = self.directory().names.iter();
                names
                    .filter(|(member, owner)| {
                        !self.directory().former.contains_key(*member)
                            && row.is_some_and(|row| row.owned_by(owner))
                    })
                    .map(|(member, _)| member.clone())
                    .collect()
            }
        }
    }

    /// Whoever answers `role`'s question next: its chain's next role, or the owner of `topic`, passing each role nobody
    /// has and `asker` itself, up to the manager.
    fn next(
        &self,
        routing: &Routing,
        role: &str,
        topic: Option<&str>,
        asker: &str,
    ) -> Result<(String, Vec<String>), Refusal> {
        let escalated = |role: &str, topic| {
            routing
                .escalate(role, topic)
                .map(|to| {
                    if to == OWNER_WORD {
                        MANAGER.to_owned()
                    } else {
                        to
                    }
                })
                .map_err(Refusal::from)
        };
        let mut to = escalated(role, topic)?;
        // A chain that runs in a circle ends at the manager too.
        for _ in 0..=routing.next.len() {
            let mut members = self.holding(&to);
            members.retain(|member| member != asker);
            if !members.is_empty() {
                return Ok((to, members));
            }
            if to == MANAGER {
                break;
            }
            to = escalated(&to, None)?;
        }
        let mut members = self.holding(MANAGER);
        members.retain(|member| member != asker);
        match members.is_empty() {
            true => Err(QuestionError::Nobody.into()),
            false => Ok((MANAGER.to_owned(), members)),
        }
    }

    /// Where the question `id` is, which `carrying` asks.
    fn placed(&self, id: QuestionId, carrying: &Sent) -> Result<Placed, Refusal> {
        Ok(Placed {
            id,
            to: carrying.address.clone(),
            members: self.names(&carrying.to)?,
            item: None,
        })
    }

    /// The names of `members`.
    fn names(&self, members: &[String]) -> Result<Vec<MemberName>, Refusal> {
        let sessions = Reach::sessions(members)?;
        Ok(sessions
            .iter()
            .map(|session| self.directory().name_of(session))
            .collect())
    }
}

/// A member's text inside a message of another's: each line is marked, so none passes for the message's own.
struct Quoted<'t>(&'t str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .every_line()
            .into_iter()
            .try_for_each(|line| writeln!(f, "> {line}"))
    }
}

/// A question as the message that carries it to `to` shows it.
struct Put<'q> {
    question: &'q Question,
    /// Its asker's name.
    asker: &'q str,
    to: &'q str,
    /// The advice of who passed it on, each with its member's name.
    advice: &'q [(String, String)],
}

impl fmt::Display for Put<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Question {
            id,
            about,
            what,
            why,
            choices,
            recommend,
            because,
            needs,
            told,
            ..
        } = self.question;
        let asker = self.asker;
        writeln!(
            f,
            "**{id}, {}'s question of {about}:** {what}\n\n{}",
            called(asker),
            Quoted(why)
        )?;
        for choice in choices {
            writeln!(f, "- {choice}")?;
        }
        if let Some(say) = recommend {
            writeln!(f, "- Recommended: {say}. {because}")?;
        }
        for (by, words) in self.advice {
            writeln!(f, "- {} advises:\n{}", called(by), Quoted(words))?;
        }
        for (others, of) in [
            ("Waits for the answer too", needs),
            ("Hears the answer too", told),
        ] {
            if !of.is_empty() {
                let of: Vec<String> = of.iter().map(Whom::to_string).collect();
                writeln!(
                    f,
                    "- {others}: {} (`--strike` leaves one out)",
                    of.join(", ")
                )?;
            }
        }
        let example = choices.first().map_or("\"<answer>\"".to_owned(), |choice| {
            format!("\"{}\", or your own words", choice.say)
        });
        write!(f, "\nAnswer it: `co answer {id}` and {example}. ")?;
        match self.to {
            MANAGER => write!(
                f,
                "Is it the owner's to decide: `co answer {id} --up \"<why you advise it>\" --step \"<where the task stands>\" --by \"<until when>\" --undo \"<how it is taken back>\"` puts it on the owner's list."
            ),
            _ => write!(
                f,
                "Not sure: `co answer {id} --up \"<your advice>\"` passes it on."
            ),
        }
    }
}

/// Who ends a question or passes it on: the sender its messages bear.
#[derive(Clone, Copy)]
struct By<'b> {
    /// The member's session, or the number of the owner's word.
    sender: &'b str,
    name: &'b str,
}

impl<'b> From<&'b answer::Asking> for By<'b> {
    fn from(asking: &'b answer::Asking) -> By<'b> {
        By {
            sender: asking.member.as_str(),
            name: asking.name.as_str(),
        }
    }
}

/// An answer to log.
struct Given<'g> {
    /// What the messages say of it.
    said: String,
    /// Whom the asker named and it does not go to.
    struck: &'g [Whom],
    /// The question as it stood on the owner's list, where that is known.
    listed: Option<String>,
    /// The item of the owner's list whose answer its asker and who needs it hear in its place.
    joins: Option<u32>,
    how: How,
}

/// The end of a question to log.
struct Closing {
    ended: Ended,
    /// Who hears an item's answer in its place.
    joined: Option<AwaitedJoined>,
}

/// What an answer settles: its words, and what follows the choice they name.
struct Settled<'q> {
    words: &'q str,
    choice: Option<&'q Choice>,
}

impl<'q> Settled<'q> {
    fn of(choices: &'q [Choice], words: &'q str) -> Settled<'q> {
        Settled {
            words,
            choice: choices.iter().find(|choice| choice.say.is_given_by(words)),
        }
    }

    /// The decision that the choice replaces.
    fn replaces(&self) -> Option<DecisionId> {
        self.choice.and_then(|choice| choice.replaces)
    }
}

impl fmt::Display for Settled<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.choice {
            Some(Choice { then, .. }) => write!(f, "{}: {then}", self.words),
            None => f.write_str(self.words),
        }
    }
}

impl Asking {
    /// Refused unless it is one a role can answer from its text alone, its choices fit each other and what follows each
    /// settles something, as a decision's sentence does.
    fn whole(&self) -> Result<(), Refusal> {
        TooLong::check(&self.what)?;
        if self.what.trim().is_empty() || !self.what.trim().is_one_line() {
            return Err(Refusal::new(
                "a question is one line: the situation goes in `--why`",
            ));
        }
        if self.why.trim().is_empty() {
            return Err(Refusal::new("a question needs its situation: `--why`"));
        }
        let because = self
            .because
            .as_deref()
            .is_some_and(|because| !because.trim().is_empty());
        if self.recommend.is_some() != because {
            return Err(Refusal::new(
                "an answer you recommend comes with why: give `--recommend` and `--because` together",
            ));
        }
        let because = self.because.as_deref().map(str::trim);
        let follows = self.choices.iter().map(|choice| choice.then.as_str());
        if because
            .into_iter()
            .chain(follows)
            .any(|text| !text.is_one_line())
        {
            return Err(Refusal::new(
                "`--because` and what follows a choice are one line each: the situation goes in `--why`",
            ));
        }
        if self.choices.is_empty() {
            return Ok(());
        }
        let first = self.choices.first().map(|choice| &choice.say);
        if let Some(say) = self.recommend.as_ref().or(first) {
            Choice::offered(&self.choices, say)?;
        }
        Ok(())
    }

    /// It as the question `id` that `asker` asked at `at`.
    fn asked(self, id: QuestionId, asker: &str, at: At) -> Question {
        let trimmed = |text: String| text.trim().to_owned();
        Question {
            id,
            at,
            asker: asker.to_owned(),
            about: self.about,
            what: trimmed(self.what),
            why: trimmed(self.why),
            choices: self.choices,
            recommend: self.recommend,
            because: self.because.map(trimmed).unwrap_or_default(),
            blocks: self.blocks,
            needs: self.needs,
            told: self.told,
            difference: None,
        }
    }

    /// Every text it holds, a line each.
    fn texts(&self) -> String {
        let recommend = self.recommend.iter().map(Say::as_str);
        let choices = self
            .choices
            .iter()
            .flat_map(|choice| [choice.say.as_str(), &choice.then]);
        let named: Vec<String> = self
            .needs
            .iter()
            .chain(&self.told)
            .map(Whom::to_string)
            .collect();
        let texts = [self.what.as_str(), self.why.as_str()].into_iter();
        let texts = texts
            .chain(self.because.as_deref())
            .chain(recommend)
            .chain(choices);
        texts
            .chain(named.iter().map(String::as_str))
            .collect::<Vec<&str>>()
            .join("\n")
    }
}

impl Questioning {
    fn now(&self) -> At {
        self.sending.clock.now().into()
    }

    /// The task as it stands now.
    fn scene(&self, task: &TaskId) -> Result<Scene, Refusal> {
        let unread =
            |error: String| Refusal::new(format!("{task} did not read: {error}"));
        let plan = self.store.plan(task.as_str());
        Ok(Scene {
            task: self
                .store
                .load(task.as_str())
                .map_err(|e| unread(e.to_string()))?,
            plan: plan.map_err(|e| unread(e.to_string()))?,
            reach: self.sending.staff.reach()?,
        })
    }

    /// The question `id` while it is open, as the log has it now.
    fn open(&self, id: QuestionId, directory: &Directory) -> Result<Open, QuestionError> {
        self.sending.room.read(|mailroom| {
            let questions = mailroom.questions();
            questions
                .get(id)
                .cloned()
                .ok_or_else(|| QuestionError::over(mailroom, id, directory))
        })
    }

    /// Logs what `stage` makes of the question `read`, which the caller read, refused where somebody ended it or passed
    /// it on since.
    fn log<T>(
        &self,
        read: &Open,
        directory: &Directory,
        stage: impl FnOnce(&Mailroom) -> Result<(Vec<Record>, T), Refusal>,
    ) -> Result<T, Refusal> {
        let id = read.question.id;
        self.append(|mailroom| match mailroom.questions().get(id) {
            None => Err(QuestionError::over(mailroom, id, directory).into()),
            Some(open) if (open.ask, open.item) != (read.ask, read.item) => {
                Err(QuestionError::Moved {
                    id,
                    to: open.to.clone(),
                }
                .into())
            }
            Some(_) => stage(mailroom),
        })
    }

    fn append<T>(
        &self,
        stage: impl FnOnce(&Mailroom) -> Result<(Vec<Record>, T), Refusal>,
    ) -> Result<T, Refusal> {
        let logged = self.sending.room.append(stage, |_, staged| staged);
        logged
            .map_err(|e| e.or(|e| Refusal::new(format!("the question did not log: {e}"))))
    }

    /// A message of `by` to `to`, whose id the append gives it.
    fn message(&self, by: By<'_>, address: &str, text: String, at: At) -> Sent {
        Sent {
            id: MessageId::DAEMON,
            at,
            sender: by.sender.to_owned(),
            name: by.name.to_owned(),
            to: Vec::new(),
            address: address.to_owned(),
            text,
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            files: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
            acts: Vec::new(),
        }
    }

    /// `carrying` under the next number of the log, to those of `members` that take it.
    fn addressed(
        &self,
        scene: &Scene,
        mailroom: &Mailroom,
        carrying: Sent,
        members: Vec<String>,
    ) -> Result<Sent, Refusal> {
        let reach = &scene.reach;
        let Dispatched { to, .. } = reach.recipients(
            &carrying,
            members,
            mailroom,
            &self.sending.settings.now().limits,
        )?;
        let id = mailroom.next_id();
        Ok(Sent { id, to, ..carrying })
    }

    /// Passes `open` to the next role up the chain, with the caller's `advice`.
    fn up(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        open: &Open,
        advice: String,
    ) -> Result<Answered, Refusal> {
        self.sending.check(&advice)?;
        let id = open.question.id;
        let set = self.sending.settings.now();
        let (to, members) =
            scene.next(&set.config.routing, &open.to, None, &open.question.asker)?;
        let named = |by: &str| scene.directory().label(by).to_owned();
        let mut advised: Vec<(String, String)> = open
            .advice
            .iter()
            .map(|advice| (named(&advice.by), advice.words.clone()))
            .collect();
        advised.push((named(by.member.as_str()), advice.clone()));
        let put = Put {
            question: &open.question,
            asker: scene.directory().label(&open.question.asker),
            to: &to,
            advice: &advised,
        };
        let at = self.now();
        let carrying = Sent {
            reply: Some(open.ask),
            ..self.message(by.into(), &to, put.to_string(), at)
        };
        let placed = self.log(open, scene.directory(), |mailroom| {
            let carrying = self.addressed(scene, mailroom, carrying, members)?;
            let passed = Passed {
                id,
                by: by.member.to_string(),
                at,
                to: to.clone(),
                ask: carrying.id,
                advice,
            };
            let placed = scene.placed(id, &carrying)?;
            Ok((
                vec![Record::QuestionPassed(passed), Record::Sent(carrying)],
                placed,
            ))
        })?;
        Ok(Answered::Passed(placed))
    }

    /// Who waits for the answer to `open`: whom its asker named, and whom its item on the owner's list says it holds up
    /// now, since a manager may have written that anew.
    fn needing(&self, open: &Open) -> Vec<Whom> {
        let Question { about, needs, .. } = &open.question;
        let mut needing = needs.clone();
        self.sending.room.read(|mailroom| {
            let item = open.item.and_then(|n| mailroom.awaited_item(n));
            let details = item.and_then(|item| item.details.as_ref());
            let holds = details.into_iter().flat_map(|details| &details.holds);
            for whom in holds.filter_map(|hold| Whom::held(hold, &about.task)?.ok()) {
                // The item shows the question's own row in its asker's place: nobody named the row's owner as waiting.
                let asked_for =
                    matches!(&whom, Whom::Row(row) if about.row.as_ref() == Some(row));
                if !asked_for && !needing.contains(&whom) {
                    needing.push(whom);
                }
            }
        });
        needing
    }

    /// Ends `open` with the item `item` of the owner's list, whose answer goes to its asker and who needs it. Its
    /// task and the rows that wait for it wait for that answer too.
    fn same(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        open: &Open,
        item: u32,
    ) -> Result<Answered, Refusal> {
        let needing = self.needing(open);
        let mut hearing: Vec<String> = needing
            .iter()
            .flat_map(|whom| scene.members(whom))
            .collect();
        hearing.push(scene.directory().heir(&open.question.asker).to_owned());
        let what = self.heard_by(item, &hearing)?;
        let words = format!(
            "item {item} of {OWNER}'s list asks it already, and its answer goes to you too: {what}"
        );
        let given = Given {
            said: words.clone(),
            struck: &[],
            listed: None,
            joins: Some(item),
            how: How::Answered {
                words,
                struck: Vec::new(),
            },
        };
        self.settle(by.into(), scene, open, given)
    }

    /// Ends `open` with an answer: its asker and who needs it are woken with the whole text, and the task's lead, who is
    /// told and the managers a question came to the owner by read one line at their next turn, with who needs it and is
    /// off.
    fn settle(
        &self,
        by: By<'_>,
        scene: &Scene,
        open: &Open,
        given: Given<'_>,
    ) -> Result<Answered, Refusal> {
        let Given {
            said,
            struck,
            listed,
            joins,
            how,
        } = given;
        let question = &open.question;
        let id = question.id;
        let needs = self.needing(open);
        let named = || needs.iter().chain(&question.told);
        if let Some(whom) = struck
            .iter()
            .find(|whom| !named().any(|named| named == *whom))
        {
            let whom = whom.clone();
            return Err(QuestionError::NotNamed { id, whom }.into());
        }
        let kept = |whom: &&Whom| !struck.contains(whom);
        let nobody: Vec<Whom> = named()
            .filter(kept)
            .filter(|whom| scene.members(whom).is_empty())
            .cloned()
            .collect();
        let mut heard = BTreeSet::from([by.sender.to_owned()]);
        let mut new = |members: Vec<String>| -> Vec<String> {
            members
                .into_iter()
                .filter(|member| heard.insert(member.clone()))
                .collect()
        };
        let asker = scene.directory().heir(&question.asker).to_owned();
        let needing = needs
            .iter()
            .filter(kept)
            .flat_map(|whom| scene.members(whom));
        let label = |member: &String| scene.directory().label(member).to_owned();
        // An answer to its own ask goes also to an asker that is off.
        let needing = needing.chain(self.joined(scene, open));
        let mut woken = new(vec![asker]);
        let limits = &self.sending.settings.now().limits;
        let (off, on): (Vec<String>, Vec<String>) = new(needing.collect())
            .into_iter()
            .partition(|member| limits.off(&label(member)).is_some());
        let unheard: String = off
            .iter()
            .map(|member| Unheard::off(label(member)).to_string())
            .collect();
        woken.extend(on);
        let joined = joins.map(|n| AwaitedJoined {
            n,
            at: self.now(),
            members: woken.iter().chain(&off).cloned().collect(),
        });
        let hearing = question
            .told
            .iter()
            .filter(kept)
            .flat_map(|whom| scene.members(whom));
        let managers = open.item.map(|_| scene.holding(MANAGER));
        let leads = scene.holding(TEAM_LEAD).into_iter();
        let told = new(leads
            .chain(managers.into_iter().flatten())
            .chain(hearing)
            .collect());

        let Question {
            about, what, why, ..
        } = question;
        let named = format!(
            "{id}, {}'s question of {about}",
            scene.directory().label(&question.asker)
        );
        // A manager may have written the item anew: then its readers need both.
        let (read, listed) = match listed.filter(|listed| listed != what) {
            Some(listed) => (
                format!("{OWNER} read:\n\n{}\nIt asked:\n\n", Quoted(&listed)),
                format!("{OWNER} read: {listed} "),
            ),
            None => Default::default(),
        };
        let recorded = match how {
            How::Owner {
                settles: Some(_), ..
            } => " The decision is recorded by itself.",
            _ => "",
        };
        let whole = format!(
            "**{named}, is answered:** {said}{recorded}\n\n{read}{}\n{}",
            Quoted(what),
            Quoted(why)
        );
        let line = format!(
            "{named}, is answered: {said} {listed}It asked: {what}{recorded}{unheard}"
        );
        let at = self.now();
        let messages = [
            Sent {
                to: woken,
                answer: true,
                reply: Some(open.first),
                ..self.message(by, scene.directory().label(&question.asker), whole, at)
            },
            Sent {
                to: self.reachable(scene, told),
                notice: true,
                wake: Some(Wake::Ride),
                ..self.message(by, TEAM_LEAD, line, at)
            },
        ];
        let ended = Ended {
            id,
            by: by.sender.to_owned(),
            at,
            how,
            item: joins,
        };
        let heard = self.end(scene, open, Closing { ended, joined }, messages)?;
        Ok(Answered::Ended { heard, nobody })
    }

    /// The members who joined the item that asks `open`.
    fn joined(&self, scene: &Scene, open: &Open) -> Vec<String> {
        self.sending.room.read(|mailroom| {
            let joined = open.item.into_iter().flat_map(|n| mailroom.joined(n));
            joined
                .map(|member| scene.directory().heir(member).to_owned())
                .collect()
        })
    }

    /// Those of `members` whose limits let a message through.
    fn reachable(&self, scene: &Scene, members: Vec<String>) -> Vec<String> {
        let limits = &self.sending.settings.now().limits;
        scene.reach.but_off(members, limits).unwrap_or_default()
    }

    /// Logs the end of `open` with those of `messages` that reach anybody: the members they reach.
    fn end(
        &self,
        scene: &Scene,
        open: &Open,
        Closing { ended, joined }: Closing,
        messages: impl IntoIterator<Item = Sent>,
    ) -> Result<Vec<MemberName>, Refusal> {
        let messages: Vec<Sent> = messages
            .into_iter()
            .filter(|sent| !sent.to.is_empty())
            .collect();
        let heard = messages
            .iter()
            .flat_map(|sent| sent.to.clone())
            .collect::<Vec<String>>();
        let heard = scene.names(&heard)?;
        self.log(open, scene.directory(), |mailroom| {
            let mut records = Vec::new();
            if let Some(n) = open.item {
                records.push(Record::AwaitedDone(AwaitedDone {
                    n,
                    at: ended.at,
                    ending: Ending::Removed(ended.by.clone()),
                }));
            }
            if let Some(joined) = joined {
                mailroom.listed([joined.n])?;
                records.push(Record::AwaitedJoined(joined));
            }
            records.push(Record::QuestionEnded(ended));
            let numbered = messages.into_iter().zip(mailroom.next_ids());
            records.extend(numbered.map(|(sent, id)| Record::Sent(Sent { id, ..sent })));
            Ok((records, ()))
        })?;
        Ok(heard)
    }

    /// Takes `open` back: who had it reads so at its next turn. Who joined its item hears at once that it has no answer,
    /// and where a manager does it, so do its asker and who needs it.
    fn take_back(
        &self,
        by: &answer::Asking,
        scene: &Scene,
        open: &Open,
    ) -> Result<Answered, Refusal> {
        let Question {
            id, about, what, ..
        } = &open.question;
        let at = self.now();
        // The managers put it to the owner, so they hear that the owner has it no more.
        let to = open.item.map_or(open.to.as_str(), |_| MANAGER);
        let me = by.member.as_str();
        let asker = scene.directory().heir(&open.question.asker);
        let mut waiting = BTreeSet::new();
        if asker != me {
            let needs = self.needing(open);
            let needing = needs.iter().flat_map(|whom| scene.members(whom));
            waiting.extend(self.reachable(scene, needing.collect()));
            waiting.insert(asker.to_owned());
        }
        waiting.extend(self.reachable(scene, self.joined(scene, open)));
        waiting.remove(me);
        let taker = match asker == me {
            true => "its asker".to_owned(),
            false => format!("a {}", called(MANAGER)),
        };
        let mut told = scene.holding(to);
        told.retain(|member| member != me && !waiting.contains(member));
        let unanswered = Sent {
            to: waiting.into_iter().collect(),
            answer: true,
            reply: Some(open.first),
            ..self.message(
                by.into(),
                scene.directory().label(&open.question.asker),
                format!(
                    "{id}, a question of {about}, is off {OWNER}'s list, without an answer: {taker} took it back. {what}"
                ),
                at,
            )
        };
        let whose = scene.directory().label(me);
        let told = WatcherNotice {
            address: to.to_owned(),
            to: self.reachable(scene, told),
            text: format!(
                "{id}, a question of {about}, needs no answer: {whose} took it back. {what}"
            ),
            at,
            wake: Wake::Ride,
        }
        .sent(MessageId::DAEMON);
        let ended = Ended {
            id: *id,
            by: by.member.to_string(),
            at,
            how: How::TakenBack,
            item: None,
        };
        let heard = self.end(
            scene,
            open,
            Closing {
                ended,
                joined: None,
            },
            [unanswered, told],
        )?;
        Ok(Answered::Ended {
            heard,
            nobody: Vec::new(),
        })
    }
}

impl Waits for Questioning {
    fn waiting(&self, member: &str) -> Vec<Waiting> {
        let open: Vec<(Open, Vec<String>)> = self.sending.room.read(|mailroom| {
            let open = mailroom.questions().open();
            open.map(|open| (open.clone(), mailroom.got(open)))
                .collect()
        });
        let now = self.sending.clock.now();
        let mut waiting = Vec::new();
        let mut scenes = BTreeMap::new();
        for (open, got) in open {
            let task = &open.question.about.task;
            let scene = scenes.entry(task.clone()).or_insert_with(|| {
                self.scene(task)
                    .inspect_err(
                        |error| tracing::warn!(%error, %task, "its questions are left out of a member's next moves"),
                    )
                    .ok()
            });
            let Some(scene) = scene else {
                continue;
            };
            let late = open.late(now);
            let mine = scene.has(&open, &got, member);
            let own = scene.asked(&open, member);
            if scene.task.open() && (mine || own && late) {
                waiting.push(Waiting {
                    id: open.question.id,
                    about: open.question.about,
                    what: open.question.what,
                    to: open.to,
                    since: open.since,
                    ask: open.ask,
                    mine,
                    late,
                });
            }
        }
        waiting.sort_by_key(|question| !question.late);
        waiting
    }
}

impl QuestionError {
    /// Why `id` is not open.
    fn over(mailroom: &Mailroom, id: QuestionId, directory: &Directory) -> QuestionError {
        match mailroom.questions().ended(id) {
            None => QuestionError::Unknown(id),
            Some(Ended { by, at, how, .. }) => QuestionError::Ended {
                id,
                by: directory.label(by).to_owned(),
                how: match how {
                    How::Answered { .. } | How::Owner { .. } => "answered it",
                    How::Decision { .. } => "ended it with a decision",
                    How::TakenBack => "took it back",
                    How::Unknown => "ended it",
                },
                at: *at,
            },
        }
    }
}

impl Open {
    /// Whether a team lead or the manager has it for too long at `now`.
    fn late(&self, now: Timestamp) -> bool {
        matches!(self.to.as_str(), TEAM_LEAD | MANAGER)
            && now.duration_since(self.since.into()) >= LATE
    }
}

impl Answer<AskRoute> for Questioning {
    /// Asks a question of an open task as the caller, whom the task or the staff gives its role.
    fn answer(&self, by: &answer::Asking, ask: Asking) -> Result<Placed, Refusal> {
        self.sending.check(&ask.texts())?;
        ask.whole()?;
        let task = &ask.about.task;
        let scene = self.scene(task)?;
        if !scene.task.open() {
            return Err(QuestionError::Closed(task.clone()).into());
        }
        scene
            .one_subtask(&ask.about)
            .or_else(|refused| match refused {
                QuestionError::Epic { task, .. } if !self.shows(&scene, by)? => {
                    Err(Refusal::from(QuestionError::Epic {
                        task,
                        rows: Vec::new(),
                    }))
                }
                refused => Err(refused.into()),
            })?;
        let plan = scene.plan.rows();
        let unknown = [&ask.needs, &ask.told]
            .into_iter()
            .flatten()
            .filter_map(|whom| match whom {
                Whom::Row(row) => Some(row),
                Whom::Member(_) | Whom::Role(_) => None,
            })
            .find(|name| !plan.iter().any(|row| name.names(row)));
        if let Some(row) = unknown {
            return Err(QuestionError::NoRow {
                task: task.clone(),
                row: row.to_string(),
            }
            .into());
        }
        let named = ask.needs.iter().chain(&ask.told);
        if let Some(whom) = named
            .filter(|whom| !matches!(whom, Whom::Row(_)))
            .find(|whom| scene.members(whom).is_empty())
        {
            return Err(QuestionError::Reaches(whom.clone()).into());
        }
        self.replaceable(&ask.choices, &ask.about)?;
        let asker = by.member.as_str();
        if ask.blocks && !scene.task.members.contains_key(asker) {
            return Err(QuestionError::Stranger(task.clone()).into());
        }
        let set = self.sending.settings.now();
        match self.answerer(&scene, &ask, &set.config.routing)? {
            Answerer::Owner(his) => return self.straight(by, &scene, ask, his),
            Answerer::Member if scene.directory().is_manager(asker) => {
                return self.straight(by, &scene, ask, None)
            }
            Answerer::Member => {}
        }
        if ask.owner.is_some() {
            return Err(QuestionError::Members.into());
        }
        let in_task = scene.task.members.get(asker).map(String::as_str);
        let role = in_task
            .or_else(|| scene.directory().held_by(asker).next())
            .ok_or_else(|| {
                Refusal::new("a question comes from a member of the task or of the staff")
            })?;
        let (to, members) =
            scene.next(&set.config.routing, role, ask.topic.as_deref(), asker)?;
        let at = self.now();
        self.append(|mailroom| {
            let question = ask.asked(mailroom.questions().next(), asker, at);
            let put = Put {
                question: &question,
                asker: scene.directory().label(asker),
                to: &to,
                advice: &[],
            };
            let carrying = self.message(by.into(), &to, put.to_string(), at);
            let carrying = self.addressed(&scene, mailroom, carrying, members)?;
            let placed = scene.placed(question.id, &carrying)?;
            let asked = Asked {
                question,
                to: to.clone(),
                ask: carrying.id,
            };
            Ok((
                vec![Record::QuestionAsked(asked), Record::Sent(carrying)],
                placed,
            ))
        })
    }
}

impl Answer<AnswerRoute> for Questioning {
    /// Ends the question or passes it on, for the role that has it or a manager. Its asker takes it back, and a manager
    /// takes it off the owner's list.
    fn answer(&self, by: &answer::Asking, ask: Answering) -> Result<Answered, Refusal> {
        let Answering { id, act } = ask;
        let reach = self.sending.staff.reach()?;
        let open = self.open(id, &reach.directory)?;
        let scene = self.scene(&open.question.about.task)?;
        let me = by.member.as_str();
        let manages = scene.directory().is_manager(me);
        let got = self.sending.room.read(|mailroom| mailroom.got(&open));
        let answers = manages || scene.has(&open, &got, me);
        match act {
            Reply::Decision { decision } if manages => {
                self.decision(by, &scene, &open, decision)
            }
            Reply::Decision { .. } => Err(QuestionError::ManagersDecide.into()),
            Reply::Word { word } if manages || scene.asked(&open, me) => {
                self.word(&scene, &open, word)
            }
            Reply::Word { .. } => Err(QuestionError::NotToYou(id).into()),
            Reply::Answer { .. } | Reply::Up { .. } | Reply::Same { .. }
                if open.item.is_some() =>
            {
                Err(QuestionError::Owners(id).into())
            }
            Reply::TakeBack
                if !scene.asked(&open, me) && !(manages && open.item.is_some()) =>
            {
                Err(QuestionError::NotYours(id).into())
            }
            Reply::Answer { .. } | Reply::Up { .. } | Reply::Same { .. } if !answers => {
                Err(QuestionError::Elsewhere { id, to: open.to }.into())
            }
            Reply::Answer { words, strike } => {
                let words = words.trim().to_owned();
                self.sending.check(&words)?;
                let settled = Settled::of(&open.question.choices, &words);
                if let Some(ends) = settled.replaces() {
                    return Err(QuestionError::Ends { id, ends }.into());
                }
                let given = Given {
                    said: settled.to_string(),
                    struck: &strike,
                    listed: None,
                    joins: None,
                    how: How::Answered {
                        words,
                        struck: strike.clone(),
                    },
                };
                self.settle(by.into(), &scene, &open, given)
            }
            Reply::Up {
                advice,
                details,
                recommend,
                unlike,
            } => {
                let bare = *details == Draft::default() && recommend.is_none();
                // Whom a manager handed its question may answer it, and puts nothing on the owner's list.
                let to_owner = open.to == MANAGER || !bare;
                match (manages && to_owner, to_owner) {
                    (true, _) => {
                        let details = *details;
                        self.to_owner(
                            by,
                            &scene,
                            &open,
                            ToOwner {
                                advice,
                                details,
                                recommend,
                                unlike,
                            },
                        )
                    }
                    (false, false) => self.up(by, &scene, &open, advice),
                    (false, true) => Err(QuestionError::NotToOwner(id, open.to).into()),
                }
            }
            Reply::Same { item } => self.same(by, &scene, &open, item),
            Reply::TakeBack => self.take_back(by, &scene, &open),
        }
    }
}

impl Answer<MineRoute> for Questioning {
    fn answer(&self, by: &answer::Asking, (): ()) -> Result<Vec<Mine>, Refusal> {
        let Reach { directory, .. } = self.sending.staff.reach()?;
        Ok(self.sending.room.read(|mailroom| {
            let open = mailroom.questions().open().map(|open| &open.question);
            open.filter(|question| directory.heir(&question.asker) == by.member.as_str())
                .map(|question| Mine {
                    id: question.id,
                    what: question.what.clone(),
                })
                .collect()
        }))
    }
}

impl Questioning {
    /// Whether the texts of the task of `scene` are for the caller.
    fn shows(&self, scene: &Scene, by: &answer::Asking) -> Result<bool, Refusal> {
        let caller = Session {
            id: by.member.as_str().to_owned(),
            claude: None,
        };
        let closed = self.build.closed_tasks()?;
        Ok(scene.directory().shows(&scene.task, &caller, &closed))
    }
}

impl Answer<RaisedRoute> for Questioning {
    /// The questions of `tasks`; of one whose texts stay with its members, any other caller learns that it was asked, to
    /// whom, by whom and since when, and not which of its rows a message waits at.
    fn answer(
        &self,
        by: &answer::Asking,
        tasks: Vec<TaskId>,
    ) -> Result<TaskQuestions, Refusal> {
        let told = self.sending.room.read(|mailroom| mailroom.told_of(&tasks));
        let caller = Session {
            id: by.member.as_str().to_owned(),
            claude: None,
        };
        let told = self.without_orders(told, &caller)?;
        let closed = self.build.closed_tasks()?;
        let is_closed = |task: &&TaskId| closed.named(task.as_str()).is_some();
        let waited: BTreeSet<TaskId> = told
            .asks_wait()
            .iter()
            .map(|row| row.task.clone())
            .collect();
        let kept: BTreeSet<&TaskId> =
            tasks.iter().chain(&waited).filter(is_closed).collect();
        if kept.is_empty() {
            return Ok(told);
        }
        let Reach { directory, .. } = self.sending.staff.reach()?;
        kept.into_iter().try_fold(told, |told, id| {
            let task = self.store.load(id.as_str())?;
            Ok(match directory.shows(&task, &caller, &closed) {
                true => told,
                false => told.without_texts(id),
            })
        })
    }
}
