//! A question of the page to the daemon: a route on a closed list, and its ask from the address's query.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use co_core::daemon::{self, Daemon, Route, Unanswered};
use co_messages::envelope::Seq;
use co_messages::traffic::TrafficRoute;
use co_page::day::DayRoute;
use co_page::decisions::DecisionsRoute;
use co_page::deploys::DeploysRoute;
use co_page::disk::{AskDisk, DiskRoute};
use co_page::follow::{FollowRoute, Marks};
use co_page::history::HistoryRoute;
use co_page::look::LookRoute;
use co_page::members::MembersRoute;
use co_page::merges::{MergeTitlesRoute, MergesRoute};
use co_page::notes::NotesRoute;
use co_page::roles::RolesRoute;
use co_page::rows::RowsRoute;
use co_page::runs::RunsRoute;
use co_page::steps::StepsRoute;
use co_page::switches::SwitchesRoute;
use co_page::talk::TalkRoute;
use co_page::tasks::TasksRoute;
use co_page::waits::WaitsRoute;
use co_page::wishes::WishesRoute;
use co_watch::versions::VersionsRoute;
use percent_encoding::percent_decode_str;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::copies::Copies;
use crate::follow::Follower;
use crate::text::Text;

/// How long the daemon has for one answer.
pub(crate) const DEADLINE: Duration = Duration::from_secs(10);

/// How long it has where it reads GitHub first.
pub(crate) const GITHUB_DEADLINE: Duration = Duration::from_secs(60);

/// Why a question has no answer. No reason carries a word of the question or of the daemon's.
#[derive(Clone, Copy, Debug, thiserror::Error)]
pub(crate) enum NoAnswer {
    /// The route's ask has no such field, needs another, or cannot read a value.
    #[error("the question does not fit its route")]
    Unfit,
    /// The daemon refused it.
    #[error("the daemon refused the question")]
    Refused,
    /// The daemon did not answer, or not with what the route answers.
    #[error("the daemon gave no answer")]
    Silent,
    /// As many pages wait for a change as may.
    #[error("too many pages wait")]
    Full,
    /// As many files arrive as may at once.
    #[error("two files arrive already")]
    Arriving,
    /// There is no room for one more file.
    #[error("too many files wait to be sent, or the disk is full")]
    NoRoom,
    /// A file came and could not be kept.
    #[error("the file could not be kept")]
    NotKept,
}

impl From<&Unanswered> for NoAnswer {
    fn from(unanswered: &Unanswered) -> NoAnswer {
        match unanswered {
            Unanswered::Refused(_) => NoAnswer::Refused,
            Unanswered::NotRunning
            | Unanswered::Lost
            | Unanswered::Deadline(_)
            | Unanswered::Late(_)
            | Unanswered::Garbled(_) => NoAnswer::Silent,
        }
    }
}

/// How the answer to a question is read, as JSON, from the fields of its query.
type Read = fn(Fields, &dyn Daemon, &Follower) -> Result<String, NoAnswer>;

/// A route a page may ask. It only reads.
#[derive(Clone, Copy)]
pub(crate) struct Question {
    /// The route's name.
    pub(crate) name: &'static str,
    read: Read,
}

/// Every one a page may ask.
const QUESTIONS: [Question; 22] = [
    Question::whole::<TasksRoute>(),
    Question::of::<RowsRoute>(),
    Question::whole::<WaitsRoute>(),
    Question::whole::<MembersRoute>(),
    Question::whole::<MergesRoute>(),
    Question::whole::<MergeTitlesRoute>(),
    Question::whole::<RunsRoute>(),
    Question::of::<DayRoute>(),
    Question::of::<TrafficRoute>(),
    Question::whole::<SwitchesRoute>(),
    Question {
        name: DiskRoute::NAME,
        read: |fields, daemon, _| answer::<DiskRoute>(&fields.disk()?, daemon),
    },
    Question::of::<TalkRoute>(),
    Question::of::<HistoryRoute>(),
    Question::whole::<NotesRoute>(),
    Question::of::<DecisionsRoute>(),
    Question::whole::<RolesRoute>(),
    Question::of::<DeploysRoute>(),
    Question::of::<StepsRoute>(),
    Question::whole::<VersionsRoute>(),
    Question::whole::<LookRoute>(),
    Question::whole::<WishesRoute>(),
    Question {
        name: FollowRoute::NAME,
        read: |fields, daemon, follower| json(&follower.follow(fields.marks()?, daemon)?),
    },
];

impl Question {
    /// A route that takes no field.
    const fn whole<R: Route<Ask = ()>>() -> Question {
        Question {
            name: R::NAME,
            read: |fields, daemon, _| fields.none().and_then(|ask| answer::<R>(&ask, daemon)),
        }
    }

    /// A route whose ask is the query's fields.
    const fn of<R: Route>() -> Question {
        Question {
            name: R::NAME,
            read: |fields, daemon, _| fields.ask().and_then(|ask| answer::<R>(&ask, daemon)),
        }
    }

    /// The route `name` names, if a page may ask it.
    pub(crate) fn named(name: &str) -> Option<Question> {
        QUESTIONS.into_iter().find(|question| question.name == name)
    }

    /// The daemon's answer as JSON to the ask that `query` holds, the text behind the address's `?`.
    pub(crate) fn ask(self, query: &str, daemon: &dyn Daemon, shared: &Shared) -> Result<Arc<Text>, NoAnswer> {
        let read = || {
            let json = (self.read)(Fields::read(query)?, daemon, &shared.follower)?;
            Ok(Arc::new(Text::from(json)))
        };
        match self.name {
            // A copy would begin no new look, and hold an old free space.
            FollowRoute::NAME | DiskRoute::NAME => read(),
            name => shared.copies.outcome((name, query.to_owned()), &shared.follower, read),
        }
    }

    /// Whether its answer goes out packed. The length of a packed answer tells whether what somebody outside wrote stands
    /// in it twice, so an answer that also holds a secret never joins these.
    pub(crate) fn packs(self) -> bool {
        self.name == TasksRoute::NAME
    }
}

/// What the pages share, so that many ask the daemon no more than one does.
#[derive(Default)]
pub(crate) struct Shared {
    follower: Follower,
    copies: Copies,
}

impl Shared {
    /// Forgets what the pages read: something was written.
    pub(crate) fn forget(&self) {
        self.copies.forget();
    }
}

/// The answer of a route that only reads.
fn answer<R: Route>(ask: &R::Ask, daemon: &dyn Daemon) -> Result<String, NoAnswer> {
    const { assert!(!R::WRITES, "a page asks no route that writes") };
    json(&daemon::ask::<R>(daemon, ask, DEADLINE).map_err(|unanswered| NoAnswer::from(&unanswered))?)
}

/// What a browser reads.
pub(crate) fn json(answer: &impl Serialize) -> Result<String, NoAnswer> {
    serde_json::to_string(answer).map_err(|_| NoAnswer::Silent)
}

/// The fields of a query, each named once.
struct Fields(BTreeMap<String, String>);

impl Fields {
    /// The fields of `query`, encoded as a form's.
    fn read(query: &str) -> Result<Fields, NoAnswer> {
        let mut fields = BTreeMap::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').ok_or(NoAnswer::Unfit)?;
            if fields.insert(Fields::text(name)?, Fields::text(value)?).is_some() {
                return Err(NoAnswer::Unfit);
            }
        }
        Ok(Fields(fields))
    }

    /// A name or a value as it was before the encoding.
    fn text(encoded: &str) -> Result<String, NoAnswer> {
        let spaced = encoded.replace('+', " ");
        let text = percent_decode_str(&spaced).decode_utf8();
        text.map(String::from).map_err(|_| NoAnswer::Unfit)
    }

    /// The ask of a route that takes no field.
    fn none(self) -> Result<(), NoAnswer> {
        self.0.is_empty().then_some(()).ok_or(NoAnswer::Unfit)
    }

    /// The marks a page holds, or none where it names none.
    fn marks(mut self) -> Result<Option<Marks>, NoAnswer> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let marks = Marks {
            started: self.take("started")?,
            mail: Seq(self.take("mail")?),
            store: self.take("store")?,
            staff: self.take("staff")?,
            waits: self.take("waits")?,
            prs: self.take("prs")?,
            unnamed: self.take("unnamed")?,
            quiet: self.take("quiet")?,
            disk: self.take("disk")?,
            deploys: self.take("deploys")?,
            runs: self.take("runs")?,
        };
        self.none().map(|()| Some(marks))
    }

    /// What a page asks of the disk: the last look, unless it asks for another.
    fn disk(mut self) -> Result<AskDisk, NoAnswer> {
        let again = !self.0.is_empty() && self.take("again")?;
        self.none().map(|()| AskDisk { again })
    }

    /// Takes out the value of the field `name`, which has to be there.
    fn take<T: FromStr>(&mut self, name: &str) -> Result<T, NoAnswer> {
        let value = self.0.remove(name).ok_or(NoAnswer::Unfit)?;
        value.parse().map_err(|_| NoAnswer::Unfit)
    }

    /// The ask with these fields, through JSON, which an ask reads its optional fields from.
    fn ask<A: DeserializeOwned>(self) -> Result<A, NoAnswer> {
        let fields = serde_json::to_string(&self.0).map_err(|_| NoAnswer::Unfit)?;
        serde_json::from_str(&fields).map_err(|_| NoAnswer::Unfit)
    }
}
