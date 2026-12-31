//! `pr.hold`, `pr.unhold` and `pr.holds`: any member keeps one pull request from merging, whatever head it is at, until
//! that member or a manager lets it go. A hold for another member's finding ends by the word of that one.

use co_core::{
    At,
    MANAGER,
    PullRequestRef,
    Refusal,
};
use co_store::{
    called::called,
    roster::Directory,
};

use crate::{
    answer::{
        Answer,
        Asking,
    },
    messages::{
        mailroom::Mailroom,
        record::{
            MessageId,
            PrHold,
            PrUnhold,
            Record,
            Sent,
        },
        room::Room,
    },
    queue::{
        Finding,
        HeldPr,
        HoldPr,
        HoldRoute,
        HoldsRoute,
        UnholdPr,
        UnholdRoute,
    },
    send::Sending,
};

impl Answer<HoldRoute> for Sending {
    /// Holds it for the caller, whoever else holds it; a second hold of the caller's for the same finder takes the first
    /// one's place, so none for a finding goes by a new one that stops the merge alone.
    /// Refused without a reason that others can read, which is all that the stopped merge can tell.
    fn answer(
        &self,
        asking: &Asking,
        HoldPr {
            pr,
            reason,
            finding,
        }: HoldPr,
    ) -> Result<(), Refusal> {
        let reason = self.secrets.reason(&reason)?;
        let hold = PrHold {
            pr,
            by: asking.member.as_str().to_owned(),
            at: self.clock.now().into(),
            reason,
            finder: match finding {
                Some(Finding::Own) => Some(asking.member.as_str().to_owned()),
                Some(Finding::Of(address)) => Some(self.finder(address)?),
                Some(Finding::In(id)) => Some(self.finder(self.said(id)?.sender)?),
                None => None,
            },
        };
        self.room
            .append(
                |_: &Mailroom| Ok::<_, Refusal>((vec![Record::PrHeld(hold)], ())),
                |_, ()| (),
            )
            .map_err(|e| {
                e.or(|unlogged| Refusal::new(format!("it is not held: {unlogged}")))
            })
    }
}

impl Sending {
    /// The session of the member at `address`, whose finding it is. Refused for an address of several, and for who is not on
    /// the staff, since that one's word would never come.
    fn finder(&self, address: String) -> Result<String, Refusal> {
        let mut members = self.staff.reach()?.directory.resolve(&address)?;
        match (members.pop(), members.is_empty()) {
            (Some(member), true) => Ok(member),
            _ => Err(Refusal::new(format!(
                "{address} is not one member: a finding is one's, who then lets the pull request go."
            ))),
        }
    }

    /// The message `id`.
    fn said(&self, id: MessageId) -> Result<Sent, Refusal> {
        let sent = self.room.message(id)?;
        sent.ok_or_else(|| Refusal::new(format!("there is no message {id}.")))
    }

    /// The message `id`, named as a yes to `caller` about `pr`.
    fn yes(
        &self,
        id: MessageId,
        caller: &str,
        pr: &PullRequestRef,
    ) -> Result<Yes, Refusal> {
        let sent = self.said(id)?;
        let names = |text: &str| PullRequestRef::linked(text).any(|linked| linked == *pr);
        let about = names(&sent.text)
            || match sent.reply {
                Some(asked) => Some(self.said(asked)?)
                    .is_some_and(|asked| asked.sender == caller && names(&asked.text)),
                None => false,
            };
        Ok(Yes {
            fits: about && sent.to.iter().any(|to| to == caller),
            sent,
        })
    }
}

/// A message that a caller names as a yes.
struct Yes {
    sent: Sent,
    /// Whether it went to the caller and links the pull request, or answers a message of the caller's that links it.
    fits: bool,
}

/// Who lets a pull request go.
struct Letting<'l> {
    /// The caller, by session.
    caller: &'l str,
    /// Whether that is a manager.
    manager: bool,
    /// The message that the caller names as a yes.
    yes: Option<&'l Yes>,
}

impl Letting<'_> {
    /// Whether the message named is a word of `finder`'s about the pull request since `hold` was set: one from before
    /// cannot be about it.
    fn is_yes(&self, hold: &PrHold, finder: &str) -> bool {
        self.yes.is_some_and(|yes| {
            yes.fits && yes.sent.sender == finder && yes.sent.at >= hold.at
        })
    }

    /// Whether `hold` ends by the caller's word.
    fn ends(&self, hold: &PrHold) -> bool {
        self.manager
            || match hold.finder.as_deref() {
                Some(finder) => {
                    finder == self.caller
                        || hold.by == self.caller && self.is_yes(hold, finder)
                }
                None => hold.by == self.caller,
            }
    }

    /// Why none of `holds` on `pr` ends.
    fn refusal(
        &self,
        pr: &PullRequestRef,
        holds: &[PrHold],
        directory: &Directory,
    ) -> Refusal {
        if holds.is_empty() {
            return Refusal::new(format!("nobody holds {pr}."));
        }
        let waits = holds.iter().filter(|hold| hold.by == self.caller);
        if let Some(finder) = waits.filter_map(|hold| hold.finder.as_deref()).next() {
            let finder = called(directory.label(finder));
            let named = match self.yes {
                Some(yes) => format!(
                    "{} is no word of {finder}'s to you about it since you set the hold: it links the pull request, or \
                     answers a message of yours that does. ",
                    yes.sent.id
                ),
                None => String::new(),
            };
            return Refusal::new(format!(
                "{named}Your hold stands for a finding of {finder}, whose word ends it: ask them with its link, then `co pr unhold {pr} \
                 --yes <the number of their message>`. {finder} ends it without one, and so does the {}.",
                called(MANAGER)
            ));
        }
        let standing = holds
            .iter()
            .map(|hold| HeldPr::of(hold, directory).to_string());
        Refusal::new(format!(
            "none of its holds is yours: whoever set one lets it go, or the {}.\n{}",
            called(MANAGER),
            standing.collect::<Vec<_>>().join("\n")
        ))
    }
}

impl Answer<UnholdRoute> for Sending {
    /// Ends the caller's holds, or every hold for a manager, and answers those it ended. One for another's finding ends
    /// by that one's call, or with a message of theirs. Refused with who has to speak when none is the caller's to end.
    fn answer(
        &self,
        asking: &Asking,
        UnholdPr { pr, yes }: UnholdPr,
    ) -> Result<Vec<HeldPr>, Refusal> {
        let at: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let yes = yes
            .map(|id| self.yes(id, asking.member.as_str(), &pr))
            .transpose()?;
        let letting = Letting {
            caller: asking.member.as_str(),
            manager: directory.is_manager(asking.member.as_str()),
            yes: yes.as_ref(),
        };
        self.room
            .append(
                |mailroom: &Mailroom| {
                    let holds = mailroom.pr_holds(&pr);
                    let ended: Vec<&PrHold> =
                        holds.iter().filter(|hold| letting.ends(hold)).collect();
                    if ended.is_empty() {
                        return Err(letting.refusal(&pr, holds, directory));
                    }
                    let records = ended.iter().map(|hold| {
                        let word = hold
                            .finder
                            .as_deref()
                            .filter(|finder| letting.is_yes(hold, finder));
                        Record::PrUnheld(PrUnhold {
                            pr: pr.clone(),
                            holder: hold.by.clone(),
                            finder: hold.finder.clone(),
                            yes: word.and(letting.yes).map(|yes| yes.sent.id),
                            by: letting.caller.to_owned(),
                            at,
                        })
                    });
                    let named = ended.iter().map(|hold| HeldPr::of(hold, directory));
                    Ok((records.collect(), named.collect()))
                },
                |_, ended| ended,
            )
            .map_err(|e| {
                e.or(|unlogged| Refusal::new(format!("it is held still: {unlogged}")))
            })
    }
}

impl Answer<HoldsRoute> for Sending {
    /// The holds that stand on the pull requests asked, for any caller, in the order asked and then set.
    fn answer(
        &self,
        _asking: &Asking,
        prs: Vec<PullRequestRef>,
    ) -> Result<Vec<HeldPr>, Refusal> {
        Ok(self.room.held(&self.staff.reach()?.directory, &prs))
    }
}

impl Room {
    /// The holds that stand on `prs`, in their order and then as they were set, each member by its name in `directory`.
    pub fn held(&self, directory: &Directory, prs: &[PullRequestRef]) -> Vec<HeldPr> {
        self.read(|mailroom| mailroom.held(directory, prs))
    }

    /// The hold that stops the reviews of `pr`, by [`Mailroom::review_hold`], its members by their names in `directory`.
    pub fn review_hold(
        &self,
        directory: &Directory,
        pr: &PullRequestRef,
    ) -> Option<HeldPr> {
        self.read(|mailroom| {
            let hold = mailroom.review_hold(pr)?;
            Some(HeldPr::of(hold, directory))
        })
    }

    /// Whether a hold stands on any pull request.
    pub fn holds_any(&self) -> bool {
        self.read(Mailroom::holds_any)
    }
}

impl Mailroom {
    /// [`Room::held`], for a caller that reads the mailroom already.
    pub(crate) fn held(
        &self,
        directory: &Directory,
        prs: &[PullRequestRef],
    ) -> Vec<HeldPr> {
        prs.iter()
            .flat_map(|pr| self.pr_holds(pr))
            .map(|hold| HeldPr::of(hold, directory))
            .collect()
    }
}
