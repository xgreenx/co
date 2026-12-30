//! `msg.prompt`: whether a mod that delivers prompts the calling session now, or what a harness launcher hands its
//! member. `msg.post`: what a hook adds to a session's prompt, to its next tool result or to the block that keeps its
//! turn going, recorded, so `msg.prompt` leaves it to that turn. Each first settles what went before.

use std::{
    collections::BTreeSet,
    fmt,
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Clock,
    CompanySession,
    HookRoom,
    MemberName,
    Refusal,
    RunRef,
};
use co_store::roster::Directory;
use jiff::Timestamp;

use crate::{
    answer::{
        Answer,
        Asking,
    },
    envelope::{
        Delivery,
        MessageId,
        PostAsk,
        PostRoute,
        Posted,
        PromptRoute,
    },
    files::Files,
    members::Staff,
    messages::{
        record::Sent,
        room::Room,
    },
    msg::{
        begun::Begun,
        decisions::{
            Decisions,
            LogEnd,
        },
        delivered::{
            Delivered,
            Deliveries,
            Seen,
        },
        shown::Shown,
        stamps::Stamps,
        wait::Hearing,
        window::Window,
    },
};

/// How long a session asks again while a watcher's wake of it runs: the wake has its messages until it ends.
pub const WAKE_HOLD: Duration = Duration::from_secs(30);

/// How long a message a hook posted to a session stays the turn's that took it: the mod delivers it only
/// once this passes with it still unread.
pub const DELIVERED: Duration = Duration::from_secs(30 * 60);

/// Hears of the workflow runs a member's command started.
pub trait Starts: Send + Sync {
    /// `member` started `runs`.
    fn started(&self, member: &MemberName, runs: &BTreeSet<RunRef>);
}

/// `msg.prompt`'s and `msg.post`'s answers, over the daemon's mailroom.
#[derive(Clone)]
pub struct Prompting {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, for each recipient's label.
    pub staff: Arc<dyn Staff>,
    /// The owner's hold, quiet windows, stops and wakes.
    pub hearing: Arc<dyn Hearing>,
    /// What each calling session was delivered.
    pub deliveries: Arc<Deliveries>,
    /// Which asks their members have begun.
    pub begun: Arc<Begun>,
    /// The owner's decisions for each member's open rows.
    pub decisions: Arc<dyn Decisions>,
    /// What hears of the runs their commands start.
    pub starts: Arc<dyn Starts>,
    /// Which settings their sessions run with.
    pub stamps: Arc<Stamps>,
    /// The files that messages from a chat name.
    pub files: Files,
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Prompting {
    /// What to deliver to `asking`'s member of its unread messages `unread` at `now`, before any is shaped: the heard
    /// ones, none while a stop stands or the member sleeps; nothing while none of them prompts but those a hook posted to `asking`'s session
    /// within [`DELIVERED`], which are that turn's, and those whose name it has as too long to carry; a wait while the quiet
    /// window the first other one that prompts opened, or a wake, runs.
    fn due(
        &self,
        asking: &Asking,
        unread: Vec<Sent>,
        now: Timestamp,
    ) -> Result<Vec<Sent>, Delivery> {
        let member = &asking.member;
        let company = self.hearing.look();
        let heard: Vec<Sent> = unread
            .into_iter()
            .filter(|sent| company.heard(member, sent))
            .collect();
        if heard.is_empty() || company.asleep(member) || company.stopped(member) {
            return Err(Delivery::Nothing);
        }
        let held = self.deliveries.of(&asking.session);
        let taken = |sent: &Sent| {
            let turns = |at: &At| Timestamp::from(*at + DELIVERED) > now;
            match held.marks.get(&sent.id) {
                Some(at) => turns(at),
                // A name that landed has no mark any more, and only its reading ends it.
                None => held.named.contains(&sent.id),
            }
        };
        let window = Window {
            quiet: company.quiet(member),
            rushes: |sent: &Sent| company.rushes(sent),
        };
        let Some(opens) = window
            .due(heard.iter().filter(|sent| !taken(sent)))
            .map(Timestamp::from)
        else {
            return Err(Delivery::Nothing);
        };
        if opens > now {
            return Err(Delivery::Wait(now.duration_until(opens).unsigned_abs()));
        }
        if company.in_wake(member) {
            return Err(Delivery::Wait(WAKE_HOLD));
        }
        Ok(heard)
    }

    /// Records `delivered` out of its member's unread ids, read before the record's lock is taken. A record that does
    /// not save is warned of, and the delivery answers all the same.
    fn record(&self, delivered: Delivered<'_>, roster: &Directory) {
        let asking = delivered.to;
        let unread: BTreeSet<MessageId> = self.room.read(|mailroom| {
            mailroom
                .inbox(asking.member.as_str())
                .unread()
                .map(|sent| sent.id)
                .collect()
        });
        if let Err(error) = self.deliveries.record(delivered, &unread, roster) {
            error.warn(&asking.session);
        }
    }
}

impl Answer<PromptRoute> for Prompting {
    /// The caller's member's delivery now. The mailroom's lock is held only to read the unread messages, and let go
    /// before the delivered record's lock is taken.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Delivery, Refusal> {
        let now = self.clock.now();
        self.deliveries
            .settle(asking, Seen::In(None), &self.room, now.into());
        let unread = self.room.read(|mailroom| {
            mailroom
                .inbox(asking.member.as_str())
                .unread()
                .cloned()
                .collect::<Vec<Sent>>()
        });
        let heard = match self.due(asking, unread, now) {
            Ok(heard) => heard,
            Err(delivery) => return Ok(delivery),
        };
        let reach = self.staff.reach()?;
        Ok(Delivery::Carries(self.files.received(&reach, &heard)?))
    }
}

impl Prompting {
    /// [`PostRoute`]'s answer, each part timed into `parts`, once the asks the call begins are marked. The mailroom's lock is held only to read the unread
    /// messages and the log's end: whether each is heard, which can read the task store, is asked after it is let go.
    fn post(
        &self,
        asking: &Asking,
        ask: &PostAsk,
        parts: &mut PostParts,
    ) -> Result<Posted, Refusal> {
        let member = &asking.member;
        let now = self.clock.now();
        self.deliveries.settle(
            asking,
            Seen::In(ask.conversation.as_ref()),
            &self.room,
            now.into(),
        );
        parts.lap("settled");
        // Under a stop their notice stays unread, as any other message.
        let decisions = self.decided(member);
        parts.lap("decided");
        let held = self.deliveries.of(&asking.session);
        parts.lap("delivered");
        let (locked, unread, mut posted) = self.room.read(|mailroom| {
            let locked = Instant::now();
            self.begun
                .mark(&mailroom.inbox(member.as_str()), member, &ask.requests);
            let unread: Vec<Sent> = mailroom
                .inbox(member.as_str())
                .unread()
                .filter(|sent| {
                    !held.marks.contains_key(&sent.id) && !held.named.contains(&sent.id)
                })
                .cloned()
                .collect();
            let posted = Posted {
                shown: Shown::default(),
                // Until it is known who runs what, mail at an action may be this member's.
                pending: !held.marks.is_empty() || mailroom.runs_as_of().is_none(),
                log: mailroom.file().to_owned(),
                end: mailroom.end(),
                decisions,
                staff: mailroom.runs_as_of().cloned(),
            };
            (locked, unread, posted)
        });
        parts.until("locking", locked);
        parts.lap("read");
        // Most calls find nothing unread, and a stop is judged from the conversations of every member.
        if unread.is_empty() {
            return Ok(posted);
        }
        // One view of the company, read after the mailroom's lock is let go, judges the whole post.
        let company = self.hearing.look();
        parts.lap("look");
        let woken = company.in_wake(member);
        parts.lap("wake");
        let kept_back = woken || company.asleep(member) || company.stopped(member);
        parts.lap("stop");
        let (fresh, waiting): (Vec<Sent>, Vec<Sent>) = unread
            .into_iter()
            .partition(|sent| !kept_back && company.heard(member, sent));
        // The end of a rest, a stop, a wake or a hold is no record of the log, so only the next ask finds these.
        posted.pending |= !waiting.is_empty();
        parts.lap("heard");
        if fresh.is_empty() {
            return Ok(posted);
        }
        let reach = self.staff.reach()?;
        let received = self.files.received(&reach, &fresh)?;
        let (shown, left) = Shown::fitting(received, ask.room, HookRoom::hook());
        posted.pending |= left > 0 || !shown.is_empty();
        posted.shown = shown;
        parts.lap("shaped");
        if posted.shown.is_empty() {
            return Ok(posted);
        }
        let delivered = Delivered {
            to: asking,
            conversation: ask.conversation.as_ref(),
            shown: &posted.shown,
            at: At::exact(now),
        };
        self.record(delivered, &reach.directory);
        parts.lap("recorded");
        Ok(posted)
    }

    /// Sends `member` the owner's decisions that are new for its open rows, so that this post finds them unread; the
    /// decisions log as far as it was read. Decisions that do not read are warned of and hold back no message.
    fn decided(&self, member: &CompanySession) -> Option<LogEnd> {
        self.decisions
            .tell(member)
            .inspect_err(|error| {
                tracing::warn!(%member, %error, "co daemon: the decisions of a member were not read");
            })
            .ok()
            .flatten()
    }
}

impl Answer<PostRoute> for Prompting {
    /// The caller's member's heard unread messages that the calling session holds no delivery of, as many as fit,
    /// recorded as posted to it, with how far into the log they were read; how long each part took goes to the
    /// daemon's log.
    fn answer(&self, asking: &Asking, ask: PostAsk) -> Result<Posted, Refusal> {
        let mut parts = PostParts::start();
        if !ask.runs.is_empty() {
            self.starts.started(&asking.name, &ask.runs);
        }
        self.stamps
            .hear(&asking.name, ask.settings.clone(), self.clock.now());
        let posted = self.post(asking, &ask, &mut parts);
        parts.log(asking, &posted);
        posted
    }
}

/// A `msg.post` answer, or a judgement of a person's stop in it, slower than this logs its parts at info, which the
/// live daemon's log keeps, well before the PostToolUse hook gives up on it.
pub const SLOW_POST: Duration = Duration::from_secs(1);

/// How long each part of one `msg.post` answer took, so the daemon's log names the part that held a slow one.
struct PostParts {
    /// When the answer began.
    began: Instant,
    /// When the last part timed ended.
    mark: Instant,
    /// Each part that ended, by its name, in their order.
    took: Vec<(&'static str, Duration)>,
}

impl PostParts {
    /// Parts timed from now.
    fn start() -> PostParts {
        let now = Instant::now();
        PostParts {
            began: now,
            mark: now,
            took: Vec::new(),
        }
    }

    /// Ends the part `name` at `end`; it began as the last one ended.
    fn until(&mut self, name: &'static str, end: Instant) {
        self.took
            .push((name, end.saturating_duration_since(self.mark)));
        self.mark = end;
    }

    /// Ends the part `name` now.
    fn lap(&mut self, name: &'static str) {
        self.until(name, Instant::now());
    }

    /// One line for `asking`'s post, answered `posted`, with each part's time: at info when slower than
    /// [`SLOW_POST`], else at debug.
    fn log(&self, asking: &Asking, posted: &Result<Posted, Refusal>) {
        let took = self.began.elapsed();
        let refused = posted.is_err();
        let posted = posted.as_ref().map_or(0, |posted| posted.shown.whole.len());
        if took > SLOW_POST {
            tracing::info!(
                session = %asking.session,
                posted,
                refused,
                ?took,
                parts = %self,
                "co daemon: a post answered slowly"
            );
        } else {
            tracing::debug!(
                session = %asking.session,
                posted,
                refused,
                ?took,
                parts = %self,
                "co daemon: answered a post"
            );
        }
    }
}

impl fmt::Display for PostParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut before = "";
        for (name, took) in &self.took {
            write!(f, "{before}{name} {took:?}")?;
            before = ", ";
        }
        Ok(())
    }
}
