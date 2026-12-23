//! `wait.add`, `wait.done`, `wait.list` and `wait.follow`: the daemon's answers on the owner's list. Who manages is the
//! daemon's to know, from the caller's process and the staff, never the ask's to say.

use std::time::Instant;

use co_core::{At, PullRequestRef, Refusal};

use crate::answer::{Answer, Asking};
use crate::awaited::{Add, AddRoute, DoneRoute, Follow, FollowRoute, Followed, Item, ListRoute};
use crate::messages::mailroom::Mailroom;
use crate::messages::record::{Awaited, AwaitedDone, Ending, Record};
use crate::send::Sending;

impl Sending {
    fn manages(&self, asking: &Asking) -> Result<bool, Refusal> {
        Ok(self.staff.reach()?.directory.is_manager(asking.member.as_str()))
    }

    /// Refused for anyone but a manager.
    fn managers_alone(&self, asking: &Asking) -> Result<(), Refusal> {
        match self.manages(asking)? {
            true => Ok(()),
            false => Err(Refusal::new("the owner's list is a manager's to change")),
        }
    }

    /// Reads `pr` once more after an item on it logged, and takes the item off when `pr` merged or closed meanwhile:
    /// its webhook came before any item waited on it. One that does not read is left to the next webhook or the
    /// daemon's next start.
    fn ended_meanwhile(&self, pr: &PullRequestRef) {
        let ended = self.settlements.settled(pr).map_err(|e| e.to_string());
        let logged = ended.and_then(|ending| match ending {
            Some(ending) => {
                let at: At = self.clock.now().into();
                self.room.end_items(pr, &ending, at).map_err(|e| e.to_string())
            }
            None => Ok(()),
        });
        if let Err(error) = logged {
            tracing::warn!(%pr, %error, "wait.add: a PR was not read again after its item logged");
        }
    }
}

/// The owner's list as `mailroom` holds it.
fn items(mailroom: &Mailroom) -> Vec<Item> {
    mailroom.awaited_items().map(Item::from).collect()
}

impl Answer<AddRoute> for Sending {
    /// Puts the item on the list for a manager. A text of more than one line, an empty one or one with a credential is
    /// refused, and so is a pull request that merged or closed already or does not read: nothing would end the item.
    fn answer(&self, asking: &Asking, add: Add) -> Result<Item, Refusal> {
        self.managers_alone(asking)?;
        let what = add.what.trim();
        self.check(what)?;
        if what.contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
            return Err(Refusal::new(
                "an item is one line: say in one sentence what the owner is to do",
            ));
        }
        if let Some(pr) = &add.link {
            let ended = self.settlements.settled(pr).map_err(|e| {
                Refusal::new(format!(
                    "{pr} did not read on GitHub, so nothing might end its item: {e}; add it without its link, or again later"
                ))
            })?;
            if let Some(ending) = ended {
                return Err(Refusal::new(format!("{pr} {ending} already: nothing to add")));
            }
        }
        let staged = |mailroom: &Mailroom| {
            let item = Awaited {
                n: mailroom.next_item(),
                by: asking.member.to_string(),
                at: self.clock.now().into(),
                what: what.to_owned(),
                recommend: add.recommend,
                link: add.link.clone(),
            };
            let added = Item::from(&item);
            Ok::<_, Refusal>((vec![Record::Awaited(item)], added))
        };
        let added = self
            .room
            .append(staged, |_, added| added)
            .map_err(|e| e.or(|e| Refusal::new(format!("the item did not log: {e}"))))?;
        if let Some(pr) = &add.link {
            self.ended_meanwhile(pr);
        }
        Ok(added)
    }
}

impl Answer<DoneRoute> for Sending {
    /// Takes the item off the list for a manager; refused for a number that names none on it.
    fn answer(&self, asking: &Asking, n: u32) -> Result<Item, Refusal> {
        self.managers_alone(asking)?;
        let staged = |mailroom: &Mailroom| {
            let item = mailroom
                .awaited_items()
                .find(|item| item.n == n)
                .map(Item::from)
                .ok_or_else(|| Refusal::new(format!("no item {n} is on the owner's list; `co wait list` prints it")))?;
            let done = AwaitedDone {
                n,
                at: self.clock.now().into(),
                ending: Ending::Removed(asking.member.to_string()),
            };
            Ok((vec![Record::AwaitedDone(done)], item))
        };
        self.room
            .append(staged, |_, item| item)
            .map_err(|e| e.or(|e| Refusal::new(format!("the item's end did not log: {e}"))))
    }
}

impl Answer<ListRoute> for Sending {
    fn answer(&self, _: &Asking, (): ()) -> Result<Vec<Item>, Refusal> {
        Ok(self.room.read(items))
    }
}

impl Answer<FollowRoute> for Sending {
    /// The list at once when the caller holds none or another, else once it changes, until the poll ends. Whether the
    /// caller manages is read before the wait and after it, so a follower that stops managing learns of it by its next
    /// poll and gets no list.
    fn answer(&self, asking: &Asking, Follow { known, poll }: Follow) -> Result<Followed, Refusal> {
        if !self.manages(asking)? {
            return Ok(Followed::NotManager);
        }
        let found = self
            .room
            .wait(Instant::now() + poll.min(FollowRoute::POLL), |mailroom| {
                let changes = mailroom.list_changes();
                (known != Some(changes)).then(|| Followed::List {
                    changes,
                    items: items(mailroom),
                })
            });
        Ok(match self.manages(asking)? {
            true => found.unwrap_or(Followed::Unchanged),
            false => Followed::NotManager,
        })
    }
}
