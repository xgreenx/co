//! `page.gripes`: what cost the members time or was bad in their work, and what becomes of each.

use std::sync::Arc;

use co_core::{
    At,
    DecisionId,
    MemberName,
    Refusal,
    TaskId,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::gripes::{
    End,
    Gripe,
    GripeId,
    Gripes,
    Mend,
    Minutes,
    Standing,
};
use co_messages::members::KeptStaff;
use co_shown::{
    Line,
    Screens,
};
use co_store::{
    index::Index,
    order::Subtask,
    store::ReadStore,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::{
    Links as _,
    Reader,
};

/// `page.gripes`: the gripes in the order `co gripes` prints them.
pub struct GripesRoute;

impl Route for GripesRoute {
    const NAME: &'static str = "page.gripes";
    type Ask = ();
    type Answer = Griped;
    const WRITES: bool = false;
}

/// What cost the members time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Griped {
    /// Each gripe: the one that cost the most time first, then the one named most often, then the oldest.
    pub gripes: Vec<ShownGripe>,
}

/// A gripe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownGripe {
    /// Its id.
    pub id: GripeId,
    /// What it is, in the words of whoever named it first.
    pub text: Line,
    /// How often it was named.
    pub times: usize,
    /// The members who named it, each once, by name.
    pub by: Vec<MemberName>,
    /// The minutes it cost all who said so; 0 where nobody did.
    pub lost: Minutes,
    /// Since when it is open: first named then, or named again after it was over.
    pub since: At,
    /// What becomes of it.
    pub stands: Stands,
}

/// What becomes of a gripe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Stands {
    /// Nobody has answered it, or it is open again.
    Open,
    /// This row mends it and is not done yet.
    Mending {
        /// Its task.
        task: TaskId,
        /// Its id.
        row: Line,
    },
    /// This row mended it.
    Mended {
        /// Its task.
        task: TaskId,
        /// Its id.
        row: Line,
    },
    /// A decision settles it.
    Decided {
        /// The decision.
        decision: DecisionId,
    },
    /// Nothing is done about it.
    No {
        /// Why.
        reason: Line,
    },
}

/// The daemon's answer to `page.gripes`.
pub struct GripeList {
    /// The gripes' log and the plans.
    pub store: Arc<ReadStore>,
    /// The members and the tasks' repositories.
    pub staff: Arc<KeptStaff>,
    /// The judge of what the page never shows.
    pub screens: Arc<dyn Screens>,
}

impl Serves for GripeList {
    type Route = GripesRoute;
    type Error = Refusal;

    /// The gripes. One that names what the page never shows, in a field the page does not show too, is missing.
    fn serve(&self, (): ()) -> Result<Griped, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let gripes = Gripes::of(&*self.store)?;
        let mut standing = Vec::new();
        for gripe in gripes.by_cost() {
            standing.push((gripe, gripe.standing(|row| Mend::of(&*self.store, row))?));
        }
        let gripes = self.staff.read(|index, _| {
            let shown = standing
                .iter()
                .map(|(gripe, stands)| reader.gripe(gripe, *stands, index));
            shown.flatten().collect()
        })?;
        Ok(Griped { gripes })
    }
}

impl Reader {
    /// `gripe` as the page shows it; none where it, or a row it names, is kept off the page.
    fn gripe(
        &self,
        gripe: &Gripe,
        standing: Standing<'_>,
        index: &Index,
    ) -> Option<ShownGripe> {
        let ending = match standing {
            Standing::InMend(row) | Standing::Ended(End::Subtask { subtask: row }) => {
                Some(row)
            }
            Standing::Open | Standing::Ended(_) => None,
        };
        // Judged as one record: a hidden row is named by its task in one field and its id in another.
        let mut said: Vec<String> = gripe
            .named
            .iter()
            .map(|naming| naming.text.clone())
            .collect();
        let mut repos = Vec::new();
        for row in gripe
            .named
            .iter()
            .filter_map(|naming| naming.row.as_ref())
            .chain(ending)
        {
            // One whose log does not read may be kept off by its title.
            let task = index.task(&row.task)?;
            repos.extend(task.repos());
            said.extend([task.id.clone(), task.title.clone(), row.to_string()]);
        }
        match standing {
            Standing::Ended(End::Decision { decision }) => {
                said.push(decision.to_string())
            }
            Standing::Ended(End::No { reason }) => said.push(reason.clone()),
            Standing::Open
            | Standing::InMend(_)
            | Standing::Ended(End::Subtask { .. }) => {}
        }
        if self.screen.names(said.iter().map(String::as_str), &repos) {
            return None;
        }
        let place =
            |row: &Subtask| Some((row.task.clone(), self.line(&row.row, &repos)?));
        let stands = match standing {
            Standing::Open => Stands::Open,
            Standing::InMend(row) => {
                let (task, row) = place(row)?;
                Stands::Mending { task, row }
            }
            Standing::Ended(End::Subtask { subtask }) => {
                let (task, row) = place(subtask)?;
                Stands::Mended { task, row }
            }
            Standing::Ended(End::Decision { decision }) => Stands::Decided {
                decision: *decision,
            },
            Standing::Ended(End::No { reason }) => Stands::No {
                reason: self.line(reason, &repos)?,
            },
        };
        Some(ShownGripe {
            id: gripe.id,
            text: self.line(gripe.text(), &repos)?,
            times: gripe.named.len(),
            by: gripe
                .members()
                .into_iter()
                .filter_map(|name| self.named(name))
                .collect(),
            lost: gripe.minutes(),
            since: gripe.opened,
            stands,
        })
    }
}
