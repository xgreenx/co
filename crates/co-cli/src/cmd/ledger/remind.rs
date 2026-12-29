//! `remind`: the owner's reminders, which the manager writes, and later looks at rows, which their members do.

use std::fmt;

use co_core::{
    Found,
    MANAGER,
    Refusal,
    ReminderId,
    company::OWNER,
};
use co_ledger::{
    Reminders,
    gripes::Mend,
    reminders::{
        Line,
        Look,
        Reminder,
    },
};
use co_messages::envelope::{
    AnsweredBy,
    Kind,
};
use co_store::{
    called::called,
    order::Subtask,
    roster::{
        Directory,
        Roster,
    },
    task::Tasks as _,
};

use super::{
    Pen,
    RemindAdd,
    RemindCommand,
    RemindDone,
    RemindMove,
};

/// What `co remind` recorded. It reads as the line it prints.
pub struct Reminded {
    said: String,
    /// A later look that found its row broken.
    pub broken: Option<Broken>,
}

impl fmt::Display for Reminded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.said)
    }
}

/// A row that works no more, as a later look found.
pub struct Broken {
    /// The row.
    pub row: Subtask,
    /// The lead of its task, else the manager.
    lead: String,
    finding: String,
}

impl Broken {
    /// Tells the lead. Answers who got it.
    pub fn tell(&self, company: &crate::Company<'_>) -> Result<String, Refusal> {
        let Broken { row, lead, finding } = self;
        let text = format!(
            "A later look at {row} found that it works no more: {finding}\nOpen a row that mends it, first in the \
                 order, or say why not."
        );
        company.tell(lead, text, Kind::Ask(AnsweredBy::Words))
    }
}

/// The member that runs the command.
struct Caller {
    name: String,
    role: String,
}

impl Caller {
    /// None for a session that is no member.
    fn of(office: &Pen<'_>) -> Result<Option<Caller>, Refusal> {
        let directory = Directory::load(office.office.store)?;
        let Some(member) = directory.member(office.session) else {
            return Ok(None);
        };
        let role = directory
            .roles
            .iter()
            .find(|(_, held)| held.contains(member));
        Ok(role.map(|(role, _)| Caller {
            name: directory.label(member).to_owned(),
            role: role.clone(),
        }))
    }
}

/// A change of the reminders before it is written.
struct Change {
    line: Line,
    kind: &'static str,
    reminded: Reminded,
}

impl RemindCommand {
    /// Adds, moves or ends a reminder under the store lock. One of the owner's is the manager's to write; a later look, any
    /// member's to add, and its writer's, their role's or the manager's to move and to end.
    pub fn run(self, office: &Pen<'_>) -> Result<Reminded, Refusal> {
        office.store.write(|write| {
            let open = Reminders::of(write)?;
            let limits = office.build.limits().map_err(Refusal::of)?;
            let gone = Roster::of(write)?.gone(&limits);
            let caller = Caller::of(office)?;
            let member = caller.as_ref();
            let Change {
                line,
                kind,
                reminded,
            } = match self.clone() {
                RemindCommand::Add(add) => {
                    if let Some(row) = &add.row
                        && Mend::of(write, row)? == Mend::Dropped
                    {
                        return Err(Refusal::new(format!(
                            "{row} is no row of its task's plan"
                        )));
                    }
                    add.change(office, &open, member)?
                }
                RemindCommand::Move(moved) => {
                    open.may_end(moved.id, office, member)?;
                    moved.change(office, &open)?
                }
                RemindCommand::Done(done) => {
                    let reminder = open.may_end(done.id, office, member)?;
                    let lead = match &reminder.look {
                        Some(look) => {
                            let task = write.load(look.row.task.as_str())?;
                            task.lead(&gone).unwrap_or(MANAGER).to_owned()
                        }
                        None => MANAGER.to_owned(),
                    };
                    done.change(office, &open, lead)?
                }
            };
            write.add_rows(&[line], kind)?;
            Ok(reminded)
        })
    }
}

/// Whose a reminder is.
trait Ends {
    /// The open reminder `id`, where `member`, who asks, may move and end it.
    fn may_end(
        &self,
        id: ReminderId,
        office: &Pen<'_>,
        member: Option<&Caller>,
    ) -> Result<&Reminder, Refusal>;
}

impl Ends for Reminders {
    fn may_end(
        &self,
        id: ReminderId,
        office: &Pen<'_>,
        member: Option<&Caller>,
    ) -> Result<&Reminder, Refusal> {
        let own = |look: &Look| {
            member.is_some_and(|me| me.name == look.by || me.role == look.role)
        };
        let of_the_owner = format!("reminders for {OWNER} belong");
        match self.open(id) {
            Ok(reminder) => match &reminder.look {
                Some(look) if own(look) => Ok(reminder),
                Some(look) => {
                    let whose = format!(
                        "the later look {id} belongs to {}, any {} and",
                        look.by,
                        called(&look.role)
                    );
                    office.managers(&whose).map(|()| reminder)
                }
                None => office.managers(&of_the_owner).map(|()| reminder),
            },
            Err(unknown) => office.managers(&of_the_owner).and(Err(unknown)),
        }
    }
}

impl RemindAdd {
    fn change(
        self,
        office: &Pen<'_>,
        open: &Reminders,
        member: Option<&Caller>,
    ) -> Result<Change, Refusal> {
        let RemindAdd {
            due,
            text,
            link,
            row,
        } = self;
        let (reminder, line) = match row {
            Some(row) => {
                let Some(member) = member else {
                    return Err(Refusal::new(
                        "a later look is a member's: whoever writes it is asked for it that day",
                    ));
                };
                let look = Look {
                    row,
                    by: member.name.clone(),
                    role: member.role.clone(),
                };
                open.add_look(due, &text, look, office.now)?
            }
            None => {
                office.managers(&format!("reminders for {OWNER} belong"))?;
                open.add(due, &text, link.as_deref(), office.now)?
            }
        };
        let Reminder {
            id,
            due,
            text,
            look,
            ..
        } = &reminder;
        let at = look
            .as_ref()
            .map(|look| format!(" at {}", look.row))
            .unwrap_or_default();
        Ok(Change {
            line,
            kind: "reminder",
            reminded: Reminded {
                said: format!("{id}{at} due {due}: {text}"),
                broken: None,
            },
        })
    }
}

impl RemindMove {
    fn change(self, office: &Pen<'_>, open: &Reminders) -> Result<Change, Refusal> {
        let (reminder, line) = open.postpone(self.id, self.due, office.now)?;
        let Reminder {
            id, due, postponed, ..
        } = reminder;
        Ok(Change {
            line,
            kind: "reminder moved",
            reminded: Reminded {
                said: format!("{id} due {due}, postponed {postponed}"),
                broken: None,
            },
        })
    }
}

impl RemindDone {
    fn change(
        self,
        office: &Pen<'_>,
        open: &Reminders,
        lead: String,
    ) -> Result<Change, Refusal> {
        let found = match (self.seen, self.fails) {
            (Some(seen), _) => Some(Found::Works(seen)),
            (None, fails) => fails.map(Found::Fails),
        };
        let (reminder, line) = open.close(self.id, found.clone(), office.now)?;
        let broken = match (reminder.look, found) {
            (Some(look), Some(Found::Fails(finding))) => Some(Broken {
                row: look.row,
                lead,
                finding,
            }),
            _ => None,
        };
        Ok(Change {
            line,
            kind: "reminder done",
            reminded: Reminded {
                said: format!("{} done", reminder.id),
                broken,
            },
        })
    }
}
