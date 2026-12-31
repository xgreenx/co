//! Why a member that does not work stands still, by what is kept already: its rows, requests and questions, its test
//! runs and its messages.

use std::{
    cmp::Ordering,
    collections::{
        HashMap,
        HashSet,
    },
};

use co_core::{
    At,
    MemberName,
    Presence,
    PullRequestRef,
    StaffRow,
    TaskId,
    company::OWNER_WORD,
};
use co_github::AsTold;
use co_messages::traffic::{
    self,
    OpenAsk,
};
use co_shown::Line;
use co_store::{
    Judged,
    OwnerCell,
    Plan,
    raised::{
        self,
        TaskQuestions,
    },
    task::{
        Of,
        Task,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    link::PrLink,
    members::AtLimit,
    reader::{
        Links as _,
        Reader,
    },
    runs::TestRuns,
    tasks::Next,
};

/// Why a member stands still.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Stands {
    /// It waits for somebody or something.
    Waits(Wait),
    /// It cannot work.
    Unable {
        /// Why.
        why: Unable,
    },
}

/// What a member waits for. All of it is none or empty where nothing kept tells what for, and where the page never
/// shows it: the two read the same.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// What for.
    #[serde(rename = "for")]
    pub what: Option<WaitsFor>,
    /// The task it is part of.
    pub task: Option<TaskId>,
    /// The row of the task's plan, by its id.
    pub row: Option<Line>,
    /// The members whose move it is; empty for a run, a merge, and where nobody known is named.
    pub whom: Vec<MemberName>,
    /// Since when.
    pub since: Option<At>,
}

/// What a member waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitsFor {
    /// The end of a test run, here or on GitHub.
    Run,
    /// The answer to a question, a blocker or a message.
    Answer,
    /// The review of a request.
    Review,
    /// The merge of a request.
    Merge,
}

/// Why a member cannot work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unable {
    /// Its limits let nothing start it.
    Off,
    /// Its plan's usage limit ended its last turn.
    Limit,
    /// A question in its window waits for a person.
    Question,
    /// Nothing runs it.
    Down,
}

impl Unable {
    /// Why the member of `row` cannot work; none for one that could.
    pub(crate) fn of(row: &StaffRow, limits: &dyn AtLimit) -> Option<Unable> {
        match row.state {
            Presence::Working => None,
            Presence::Idle | Presence::Headless => {
                limits.limited(row).then_some(Unable::Limit)
            }
            Presence::Stuck => Some(Unable::Question),
            Presence::Down => Some(Unable::Down),
            Presence::Off => Some(Unable::Off),
        }
    }
}

/// The oldest wait of a member that the page shows, and whether it has one that the page does not.
#[derive(Default)]
struct Oldest {
    shown: Option<Wait>,
    hidden: bool,
}

impl Oldest {
    /// Takes `wait`, or none for one that the page never shows.
    fn take(&mut self, wait: Option<Wait>) {
        let Some(wait) = wait else {
            self.hidden = true;
            return;
        };
        if self
            .shown
            .as_ref()
            .is_none_or(|held| wait.before(held) == Ordering::Less)
        {
            self.shown = Some(wait);
        }
    }
}

impl Wait {
    /// Which of two is the older one, and which comes first where both began at once.
    fn before(&self, other: &Wait) -> Ordering {
        (self.since, self.what).cmp(&(other.since, other.what))
    }
}

/// Why each member may stand still, by its name.
#[derive(Default)]
pub(crate) struct Reasons {
    /// The members with an open row.
    busy: HashSet<MemberName>,
    /// The test runs that go on or wait for their turn.
    runs: HashMap<MemberName, Oldest>,
    /// All else, which holds a member with an open row alone.
    others: HashMap<MemberName, Oldest>,
}

/// What is told of the open tasks beside their logs.
pub(crate) struct Told<'t> {
    /// Their questions.
    pub(crate) questions: &'t TaskQuestions,
    /// Which checks go on or wait.
    pub(crate) tests: &'t TestRuns,
    /// Whose move each open request waits for.
    pub(crate) judged: Judged<'t>,
}

impl Reasons {
    /// Why the member `name`, which does not work now and could, does not; none for one that is free.
    pub(crate) fn of(&self, name: &MemberName) -> Option<Stands> {
        let busy = self.busy.contains(name);
        let others = self.others.get(name).filter(|_| busy);
        let held = || self.runs.get(name).into_iter().chain(others);
        let shown = held().filter_map(|oldest| oldest.shown.as_ref());
        let oldest = shown.min_by(|one, other| one.before(other)).cloned();
        let unnamed = || (busy || held().any(|oldest| oldest.hidden)).then(Wait::default);
        oldest.or_else(unnamed).map(Stands::Waits)
    }

    /// Counts the open runs of `tests` in this machine's queue.
    pub(crate) fn queued(&mut self, tests: &TestRuns) {
        for run in tests
            .here
            .iter()
            .flatten()
            .filter(|run| run.ended.is_none())
        {
            let Some(owner) = &run.owner else { continue };
            // Nobody waits for the end of a hold or of a hint.
            if run
                .what
                .as_ref()
                .is_some_and(|what| what.holds || what.hint)
            {
                continue;
            }
            let wait = run.what.as_ref().map(|what| Wait {
                what: Some(WaitsFor::Run),
                task: what.task.clone(),
                since: Some(run.added),
                ..Wait::default()
            });
            self.runs.entry(owner.clone()).or_default().take(wait);
        }
    }

    /// Counts the open asks of members to others.
    pub(crate) fn asked(&mut self, asks: Vec<OpenAsk>) {
        for ask in asks
            .into_iter()
            .filter(|ask| ask.state != traffic::Waits::Old)
        {
            self.others.entry(ask.from).or_default().take(Some(Wait {
                what: Some(WaitsFor::Answer),
                task: ask.task,
                row: None,
                whom: vec![ask.to],
                since: Some(ask.since),
            }));
        }
    }

    /// Counts the rows that `plan`, an open task's, says are taken and have something left to do.
    pub(crate) fn rows(&mut self, plan: &Plan) {
        let rows = plan.open_rows();
        let taken = rows.iter().filter_map(|row| match row.cell() {
            Some(OwnerCell::Took { by, .. }) => by.parse().ok(),
            _ => None,
        });
        self.busy.extend(taken);
    }

    /// Counts the open requests of `task` and its open blockers and questions, as `told` has them.
    pub(crate) fn task(&mut self, task: &Task, told: &Told<'_>, reader: &Reader) {
        let Told {
            questions,
            tests,
            judged,
        } = *told;
        let mut carry = AsTold(judged.carried.as_ref());
        let mut turns = task.turns(&mut carry).by(judged.carried);
        for (pr, by) in task.unsettled_pr_links() {
            let Some(name) = reader.member(by) else {
                continue
            };
            let rows = task.rows_of(pr, Of::Any);
            let shown = |what, since, whom| {
                let link = pr.to_string();
                let mut texts = vec![link.as_str()];
                texts.extend(rows.iter().map(String::as_str));
                // A request for several rows waits at its first one.
                let row = rows.first().map(String::as_str);
                reader.wait(task, row, &texts, Wait::of(what, since, whom))
            };
            if let Some(since) = tests.checking(pr) {
                let wait = shown(WaitsFor::Run, since, Vec::new());
                self.runs.entry(name).or_default().take(wait);
                continue;
            }
            let Ok(turn) = turns.turn(pr);
            let Some(turn) = turn else { continue };
            let mover = judged.movers.of(pr, &turn, judged.now);
            let wait = match Next::of(mover.as_ref()) {
                Next::Reviewers => {
                    // Where nobody is there to review, the turn names the author.
                    let whom = turn
                        .notify
                        .iter()
                        .filter(|_| {
                            turn.mover(judged.now).is_some_and(|one| one.reviews())
                        })
                        .filter_map(|session| reader.member(session));
                    shown(
                        WaitsFor::Review,
                        turn.since,
                        whom.filter(|whom| *whom != name).collect(),
                    )
                }
                Next::Merge => shown(WaitsFor::Merge, turn.since, Vec::new()),
                Next::Author => continue,
            };
            self.others.entry(name).or_default().take(wait);
        }
        for raised in questions.raised(task) {
            let raised::Stands::Open {
                asker,
                what,
                beside,
            } = &raised.stands
            else {
                continue;
            };
            let Some(name) = reader.member(asker) else {
                continue
            };
            let id = raised.id.to_string();
            let mut texts = vec![id.as_str(), what, &raised.to];
            texts.extend(beside.iter().map(String::as_str));
            let whom = reader.answers(task, &raised.to, &name);
            let wait = reader.wait(
                task,
                None,
                &texts,
                Wait::of(WaitsFor::Answer, raised.since, whom),
            );
            self.others.entry(name).or_default().take(wait);
        }
    }
}

impl Wait {
    fn of(what: WaitsFor, since: At, whom: Vec<MemberName>) -> Wait {
        Wait {
            what: Some(what),
            whom,
            since: Some(since),
            ..Wait::default()
        }
    }
}

impl TestRuns {
    /// Since when checks of `pr` that its base branch requires go on or wait; none where none does.
    fn checking(&self, pr: &PullRequestRef) -> Option<At> {
        let pr = PrLink::from(pr.clone());
        let request = self
            .requests
            .iter()
            .find(|request| request.tested.pr == pr)?;
        let open = request
            .tested
            .checks
            .iter()
            .filter(|check| check.ended.is_none());
        let since = open.map(|check| check.since.unwrap_or(request.read)).min();
        since.filter(|_| !request.tested.through)
    }
}

impl Reader {
    /// `wait` with its task and `row`; none where one of them, a name or one of `texts` is what the page never shows.
    fn wait(
        &self,
        task: &Task,
        row: Option<&str>,
        texts: &[&str],
        wait: Wait,
    ) -> Option<Wait> {
        let repos = task.repos();
        let own = [task.id.as_str(), &task.title].into_iter().chain(row);
        let names = wait.whom.iter().map(MemberName::as_str);
        if self
            .screen
            .names(own.chain(names).chain(texts.iter().copied()), &repos)
        {
            return None;
        }
        Some(Wait {
            task: task.id.parse().ok(),
            row: row.and_then(|row| self.line(row, &repos)),
            ..wait
        })
    }

    /// The members that answer what `asker` raised in `task` for `to`: those with that role there, else on the staff;
    /// none for the owner.
    fn answers(&self, task: &Task, to: &str, asker: &MemberName) -> Vec<MemberName> {
        if to == OWNER_WORD {
            return Vec::new();
        }
        let here = task.members.iter().filter(|(_, role)| *role == to);
        let mut sessions: Vec<&str> = here
            .map(|(member, _)| member.as_str())
            .filter(|member| self.directory.staff.contains_key(*member))
            .collect();
        if sessions.is_empty() {
            sessions = self.directory.holders(to);
        }
        let named = sessions
            .into_iter()
            .filter_map(|session| self.member(session));
        named.filter(|name| name != asker).collect()
    }
}
