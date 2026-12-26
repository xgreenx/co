//! `co pr design`: a row's design, a draft request that calls the roles named for it before anybody writes code.

use co_core::{
    ARCHITECT,
    ChangeName,
    DEVELOPER,
    Designs,
    Group,
    MANAGER,
    PrTagged,
    PullRequestRef,
    Refusal,
    Repo,
    ScopePlaces,
    TEAM_LEAD,
};
use co_store::{
    Row,
    order::Subtask,
    store::ReadStore,
    task::Tasks as _,
};

use crate::company::{
    Company,
    CompanyError,
};

/// How many roles write a design at most.
const MOST: usize = 5;

/// The design of a row, before its request is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Design {
    /// The row.
    pub row: Subtask,
    /// The roles that it calls.
    pub roles: Vec<String>,
    /// The repository in which it lies.
    pub repository: Repo,
    /// The row's goal, which is all that stands in it at first.
    pub goal: String,
}

impl Design {
    /// Its name, that of its folder.
    fn name(&self) -> String {
        format!("{}-{}", self.row.task, self.row.row)
    }

    /// Its branch.
    pub fn branch(&self) -> String {
        format!("design-{}", self.name())
    }

    /// Its file.
    pub fn file(&self) -> String {
        Designs::file(&self.name())
    }

    /// The title of its request.
    pub fn title(&self) -> String {
        format!("The design of {}", self.row)
    }

    /// The text that `row`, whose id is `id`, sets as its goal.
    fn goal(id: &Subtask, row: &Row) -> String {
        let mut goal = format!("# The design of {id}\n\n**Goal:** {}\n", row.label);
        if let Some(plain) = &row.plain {
            let said = [
                ("What", Some(&plain.what)),
                ("Why", plain.why.as_ref()),
                ("Gives", plain.gives.as_ref()),
            ];
            for (name, words) in said {
                if let Some(words) = words {
                    goal += &format!("\n- **{name}:** {words}");
                }
            }
            goal.push('\n');
        }
        goal
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The design of `row`, which `named` write beside an architect and a developer. Refused where the settings name no
    /// place for designs, to all but the task's team lead and the manager, for a task whose texts stay with its members, where
    /// the row is not open or has an open design, for a role that reviews nothing, and for more than [`MOST`].
    pub fn design(
        &self,
        row: &Subtask,
        named: &[String],
    ) -> Result<Design, CompanyError> {
        let designs = self.config.routing.designs().ok_or_else(|| {
            Refusal::new(
                "routing.toml names no repository for designs: a path rule of the one that holds them has `designs/**` in its globs",
            )
        })?;
        let store = self.store.as_ref();
        let id = row.task.as_str();
        let task = store.load(id)?;
        self.member(&task, &[self.config.roles.holder(TEAM_LEAD), MANAGER])?;
        if self.build.closed_tasks()?.named(id).is_some() {
            return Err(Refusal::new(format!(
                "the texts of {id} stay with its members, and every member reads a design"
            ))
            .into());
        }
        let mut open = task.unsettled_links().map(|(pr, _)| pr);
        let is_its = |pr: &&ChangeName| {
            task.designs
                .get(*pr)
                .is_some_and(|rows| rows.contains(&row.row))
        };
        if let Some(pr) = open.find(is_its) {
            return Err(Refusal::new(format!("{row} has its design: {pr}")).into());
        }
        let plan = store.plan(&task.id)?;
        let goal = plan
            .unfinished_row(&row.row)
            .ok_or_else(|| Refusal::new(format!("{id} has no open row {}.", row.row)))?;
        let mut roles = vec![ARCHITECT.to_owned(), DEVELOPER.to_owned()];
        for role in named {
            let group: Group = vec![role.clone()];
            // The calls leave a manager's seat out.
            if role == MANAGER || !self.config.roles.gives(&group) {
                return Err(Refusal::new(format!(
                    "{role:?} is no role that gives reviews, so nobody of it can be called"
                ))
                .into());
            }
            if !roles.contains(role) {
                roles.push(role.clone());
            }
        }
        if roles.len() > MOST {
            return Err(Refusal::new(format!(
                "at most {MOST} roles write a design, and these are {}: {}",
                roles.len(),
                roles.join(", ")
            ))
            .into());
        }
        Ok(Design {
            row: row.clone(),
            roles,
            repository: designs.repository,
            goal: Design::goal(row, &goal),
        })
    }
}

impl Company<'_> {
    /// Links `pr`, the draft request of `design`, to its row, and has it call each of its roles, in one write.
    pub fn opens_design(
        &mut self,
        design: &Design,
        pr: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            self.link_for(write, &design.row, pr, String::new())?;
            for role in &design.roles {
                let seat = PrTagged {
                    url: pr.clone().into(),
                    importance: Designs::seat(role),
                    groups: vec![vec![role.clone()]],
                    holds: ScopePlaces::default(),
                };
                self.append(write, design.row.task.as_str(), seat.into(), None)?;
            }
            Ok(())
        })
    }
}
