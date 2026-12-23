//! `msg.prompt`: whether a mod that delivers prompts the calling session now, or what a harness launcher hands its
//! member. `msg.post`: what a hook adds to a session's prompt, to its next tool result or to the block that keeps its
//! turn going, recorded, so `msg.prompt` leaves it to that turn. Each first settles what went before.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{At, Clock, HookRoom, Refusal};
use co_store::roster::Directory;
use jiff::Timestamp;

use crate::answer::{Answer, Asking};
use crate::envelope::{Delivery, MessageId, PostAsk, PostRoute, Posted, PromptRoute};
use crate::members::Staff;
use crate::messages::record::Sent;
use crate::messages::room::Room;
use crate::msg::begun::Begun;
use crate::msg::decisions::{Decisions, DecisionsAsk, Which};
use crate::msg::delivered::{Delivered, Deliveries, Seen};
use crate::msg::reads::Reading;
use crate::msg::shown::Shown;
use crate::msg::wait::Hearing;
use crate::msg::window::Window;

/// How long a session asks again while a watcher's wake of it runs: the wake has its messages until it ends.
pub const WAKE_HOLD: Duration = Duration::from_secs(30);

/// How long a message a hook posted to a session stays the turn's that took it: the mod delivers it only
/// once this passes with it still unread.
pub const DELIVERED: Duration = Duration::from_secs(30 * 60);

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
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Prompting {
    /// What to deliver to `asking`'s member of its unread messages `unread` at `now`, before any is shaped: the heard
    /// ones, none while a stop stands; nothing while none of them prompts but those a hook posted to `asking`'s session
    /// within [`DELIVERED`], which are that turn's, and those named to it as too long to carry; a wait while the quiet
    /// window the first other one that prompts opened, or a wake, runs.
    fn due(&self, asking: &Asking, unread: Vec<Sent>, now: Timestamp) -> Result<Vec<Sent>, Delivery> {
        let member = &asking.member;
        let company = self.hearing.look();
        let heard: Vec<Sent> = unread.into_iter().filter(|sent| company.heard(sent)).collect();
        if heard.is_empty() || company.stopped(member) {
            return Err(Delivery::Nothing);
        }
        let held = self.deliveries.of(&asking.session);
        let taken = |sent: &Sent| {
            let turns = |at: &At| Timestamp::from(*at + DELIVERED) > now;
            held.named.contains(&sent.id) || held.marks.get(&sent.id).is_some_and(turns)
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
            tracing::warn!(
                session = %asking.session,
                %error,
                "co daemon: the delivered record did not save; the daemon keeps it until a save lands"
            );
        }
    }
}

impl Answer<PromptRoute> for Prompting {
    /// The caller's member's delivery now. The mailroom's lock is held only to read the unread messages, and let go
    /// before the delivered record's lock is taken.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Delivery, Refusal> {
        let now = self.clock.now();
        self.deliveries.settle(asking, Seen::In(None), &self.room, now.into());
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
        Ok(Delivery::Carries(Reading::received(&reach, &heard)?))
    }
}

impl Prompting {
    /// [`PostRoute`]'s answer, each part timed into `parts`, once the asks the call begins are marked. The mailroom's lock is held only to read the unread
    /// messages and the log's end: whether each is heard, which can read the task store, is asked after it is let go.
    fn post(&self, asking: &Asking, ask: &PostAsk, parts: &mut PostParts) -> Result<Posted, Refusal> {
        let member = &asking.member;
        let now = self.clock.now();
        self.deliveries
            .settle(asking, Seen::In(ask.conversation.as_ref()), &self.room, now.into());
        parts.settled = parts.lap();
        // One view of the company, read before the mailroom's lock is taken, judges the whole post.
        let company = self.hearing.look();
        parts.look = parts.lap();
        let woken = company.in_wake(member);
        parts.wake = parts.lap();
        let kept_back = woken || company.stopped(member);
        parts.stop = parts.lap();
        let held = self.deliveries.of(&asking.session);
        parts.delivered = parts.lap();
        let (locked, unread, mut posted) = self.room.read(|mailroom| {
            let locked = Instant::now();
            self.begun.mark(mailroom.inbox(member.as_str()), member, &ask.requests);
            let unread: Vec<Sent> = mailroom
                .inbox(member.as_str())
                .unread()
                .filter(|sent| !held.marks.contains_key(&sent.id) && !held.named.contains(&sent.id))
                .cloned()
                .collect();
            let posted = Posted {
                shown: Shown::default(),
                pending: !held.marks.is_empty(),
                log: mailroom.file().to_owned(),
                end: mailroom.end(),
                decisions: None,
            };
            (locked, unread, posted)
        });
        parts.locking = parts.until(locked);
        parts.read = parts.lap();
        let (fresh, waiting): (Vec<Sent>, Vec<Sent>) =
            unread.into_iter().partition(|sent| !kept_back && company.heard(sent));
        // The end of a stop, a wake or a hold is no record of the log, so only the next ask finds these.
        posted.pending |= !waiting.is_empty();
        parts.heard = parts.lap();
        if !fresh.is_empty() {
            let (shown, left) = self.carry(asking, ask, &fresh, parts)?;
            posted.pending |= left || !shown.is_empty();
            posted.shown = shown;
        }
        if !kept_back {
            self.decide(asking, ask, &mut posted);
        }
        parts.decided = parts.lap();
        Ok(posted)
    }

    /// As many of `fresh`, messages the calling session holds no delivery of, as fit `ask`'s room, recorded as posted to
    /// it, and whether some are left.
    fn carry(
        &self,
        asking: &Asking,
        ask: &PostAsk,
        fresh: &[Sent],
        parts: &mut PostParts,
    ) -> Result<(Shown, bool), Refusal> {
        let reach = self.staff.reach()?;
        let received = Reading::received(&reach, fresh)?;
        let (shown, left) = Shown::fitting(received, ask.room, HookRoom::hook());
        parts.shaped = parts.lap();
        if shown.is_empty() {
            return Ok((shown, left > 0));
        }
        let delivered = Delivered {
            to: asking,
            conversation: ask.conversation.as_ref(),
            shown: &shown,
            at: At::exact(self.clock.now()),
        };
        self.record(delivered, &reach.directory);
        parts.recorded = parts.lap();
        Ok((shown, left > 0))
    }

    /// Adds to `posted` the owner's decisions that are new for the member's open rows, where they fit beside the
    /// messages. Decisions that do not read are warned of and hold back no message.
    fn decide(&self, asking: &Asking, ask: &PostAsk, posted: &mut Posted) {
        let mut room = ask.room;
        if !posted.shown.is_empty() {
            room.take(&format!("{}{}", posted.shown, Shown::GAP));
        }
        let which = Which::New;
        match self.decisions.show(&asking.member, DecisionsAsk { which, room }) {
            Ok(found) => {
                posted.pending |= found.left;
                posted.decisions = found.log;
                posted.shown.decided = found.text;
            }
            Err(error) => {
                tracing::warn!(member = %asking.member, %error, "co daemon: the decisions of a member were not read");
            }
        }
    }
}

impl Answer<PostRoute> for Prompting {
    /// The caller's member's heard unread messages that the calling session holds no delivery of, as many as fit,
    /// recorded as posted to it, with how far into the log they were read; how long each part took goes to the
    /// daemon's log.
    fn answer(&self, asking: &Asking, ask: PostAsk) -> Result<Posted, Refusal> {
        let mut parts = PostParts::start();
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
    /// The read of the transcript for what was posted before.
    settled: Duration,
    /// The company's members and roster, read once for the post.
    look: Duration,
    /// Whether a watcher's wake of the member runs.
    wake: Duration,
    /// Whether a person's stop of the member stands, asked only when no wake runs.
    stop: Duration,
    /// The calling session's delivered record.
    delivered: Duration,
    /// The wait for the mailroom's lock.
    locking: Duration,
    /// The read of the unread messages under that lock.
    read: Duration,
    /// Whether each unread message is heard.
    heard: Duration,
    /// The members' reach and the messages shaped from it.
    shaped: Duration,
    /// The record of what was posted.
    recorded: Duration,
    /// The decisions for the member's open rows.
    decided: Duration,
}

impl PostParts {
    /// Parts timed from now.
    fn start() -> PostParts {
        let now = Instant::now();
        PostParts {
            began: now,
            mark: now,
            settled: Duration::ZERO,
            look: Duration::ZERO,
            wake: Duration::ZERO,
            stop: Duration::ZERO,
            delivered: Duration::ZERO,
            locking: Duration::ZERO,
            read: Duration::ZERO,
            heard: Duration::ZERO,
            shaped: Duration::ZERO,
            recorded: Duration::ZERO,
            decided: Duration::ZERO,
        }
    }

    /// The time from the last part's end to `end`, which ends this part.
    fn until(&mut self, end: Instant) -> Duration {
        let took = end.saturating_duration_since(self.mark);
        self.mark = end;
        took
    }

    /// The time since the last part ended, which ends this part now.
    fn lap(&mut self) -> Duration {
        self.until(Instant::now())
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
        write!(
            f,
            "settled {:?}, look {:?}, wake {:?}, stop {:?}, delivered {:?}, locking {:?}, read {:?}, heard {:?}, \
             shaped {:?}, recorded {:?}, decided {:?}",
            self.settled,
            self.look,
            self.wake,
            self.stop,
            self.delivered,
            self.locking,
            self.read,
            self.heard,
            self.shaped,
            self.recorded,
            self.decided
        )
    }
}
