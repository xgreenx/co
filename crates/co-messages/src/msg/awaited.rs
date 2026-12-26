//! `wait.add`, `wait.edit`, `wait.done`, `wait.list`, `wait.blockers` and `wait.follow`: the daemon's answers on the
//! owner's list. Who manages is the daemon's to know, from the caller's process and the staff, never the ask's to say.

use std::fmt;
use std::iter;
use std::sync::Arc;
use std::time::Instant;

use co_core::details::{Belongs, Details, Draft, DraftError, Hold};
use co_core::{At, DecisionId, MANAGER, MemberName, OneLine as _, PullRequestRef, Refusal, TooLong};
use co_store::called::called;

use crate::answer::{Answer, Asking};
use crate::awaited::{
    Add, AddRoute, BlockersRoute, DoneRoute, Edit, EditRoute, Follow, FollowRoute, Followed, Item, Link, ListRoute,
    NotListed, OwnersBlocker,
};
use crate::button::Act;
use crate::messages::TakenOff;
use crate::messages::mailroom::Mailroom;
use crate::messages::presses::PressedAct;
use crate::messages::record::{Awaited, AwaitedDone, AwaitedEdited, AwaitedRun, Ending, Record, RunEnding, Wake};
use crate::msg::question::QuestionError;
use crate::send::Sending;

/// What a draft says stands still until its item ends.
pub(crate) trait StandsStill {
    /// The number of each other item.
    fn held_items(&self) -> impl Iterator<Item = u32>;

    /// Each member.
    fn held_members(&self) -> impl Iterator<Item = &MemberName>;
}

impl StandsStill for Draft {
    fn held_items(&self) -> impl Iterator<Item = u32> {
        self.holds.iter().flatten().filter_map(|hold| match hold {
            Hold::Wait(n) => Some(*n),
            Hold::Member(_) | Hold::Row { .. } => None,
        })
    }

    fn held_members(&self) -> impl Iterator<Item = &MemberName> {
        self.holds.iter().flatten().filter_map(|hold| match hold {
            Hold::Member(name) => Some(name),
            Hold::Row { .. } | Hold::Wait(_) => None,
        })
    }
}

/// A draft of an item that is no question.
trait NoQuestion {
    /// Refused where one of its choices replaces a decision and none of `held` does: only the answer to a question is
    /// recorded as a decision.
    fn decides_nothing(&self, held: Option<&Details>) -> Result<(), DraftError>;
}

impl NoQuestion for Draft {
    fn decides_nothing(&self, held: Option<&Details>) -> Result<(), DraftError> {
        let known = held.into_iter().flat_map(|held| &held.choices);
        let known: Vec<DecisionId> = known.filter_map(|choice| choice.replaces).collect();
        let mut replaced = self.choices.iter().flatten().filter_map(|choice| choice.replaces);
        match replaced.find(|id| !known.contains(id)) {
            Some(id) => Err(DraftError::Replaces(id)),
            None => Ok(()),
        }
    }
}

impl Sending {
    fn manages(&self, asking: &Asking) -> Result<bool, Refusal> {
        Ok(self.staff.reach()?.directory.is_manager(asking.member.as_str()))
    }

    /// Refused for anyone but a manager.
    pub(crate) fn managers_alone(&self, asking: &Asking) -> Result<(), Refusal> {
        match self.manages(asking)? {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "the owner's list is a {}'s to change",
                called(MANAGER)
            ))),
        }
    }

    /// Refused when `what` is empty, too long, of more than one line or holds a credential.
    pub(crate) fn sentence(&self, what: &str) -> Result<(), Refusal> {
        self.check(what)?;
        TooLong::check(what)?;
        match what.is_one_line() {
            true => Ok(()),
            false => Err(Refusal::new(
                "an item is one line: say in one sentence what the owner is to do",
            )),
        }
    }

    /// Refused when `details` hold a credential, or name as held a member there is not.
    pub(crate) fn recordable(&self, details: &Draft) -> Result<(), Refusal> {
        let texts: Vec<&str> = details.texts().collect();
        if texts.iter().any(|text| !text.trim().is_empty()) {
            self.check(&texts.join("\n"))?;
        }
        let directory = self.staff.reach()?.directory;
        let mut held = details.held_members();
        held.try_for_each(|name| directory.resolve(name.as_str()).map(drop))
    }

    /// Refused when a text of `button` holds a credential.
    pub(crate) fn pressable(&self, button: &Act) -> Result<(), Refusal> {
        let text =
            serde_json::to_string(button).map_err(|e| Refusal::new(format!("the button does not write: {e}")))?;
        self.check(&text)
    }

    /// Reads `link` once more after an item on it logged, and takes the item off when `link` ended meanwhile: its
    /// webhook came before any item waited on it. One that does not read is left to the next webhook or the daemon's
    /// next start.
    pub(crate) fn ended_meanwhile(&self, link: &Link) {
        let at: At = self.clock.now().into();
        let logged = match link {
            Link::PullRequest(pr) => self.settlements.settled(pr).map(|ending| match ending {
                Some(ending) => self.room.end_items(pr, &ending, at),
                None => Ok(()),
            }),
            Link::Run(run) => self.settlements.run(run).map(|now| self.room.run_moved(run, &now, at)),
        };
        match logged {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%link, %error, "wait.add: an item's end did not log"),
            Err(error) => tracing::warn!(%link, %error, "wait.add: a link was not read again after its item logged"),
        }
    }

    /// The pull request or the run an item on `link` waits on, as the log holds each; refused when it ended already or
    /// does not read, since nothing would end the item.
    fn waited(&self, link: Option<Link>) -> Result<(Option<PullRequestRef>, Option<AwaitedRun>), Refusal> {
        let unread = |link: &dyn fmt::Display, e: Refusal| {
            Refusal::new(format!(
                "{link} did not read on GitHub, so nothing might end its item: {e}; add it without its link, or again later"
            ))
        };
        match link {
            None => Ok((None, None)),
            Some(Link::PullRequest(pr)) => match self.settlements.settled(&pr).map_err(|e| unread(&pr, e))? {
                Some(ending) => Err(Refusal::new(format!("{pr} {ending} already: nothing to add"))),
                None => Ok((Some(pr), None)),
            },
            Some(Link::Run(run)) => {
                let now = self.settlements.run(&run).map_err(|e| unread(&run, e))?;
                match now.ended {
                    Some(how) => Err(Refusal::new(format!(
                        "{run} {} already: nothing to add",
                        RunEnding::Ended(how)
                    ))),
                    None => Ok((None, Some(AwaitedRun::of(run, &now)))),
                }
            }
        }
    }
}

impl Answer<AddRoute> for Sending {
    /// Puts the item on the list for a manager, as no question. A text of more than one line, an empty one or one with a
    /// credential is refused, and so are details that are not whole and a link that ended already or does not read. An
    /// item with a button and no link ends with what the button is about; one with another link is refused, and so is one
    /// that may ask what an open item asks while the manager did not say that it doesn't.
    fn answer(&self, asking: &Asking, add: Add) -> Result<Item, Refusal> {
        self.managers_alone(asking)?;
        let what = add.what.trim();
        self.sentence(what)?;
        self.recordable(&add.details)?;
        add.details.decides_nothing(None)?;
        let held: Vec<u32> = add.details.held_items().collect();
        let details = add.details.over(None, &add.recommend)?;
        let link = add.link.or_else(|| Link::of(add.button.as_ref()?));
        if let Some(button) = &add.button {
            self.pressable(button)?;
            Link::fits(link.as_ref(), button)?;
        }
        let (pr, run) = self.waited(link.clone())?;
        let staged = |mailroom: &Mailroom| {
            mailroom.listed(held)?;
            let item = Awaited {
                n: mailroom.next_item(),
                by: asking.member.to_string(),
                at: self.clock.now().into(),
                what: what.to_owned(),
                recommend: add.recommend.clone(),
                link: pr.clone(),
                run: run.clone(),
                details: Some(details.clone()),
                button: add.button.clone(),
            };
            mailroom.asked_once(&item, &add.unlike)?;
            let added = mailroom.item(&item);
            Ok::<_, Refusal>((vec![Record::from(item)], added))
        };
        let added = self
            .room
            .append(staged, |_, added| added)
            .map_err(|e| e.or(|e| Refusal::new(format!("the item did not log: {e}"))))?;
        if let Some(link) = &link {
            self.ended_meanwhile(link);
        }
        Ok(added)
    }
}

impl Answer<EditRoute> for Sending {
    /// Writes the item anew for a manager, what the edit leaves out as it stood; refused for a number that names none
    /// on the list, for an item that would wait on itself, for a button about something else than the item, for a
    /// button or another task on an item that asks a question, and while its details are not whole.
    fn answer(&self, asking: &Asking, edit: Edit) -> Result<Item, Refusal> {
        self.managers_alone(asking)?;
        let what = edit.what.as_deref().map(str::trim);
        if let Some(what) = what {
            self.sentence(what)?;
        }
        self.recordable(&edit.details)?;
        if let Some(button) = &edit.button {
            self.pressable(button)?;
        }
        if edit.details.held_items().any(|held| held == edit.n) {
            return Err(Refusal::new(format!("item {} can't wait on itself", edit.n)));
        }
        let staged = |mailroom: &Mailroom| {
            let mut item = mailroom.awaited_item(edit.n).cloned().ok_or(NotListed(edit.n))?;
            mailroom.listed(edit.details.held_items())?;
            edit.details.decides_nothing(item.details.as_ref())?;
            mailroom.press_ended(edit.n)?;
            if let Some(open) = mailroom.questions().on_item(edit.n) {
                let own = Belongs::Task(open.question.about.task.clone());
                let stray = match (&edit.button, &edit.details.task) {
                    (Some(_), _) => Some("a press of its button"),
                    (None, Some(task)) if *task != own => Some("another task"),
                    (None, _) if edit.row.is_some() && edit.row != open.question.about.row => Some("another subtask"),
                    (None, _) => None,
                };
                if let Some(stray) = stray {
                    return Err(QuestionError::Strays(edit.n, open.question.id, stray).into());
                }
            }
            if let Some(button) = &edit.button {
                Link::fits(item.ends().as_ref(), button)?;
            }
            let recommend = edit.recommend.as_ref().unwrap_or(&item.recommend).clone();
            let edited = AwaitedEdited {
                n: edit.n,
                by: asking.member.to_string(),
                at: self.clock.now().into(),
                what: what.unwrap_or(&item.what).to_owned(),
                details: edit.details.clone().over(item.details.as_ref(), &recommend)?,
                button: match edit.no_button {
                    true => None,
                    false => edit.button.as_ref().or(item.button.as_ref()).cloned(),
                },
                recommend,
            };
            edited.write_on(&mut item);
            Ok::<_, Refusal>((vec![Record::AwaitedEdited(edited)], mailroom.item(&item)))
        };
        self.room
            .append(staged, |_, item| item)
            .map_err(|e| e.or(|e| Refusal::new(format!("the item's edit did not log: {e}"))))
    }
}

impl Mailroom {
    /// Refused while a press of item `n` is open: the owner reads there what becomes of it.
    fn press_ended(&self, n: u32) -> Result<(), Refusal> {
        match self.press(n).is_some_and(PressedAct::is_open) {
            true => Err(Refusal::new(format!(
                "the owner pressed the button of item {n}, and more is to come of it: change the item once that ended"
            ))),
            false => Ok(()),
        }
    }
}

impl Answer<DoneRoute> for Sending {
    /// Takes the item off the list for a manager; refused for a number that names none on it. Who joined it reads so at
    /// the next turn.
    fn answer(&self, asking: &Asking, n: u32) -> Result<Item, Refusal> {
        self.managers_alone(asking)?;
        let staged = |mailroom: &Mailroom| {
            let listed = mailroom.awaited_item(n).ok_or(NotListed(n))?;
            let item = mailroom.item(listed);
            mailroom.press_ended(n)?;
            if let Some(open) = mailroom.questions().on_item(n) {
                return Err(QuestionError::Asks(n, open.question.id).into());
            }
            let at = self.clock.now().into();
            let done = AwaitedDone {
                n,
                at,
                ending: Ending::Removed(asking.member.to_string()),
            };
            let items = [listed];
            let joined = mailroom.joined(n).filter(|member| *member != asking.member.as_str());
            let told = joined.map(|by| {
                let what = format!("Item {n} was taken off by a {}", called(MANAGER));
                TakenOff { by, items: &items }.off(what, at, Wake::Ride)
            });
            let records = iter::once(Record::AwaitedDone(done)).chain(mailroom.numbered(told));
            Ok::<_, Refusal>((records.collect(), item))
        };
        self.room
            .append(staged, |_, item| item)
            .map_err(|e| e.or(|e| Refusal::new(format!("the item's end did not log: {e}"))))
    }
}

impl Answer<ListRoute> for Sending {
    fn answer(&self, _: &Asking, (): ()) -> Result<Vec<Item>, Refusal> {
        Ok(self.room.read(|mailroom| mailroom.items().collect()))
    }
}

/// Where the daemon reads the open blockers to the owner.
pub trait Blockers: Send + Sync {
    /// Each one, task by task, with its words where `reader` may read the task's texts.
    fn to_owner(&self, reader: &Asking) -> Result<Vec<OwnersBlocker>, Refusal>;
}

/// The `wait.blockers` and `wait.follow` answers: the owner's list with the blockers beside its items.
#[derive(Clone)]
pub struct Following {
    /// The mailroom that holds the items, and who manages.
    pub sending: Sending,
    /// The blockers.
    pub blockers: Arc<dyn Blockers>,
}

impl Answer<BlockersRoute> for Following {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Vec<OwnersBlocker>, Refusal> {
        self.blockers.to_owner(asking)
    }
}

impl Answer<FollowRoute> for Following {
    /// The list at once when the caller holds none or another, else once its items change or the poll ends. Whether the
    /// caller manages is read before the wait and after it, so a follower that stops managing learns of it by its next
    /// poll and gets no list.
    fn answer(&self, asking: &Asking, follow: Follow) -> Result<Followed, Refusal> {
        if !self.sending.manages(asking)? {
            return Ok(Followed::NotManager);
        }
        let Follow { known, blockers, poll } = follow;
        let moved = |now: &[OwnersBlocker]| {
            let held = blockers.as_ref();
            held.is_some_and(|held| !now.iter().map(|blocker| &blocker.blocker).eq(held))
        };
        let room = &self.sending.room;
        if !moved(&self.blockers.to_owner(asking)?) {
            room.wait(Instant::now() + poll.min(FollowRoute::POLL), |mailroom| {
                (known != Some(mailroom.list_changes())).then_some(())
            });
        }
        if !self.sending.manages(asking)? {
            return Ok(Followed::NotManager);
        }
        let blockers = self.blockers.to_owner(asking)?;
        Ok(room.read(|mailroom| {
            let changes = mailroom.list_changes();
            match known != Some(changes) || moved(&blockers) {
                true => Followed::List {
                    changes,
                    items: mailroom.items().collect(),
                    blockers,
                },
                false => Followed::Unchanged,
            }
        }))
    }
}
