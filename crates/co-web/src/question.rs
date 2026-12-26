//! A question of the page to the daemon: a route on a closed list, and its ask from the address's query.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use co_core::daemon::{
    self,
    Daemon,
    Route,
    Unanswered,
};
use co_messages::{
    envelope::Seq,
    traffic::TrafficRoute,
};
use co_page::{
    day::DayRoute,
    decisions::DecisionsRoute,
    deploys::DeploysRoute,
    disk::{
        AskDisk,
        DiskRoute,
    },
    follow::{
        FollowRoute,
        Marks,
    },
    gripes::GripesRoute,
    history::HistoryRoute,
    look::LookRoute,
    mail::MailRoute,
    members::MembersRoute,
    merges::{
        MergeTitlesRoute,
        MergesRoute,
    },
    notes::NotesRoute,
    roles::RolesRoute,
    rows::RowsRoute,
    runs::RunsRoute,
    steps::StepsRoute,
    stream::{
        Held,
        Stream,
        StreamRoute,
        Topic,
    },
    switches::SwitchesRoute,
    table::TableRoute,
    talk::TalkRoute,
    tasks::TasksRoute,
    waits::WaitsRoute,
    wishes::WishesRoute,
};
use co_watch::versions::VersionsRoute;
use percent_encoding::percent_decode_str;
use serde::{
    Serialize,
    de::DeserializeOwned,
};

use crate::{
    body::Body,
    copies::Copies,
    follow::Follower,
};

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
    /// The speech program wrote no text.
    #[error("the speech program wrote no text")]
    Unheard,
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

/// Whether an answer goes out packed. The length of a packed answer tells whether what somebody outside wrote stands in
/// it twice, so one that also holds a secret goes as it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holds {
    /// A value that grants something, such as the mark a press must carry.
    Secret,
    /// None: it goes packed.
    Nothing,
    /// What the topics it is asked for hold.
    ByTopic,
}

/// A route a page may ask. It only reads.
#[derive(Clone, Copy)]
pub(crate) struct Question {
    /// The route's name.
    pub(crate) name: &'static str,
    /// A sample of its answer, as `cargo run -p co-web --example samples` writes it. The file of a new route starts
    /// empty.
    pub(crate) sample: &'static str,
    holds: Holds,
    read: Read,
}

/// Every one a page may ask.
pub(crate) const QUESTIONS: [Question; 26] = [
    Question::whole::<TasksRoute>(
        Holds::Nothing,
        include_str!("../answers/page.tasks.json"),
    ),
    Question::whole::<TableRoute>(
        Holds::Nothing,
        include_str!("../answers/page.table.json"),
    ),
    Question::of::<RowsRoute>(Holds::Nothing, include_str!("../answers/page.rows.json")),
    Question::whole::<WaitsRoute>(
        Holds::Secret,
        include_str!("../answers/page.waits.json"),
    ),
    Question::whole::<MembersRoute>(
        Holds::Nothing,
        include_str!("../answers/page.members.json"),
    ),
    Question::whole::<MergesRoute>(
        Holds::Nothing,
        include_str!("../answers/page.merges.json"),
    ),
    Question::whole::<MergeTitlesRoute>(
        Holds::Nothing,
        include_str!("../answers/page.merge_titles.json"),
    ),
    Question::whole::<RunsRoute>(
        Holds::Nothing,
        include_str!("../answers/page.runs.json"),
    ),
    Question::of::<DayRoute>(Holds::Nothing, include_str!("../answers/page.day.json")),
    // Ids, names, kinds and moments: a field with a mark, a pass or a message's words would make this `Holds::Secret`.
    Question::of::<TrafficRoute>(
        Holds::Nothing,
        include_str!("../answers/msg.traffic.json"),
    ),
    Question::whole::<SwitchesRoute>(
        Holds::Nothing,
        include_str!("../answers/page.switches.json"),
    ),
    Question {
        name: DiskRoute::NAME,
        sample: include_str!("../answers/disk.look.json"),
        holds: Holds::Secret,
        read: |fields, daemon, _| answer::<DiskRoute>(&fields.disk()?, daemon),
    },
    Question::of::<TalkRoute>(Holds::Nothing, include_str!("../answers/page.talk.json")),
    Question::whole::<MailRoute>(
        Holds::Nothing,
        include_str!("../answers/page.mail.json"),
    ),
    Question::of::<HistoryRoute>(
        Holds::Nothing,
        include_str!("../answers/page.history.json"),
    ),
    Question::whole::<GripesRoute>(
        Holds::Nothing,
        include_str!("../answers/page.gripes.json"),
    ),
    Question::whole::<NotesRoute>(
        Holds::Nothing,
        include_str!("../answers/page.notes.json"),
    ),
    Question::of::<DecisionsRoute>(
        Holds::Nothing,
        include_str!("../answers/page.decisions.json"),
    ),
    Question::whole::<RolesRoute>(
        Holds::Nothing,
        include_str!("../answers/page.roles.json"),
    ),
    Question::of::<DeploysRoute>(
        Holds::Nothing,
        include_str!("../answers/page.deploys.json"),
    ),
    Question::of::<StepsRoute>(
        Holds::Nothing,
        include_str!("../answers/page.steps.json"),
    ),
    Question::whole::<VersionsRoute>(
        Holds::Nothing,
        include_str!("../answers/versions.read.json"),
    ),
    Question::whole::<LookRoute>(
        Holds::Nothing,
        include_str!("../answers/page.look.json"),
    ),
    Question::whole::<WishesRoute>(
        Holds::Nothing,
        include_str!("../answers/page.wishes.json"),
    ),
    Question {
        name: FollowRoute::NAME,
        sample: include_str!("../answers/page.follow.json"),
        holds: Holds::Nothing,
        read: |fields, daemon, follower| json(&follower.follow(fields.marks()?, daemon)?),
    },
    Question {
        name: StreamRoute::NAME,
        sample: include_str!("../answers/page.stream.json"),
        holds: Holds::ByTopic,
        read: |fields, daemon, _| {
            let ask = fields.stream()?;
            answer_within::<StreamRoute>(
                &ask,
                daemon,
                StreamRoute::POLL.saturating_add(DEADLINE),
            )
        },
    },
];

/// The same sample under the name by which a page keeps it that knew the answer in two forms.
pub(crate) const STREAM_BY_TOPIC: (&str, &str) = (
    "page.stream.by_topic",
    include_str!("../answers/page.stream.by_topic.json"),
);

impl Question {
    /// A route that takes no field.
    const fn whole<R: Route<Ask = ()>>(holds: Holds, sample: &'static str) -> Question {
        Question {
            name: R::NAME,
            sample,
            holds,
            read: |fields, daemon, _| {
                fields.none().and_then(|ask| answer::<R>(&ask, daemon))
            },
        }
    }

    /// A route whose ask is the query's fields.
    const fn of<R: Route>(holds: Holds, sample: &'static str) -> Question {
        Question {
            name: R::NAME,
            sample,
            holds,
            read: |fields, daemon, _| {
                fields.ask().and_then(|ask| answer::<R>(&ask, daemon))
            },
        }
    }

    /// The route `name` names, if a page may ask it.
    pub(crate) fn named(name: &str) -> Option<Question> {
        QUESTIONS.into_iter().find(|question| question.name == name)
    }

    /// The daemon's answer as JSON to the ask that `query` holds, the text behind the address's `?`.
    pub(crate) fn ask(
        self,
        query: &str,
        daemon: &dyn Daemon,
        shared: &Shared,
    ) -> Result<Arc<Body>, NoAnswer> {
        let read = || {
            let json = (self.read)(Fields::read(query)?, daemon, &shared.follower)?;
            Ok(Arc::new(Body::from(json.into_bytes())))
        };
        match self.shares() {
            true => shared.copies.outcome(
                (self.name, query.to_owned()),
                &shared.follower,
                read,
            ),
            false => read(),
        }
    }

    /// Whether its answer to `query` goes out packed.
    pub(crate) fn packs(self, query: &str) -> bool {
        match self.holds {
            Holds::Nothing => true,
            Holds::Secret => false,
            Holds::ByTopic => {
                let asked = Fields::read(query).and_then(Fields::stream);
                asked.is_ok_and(|asked| !asked.topics.iter().any(|topic| topic.grants()))
            }
        }
    }

    /// Whether the pages share one copy of its answer, by whose tag each asks for it again. A copy of the others would
    /// begin no new look, and hold an old free space.
    pub(crate) fn shares(self) -> bool {
        !self.waits() && self.name != DiskRoute::NAME
    }

    /// Whether its answer comes once something changed, so that a page waits for it.
    pub(crate) fn waits(self) -> bool {
        matches!(self.name, FollowRoute::NAME | StreamRoute::NAME)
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
    answer_within::<R>(ask, daemon, DEADLINE)
}

/// The answer of a route that only reads, which has until the `deadline`.
fn answer_within<R: Route>(
    ask: &R::Ask,
    daemon: &dyn Daemon,
    deadline: Duration,
) -> Result<String, NoAnswer> {
    const { assert!(!R::WRITES, "a page asks no route that writes") };
    json(
        &daemon::ask::<R>(daemon, ask, deadline)
            .map_err(|unanswered| NoAnswer::from(&unanswered))?,
    )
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
            if fields
                .insert(Fields::text(name)?, Fields::text(value)?)
                .is_some()
            {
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

    /// What a page asks of the stream: `topics`, and the state it holds, which is `of` some. A page that knows no topics
    /// names none, and means the table in both. One that asks `anew` hears at once.
    /// The word `by_topic` says nothing more: a page of before says with it that it holds each topic by itself, as all do.
    fn stream(mut self) -> Result<Stream, NoAnswer> {
        let topics = self.topics("topics")?;
        let anew = self.0.contains_key("anew") && self.take("anew")?;
        if self.0.contains_key("by_topic") {
            self.take::<bool>("by_topic")?;
        }
        let known = match self.0.is_empty() {
            true => None,
            false => Some(Held {
                started: self.take("started")?,
                change: self.take("change")?,
                topics: self.topics("of")?,
            }),
        };
        self.none().map(|()| Stream {
            known,
            topics,
            poll: if anew {
                Duration::ZERO
            } else {
                StreamRoute::POLL
            },
            anew,
        })
    }

    /// Takes out the topics that the field `name` lists, with commas between them; the table where there is none.
    fn topics(&mut self, name: &str) -> Result<BTreeSet<Topic>, NoAnswer> {
        if !self.0.contains_key(name) {
            return Ok([Topic::Table].into());
        }
        let listed: String = self.take(name)?;
        let topics = listed.split(',').map(str::parse);
        topics
            .collect::<Result<_, _>>()
            .map_err(|_| NoAnswer::Unfit)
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
