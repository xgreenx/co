//! `co decision confirm`: a second person confirms that a decision of the owner's asks for nothing to be built. The
//! task's lead confirms what a manager said, a manager what the lead said; nobody confirms their own word.

use clap::Args;
use co_core::{
    DecisionId,
    MANAGER,
    Refusal,
};
use co_ledger::{
    Signature,
    decisions::Ledger,
};
use co_store::{
    called::called,
    roster::{
        Directory,
        Roster,
    },
    task::Tasks as _,
};

use crate::cmd::ledger::Pen;

/// `co decision confirm`.
#[derive(Debug, Args)]
pub struct DecisionConfirm {
    /// P-….
    pub id: DecisionId,
}

impl DecisionConfirm {
    /// Records under the store lock that the caller confirms decision `id` asks for nothing to be built. Refused where
    /// it waits for no confirmation, or where the caller is not the second person it waits for.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
        office.store.write(|write| {
            let ledger = Ledger::of(write)?;
            let said_by = ledger.said_nothing(self.id)?;
            let directory = Directory::load(office.store)?;
            let me = directory.member(office.session);
            let by = me.map_or(office.session.id.as_str(), |me| directory.label(me));
            let lead = match ledger.recorded(self.id).and_then(|decision| decision.task.as_deref()) {
                Some(task) => {
                    let roster = Roster::of(&**office.store)?;
                    office.store.load(task)?.lead(&roster.fired).map(str::to_owned)
                }
                None => None,
            };
            let manager = called(MANAGER).to_string();
            let said = said_by.unwrap_or(&manager);
            let lead_said = lead.as_deref().is_some_and(|lead| said == directory.label(lead));
            let (second, whom) = match lead.as_deref().filter(|_| !lead_said) {
                Some(lead) => (me == Some(lead), directory.label(lead).to_owned()),
                None => {
                    let manages = me.is_some_and(|me| directory.roles.get(MANAGER).is_some_and(|all| all.contains(me)));
                    (manages && said_by.is_some_and(|said| said != by), manager.clone())
                }
            };
            if !second {
                return Err(Refusal::new(format!(
                    "{id} asks for nothing to be built on the word of {said}; a second person confirms it: {whom}, \
                     with `co decision confirm {id}`. Where it asks for something: `co decision work {id} --features \
                     <file>`",
                    id = self.id
                )));
            }
            let signature = Signature { by, at: office.now };
            write.add_rows(
                &[ledger.confirm(self.id, signature)?],
                "a decision asks for nothing, confirmed",
            )?;
            Ok(format!("{}: confirmed: it asks for nothing to be built\n", self.id))
        })
    }
}
