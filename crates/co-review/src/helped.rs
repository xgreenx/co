//! What a member did for a pull request of somebody else beside a review, such as a mend or a merge of main.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    At,
    PrHelped,
    PullRequestRef,
    Refusal,
};
use co_ledger::gripes::Minutes;
use co_store::{
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};

use jiff::{
    Timestamp,
    civil::Date,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    joined::Joined,
    last_row::count,
    look::OneLine,
};

/// The help that a member tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Help {
    /// The request.
    pub pr: PullRequestRef,
    /// What they did.
    pub what: OneLine,
    /// How long it took them.
    pub took: Minutes,
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// What members did for `pr` beside a review, as the task that links it has it.
    pub(crate) fn helps(
        &self,
        pr: &PullRequestRef,
    ) -> Result<Vec<PrHelped>, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let helps = listing.task_of(&pr.into()).into_iter();
        let helps = helps.flat_map(|task| task.helps_of(pr));
        Ok(helps.map(|help| help.body.clone()).collect())
    }
}

impl Company<'_> {
    /// Records `help` as this session's member's, for a request of somebody else that an open task links, and answers it
    /// as recorded. The same words of the same member for the request are recorded once.
    pub fn helped(&mut self, help: &Help) -> Result<PrHelped, CompanyError> {
        let Help {
            pr,
            what: OneLine(what),
            took: Minutes(minutes),
        } = help;
        self.clean(what)?;
        let staff = self.staff()?;
        let store = self.store;
        store.write(|write| {
            let listing = write.tasks()?;
            let links = |task: &&Task| task.open() && task.prs.contains_key(pr);
            let Some(task) = listing.task_of(&pr.into()).filter(links) else {
                let why = format!("no open task links {pr}, so nobody was helped with it.");
                return Err(Refusal::new(why).into());
            };
            let session = &self.session.id;
            let member = task.member_of(&self.session).unwrap_or(session);
            let name = match staff.by_session(session) {
                Some(helper) => Some(&helper.name),
                None => task.names.get(member),
            };
            let Some(name) = name else {
                let why = "only a member of the staff or of the request's task tells of a help.";
                return Err(Refusal::new(why).into());
            };
            if task.self_reviewer(pr) == Some(member) {
                let why = format!(
                    "{pr} is your own: a help is what you do for somebody else's request."
                );
                return Err(Refusal::new(why).into());
            }
            let helped = PrHelped {
                url: pr.clone(),
                name: name.clone(),
                what: what.clone(),
                minutes: *minutes,
            };
            let told = task.helps_of(pr).find(|told| {
                told.body.name == helped.name && told.body.what == helped.what
            });
            if let Some(told) = told {
                return Ok(told.body.clone());
            }
            let id = task.id.clone();
            self.append(write, &id, helped.clone().into(), None)?;
            Ok(helped)
        })
    }
}

/// How much the members helped each other on one day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HelpDay {
    /// The requests that somebody else than their author helped with or put a change into.
    pub requests: BTreeSet<PullRequestRef>,
    /// How long each finished branch waited that got a place or went into another request, the shortest first.
    pub waits: Vec<Minutes>,
}

/// How much the members helped each other, by day in UTC. Prints a line for each day that has something to tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HelpDays(pub BTreeMap<Date, HelpDay>);

impl HelpDays {
    /// From `since` on, by the logs of `tasks` and by the `waits` of finished branches, each with when it ended.
    pub fn of(
        tasks: &[Arc<Task>],
        waits: impl IntoIterator<Item = (At, Minutes)>,
        since: At,
    ) -> HelpDays {
        let mut days = BTreeMap::<_, HelpDay>::new();
        let day = |at: At| Timestamp::from(at).utc_day();
        for task in tasks {
            let told = task.helps.iter().map(|help| (&help.body.url, help.at));
            let helped = told.chain(Joined::from_others(task, tasks));
            for (pr, at) in helped.filter(|(_, at)| *at >= since) {
                days.entry(day(at)).or_default().requests.insert(pr.clone());
            }
        }
        for (at, waited) in waits.into_iter().filter(|(at, _)| *at >= since) {
            days.entry(day(at)).or_default().waits.push(waited);
        }
        for day in days.values_mut() {
            day.waits.sort_unstable();
        }
        HelpDays(days)
    }
}

impl fmt::Display for HelpDays {
    /// `2026-12-17: 2 requests helped by somebody else than their author; 3 finished branches got a place or were joined,
    /// after 12 min, the middle one, and 40 min at most`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (date, HelpDay { requests, waits }) in &self.0 {
            write!(
                f,
                "{date}: {} helped by somebody else than their author",
                count(requests.len(), "request")
            )?;
            if let (Some(middle), Some(most)) = (waits.get(waits.len() / 2), waits.last())
            {
                let branches = match waits.len() {
                    1 => "1 finished branch".to_owned(),
                    many => format!("{many} finished branches"),
                };
                write!(
                    f,
                    "; {branches} got a place or were joined, after {middle}, the middle one, and {most} at most"
                )?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}
