//! What goes on now, as the daemon answers it from what it keeps: it asks GitHub nothing.

use std::{
    collections::BTreeSet,
    iter,
    sync::Arc,
};

use co_core::{
    PullRequestRef,
    Refusal,
};
use co_ledger::reminders::Reminders;
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::crew_now::CrewNow;
use co_store::{
    roster::{
        Absent,
        Directory,
        Roster,
        Session,
    },
    task::Task,
};
use co_watch::next::{
    Next,
    NextRoute,
    Nexts,
};

use super::states::States;
use crate::cmd::{
    pages::TellsOrders,
    staff::overview::{
        Overview,
        OverviewRoute,
        Part,
        RequestsRoute,
    },
};

/// Tells a member what goes on now.
pub struct Overviews<G> {
    /// Where the open requests stand.
    pub states: States,
    /// What waits on the member, with the tasks, the settings and the holds.
    pub nexts: Nexts,
    /// The order of the open rows.
    pub orders: TellsOrders<G>,
}

/// The open tasks whose texts the member may read, with the staff.
struct Around<'a> {
    /// The tasks, those that the member leads first.
    tasks: Vec<&'a Task>,
    roster: &'a Roster,
    /// Who is off or left.
    gone: Absent,
}

impl Around<'_> {
    /// The requests that are neither merged nor closed, each once, with its task.
    fn requests(&self) -> Vec<(&Task, &PullRequestRef)> {
        let mut seen = BTreeSet::new();
        let tasks = self.tasks.iter();
        let requests =
            tasks.flat_map(|task| task.unsettled_prs().map(move |pr| (*task, pr)));
        requests.filter(|(_, pr)| seen.insert(*pr)).collect()
    }

    /// Who works on which row and who is free; a row of a task that is not shown is named by its task alone.
    fn crew(&self, crew: CrewNow) -> Vec<String> {
        let shown: BTreeSet<&str> =
            self.tasks.iter().map(|task| task.id.as_str()).collect();
        let named = |what: &str, names: Vec<String>| {
            (!names.is_empty()).then(|| format!("{what}: {}", names.join(", ")))
        };
        let holders = crew.holders.into_iter().map(|mut holder| {
            for one in &mut holder.rows {
                if !shown.contains(one.task.as_str()) {
                    one.row = "a row".to_owned();
                    one.waits = None;
                }
            }
            holder.to_string()
        });
        let idle = [named("free", crew.free), named("at rest", crew.resting)];
        idle.into_iter().flatten().chain(holders).collect()
    }
}

impl<G: Send + Sync> Overviews<G> {
    /// Each open request with what it lacks, as far as that is told: those of the tasks that `member` leads which lack
    /// something first.
    fn requests(
        &self,
        around: &Around<'_>,
        member: &str,
    ) -> Result<Vec<String>, Refusal> {
        let set = self.states.looks.settings();
        let company = self.states.looks.company(&set);
        let told = self.states.standings.told();
        let requests = around.requests().into_iter();
        let lines = requests.map(|(task, pr)| {
            let author = task
                .developer(pr, &around.gone)
                .map(|author| format!(", {}", task.name_of(author, around.roster)))
                .unwrap_or_default();
            let (lacks, stands) = match self.states.told_state(&company, &told, pr) {
                Ok(Some((state, old))) => (state.lacks_some(), state.in_short(&old)),
                Ok(None) => (false, "not told yet".to_owned()),
                Err(why) => (false, format!("not read: {why}")),
            };
            let first = lacks && task.lead(&around.gone) == Some(member);
            (first, format!("{pr} ({}{author}): {stands}", task.id))
        });
        let (first, rest): (Vec<_>, Vec<_>) = lines.partition(|(first, _)| *first);
        Ok(first
            .into_iter()
            .chain(rest)
            .map(|(_, line)| line)
            .collect())
    }

    /// The holds that stand on the open requests.
    fn holds(
        &self,
        asking: &Asking,
        around: &Around<'_>,
    ) -> Result<Vec<String>, Refusal> {
        let requests = around.requests().into_iter();
        let requests = requests.map(|(_, pr)| pr.clone()).collect();
        let holds = self.nexts.holds.answer(asking, requests)?;
        Ok(holds.iter().map(ToString::to_string).collect())
    }

    /// What the member named `name` promised and has not ended, the first due first.
    fn promises(&self, name: &str) -> Result<Vec<String>, Refusal> {
        let reminders = Reminders::of(&*self.nexts.store)?;
        let promise = format!("Promise of {name} to ");
        let looks = reminders.looks().into_iter();
        let promises = looks.filter(|(reminder, _)| reminder.text.starts_with(&promise));
        Ok(promises
            .map(|(reminder, look)| {
                format!(
                    "{} due {}, {}: {}",
                    reminder.id, reminder.due, look.row, reminder.text
                )
            })
            .collect())
    }
}

impl<G: Send + Sync> Answer<RequestsRoute> for Arc<Overviews<G>> {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Part, Refusal> {
        let set = self.states.looks.settings();
        let company = self.states.looks.company(&set);
        let gone = self.nexts.store.roster()?.gone(&set.limits);
        let kept = self.nexts.staff.read(|index, _| index.shared())?;
        let told = self.states.standings.told();
        let member = asking.member.as_str();
        let open = kept.iter().filter(|task| task.open());
        let requests =
            open.flat_map(|task| task.unsettled_prs().map(move |pr| (task, pr)));
        let own = requests
            .filter(|(task, pr)| task.developer(*pr, &gone) == Some(member))
            .map(|(_, pr)| pr);
        let own: BTreeSet<&PullRequestRef> = own.collect();
        let lines = own.into_iter().map(|pr| {
            let stands = match self.states.told_state(&company, &told, pr) {
                Ok(Some((state, old))) => state.for_its_author(&old),
                Ok(None) => "not told yet".to_owned(),
                Err(why) => format!("not read: {why}"),
            };
            let next = self.states.movers.mover(pr);
            let next =
                next.map_or_else(String::new, |next| format!("waits for {next}; "));
            format!("{pr}: {next}{stands}")
        });
        Ok(Part::of(
            "Your open requests as they stand now, so ask for none of it; `co pr state <link>` has the rest of a line that ends with `…`",
            Some("pr state <link>"),
            Ok(lines.collect()),
        ))
    }
}

impl<G: Send + Sync> Answer<OverviewRoute> for Arc<Overviews<G>> {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Overview, Refusal> {
        let member = asking.member.as_str();
        let store = &self.nexts.store;
        let roster = store.roster()?;
        let kept = self.nexts.staff.read(|index, _| index.shared())?;
        let set = self.nexts.settings.now();
        let closed = set.build.closed_tasks()?;
        let gone = roster.gone(&set.limits);
        let directory = Directory::of(iter::empty(), &roster);
        let session = Session {
            id: member.to_owned(),
            claude: None,
        };
        let mut tasks: Vec<&Task> = kept
            .iter()
            .map(|task| &**task)
            .filter(|task| task.open() && directory.shows(task, &session, &closed))
            .collect();
        tasks.sort_by_key(|task| task.lead(&gone) != Some(member));
        let around = Around {
            tasks,
            roster: &roster,
            gone,
        };
        let looks = &self.states.looks;
        let set = looks.settings();
        let crew = looks.company(&set).crew_now(&roster, &around.gone);
        let crew = crew.map(|crew| around.crew(crew)).map_err(Refusal::from);
        let name = directory.label(member);
        let asks = Answer::<NextRoute>::answer(&self.nexts, asking, ());
        Ok(Overview {
            parts: vec![
                Part::of("Who works on what", Some("staff list"), crew),
                Part::of(
                    "Open requests and what each lacks",
                    Some("pr state <link>"),
                    self.requests(&around, member),
                ),
                Part::of("Held", Some("pr state <link>"), self.holds(asking, &around)),
                Part::of("Your promises", None, self.promises(name)),
                Part::of("Next rows", Some("order --all"), self.orders.next_rows()),
                Part::of(
                    "Asks that wait on you",
                    Some("next"),
                    asks.map(|next: Next| next.asked_of_it()),
                ),
            ],
        })
    }
}
