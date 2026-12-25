//! `gripe` and `gripes`: a member names what cost time or was bad, and the manager answers each.

use std::fmt;

use clap::{ArgGroup, Args, Subcommand};
use co_core::daemon::ask;
use co_core::{DecisionId, Refusal};
use co_ledger::Signature;
use co_ledger::decisions::Ledger;
use co_ledger::gripes::{End, Gripe, GripeId, Gripes, Mend, Minutes, Named, Naming, Standing, Which};
use co_messages::envelope::{Kind, Outgoing, SendRoute};
use co_store::Plan;
use co_store::order::Subtask;
use co_store::store::StoreError;
use co_store::task::{TaskFile, Tasks};

use super::{Office, Pen, Staffed};
use crate::cmd::msg::ANSWER;

/// How many near gripes are shown.
const NEAR: usize = 5;

/// `co gripe`.
#[derive(Debug, Args)]
pub struct GripeArgs {
    /// What cost you time or was bad, in one line.
    pub text: String,
    /// The time it cost you, such as 40m or 1h30m.
    #[arg(long)]
    pub lost: Option<Minutes>,
    /// The subtask you worked on, such as T-0001/Menu.
    #[arg(long)]
    pub row: Option<Subtask>,
    /// The gripe that this one is, `G-0001`: it then counts once more, and stands open again where it had ended.
    #[arg(long, conflicts_with = "new")]
    pub same: Option<GripeId>,
    /// It is none of the near ones that `co` showed.
    #[arg(long)]
    pub new: bool,
}

/// `co gripes`.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct GripesArgs {
    /// The ended ones too.
    #[arg(long)]
    pub all: bool,
    /// The answer to one.
    #[command(subcommand)]
    pub answer: Option<GripesCommand>,
}

/// `co gripes`' subcommands.
#[derive(Debug, Subcommand)]
pub enum GripesCommand {
    /// Answer a gripe by the subtask that mends it, by the decision that settles it, or by a no (manager).
    End(GripesEnd),
}

/// `co gripes end`.
#[derive(Debug, Args)]
#[command(group = ArgGroup::new("by").required(true))]
pub struct GripesEnd {
    /// G-….
    pub id: GripeId,
    /// The subtask that mends it, such as T-0001/Menu: the gripe is over once that is done.
    #[arg(long, group = "by")]
    pub subtask: Option<Subtask>,
    /// The decision that settles it, `P-0001`.
    #[arg(long, group = "by")]
    pub decision: Option<DecisionId>,
    /// Why nothing is done about it; each member who named it is told.
    #[arg(long, group = "by", value_name = "reason")]
    pub no: Option<String>,
}

/// The subtasks as their tasks' plans hold them.
trait Subtasks: Tasks {
    /// How the plan holds `subtask`; dropped where it names none.
    fn mend(&self, subtask: &Subtask) -> Result<Mend, StoreError> {
        let plan = Plan::from(self.text(subtask.task.as_str(), TaskFile::Plan)?.as_str());
        let row = plan.rows().into_iter().find(|row| row.id() == subtask.row);
        Ok(match row {
            Some(row) if row.done() => Mend::Done,
            Some(row) if !row.closed() => Mend::Waits,
            _ => Mend::Dropped,
        })
    }
}

impl<T: Tasks + ?Sized> Subtasks for T {}

/// A gripe as a list prints it.
struct Shown<'g> {
    gripe: &'g Gripe,
    standing: Standing<'g>,
}

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Shown { gripe, standing } = self;
        let members: Vec<&str> = gripe.members().into_iter().collect();
        write!(f, "{}: {}\n  named ", gripe.id, gripe.text())?;
        match gripe.named.len() {
            1 => write!(f, "once")?,
            times => write!(f, "{times} times")?,
        }
        write!(f, " by {}; ", members.join(", "))?;
        match gripe.minutes() {
            Minutes(0) => write!(f, "nobody said how long it took")?,
            lost => write!(f, "{lost} lost")?,
        }
        match standing {
            Standing::Open => match &gripe.end {
                Some(ended) => writeln!(f, "; open again after {}", ended.end),
                None => writeln!(f),
            },
            Standing::InMend(subtask) => writeln!(f, "; in mend: {subtask}"),
            Standing::Ended(end) => writeln!(f, "; ended by {end}"),
        }
    }
}

impl GripeArgs {
    /// Records under the store lock what the caller names. Refused with the near ones where there are any and the caller
    /// has not said which one it is.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
        let staffed = Staffed::of(office.office.store, office.build)?;
        office.store.write(|write| {
            if let Some(row) = &self.row
                && write.mend(row)? == Mend::Dropped
            {
                return Err(Refusal::new(format!("{row} is no subtask of its task's plan")));
            }
            let which = match (self.same, self.new) {
                (Some(id), _) => Which::Same(id),
                (None, true) => Which::New,
                (None, false) => Which::Unsaid,
            };
            let naming = Naming {
                at: office.now,
                by: office.caller()?,
                row: self.row,
                text: self.text,
                minutes: self.lost,
            };
            let gripes = Gripes::of(write)?.shown(|task| staffed.shows(task, office.session));
            match gripes.name(which, naming, &office.config.approvals)? {
                Named::Recorded { gripe, line } => {
                    write.add_rows(&[line], "gripe")?;
                    let standing = Standing::Open;
                    Ok(Shown {
                        gripe: &gripe,
                        standing,
                    }
                    .to_string())
                }
                Named::Near(near) => {
                    let mut said = "not recorded yet. Is it one of these?\n".to_owned();
                    for gripe in near.into_iter().take(NEAR) {
                        let standing = gripe.standing(|subtask| write.mend(subtask))?;
                        said.push_str(&Shown { gripe, standing }.to_string());
                    }
                    said.push_str("Then send it again with `--same <its id>`. If it is none of them, with `--new`.");
                    Err(Refusal::new(said))
                }
            }
        })
    }
}

impl GripesArgs {
    /// The gripes that nobody has ended, with `all` each other one too.
    pub fn list(all: bool, office: &Office<'_>) -> Result<String, Refusal> {
        let staffed = Staffed::of(office.store, office.build)?;
        let gripes = Gripes::of(office.store)?.shown(|task| staffed.shows(task, office.session));
        let mut listed = String::new();
        for gripe in gripes.by_cost() {
            let standing = gripe.standing(|subtask| office.store.mend(subtask))?;
            if all || !matches!(standing, Standing::Ended(_)) {
                listed.push_str(&Shown { gripe, standing }.to_string());
            }
        }
        if listed.is_empty() {
            listed.push_str("no open gripe\n");
        }
        Ok(listed)
    }
}

/// An answered gripe, whose members hear a no.
pub struct Answered {
    gripe: Gripe,
    end: End,
    by: String,
}

impl fmt::Display for Answered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.end {
            End::Subtask { subtask } => writeln!(f, "{} ends once {subtask} is done", self.gripe.id),
            end => writeln!(f, "{} is ended by {end}", self.gripe.id),
        }
    }
}

impl GripesEnd {
    /// Records the answer under the store lock, the caller checked as the manager first; refused where it names no
    /// subtask that stands or no decision.
    pub fn run(self, office: &Pen<'_>) -> Result<Answered, Refusal> {
        let end = match (self.subtask, self.decision, self.no) {
            (Some(subtask), ..) => End::Subtask { subtask },
            (_, Some(decision), _) => End::Decision { decision },
            (.., reason) => End::No {
                reason: reason.unwrap_or_default(),
            },
        };
        office.store.write(|write| {
            office.managers("the answer to a gripe belongs")?;
            match &end {
                End::Subtask { subtask } if write.mend(subtask)? == Mend::Dropped => {
                    return Err(Refusal::new(format!(
                        "{subtask} is no subtask that mends anything: the plan has dropped it or has no such row"
                    )));
                }
                End::Decision { decision } if Ledger::of(write)?.recorded(*decision).is_none() => {
                    return Err(Refusal::new(format!("{decision} is no decision of the ledger")));
                }
                _ => {}
            }
            let by = office.caller()?;
            let signature = Signature {
                by: &by,
                at: office.now,
            };
            let (gripe, line) = Gripes::of(write)?.end(self.id, end.clone(), signature, &office.config.approvals)?;
            write.add_rows(&[line], "gripe ended")?;
            Ok(Answered { gripe, end, by })
        })
    }
}

impl Answered {
    /// The members to tell: each who named a gripe that got a no, but for the one who gave it.
    pub fn untold(&self) -> impl Iterator<Item = &str> {
        let no = matches!(self.end, End::No { .. });
        let members = self.gripe.members().into_iter();
        members.filter(move |member| no && *member != self.by)
    }

    /// Tells `member` the reason. Answers who got it.
    pub fn tell(&self, member: &str, company: &crate::Company<'_>) -> Result<String, Refusal> {
        let Answered { gripe, end, .. } = self;
        let outgoing = Outgoing {
            address: member.to_owned(),
            text: format!(
                "Your gripe {id} ({text}) is ended by {end}. Met again? `co gripe \"<what it cost>\" --same {id}` opens it.",
                id = gripe.id,
                text = gripe.text(),
            ),
            kind: Kind::Notice,
            no_deadline: false,
            merge: None,
        };
        let sent = ask::<SendRoute>(company.daemon()?, &outgoing, ANSWER)?;
        let names: Vec<&str> = sent.to.iter().map(|to| to.name.as_str()).collect();
        Ok(format!("{} with {}", names.join(", "), sent.id))
    }
}
