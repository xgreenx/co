//! A merge on the owner's list that no member put there: its author's merge line asks for it, and only the owner's word is
//! missing.

use co_core::company::OWNER;
use co_core::details::{Details, His, Say};
use co_core::{At, MANAGER, PullRequestRef, Refusal, Sha, WATCHER};

use crate::awaited::{Item, Link};
use crate::button::Act;
use crate::messages::WatcherNotice;
use crate::messages::mailroom::{Mailroom, MailroomError};
use crate::messages::presses::PressedAct;
use crate::messages::record::{Awaited, AwaitedDone, Ending, MergeLine, Record, Wake};
use crate::messages::room::Unappended;
use crate::send::Sending;

/// A merge as the owner reads it before the press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// What the press does: the merge, or the approval that GitHub merges on by itself.
    pub act: Act,
    /// What the owner is to do, in one line.
    pub what: String,
    /// The answer that lets it merge.
    pub recommend: Say,
    /// What the owner needs to decide on it.
    pub details: Details,
}

/// Whose merge a line asks for, and whether it can be pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The company's. Only another approve or another line changes that.
    Company,
    /// The owner's or nobody's yet: something else than the owner's word is missing, or the line can't tell.
    NotYet,
    /// Not yet, and no event tells when that ends: GitHub works out whether it merges, or the owner stops all work.
    Untold,
    /// The owner's, and nothing else is missing.
    Owner(Box<Offer>),
}

impl Sending {
    /// Puts `offer` on the owner's list for `line`, and tells the managers in the same write. None, and nothing is
    /// written, where the line is answered or its author sent a later one, a member holds the pull request, an item of the list
    /// waits on it already, or the list ever had a button for this head.
    pub fn offer_merge(&self, line: &MergeLine, offer: Offer) -> Result<Option<Item>, Refusal> {
        let Offer {
            act,
            what,
            recommend,
            details,
        } = offer;
        self.sentence(&what)?;
        self.check(&details.texts().collect::<Vec<&str>>().join("\n"))?;
        self.pressable(&act)?;
        let managers = self.staff.reach()?.directory.resolve(MANAGER)?;
        let pr = &line.pr;
        let at: At = self.clock.now().into();
        let staged = |mailroom: &Mailroom| {
            let stands = mailroom.last_merge_lines(pr).any(|last| last.id == line.id);
            let listed = mailroom.items_on(pr).next().is_some() || mailroom.was_offered(pr, act.head());
            if !stands || listed || !mailroom.pr_holds(pr).is_empty() {
                return Ok::<_, Refusal>((Vec::new(), None));
            }
            let item = Awaited {
                n: mailroom.next_item(),
                by: line.by.clone(),
                at,
                what,
                recommend,
                link: Some(pr.clone()),
                run: None,
                details: Some(details),
                button: Some(act),
            };
            let n = item.n;
            let told = WatcherNotice {
                address: MANAGER.to_owned(),
                to: managers,
                text: format!(
                    "{pr} is on {OWNER}'s list as item {n}: its author asks for the merge, and that is {OWNER}'s. `co wait \
                     done {n}` takes it off."
                ),
                at,
                wake: Wake::Ride,
            };
            let added = Item::from(&item);
            Ok((
                vec![Record::from(item), Record::Sent(told.sent(mailroom.next_id()))],
                Some(added),
            ))
        };
        let added = self
            .room
            .append(staged, |_, added| added)
            .map_err(|e| e.or(|e| Refusal::new(format!("the merge's item did not log: {e}"))))?;
        if added.is_some() {
            self.ended_meanwhile(&Link::PullRequest(pr.clone()));
        }
        Ok(added)
    }

    /// Takes off the owner's list each merge that [`Sending::offer_merge`] put there for another head of `pr` than
    /// `head`, but for one whose press still runs.
    pub fn merge_moved(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), MailroomError> {
        let at: At = self.clock.now().into();
        let staged = |mailroom: &Mailroom| {
            let past = mailroom.offers().filter(|item| {
                let moved =
                    item.link.as_ref() == Some(pr) && item.button.as_ref().is_some_and(|act| act.head() != head);
                moved
                    && !mailroom
                        .press(item.n)
                        .is_some_and(|press| PressedAct::is_open(press) && item.n == 0)
            });
            let done = past.map(|item| {
                Record::AwaitedDone(AwaitedDone {
                    n: item.n,
                    at,
                    ending: Ending::Removed(WATCHER.to_owned()),
                })
            });
            Ok((done.collect(), ()))
        };
        self.room.append(staged, |_, ()| ()).map_err(Unappended::flat)
    }
}

impl Mailroom {
    /// The merges that a merge line put on the owner's list.
    pub fn offers(&self) -> impl Iterator<Item = &Awaited> {
        self.awaited_items().filter(|item| {
            let his = item.details.as_ref().and_then(|details| details.his.as_ref());
            matches!(his, Some(His::Act(_)))
        })
    }
}
