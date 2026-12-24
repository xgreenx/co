//! `pr.hold`, `pr.unhold` and `pr.holds`: any member keeps one pull request from merging, whatever head it is at, until
//! that member or a manager lets it go.

use co_core::{At, MANAGER, OneLine as _, PullRequestRef, Refusal, TooLong};
use co_store::called::called;
use co_store::roster::Directory;

use crate::answer::{Answer, Asking};
use crate::messages::mailroom::Mailroom;
use crate::messages::record::{PrHold, PrUnhold, Record};
use crate::messages::room::Room;
use crate::queue::{HeldPr, HoldPr, HoldRoute, HoldsRoute, UnholdRoute};
use crate::send::Sending;

impl Answer<HoldRoute> for Sending {
    /// Holds it for the caller, whoever else holds it; a second hold of the caller's takes the first one's place.
    /// Refused without a reason, which is all that the stopped merge can tell, and with one that is long, takes more
    /// than one line or holds a credential.
    fn answer(&self, asking: &Asking, HoldPr { pr, reason }: HoldPr) -> Result<(), Refusal> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Refusal::new(format!("a hold of {pr} says why: --reason \"…\"")));
        }
        if !reason.is_one_line() {
            return Err(Refusal::new(
                "the reason of a hold is one line: a refused merge prints it.",
            ));
        }
        TooLong::check(reason).map_err(|e| Refusal::new(e.to_string()))?;
        if let Some(found) = self.secrets.secret(reason) {
            return Err(Refusal::new(format!(
                "the reason holds a credential ({found}); the log keeps every reason."
            )));
        }
        let hold = PrHold {
            pr,
            by: asking.member.as_str().to_owned(),
            at: self.clock.now().into(),
            reason: reason.to_owned(),
        };
        self.room
            .append(
                |_: &Mailroom| Ok::<_, Refusal>((vec![Record::PrHeld(hold)], ())),
                |_, ()| (),
            )
            .map_err(|e| e.or(|unlogged| Refusal::new(format!("it is not held: {unlogged}"))))
    }
}

impl Answer<UnholdRoute> for Sending {
    /// Ends the caller's hold, or every hold for a manager, and answers those it ended. Refused with the holds that
    /// stand when none is the caller's to end.
    fn answer(&self, asking: &Asking, pr: PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        let at: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let caller = asking.member.as_str();
        let manager = directory.is_manager(caller);
        let named = |hold: &PrHold| HeldPr::of(hold, directory.label(&hold.by));
        self.room
            .append(
                |mailroom: &Mailroom| {
                    let holds = mailroom.pr_holds(&pr);
                    let ended: Vec<&PrHold> = holds.iter().filter(|hold| manager || hold.by == caller).collect();
                    if ended.is_empty() {
                        let standing: Vec<String> = holds.iter().map(|hold| named(hold).to_string()).collect();
                        return Err(match standing.is_empty() {
                            true => Refusal::new(format!("nobody holds {pr}.")),
                            false => Refusal::new(format!(
                                "none of its holds is yours: whoever set one lets it go, or the {}.\n{}",
                                called(MANAGER),
                                standing.join("\n")
                            )),
                        });
                    }
                    let records = ended.iter().map(|hold| {
                        Record::PrUnheld(PrUnhold {
                            pr: pr.clone(),
                            holder: hold.by.clone(),
                            by: caller.to_owned(),
                            at,
                        })
                    });
                    Ok((records.collect(), ended.iter().map(|hold| named(hold)).collect()))
                },
                |_, ended| ended,
            )
            .map_err(|e| e.or(|unlogged| Refusal::new(format!("it is held still: {unlogged}"))))
    }
}

impl Answer<HoldsRoute> for Sending {
    /// The holds that stand on the pull requests asked, for any caller, in the order asked and then set.
    fn answer(&self, _asking: &Asking, prs: Vec<PullRequestRef>) -> Result<Vec<HeldPr>, Refusal> {
        Ok(self.room.held(&self.staff.reach()?.directory, &prs))
    }
}

impl Room {
    /// The holds that stand on `prs`, in their order and then as they were set, each member by its name in `directory`.
    pub fn held(&self, directory: &Directory, prs: &[PullRequestRef]) -> Vec<HeldPr> {
        self.read(|mailroom| mailroom.held(directory, prs))
    }

    /// Whether a hold stands on any pull request.
    pub fn holds_any(&self) -> bool {
        self.read(Mailroom::holds_any)
    }
}

impl Mailroom {
    /// [`Room::held`], for a caller that reads the mailroom already.
    pub(crate) fn held(&self, directory: &Directory, prs: &[PullRequestRef]) -> Vec<HeldPr> {
        prs.iter()
            .flat_map(|pr| self.pr_holds(pr))
            .map(|hold| HeldPr::of(hold, directory.label(&hold.by)))
            .collect()
    }
}
