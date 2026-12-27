//! The news of the tasks a member runs that the owner has not been told, named to it as its turn ends.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    Body,
    Conclusion,
    MANAGER,
    NewsNamed,
    daemon::Route,
};
use co_store::{
    roster::Member,
    task::{
        Task,
        Tasks as _,
        Telling,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::company::{
    Company,
    CompanyError,
};

/// So long a piece of news stays news: what is older the owner reads on his page.
const FRESH: SignedDuration = SignedDuration::from_hours(24);
/// So long a member's news waits after the last it heard, so that it names many tasks in one turn's end; what went live
/// ends the wait.
const PAUSE: SignedDuration = SignedDuration::from_hours(3);

/// `news.untold`: the news of the tasks the caller runs, as the line it reads; none where there is none.
pub struct NewsRoute;

impl Route for NewsRoute {
    const NAME: &'static str = "news.untold";
    type Ask = ();
    type Answer = Option<GivenNews>;
}

/// News on its way to its member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenNews {
    /// The member's session.
    pub member: String,
    /// The tasks it names.
    pub tasks: Vec<String>,
    /// The line the member reads.
    pub line: String,
}

/// Whose news is looked for, and what the owner's page shows.
#[derive(Clone, Copy, Debug)]
pub struct Looking<'a> {
    /// The member.
    pub member: &'a Member,
    /// The tasks the page never shows: the owner hears of none of them.
    pub hidden: &'a BTreeSet<String>,
    /// Now.
    pub now: Timestamp,
}

/// What one task has new.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskNews {
    /// Its id.
    pub task: String,
    /// Its title.
    pub title: String,
    /// The flow steps it took.
    pub steps: Vec<String>,
    /// The rows of its plan that are done.
    pub rows: Vec<String>,
    /// What went live, in the owner's words.
    pub live: Vec<String>,
}

impl TaskNews {
    /// What `task` has new since the owner was last told of it, or `member` last heard of it, and since `from`.
    fn of(task: &Task, member: &str, from: Timestamp) -> TaskNews {
        let told = task
            .events
            .iter()
            .filter(|event| matches!(event.body, Body::Told(_)))
            .map(|event| Timestamp::from(event.at));
        let heard = task.heard(member);
        let since = told.chain(heard).fold(from, Timestamp::max);
        let mut news = TaskNews {
            task: task.id.clone(),
            title: task.title.clone(),
            ..TaskNews::default()
        };
        for event in task
            .events
            .iter()
            .filter(|event| Timestamp::from(event.at) > since)
        {
            let (items, item) = match &event.body {
                Body::StepTaken(taken) => (&mut news.steps, &taken.step),
                Body::Finished(finished) if finished.dropped.is_none() => {
                    (&mut news.rows, &finished.row)
                }
                Body::Deployed(deployed) if deployed.how == Conclusion::Success => {
                    (&mut news.live, &deployed.name)
                }
                _ => continue,
            };
            // A step taken again, or a version deployed twice, is named once.
            if !items.contains(item) {
                items.push(item.clone());
            }
        }
        news
    }

    /// Whether it holds nothing.
    fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.rows.is_empty() && self.live.is_empty()
    }
}

impl fmt::Display for TaskNews {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TaskNews {
            task,
            title,
            steps,
            rows,
            live,
        } = self;
        let parts = [
            ("step", "steps", steps, "taken"),
            ("row", "rows", rows, "done"),
            ("", "", live, "live"),
        ];
        let said: Vec<String> = parts
            .into_iter()
            .filter(|(.., items, _)| !items.is_empty())
            .map(|(one, many, items, what)| {
                let noun = if items.len() == 1 { one } else { many };
                let named = items.join(", ");
                match noun {
                    "" => format!("{named} {what}"),
                    noun => format!("{noun} {named} {what}"),
                }
            })
            .collect();
        write!(f, "- {task} {title}: {}", said.join("; "))
    }
}

/// What a member heard of a task.
trait Heard {
    /// When `member` last heard news of it.
    fn heard(&self, member: &str) -> Option<Timestamp>;
}

impl Heard for Task {
    fn heard(&self, member: &str) -> Option<Timestamp> {
        let heard = self
            .events
            .iter()
            .filter(|event| matches!(&event.body, Body::NewsNamed(named) if named.member == member));
        heard.map(|event| Timestamp::from(event.at)).max()
    }
}

/// The news of the tasks a member runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    /// Each task with news, in the order of the company's list.
    pub tasks: Vec<TaskNews>,
}

impl News {
    /// It for `member`.
    pub fn given(&self, member: &Member) -> GivenNews {
        GivenNews {
            member: member.session.clone(),
            tasks: self.tasks.iter().map(|news| news.task.clone()).collect(),
            line: self.to_string(),
        }
    }
}

impl fmt::Display for News {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("News of the tasks you run that the owner has not been told:")?;
        for news in &self.tasks {
            write!(f, "\n{news}")?;
        }
        f.write_str(
            "\nTell him in each task's chat what he needs of it: `co tell <task> --body-file -`. Each is named once.",
        )
    }
}

impl Company<'_> {
    /// The news of each open task that the member `looking` names runs, which [`Company::news_reached`] records once
    /// the member has it: at most once in [`PAUSE`], unless something went live. Only for a member the company names
    /// news to: a task's team lead, else its manager; none of a task kept back from every chat or one the page never
    /// shows.
    pub fn untold(&self, looking: &Looking<'_>) -> Result<Option<News>, CompanyError> {
        let Looking {
            member,
            hidden,
            now,
        } = *looking;
        if !self.config.routing.news.serves(&member.name, &member.role) {
            return Ok(None);
        }
        let roster = self.staff()?;
        let store = self.store.as_ref();
        let listing = store.tasks()?;
        let from = now.checked_sub(FRESH).unwrap_or(Timestamp::MIN);
        let runs = |task: &&Task| match task.lead(&roster.fired) {
            Some(lead) => lead == member.session,
            None => member.role == MANAGER,
        };
        let tasks: Vec<TaskNews> = listing
            .iter()
            .filter(|task| task.open())
            .filter(|task| {
                task.telling != Some(Telling::KeptBack) && !hidden.contains(&task.id)
            })
            .filter(runs)
            .map(|task| TaskNews::of(task, &member.session, from))
            .filter(|news| !news.is_empty())
            .collect();
        let last = listing
            .iter()
            .filter_map(|task| task.heard(&member.session))
            .max();
        let pausing = last.is_some_and(|last| now < last + PAUSE);
        let live = tasks.iter().any(|news| !news.live.is_empty());
        Ok((!tasks.is_empty() && (live || !pausing)).then_some(News { tasks }))
    }

    /// Records that its member has `news`, so none of it is named to that member again.
    pub fn news_reached(&mut self, news: GivenNews) -> Result<(), CompanyError> {
        let GivenNews { member, tasks, .. } = news;
        let store = self.store;
        store.write(|write| {
            for task in &tasks {
                let named = NewsNamed {
                    member: member.clone(),
                };
                self.append(write, task, named.into(), None)?;
            }
            Ok::<_, CompanyError>(())
        })?;
        Ok(())
    }
}
