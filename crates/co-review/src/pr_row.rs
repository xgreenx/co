//! Which plan row a change is for: what tells the row that waits for a review from those left to start.

use std::fmt;

use co_core::{
    AnsweredPoint,
    ChangeName,
    DecisionId,
    MANAGER,
    NamesChange,
    PrDecided,
    PrHandedUp,
    PrJoined,
    PrMends,
    PrRow,
    PrSettled,
    PrState,
    PrWentInto,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
    TaskId,
};
use co_ledger::decisions::OrderWords;
use co_store::{
    OwnerCell,
    Plan,
    Row,
    Waits,
    roster::Roster,
    task::{
        LinkedRequest,
        Named as _,
        Of,
        Recorded,
        Task,
        TaskFile,
        Tasks as _,
    },
};

use crate::{
    before_code::{
        Built,
        PointsTaken,
    },
    company::{
        AskFirst,
        Company,
        CompanyError,
        QuestionTasks as _,
        Took,
    },
    look::OneLine,
    step::Seen,
    take::Taking,
    wanted::Wanted,
};

/// The rows a pull request is for, as far as the plan tells it.
#[derive(Clone, Debug)]
pub enum RowOfPr {
    /// These rows, which the task's log holds.
    Named(Vec<String>),
    /// This row, which the link took for the member who linked it, and the task after it.
    Taken(Box<Took>),
    /// This row, which the log holds and the link could not take for the member, and why.
    Untaken(String, Refusal),
    /// One of these, the open rows of the member who linked it.
    OneOf(Vec<String>),
    /// None: that member has no open row in the task.
    NoRow,
}

/// An open row of a task's plan, which [`Company::open_row`] found there.
#[derive(Clone, Debug)]
pub struct OpenRow {
    id: String,
    beside: Vec<String>,
    /// How the member builds the points of the owner that it names.
    points: Vec<AnsweredPoint>,
}

impl OpenRow {
    /// Its id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// This row, and `rows`, which the request is for too.
    #[must_use]
    pub fn beside(self, rows: &[String]) -> OpenRow {
        OpenRow {
            beside: rows.to_vec(),
            ..self
        }
    }
}

/// Who began a row that a link names.
#[derive(Clone, Debug)]
enum Begun {
    /// Its owners, before the link.
    Before,
    /// The link, for its member, and the task after it.
    Now(Box<Took>),
    /// Nobody: the take was refused, which stops no link.
    Refused(Refusal),
}

impl Begun {
    fn of(take: Result<Took, AskFirst>) -> Result<Begun, AskFirst> {
        match take {
            Ok(taken) => Ok(Begun::Now(Box::new(taken))),
            // Its first line says why; the others list the rows to take in its place.
            Err(AskFirst::Error(CompanyError::Refused(why))) => {
                let first = why.reason().lines().next().unwrap_or_default();
                Ok(Begun::Refused(Refusal::new(first.to_owned())))
            }
            Err(error) => Err(error),
        }
    }

    /// What the link says of the row `id`, one of `rows`, all that the request is for.
    fn row(self, id: String, rows: Vec<String>) -> RowOfPr {
        match self {
            Begun::Before => RowOfPr::Named(rows),
            Begun::Now(taken) => RowOfPr::Taken(taken),
            Begun::Refused(why) => RowOfPr::Untaken(id, why),
        }
    }
}

/// What the member reads after the link.
#[derive(Clone, Debug)]
pub struct RowLine<'l> {
    /// The task.
    pub task: &'l TaskId,
    /// The change.
    pub change: &'l ChangeName,
    /// Its row.
    pub row: &'l RowOfPr,
}

impl fmt::Display for RowLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let RowLine {
            task,
            change: pr,
            row,
        } = self;
        match row {
            RowOfPr::Named(rows) => match rows.as_slice() {
                [row] => writeln!(f, "{pr} is for row {row}."),
                rows => writeln!(f, "{pr} is for rows {}.", rows.join(", ")),
            },
            RowOfPr::Taken(taken) => {
                let (after, row) = (&taken.task, taken.row.id());
                writeln!(f, "{pr} is for row {row}, which is yours now.")?;
                let mut before = after
                    .rows_of(*pr, Of::Any)
                    .iter()
                    .map(String::as_str)
                    .filter(|one| *one != row)
                    .peekable();
                match before.peek() {
                    Some(_) => writeln!(
                        f,
                        "It is for {} too.",
                        before.collect::<Vec<_>>().join(", ")
                    ),
                    None => Ok(()),
                }
            }
            RowOfPr::Untaken(row, why) => {
                writeln!(f, "{pr} is for row {row}, which you have not taken: {why}")
            }
            RowOfPr::OneOf(rows) => {
                let named = match pr {
                    ChangeName::Number(_) => format!("co change open {task}"),
                    ChangeName::PullRequest(pr) => format!("co pr link {task} {pr}"),
                };
                writeln!(
                    f,
                    "You have several open rows in {task}: {}. Name the one it is for: `{named} --row <row>`.",
                    rows.join(", ")
                )
            }
            RowOfPr::NoRow => Ok(()),
        }
    }
}

/// A merged request that another repairs.
#[derive(Clone, Debug)]
pub struct Mended {
    /// Its link.
    pub pr: PullRequestRef,
    /// The rows it was for, ended ones too.
    pub rows: Vec<String>,
    /// The session of the member that linked it.
    pub author: String,
}

/// Rows of one task whose work goes into a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinedRows {
    /// The task's id.
    pub task: String,
    /// The rows' ids.
    pub rows: Vec<String>,
}

/// What a change goes into.
#[derive(Clone, Copy, Debug)]
pub enum JoinInto<'a> {
    /// An open request.
    Open {
        /// The member in whose clone the change stands, by name.
        at: Option<&'a str>,
    },
    /// A request that merged with the change in it.
    Merged,
}

impl Company<'_> {
    /// The open row `named` of `task_id`'s plan for a request this session links. Refused where the plan has no such row or
    /// another member took it, and to a session outside the task, before anything of the link is written.
    pub fn open_row(
        &self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<OpenRow, CompanyError> {
        let task = self.store.load(task_id.as_str())?;
        let plan = self.store.plan(task_id.as_str())?;
        let roster = self.staff()?;
        self.row_to_link((&task, &roster), &plan, named)
    }

    /// The same for each of `named`, which one request is for.
    pub fn open_rows(
        &self,
        task_id: &TaskId,
        named: &[String],
    ) -> Result<Vec<OpenRow>, CompanyError> {
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let task = self.store.load(task_id.as_str())?;
        let plan = self.store.plan(task_id.as_str())?;
        let roster = self.staff()?;
        let rows = named.iter().map(|one| {
            let row = self.row_to_link((&task, &roster), &plan, one)?;
            Ok(row.beside(named))
        });
        rows.collect()
    }

    /// The open rows of `task_id` that `pr` is for already and that this session may link it for. A join brings rows along,
    /// those of other members among them, which are left out.
    pub fn own_rows_of(
        &self,
        task_id: &TaskId,
        pr: &PullRequestRef,
    ) -> Result<Vec<String>, CompanyError> {
        let task = self.store.load(task_id.as_str())?;
        let plan = self.store.plan(task_id.as_str())?;
        let roster = self.staff()?;
        let mut own = Vec::new();
        for row in task.rows_of(pr, Of::Any) {
            match self.row_to_link((&task, &roster), &plan, row) {
                Ok(row) => own.push(row.id),
                Err(CompanyError::Refused(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(own)
    }

    /// The row `named` of `plan`, that of `task`, where this session may link a request to it.
    fn row_to_link(
        &self,
        (task, roster): (&Task, &Roster),
        plan: &Plan,
        named: &str,
    ) -> Result<OpenRow, CompanyError> {
        self.linkable_row((task, roster), plan, named)?;
        if self.member_of(task, roster).is_none() {
            let id = &task.id;
            return Err(Refusal::new(format!(
                "you are not in {id}; take the row first: `co take {id} {named}`."
            ))
            .into());
        }
        Ok(OpenRow {
            id: named.to_owned(),
            beside: Vec::new(),
            points: Vec::new(),
        })
    }

    /// `rows`, which a link names for the change `pr`, with the answers `given` to the points of the owner that those of them
    /// build which it takes for this session's member; in place of none, the member's only open row, where `pr` is for no
    /// row yet. Refused with each point that has no answer, before anything of the link is written.
    pub fn rows_answered(
        &self,
        task_id: &TaskId,
        pr: Option<&ChangeName>,
        mut rows: Vec<OpenRow>,
        given: &[AnsweredPoint],
    ) -> Result<Vec<OpenRow>, CompanyError> {
        for one in given {
            self.clean(&one.answer.to_string())?;
        }
        let store = self.store.as_ref();
        let (task, plan) = (store.load(task_id.as_str())?, store.plan(task_id.as_str())?);
        let roster = self.staff()?;
        if rows.is_empty() && pr.is_none_or(|pr| task.rows_of(pr, Of::Any).is_empty()) {
            let name = task.names.get(task.member_id(&self.session.id));
            let mut own = plan.open_rows();
            own.retain(|row| name.is_some_and(|name| row.owned_by(name)));
            if let [only] = &own[..] {
                rows.push(OpenRow {
                    id: only.id().to_owned(),
                    beside: Vec::new(),
                    points: Vec::new(),
                });
            }
        }
        // Only a standing member takes a row, and a design stays that of its row.
        let takes = roster.by_session(&self.session.id).is_some()
            && !pr.is_some_and(|pr| task.is_design(pr));
        let begun: Vec<Row> = rows
            .iter()
            .filter(|_| takes)
            .filter_map(|row| plan.open_row(&row.id))
            .filter(Row::begins_with_link)
            .collect();
        let points = match self.before_code(&Built::of(&task, begun.iter()))? {
            Some(asks) => asks.of_take(&task, &plan, begun.iter(), given)?,
            None => PointsTaken::unasked(given)?,
        };
        let answered = points.all()?;
        for row in &mut rows {
            let own = answered.iter().filter(|said| said.row == row.id);
            row.points = own.map(|said| said.answered.clone()).collect();
        }
        Ok(rows)
    }

    /// `pr`, a merged request of `task_id` for its rows, whose repair this session links: whoever wrote it, and whether its
    /// rows ended or not. Refused where the task links no such request of a row that merged.
    pub fn mended(
        &self,
        task_id: &TaskId,
        pr: &PullRequestRef,
    ) -> Result<Mended, CompanyError> {
        Ok(self.store.load(task_id.as_str())?.mended(pr)?)
    }

    /// Records that `pr`, linked by this session's member, mends `mended`, and is for its rows too: whether it is
    /// new. What is recorded already is written no second time.
    pub fn mends(
        &mut self,
        task_id: &TaskId,
        pr: &PullRequestRef,
        mended: &Mended,
    ) -> Result<bool, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let member = task.member_id(&self.session.id);
            if task.prs.get(pr).is_none_or(|by| by != member) {
                return Err(
                    Refusal::new(format!("{task_id} links no {pr} of yours.")).into()
                );
            }
            let held = task.rows_of(pr, Of::Any);
            let mut rows = mended
                .rows
                .iter()
                .filter(|row| !held.contains(row))
                .cloned();
            if let Some(row) = rows.next() {
                let named = PrRow {
                    url: pr.clone().into(),
                    row,
                    beside: held.iter().cloned().chain(rows).collect(),
                };
                self.append(write, task_id.as_str(), named.into(), None)?;
            }
            let new = !task
                .request(pr)
                .and_then(LinkedRequest::mends)
                .is_some_and(|mends| task.is_one(&mended.pr, mends));
            if new {
                let mend = PrMends {
                    url: pr.clone().into(),
                    mends: mended.pr.clone().into(),
                };
                self.append(write, task_id.as_str(), mend.into(), None)?;
            }
            Ok(new)
        })
    }

    /// Refused for a member who may not name the decision of `pr`, which `task` links: neither linked it nor leads work there.
    pub fn names_decision(
        &self,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        let member = task.member_id(&self.session.id);
        if task.prs.get(pr).is_none_or(|by| by != member) {
            self.member(task, &[TEAM_LEAD, MANAGER])?;
        }
        Ok(())
    }

    /// Whether this session's member may name the decision of `pr`, which `task_id` links.
    pub fn may_name_decision(
        &self,
        task_id: &TaskId,
        pr: &PullRequestRef,
    ) -> Result<bool, CompanyError> {
        let task = self.store.load(task_id.as_str())?;
        match self.names_decision(&task, pr) {
            Ok(()) => Ok(true),
            Err(CompanyError::Refused(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Records that `pr` is to merge by the owner's decision `id`, as whoever linked it, a team lead or a manager names it:
    /// whether that is new. Refused where the merge would refuse the decision ([`Company::yes_to`]).
    pub fn decides(
        &mut self,
        task_id: &TaskId,
        pr: &PullRequestRef,
        id: DecisionId,
    ) -> Result<bool, CompanyError> {
        let store = self.store;
        self.yes_to(id, pr, None)?;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            self.names_decision(&task, pr)?;
            let new = task.request(pr).and_then(LinkedRequest::decision) != Some(id);
            if new {
                let decided = PrDecided {
                    url: pr.clone().into(),
                    decision: id,
                };
                self.append(write, task_id.as_str(), decided.into(), None)?;
            }
            Ok(new)
        })
    }

    /// Has the owner decide on the merge of `pr`, for the reason `why`, or, without one, no longer has them: whether that is
    /// new. It holds at every later commit, whoever merges in the repository. A new reason, and the end of it, go into each
    /// task that holds one of `pr` too: one that closed since asks the owner as long as it holds there. Refused for
    /// anybody but a manager.
    pub fn hands_up(
        &mut self,
        pr: &PullRequestRef,
        why: Option<OneLine>,
    ) -> Result<bool, CompanyError> {
        let why = why.map(|OneLine(why)| why);
        if let Some(why) = &why {
            self.clean(why)?;
        }
        let store = self.store;
        store.write(|write| {
            let listing = write.tasks()?;
            let task = self.linking(&listing, pr)?;
            self.member(task, &[MANAGER])?;
            let changed: Vec<&Task> = listing
                .iter()
                .filter(|one| {
                    let handed = one.request(pr).and_then(LinkedRequest::handed);
                    let holds = one.id == task.id || handed.is_some();
                    holds && handed != why.as_deref()
                })
                .collect();
            for task in &changed {
                let handed = PrHandedUp {
                    url: pr.clone().into(),
                    why: why.clone(),
                };
                self.append(write, &task.id, handed.into(), None)?;
            }
            Ok(!changed.is_empty())
        })
    }

    /// The row `named` of `task`'s `plan`, open and taken by nobody else of `roster`.
    fn linkable_row(
        &self,
        (task, roster): (&Task, &Roster),
        plan: &Plan,
        named: &str,
    ) -> Result<Row, CompanyError> {
        let id = &task.id;
        let mut rows = plan.open_rows();
        let Some(at) = rows.iter().position(|row| row.id() == named) else {
            let ids: Vec<&str> = rows.iter().map(|row| row.id()).collect();
            let ids = ids.join(", ");
            return Err(Refusal::new(format!(
                "{id} has no open row {named}; its open rows: {ids}."
            ))
            .into());
        };
        let row = rows.swap_remove(at);
        if let Some(by) = row.taker() {
            let known = self
                .member_of(task, roster)
                .and_then(|member| task.names.get(member));
            if known.is_none_or(|name| name != by) {
                return Err(Refusal::new(format!(
                    "row {named} of {id} is {by}'s, who took it."
                ))
                .into());
            }
        }
        Ok(row)
    }

    /// Records that `into`, which stands as `state`, is for the rows of `joined` too, whose work stands on its branch now:
    /// those rows. A task that does not link it records that it joined it, and in the same write that it merged. What is
    /// recorded already is written no second time. Refused where no task links it.
    pub fn rows_go_along(
        &mut self,
        joined: &[JoinedRows],
        (into, state): (&PullRequestRef, PrState),
    ) -> Result<Vec<String>, CompanyError> {
        let store = self.store;
        store.write(|write| {
            // It may have settled between the look at GitHub and this write, and that event is over.
            let linking = write.tasks()?;
            if linking.task_of(&into.into()).is_none() {
                return Err(Refusal::new(format!("no task links {into}")).into());
            }
            let settled = linking.iter().find_map(|task| task.settled.get(into));
            let state = settled.map_or(state, |settled| settled.body.state);
            for JoinedRows { task: id, rows } in joined {
                let task = write.load(id)?;
                let mut all = task.rows_of(into, Of::Any).to_vec();
                let mut new: Vec<String> = rows
                    .iter()
                    .filter(|row| !all.contains(row))
                    .cloned()
                    .collect();
                let Some(row) = new.pop() else {
                    continue;
                };
                all.append(&mut new);
                if task.prs.contains_key(into) {
                    let named = PrRow {
                        url: into.clone().into(),
                        row,
                        beside: all,
                    };
                    self.append(write, id, named.into(), None)?;
                    continue;
                }
                all.push(row);
                let joined = PrJoined {
                    url: into.clone().into(),
                    rows: all,
                };
                let task = self.append(write, id, joined.into(), None)?;
                if state != PrState::Open {
                    self.advanced(write, id, &Seen::reported(&task, [(into, state)]))?;
                }
            }
            Ok(joined.iter().flat_map(|one| &one.rows).cloned().collect())
        })
    }

    /// Records that the commits of `own` stand on the branch of `into` now, in each open task that links `own`. What is
    /// recorded already is written no second time.
    pub fn goes_into(
        &mut self,
        own: &PullRequestRef,
        into: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            let linking = write.tasks()?;
            let own_tasks = linking.iter().filter(|task| {
                let went = task.went_into.get(own);
                task.open()
                    && task.prs.contains_key(own)
                    && went.is_none_or(|had| !task.is_one(into, had))
            });
            let ids: Vec<String> = own_tasks.map(|task| task.id.clone()).collect();
            for id in ids {
                let went = PrWentInto {
                    url: own.clone().into(),
                    into: into.clone().into(),
                };
                self.append(write, &id, went.into(), None)?;
            }
            Ok(())
        })
    }

    /// The rows that `pr` is for, by the task that names them; none where it names none.
    pub fn rows_of(&self, pr: &PullRequestRef) -> Result<Vec<JoinedRows>, CompanyError> {
        let listing = self.store.tasks()?;
        let named = listing.iter().rows_for(pr);
        Ok(named
            .filter(|(_, rows)| !rows.is_empty())
            .map(|(task, rows)| JoinedRows {
                task: task.id.clone(),
                rows: rows.to_vec(),
            })
            .collect())
    }

    /// Refused where the owner's stop holds the work that is to go into `into`, which would merge with it: one of the rows
    /// of `joined`, the merge of `own`, the request it had, or without one a change for no row.
    pub fn may_go_along(
        &self,
        own: Option<&PullRequestRef>,
        joined: &[JoinedRows],
        into: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        let staff = self.staff()?;
        let Some(hold) = &staff.hold else {
            return Ok(());
        };
        let mut rows = joined
            .iter()
            .flat_map(|one| one.rows.iter().map(move |row| (&one.task, row)));
        let held = match (rows.find(|(task, row)| hold.holds(task, row)), own) {
            (Some((task, row)), _) => format!("row {row} of {task} does not go"),
            (None, Some(own)) => {
                let listing = self.store.tasks()?;
                if staff.hold_of_merge(listing.iter(), own).is_none() {
                    return Ok(());
                }
                format!("{own} is for no row that goes on, so it does not go")
            }
            (None, None) if joined.is_empty() => {
                "this branch is for no open row of yours, so it does not go".to_owned()
            }
            (None, None) => return Ok(()),
        };
        Err(Refusal::new(format!("{held} into {into}, since all work is {hold}.")).into())
    }

    /// Refused where a finding that is mended now is open on `own`, or on what went into it: whoever reviews the
    /// request that it is to go into reads no finding of another, so none of them would judge it.
    pub fn may_leave_its_reviewers(
        &self,
        own: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        let listing = self.store.tasks()?;
        let mut open = listing.iter().flat_map(|task| task.faults_to_answer(own));
        let Some(first) = open.next() else {
            return Ok(());
        };
        Err(Refusal::new(format!(
            "nothing is joined: {own} has {} open finding(s) to be mended now, the first at {}. Whoever raised one \
             judges your mend there first.",
            open.count() + 1,
            first.tags.place
        ))
        .into())
    }

    /// The rows that a change of the caller without a request of its own is for, which is to go into `into`: `named`, or
    /// without one its only open row that works in that repository; none where it has none. A row of the task that links
    /// `into` comes before those of others. A team lead, and whoever goes on with `into`, may name the row of another member who
    /// took it, while `into` is open. A change that stands in the clone of another member is for none of the caller's by itself.
    /// Refused for a row that is not the caller's else, and where there are several or another's and none is named.
    pub fn rows_to_join(
        &self,
        into: &PullRequestRef,
        named: &[String],
        what: JoinInto<'_>,
    ) -> Result<Option<JoinedRows>, CompanyError> {
        let repo = &into.repo;
        let listing = self.store.tasks()?;
        let staff = self.staff()?;
        let is_own = |name: &str| {
            let mut own = listing
                .iter()
                .filter_map(|task| task.names.get(task.member_id(&self.session.id)));
            own.any(|own| own == name)
                || staff
                    .by_session(&self.session.id)
                    .is_some_and(|own| own.name == name)
        };
        let is_member = |name: &str| {
            let mut named = listing.iter().flat_map(|task| task.names.values());
            named.any(|named| named == name)
                || staff.harnesses().any(|(member, _)| member == name)
        };
        let (is_open, at) = match what {
            JoinInto::Open { at } => (true, at),
            JoinInto::Merged => (false, None),
        };
        if let Some(other) = at.filter(|at| named.is_empty() && !is_own(at)) {
            let mut theirs = Vec::new();
            for task in listing.iter().filter(|task| task.open()) {
                let mut rows = self.store.plan(&task.id)?.open_rows();
                rows.retain(|row| {
                    row.owned_by(other) && task.works_in(row).contains(repo)
                });
                theirs.extend(rows.iter().map(|row| row.id().to_owned()));
            }
            if !theirs.is_empty() {
                return Err(Refusal::new(format!(
                    "this folder is {other}'s: run it again with `--row` for each row that the branch is for, of {}",
                    theirs.join(", ")
                ))
                .into());
            }
            if is_member(other) {
                return Err(Refusal::new(format!(
                    "this folder is {other}'s, who has no open row in {repo}: run it again with `--row` for each row that \
                     the branch is for"
                ))
                .into());
            }
        }
        let goes_on = self
            .author_of(into)?
            .is_some_and(|(author, _)| author == self.session.id);
        let names_others = is_open && !named.is_empty();
        let mut mine: Vec<(&Task, Vec<Row>)> = Vec::new();
        for task in listing.iter().filter(|task| task.open()) {
            let mut own = self.own_rows(task)?;
            if names_others && (goes_on || self.leads(task, &staff)) {
                let taken = self.store.plan(&task.id)?.open_rows();
                let taken = taken.into_iter().filter(|row| {
                    row.taker().is_some() && own.iter().all(|had| had.id() != row.id())
                });
                let taken: Vec<Row> = taken.collect();
                own.extend(taken);
            }
            if !own.is_empty() {
                mine.push((task, own));
            }
        }
        mine.sort_by_key(|(task, _)| !task.prs.contains_key(into));
        let links = |task: &Task| task.prs.contains_key(into);
        let joined = |task: &Task, rows: Vec<String>| {
            Ok(Some(JoinedRows {
                task: task.id.clone(),
                rows,
            }))
        };
        if !named.is_empty() {
            let has =
                |rows: &[Row], name: &String| rows.iter().any(|row| row.id() == name);
            if let Some(other) = named
                .iter()
                .find(|name| !mine.iter().any(|(_, rows)| has(rows, name)))
            {
                return Err(
                    Refusal::new(format!("{other} is no open row of yours")).into()
                );
            }
            let with: Vec<&Task> = mine
                .iter()
                .filter(|(_, rows)| named.iter().all(|name| has(rows, name)))
                .map(|(task, _)| *task)
                .collect();
            return match with.as_slice() {
                [task] => joined(task, named.to_vec()),
                [task, ..] if links(task) => joined(task, named.to_vec()),
                [] => Err(Refusal::new(format!(
                    "{} are rows of several tasks: run it once for the rows of each",
                    named.join(", ")
                ))
                .into()),
                _ => Err(Refusal::new(format!(
                    "{} is open for you in each of {}: end one first",
                    named.join(", "),
                    with.iter()
                        .map(|task| task.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
                .into()),
            };
        }
        for (task, own) in &mut mine {
            own.retain(|row| task.works_in(row).contains(repo));
        }
        mine.retain(|(_, own)| !own.is_empty());
        if mine.first().is_some_and(|(task, _)| links(task)) {
            mine.truncate(1);
        }
        let rows: Vec<(&Task, &str)> = mine
            .iter()
            .flat_map(|(task, own)| own.iter().map(|row| (*task, row.id())))
            .collect();
        match rows.as_slice() {
            [] => Ok(None),
            [(task, row)] => joined(task, vec![(*row).to_owned()]),
            _ => Err(Refusal::new(format!(
                "several open rows of yours work in {repo}: run it again with `--row` for each it is for, of {}",
                rows.iter()
                    .map(|(_, row)| *row)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
            .into()),
        }
    }

    /// The open rows of `task` that are the caller's; none where it is no member of it.
    fn own_rows(&self, task: &Task) -> Result<Vec<Row>, CompanyError> {
        if task.member_of(&self.session).is_none() {
            return Ok(Vec::new());
        }
        let member = task.member_id(&self.session.id);
        let Some(name) = task.names.get(member) else {
            return Ok(Vec::new());
        };
        let mut own = self.store.plan(&task.id)?.open_rows();
        own.retain(|row| row.owned_by(name));
        Ok(own)
    }

    /// Records which row of `task_id`'s plan `pr`, a change linked or opened by this session's member, is for: `named`, with those
    /// beside it that the request was last for and in place of any other; or else the ones recorded before, or the member's
    /// only open row there. A standing member takes the row with it where nobody has begun it. What is recorded already is
    /// written no second time. Refused where the member's link does not stand, and where the owner's stop holds a row that
    /// the request would be for no more.
    pub fn row_of(
        &mut self,
        task_id: &TaskId,
        pr: &impl NamesChange,
        named: Option<OpenRow>,
    ) -> Result<RowOfPr, CompanyError> {
        let limits = self.build.limits_by(&self.config.routing)?;
        self.write_with_questions(|co, write, asked| {
            // A stop is written under the same lock, so none comes between this read and the link's record.
            let roster = co.staff()?;
            let task = write.load(task_id.as_str())?;
            let member = task.member_id(&co.session.id);
            if task.prs.get(pr).is_none_or(|by| by != member) {
                return Err(
                    Refusal::new(format!("{task_id} links no {pr} of yours.")).into()
                );
            }
            // A design stays that of its row, whoever writes it.
            let held = task.rows_of(pr, Of::Any);
            if task.is_design(pr) && !held.is_empty() {
                return Ok(RowOfPr::Named(held.to_vec()));
            }
            let plan = write.text(task_id.as_str(), TaskFile::Plan)?;
            let plan = Plan::from(plan.as_str());
            let (row, beside) = match &named {
                Some(OpenRow { id, beside, .. }) => (
                    co.linkable_row((&task, &roster), &plan, id)?,
                    beside.clone(),
                ),
                None => {
                    if !held.is_empty() {
                        return Ok(RowOfPr::Named(held.to_vec()));
                    }
                    let name = task.names.get(member).map_or("", String::as_str);
                    let mut own = plan.open_rows();
                    own.retain(|row| row.owned_by(name));
                    match <[Row; 1]>::try_from(own) {
                        Ok([row]) => (row, Vec::new()),
                        Err(own) if own.is_empty() => return Ok(RowOfPr::NoRow),
                        Err(own) => {
                            return Ok(RowOfPr::OneOf(
                                own.iter().map(|row| row.id().to_owned()).collect(),
                            ))
                        }
                    }
                }
            };
            // What another member's change that was joined into it is for stays, whatever its author names, and whoever links
            // it by now. Of one member's request that another links, the row goes: the link before may have been wrong.
            let last = task.request(pr).map_or(&[][..], LinkedRequest::last_rows);
            let open = plan.open_rows();
            let own = task.names.get(member).map_or("", String::as_str);
            let taker = |id: &String| {
                let row = open.iter().find(|row| row.id() == *id)?;
                row.taker()
            };
            let is_joint = !held.is_empty() || task.takers(pr, &plan).len() > 1;
            let mut beside = beside;
            let joined = last.iter().filter(|id| {
                is_joint && **id != row.id() && taker(id).is_some_and(|by| by != own)
            });
            let joined: Vec<String> =
                joined.filter(|id| !beside.contains(id)).cloned().collect();
            beside.extend(joined);
            let dropped = last
                .iter()
                .filter(|one| **one != row.id() && !beside.contains(one));
            roster.keeps_rows(&task, &pr.name(), dropped)?;
            let begins = row.begins_with_link();
            let row = row.id().to_owned();
            let points = named.as_ref().map_or(&[][..], |named| &named.points);
            let begun = match roster.by_session(&co.session.id).filter(|_| begins) {
                Some(member) => {
                    let listing = write.tasks()?;
                    let told =
                        asked.for_tasks(write.question_tasks(
                            &listing.tasks,
                            co.config.routing.asks_word,
                        )?)?;
                    let word = OrderWords::read(
                        co.config.routing.asks_word,
                        co.build,
                        write,
                        write.now(),
                    )?;
                    let waits =
                        Waits::of(&listing.tasks, |id| write.plan(id), &told, &word)?;
                    let taking = Taking {
                        member,
                        limits: &limits,
                        staff: co.sharing(&roster, write.now()),
                        wanted: &Wanted {
                            points: points.to_vec(),
                            ..Wanted::from(row.as_str())
                        },
                        waits: &waits,
                        board: None,
                        fresh: None,
                        asked,
                    };
                    Begun::of(co.take_in(write, task_id, &taking))?
                }
                None => Begun::Before,
            };
            let mut rows = held.to_vec();
            let named = |one: &String| *one == row || beside.contains(one);
            if !rows.contains(&row) || !rows.iter().all(named) {
                // Of a request that another member linked before, the rows named beside this one stay in the same write.
                rows = last.to_vec();
                rows.retain(|one| *one != row && beside.contains(one));
                let named = PrRow {
                    url: pr.name().into(),
                    row: row.clone(),
                    beside: rows.clone(),
                };
                co.append(write, task_id.as_str(), named.into(), None)?;
                rows.push(row.clone());
            }
            Ok(begun.row(row, rows))
        })
    }
}

/// Whether a link takes a row.
trait Begins {
    /// Whether nobody began the row, so that the link of a member takes it.
    fn begins_with_link(&self) -> bool;
}

impl Begins for Row {
    fn begins_with_link(&self) -> bool {
        match self.cell() {
            Some(OwnerCell::Free(_) | OwnerCell::Wish(_)) => true,
            Some(OwnerCell::Only(names)) => names.len() == 1,
            Some(OwnerCell::Took { .. }) | None => false,
        }
    }
}

/// A task's merged requests, as a repair of one asks for them.
trait Mendable {
    /// `pr`, which merged and is for a row.
    fn mended(&self, pr: &PullRequestRef) -> Result<Mended, Refusal>;
}

impl Mendable for Task {
    fn mended(&self, pr: &PullRequestRef) -> Result<Mended, Refusal> {
        let id = &self.id;
        let Some(author) = self.prs.get(pr) else {
            return Err(Refusal::new(format!(
                "{id} links no {pr}, so its repair is for no row there."
            )));
        };
        let merged =
            |settled: &Recorded<PrSettled>| settled.body.state == PrState::Merged;
        if !self.settled.get(pr).is_some_and(merged) {
            return Err(Refusal::new(format!(
                "{pr} is not merged: its author mends it on its own branch."
            )));
        }
        let rows = self.rows_of(pr, Of::Any).to_vec();
        if rows.is_empty() {
            return Err(Refusal::new(format!(
                "{pr} is for no row of {id}, so its repair is for none."
            )));
        }
        Ok(Mended {
            pr: pr.clone(),
            rows,
            author: author.clone(),
        })
    }
}
