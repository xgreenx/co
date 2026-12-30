//! `gripe` and `gripes`: a member names what cost time or was bad, and the manager answers each.

use std::fmt;

use clap::{
    ArgGroup,
    Args,
    Subcommand,
};
use co_core::{
    DecisionId,
    MANAGER,
    Refusal,
};
use co_ledger::{
    Signature,
    decisions::Ledger,
    gripes::{
        End,
        Gripe,
        GripeId,
        Gripes,
        Mend,
        Minutes,
        Named,
        Naming,
        Shown,
        Standing,
        Which,
    },
};
use co_messages::envelope::Outgoing;
use co_store::{
    order::Subtask,
    roster::Directory,
};

use super::{
    Office,
    Pen,
};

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
    /// The gripe that this one is, `G-0001`: it then counts once more, and is open again where it was over.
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

impl GripeArgs {
    /// Records under the store lock what the caller names. Refused with the near ones where there are any and the caller
    /// has not said which one it is.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
        office.store.write(|write| {
            if let Some(row) = &self.row
                && Mend::of(write, row)? == Mend::Dropped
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
                row: self.row.clone(),
                text: self.text.clone(),
                minutes: self.lost,
                counts: None,
            };
            let gripes = Gripes::of(write)?;
            let hidden = office.hidden(gripes.tasks())?;
            let gripes = gripes.shown(|task| !hidden.contains(task));
            match gripes.name(which, naming, &office.config.approvals, |subtask| {
                Mend::of(write, subtask)
            })? {
                Named::Recorded { gripe, line } => {
                    write.add_rows(&[line], "gripe")?;
                    let standing = gripe.standing(|subtask| Mend::of(write, subtask))?;
                    Ok(Shown {
                        gripe: &gripe,
                        standing,
                    }
                    .to_string())
                }
                Named::Near(near) => {
                    let mut said = "not recorded yet. Is it one of these?\n".to_owned();
                    for gripe in near.into_iter().take(NEAR) {
                        let standing = gripe.standing(|subtask| Mend::of(write, subtask))?;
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
        let gripes = Gripes::of(office.store)?;
        let hidden = office.hidden(gripes.tasks())?;
        let gripes = gripes.shown(|task| !hidden.contains(task));
        let mut listed = String::new();
        for gripe in gripes.by_cost() {
            let standing = gripe.standing(|subtask| Mend::of(office.store, subtask))?;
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
    /// What the caller tells of a no.
    pub told: Vec<Outgoing>,
    /// Who hears nothing of it.
    untold: Vec<Untold>,
}

/// A member who named a gripe and does not hear of its no.
struct Untold {
    /// The member's name.
    member: String,
    /// Why.
    why: Refusal,
}

impl fmt::Display for Answered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.end {
            End::Subtask { subtask } => {
                writeln!(f, "{} ends once {subtask} is done", self.gripe.id)
            }
            end => writeln!(f, "{} is ended by {end}", self.gripe.id),
        }?;
        self.untold.iter().try_for_each(|Untold { member, why }| {
            writeln!(f, "not told: {member}: {why}")
        })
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
                End::Subtask { subtask } if Mend::of(write, subtask)? == Mend::Dropped => {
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
            let (told, untold) = office.told_no(&gripe, &end, &by);
            Ok(Answered { gripe, end: end.clone(), told, untold })
        })
    }
}

impl Pen<'_> {
    /// The no that `end` gives to `gripe`, for each member who named it but the one who gave it, at the row that they last
    /// named it on; and who hears none of it, with the reason. Neither for another end.
    fn told_no(
        &self,
        gripe: &Gripe,
        end: &End,
        by: &str,
    ) -> (Vec<Outgoing>, Vec<Untold>) {
        let mut told = (Vec::new(), Vec::new());
        if !matches!(end, End::No { .. }) {
            return told;
        }
        for member in gripe.members().into_iter().filter(|member| *member != by) {
            let named = gripe.named.iter().rev();
            let row = named
                .filter(|naming| naming.by == member)
                .find_map(|naming| naming.row.as_ref());
            match self.reads_no(member, row) {
                Ok(address) => {
                    let text = format!(
                        "The gripe {id} of {member} ({text}) is ended by {end}. Met again? `co gripe \"<what it cost>\" --same {id}` \
                         opens it.",
                        id = gripe.id,
                        text = gripe.text(),
                    );
                    told.0.push(Outgoing::notice(&address, text));
                }
                Err(why) => told.1.push(Untold {
                    member: member.to_owned(),
                    why,
                }),
            }
        }
        told
    }

    /// Where `member`, by its name, reads that its gripe on `row` got a no. Refused where that is the caller.
    fn reads_no(&self, member: &str, row: Option<&Subtask>) -> Result<String, Refusal> {
        let row = row.ok_or_else(|| Refusal::new("they named it on no row"))?;
        let directory = Directory::load(self.office.store)?;
        let session = directory.resolve(member).ok();
        let session = session.and_then(|all| all.into_iter().next());
        let session = session.as_deref().unwrap_or(member);
        let address = self.reads_of(&directory, session, row)?;
        let me = directory.member(self.session);
        let is_mine =
            |me: &str| me == address || address == MANAGER && directory.is_manager(me);
        if me.is_some_and(is_mine) {
            return Err(Refusal::new(format!(
                "{row} is over or yours, so the word would come to you"
            )));
        }
        Ok(address)
    }
}
