//! The word to a member whose rest ended while it has rows: nothing else begins a turn in a chat that stands at one of them.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    CompanyRoles,
    MANAGER,
    Refusal,
    TEAM_LEAD,
};
use co_messages::envelope::Kind;
use co_store::{
    action::Action,
    order::Subtask,
    roster::{
        Change,
        InHand,
        Roster,
    },
};

use crate::{
    Company,
    cmd::staff::last_turn::LastTurn,
};

/// A member whose rest ended, with rows that go on.
pub(crate) struct BackAtWork {
    name: String,
    /// Where its chat reads the word.
    at: String,
    rows: Vec<Subtask>,
}

impl BackAtWork {
    /// Those whose rest `lines` end and who have a row by `hands`, but for the caller `me`.
    pub(crate) fn after(
        lines: &[Change],
        (roster, hands): (&Roster, &BTreeMap<String, InHand>),
        me: &str,
        company: &Company<'_>,
    ) -> Result<Vec<BackAtWork>, Refusal> {
        let mut back = Vec::new();
        for line in lines {
            let Change::RestEnd(end) = line else {
                continue;
            };
            let member = roster.on_staff(&end.name)?;
            let session = &member.session;
            let rows = hands.get(session).map(|hand| hand.rows.clone());
            let rows = rows.unwrap_or_default();
            let Some(first) = rows.first().filter(|_| session != me) else {
                continue;
            };
            // No message waits at a lead's row.
            let at = match [MANAGER, TEAM_LEAD].contains(&member.role.as_str()) {
                true => session.clone(),
                false => {
                    let role = CompanyRoles::position_of(&member.role);
                    LastTurn::reads(session, roster, company)?
                        .unwrap_or_else(|| Action::work(role, first.clone()))
                        .to_string()
                }
            };
            back.push(BackAtWork {
                name: member.name.clone(),
                at,
                rows,
            });
        }
        Ok(back)
    }

    /// Tells the member, and gives a line for the caller. The rest is over by then, so a word that does not go is no refusal.
    pub(crate) fn tell(&self, company: &Company<'_>) -> String {
        let BackAtWork { name, at, .. } = self;
        match company.tell(at, self.to_string(), Kind::Prompt) {
            Ok(_) => format!("{name} was told which rows go on\n"),
            Err(error) => BackAtWork::untold(name, &error),
        }
    }

    /// The line for the caller where the member `name` heard nothing, for the reason `why`.
    pub(crate) fn untold(name: &str, why: &impl fmt::Display) -> String {
        format!("{name} was not told that its rest is over: {why}\n")
    }
}

/// What the member reads.
impl fmt::Display for BackAtWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows: Vec<String> = self.rows.iter().map(Subtask::to_string).collect();
        write!(
            f,
            "**Your rest is over.** Of yours these rows go on: {}. Go on with the one that this chat works on; `co next` names what \
             else waits for you.",
            rows.join(", ")
        )
    }
}
