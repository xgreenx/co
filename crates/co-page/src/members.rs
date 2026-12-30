//! `page.members`: who is on the staff, and what each member does now.

mod stands;

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    At,
    Clock,
    MemberName,
    Presence,
    Refusal,
    StaffRoute,
    StaffRow,
    TaskId,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::{
    members::KeptStaff,
    traffic::{
        OpenAsk,
        Start,
        TrafficRoute,
    },
};
use co_shown::{
    Line,
    PageScreen,
    Screens,
};
use co_store::{
    Judged,
    Movers,
    action::{
        Act,
        ChatsRoute,
    },
    board::TellsCarried,
    raised::TellsQuestions,
    store::ReadStore,
    task::{
        Of,
        Tasks as _,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

pub use stands::{
    Stands,
    Unable,
    Wait,
    WaitsFor,
};

use crate::{
    members::stands::{
        Reasons,
        Told,
    },
    reader::{
        Links as _,
        Reader,
    },
    runs::{
        RunsRoute,
        TestRuns,
    },
};

/// `page.members`: the standing members, by role then name.
pub struct MembersRoute;

impl Route for MembersRoute {
    const NAME: &'static str = "page.members";
    type Ask = ();
    type Answer = Crew;
    const WRITES: bool = false;
}

/// The standing members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crew {
    /// They, by role then name.
    pub members: Vec<Member>,
}

/// A member now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Its name.
    pub name: MemberName,
    /// Its role; none where the page may not show the text.
    pub role: Option<Line>,
    /// What it does.
    pub state: Presence,
    /// Since when it works, is stuck or idles; none in any other state, and where its session does not say.
    pub since: Option<At>,
    /// Why it stands still; none while it works, and for one that is free.
    pub stands: Option<Stands>,
    /// What its chat holds; none where that is nothing, and where the page never shows it.
    pub holds: Option<Held>,
}

/// What the chat of a member holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// The action, in a few words.
    pub action: Line,
    /// The task it is part of.
    pub task: TaskId,
    /// The row that it works on; none for a review and for anything else that is no work on a row.
    pub row: Option<Line>,
    /// What it waits for; none where the move is the member's, and where the page never shows it.
    pub waits: Option<Line>,
}

/// Tells which members their plan keeps from work.
pub trait AtLimit: Send + Sync {
    /// Whether the last turn of `member`, which waits now, ended on its plan's usage limit.
    fn limited(&self, member: &StaffRow) -> bool;
}

/// The `page.members` route's handler, over the handlers of the staff list `S`, the test runs `R` and the messages `M`.
pub struct Crews<S, R, M> {
    /// Where the staff list comes from.
    pub staff: S,
    /// Where what each chat holds comes from.
    pub chats: Box<dyn Serves<Route = ChatsRoute, Error = Refusal>>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// Who stands at its plan's limit.
    pub limits: Arc<dyn AtLimit>,
    /// The tasks and the members.
    pub kept: Arc<KeptStaff>,
    /// The store, for the tasks' plans.
    pub store: Arc<ReadStore>,
    /// The questions asked in the tasks.
    pub questions: Arc<dyn TellsQuestions + Send + Sync>,
    /// Whose move each open request waits for.
    pub movers: Arc<dyn Movers>,
    /// Which verdicts of earlier commits count.
    pub carried: Box<TellsCarried>,
    /// Which tests go on or wait.
    pub runs: Arc<R>,
    /// Who waits for whose answer.
    pub messages: Arc<M>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl<S, R, M> Serves for Crews<S, R, M>
where
    S: Serves<Route = StaffRoute>,
    R: Serves<Route = RunsRoute>,
    M: Serves<Route = TrafficRoute>,
{
    type Route = MembersRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Crew, Refusal> {
        let screen = self.screens.screen()?;
        let list = self.staff.serve(()).map_err(Refusal::of)?;
        let holds = self.holds(&screen);
        let mut members: Vec<Member> = list
            .staff
            .iter()
            .filter_map(|row| {
                let member = Member::of(row, &screen, &*self.limits)?;
                Some(Member {
                    holds: holds.get(&row.session).cloned(),
                    ..member
                })
            })
            .collect();
        let mut rest = members
            .iter_mut()
            .filter(|member| member.rests())
            .peekable();
        if rest.peek().is_some() {
            let reasons = self.reasons()?;
            rest.for_each(|member| member.stands = reasons.of(&member.name));
        }
        Ok(Crew { members })
    }
}

impl<S, R, M> Crews<S, R, M>
where
    R: Serves<Route = RunsRoute>,
    M: Serves<Route = TrafficRoute>,
{
    /// Why each member may stand still. A source that does not read is left out, so a member with an open row waits all
    /// the same.
    fn reasons(&self) -> Result<Reasons, Refusal> {
        let reader = Reader::of(&self.kept, &*self.screens)?;
        // Each of these has a lock of its own, so they are read before the staff is taken again.
        let ids = self.kept.read(|index, _| index.ids())?;
        let questions = self.questions.of(&ids)?;
        let tests = self.runs.serve(()).unwrap_or_else(|error| {
            tracing::warn!(%error, "page.members: no member waits for a test run");
            TestRuns::none(self.clock.now())
        });
        let mut reasons = Reasons::default();
        let mut open = self.kept.read(|index, _| index.shared())?;
        open.retain(|task| task.open());
        // The files and whose move the requests wait for are read once the staff is free again.
        let carried = (self.carried)();
        let told = Told {
            questions: &questions,
            tests: &tests,
            judged: Judged {
                movers: &*self.movers,
                carried: (*carried).as_ref(),
                now: self.clock.now().into(),
            },
        };
        for task in &open {
            reasons.task(task, &told, &reader);
        }
        reasons.queued(&tests);
        reasons.asked(self.asks());
        for task in &open {
            match self.store.plan(task.id.as_str()) {
                Ok(plan) => reasons.rows(&plan),
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "page.members: a plan is not read")
                }
            }
        }
        Ok(reasons)
    }

    /// What each chat holds, by its member's session, less what the page never shows. Without an answer no member holds
    /// anything here.
    fn holds(&self, screen: &PageScreen) -> BTreeMap<String, Held> {
        let held = self.chats.serve(()).and_then(|chats| {
            // The staff is free again before the judge reads: only what it judges is taken out here.
            let of = self.kept.read(|index, _| {
                let of = chats.into_iter().filter_map(|(session, chat)| {
                    let id = chat.task.as_ref()?.as_str();
                    let task = index.tasks().find(|task| task.id == id)?;
                    let change = chat.action.act.change();
                    // A review names no row, though its request may be for a hidden one.
                    let rows =
                        change.map(|change| task.rows_of(change, Of::Any).join(" "));
                    let names = [
                        task.id.clone(),
                        task.title.clone(),
                        rows.unwrap_or_default(),
                    ];
                    let of = (names, task.repos());
                    Some((session, chat, of))
                });
                of.collect::<Vec<_>>()
            })?;
            let held = of
                .into_iter()
                .filter_map(|(session, chat, (names, repos))| {
                    let key = chat.action.to_string();
                    // Judged as one record: a hidden row is known by its task beside its name.
                    let waits = chat.waits.as_deref().unwrap_or_default();
                    let texts = names.iter().map(String::as_str);
                    if screen.names(texts.chain([key.as_str(), waits]), &repos) {
                        return None;
                    }
                    let line = |text: &str| Line::of(text, screen, &repos).ok();
                    let held = Held {
                        action: line(&chat.action.act.short())?,
                        task: chat.task?,
                        row: match &chat.action.act {
                            Act::Work(row) => line(&row.row),
                            _ => None,
                        },
                        waits: chat.waits.as_deref().and_then(line),
                    };
                    Some((session, held))
                });
            Ok(held.collect())
        });
        held.unwrap_or_else(|error| {
            tracing::warn!(%error, "page.members: what the chats hold is not told");
            BTreeMap::new()
        })
    }

    /// The open asks between members that the page shows.
    fn asks(&self) -> Vec<OpenAsk> {
        match self.messages.serve(Start::Since(self.clock.now().into())) {
            Ok(moves) => moves.asks,
            Err(error) => {
                tracing::warn!(%error, "page.members: no member waits for the answer to a message");
                Vec::new()
            }
        }
    }
}

impl Member {
    /// Whether it could work and does not.
    fn rests(&self) -> bool {
        self.stands.is_none() && matches!(self.state, Presence::Idle | Presence::Headless)
    }

    /// The member of `row`, which may stand at its plan's limit as `limits` tells; none for one whose name or role names
    /// what the page never shows.
    fn of(row: &StaffRow, screen: &PageScreen, limits: &dyn AtLimit) -> Option<Member> {
        if screen.names([row.name.as_str(), row.role.as_str()], &[]) {
            return None;
        }
        Some(Member {
            name: row.name.parse().ok()?,
            role: Line::of(&row.role, screen, &[]).ok(),
            state: row.state,
            since: row.since,
            stands: Unable::of(row, limits).map(|why| Stands::Unable { why }),
            holds: None,
        })
    }
}
