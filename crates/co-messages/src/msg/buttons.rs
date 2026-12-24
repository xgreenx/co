//! Where each button of the owner's list stood when GitHub was last read, so that showing the list asks GitHub nothing.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use co_core::{Repo, Sha};
use jiff::Timestamp;

use crate::awaited::Item;
use crate::button::{Act, Stand};
use crate::messages::mailroom::Mailroom;
use crate::messages::presses::PressedAct;
use crate::messages::record::PrHold;
use crate::messages::room::{Part, Room};
use crate::msg::press::{NotPressed, Pressing};

/// The buttons of the owner's list, each read from GitHub when it is new, when an event names it, when a press
/// on it was refused and every [`KeptButtons::PERIOD`]. A press never relies on it: it reads GitHub itself.
pub struct KeptButtons {
    pressing: Pressing,
    kept: Mutex<BTreeMap<u32, Kept>>,
    /// How many events named a button's act, and how many presses were refused.
    news: AtomicU64,
}

/// What a stand was read for: another word of the item, another press of it, its turn in a pressed list, another hold
/// or conflict of what it merges, and the stand says nothing any more.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Subject {
    item: Item,
    press: Option<PressedAct>,
    /// The pressed list it waits for its turn in.
    list: Option<u32>,
    /// The members' holds in the repository of the pull request it merges: only GitHub tells which others that one joins.
    holds: Vec<PrHold>,
    /// Who mends the conflict of that pull request.
    conflict: Option<String>,
}

impl Subject {
    /// `item` as `mailroom`, that of `room`, holds its press; none for one without a button.
    fn of(room: &Room, mailroom: &Mailroom, item: Item) -> Option<Subject> {
        let holds = match item.button.as_ref()? {
            Act::Merge { pr, .. } => mailroom.repo_holds(&pr.repo),
            _ => Vec::new(),
        };
        let press = mailroom.press(item.n).cloned();
        let list = mailroom.lists().find_map(|kept| kept.list.waiting(item.n));
        Some(Subject {
            conflict: Pressing::conflict(room, &item),
            item,
            press,
            list,
            holds,
        })
    }

    /// Where the button stands by the log alone; none where GitHub says it.
    fn logged(&self) -> Option<Stand> {
        if let Some(list) = self.list {
            return Some(Stand::Listed { list });
        }
        let press = self.press.as_ref().filter(|press| !press.is_failed())?;
        Some(press.stand(None))
    }

    /// Whether an event on `repo`, its pull request `number` or its commit `head` may move the button.
    fn named(&self, repo: &Repo, number: Option<u64>, head: Option<&Sha>) -> bool {
        let Some(act) = &self.item.button else {
            return false;
        };
        let pr = act.pr().map(|pr| pr.number);
        act.repo() == repo && ((pr.is_some() && pr == number) || head == Some(act.head()))
    }
}

/// Where a button stands now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// Where it stands.
    pub stand: Stand,
    /// Whether the log or GitHub has told so of the item as it is now; before, it stands as its act and the holds have it.
    pub told: bool,
}

/// What GitHub last told of a button.
struct Kept {
    subject: Subject,
    /// The last stand, and when GitHub told it.
    told: Option<(Stand, Timestamp)>,
    /// What GitHub had told of it when the room last heard.
    shown: Option<Stand>,
    asked: Timestamp,
    /// When it is read again.
    due: Timestamp,
}

impl Kept {
    /// What GitHub last told of the button; none at `now` where that is too old.
    fn last(&self, now: Timestamp) -> Option<Stand> {
        let (stand, at) = self.told.as_ref()?;
        (now.duration_since(*at).unsigned_abs() < KeptButtons::STALE).then(|| stand.clone())
    }
}

impl KeptButtons {
    /// How long a stand is kept before GitHub is read again without an event: a branch that moves on or a
    /// deployment's approval may send none.
    pub const PERIOD: Duration = Duration::from_secs(5 * 60);
    /// How long after a read that failed, or that found a stop which was not there before, GitHub is read again: it may
    /// still have been working out whether a pull request merges.
    pub const AGAIN: Duration = Duration::from_secs(60);
    /// The least time between two reads of one button, so that the many events of one CI run cost few.
    pub const GAP: Duration = Duration::from_secs(10);
    /// How old a stand may be. An older one is no answer.
    pub const STALE: Duration = Duration::from_secs(15 * 60);

    /// The buttons `pressing` reads and presses, none read yet.
    pub fn of(pressing: Pressing) -> KeptButtons {
        KeptButtons {
            pressing,
            kept: Mutex::default(),
            news: AtomicU64::new(0),
        }
    }

    /// Where the button of `item` stands; none for an item without one. It asks GitHub nothing: until that has told of
    /// the item as it is now, the button stands as its act and the log have it.
    pub fn stand(&self, item: &Item) -> Option<Standing> {
        let room = &self.pressing.room;
        let subject = room.read(|mailroom| Subject::of(room, mailroom, item.clone()))?;
        if let Some(stand) = subject.logged() {
            return Some(Standing { stand, told: true });
        }
        let now = self.pressing.clock.now();
        let kept = self.kept();
        let told = kept.get(&item.n).filter(|kept| kept.subject == subject);
        let told = told.and_then(|kept| kept.last(now));
        drop(kept);
        let (stand, told) = match told {
            Some(stand) => (stand, true),
            None => (self.unread(item)?, false),
        };
        Some(Standing { stand, told })
    }

    /// Where the button of `item` stands without a word from GitHub.
    fn unread(&self, item: &Item) -> Option<Stand> {
        self.pressing.unread(item).unwrap_or_else(|error| {
            tracing::warn!(item = item.n, %error, "co_messages::msg::buttons::KeptButtons::unread: nobody can tell where a button stands");
            let why = vec!["Nobody can tell now whether somebody holds it.".to_owned()];
            Some(Stand::Stopped { why })
        })
    }

    /// Takes in an event on `repo`, its pull request `number` or its commit `head`: a button it may move is read soon.
    pub fn hear(&self, repo: &Repo, number: Option<u64>, head: Option<&Sha>) {
        self.read_soon(|subject| subject.named(repo, number, head));
    }

    /// Reads the buttons of `items` soon: a press on them was refused, so they may stand otherwise than the owner read.
    pub fn refused(&self, items: &[u32]) {
        self.read_soon(|subject| items.contains(&subject.item.n));
    }

    fn read_soon(&self, about: impl Fn(&Subject) -> bool) {
        let mut kept = self.kept();
        let mut found = false;
        for one in kept.values_mut().filter(|one| about(&one.subject)) {
            one.due = one.due.min(one.asked + KeptButtons::GAP);
            found = true;
        }
        drop(kept);
        if found {
            self.news.fetch_add(1, Ordering::SeqCst);
            self.pressing.room.wake();
        }
    }

    /// Reads each button that is due, and forgets those off the list; answers when the next is due.
    pub fn read_due(&self) -> Timestamp {
        let room = &self.pressing.room;
        let subjects: Vec<Subject> = room.read(|mailroom| {
            let items = mailroom.awaited_items().map(Item::from);
            items.filter_map(|item| Subject::of(room, mailroom, item)).collect()
        });
        self.kept()
            .retain(|n, _| subjects.iter().any(|subject| subject.item.n == *n));
        let asks_github = subjects.into_iter().filter(|subject| subject.logged().is_none());
        for subject in asks_github {
            let now = self.pressing.clock.now();
            let waits = self
                .kept()
                .get(&subject.item.n)
                .is_some_and(|kept| kept.subject == subject && kept.due > now);
            if !waits {
                self.read(subject, now);
            }
        }
        let latest = self.pressing.clock.now() + KeptButtons::PERIOD;
        self.kept().values().map(|kept| kept.due).fold(latest, Timestamp::min)
    }

    /// Reads the buttons as they come due, for as long as the daemon runs.
    pub fn follow(&self) -> Infallible {
        let room = &self.pressing.room;
        let state = |mailroom: &Mailroom| {
            let news = self.news.load(Ordering::SeqCst);
            (mailroom.list_changes(), room.moves(Part::Conflicts), news)
        };
        loop {
            let read = room.read(state);
            let left = self.read_due().duration_since(self.pressing.clock.now());
            let deadline = Instant::now() + Duration::try_from(left).unwrap_or_default();
            room.wait(deadline, |mailroom| (state(mailroom) != read).then_some(()));
        }
    }

    /// Asks GitHub where the button of `subject` stands, and counts in the room a stand that is another one.
    fn read(&self, subject: Subject, asked: Timestamp) {
        let n = subject.item.n;
        self.begin(subject.clone(), asked);
        let read = self.pressing.stand(&subject.item);
        let now = self.pressing.clock.now();
        let mut kept = self.kept();
        let Some(one) = kept.get_mut(&n) else { return };
        let mut wait = KeptButtons::PERIOD;
        match read {
            Ok(Some(stand)) => {
                let known = one.told.as_ref().is_some_and(|(told, _)| *told == stand);
                if matches!(
                    stand,
                    Stand::Stopped { .. } | Stand::Held { .. } | Stand::Conflict { .. }
                ) && !known
                {
                    wait = KeptButtons::AGAIN;
                }
                one.told = Some((stand, now));
            }
            // The item lost its button meanwhile, and the next look forgets it.
            Ok(None) => {}
            Err(error) => {
                KeptButtons::warn(n, &error);
                wait = KeptButtons::AGAIN;
            }
        }
        // An event during the read is of something GitHub may not have told in it.
        one.due = one.due.min(now + wait);
        let last = one.last(now);
        let moved = last != one.shown;
        one.shown = last;
        drop(kept);
        if moved {
            self.pressing.room.moved(Part::Buttons);
        }
    }

    /// Notes that GitHub is asked at `asked`, keeping what it told of the same `subject` before.
    fn begin(&self, subject: Subject, asked: Timestamp) {
        let n = subject.item.n;
        let mut kept = self.kept();
        let before = kept.remove(&n).filter(|kept| kept.subject == subject);
        let (told, shown) = before.map_or((None, None), |kept| (kept.told, kept.shown));
        let one = Kept {
            subject,
            told,
            shown,
            asked,
            due: asked + KeptButtons::PERIOD,
        };
        kept.insert(n, one);
    }

    fn warn(item: u32, error: &NotPressed) {
        tracing::warn!(item, %error, "co_messages::msg::buttons::KeptButtons::read: GitHub did not say where a button stands");
    }

    fn kept(&self) -> MutexGuard<'_, BTreeMap<u32, Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
