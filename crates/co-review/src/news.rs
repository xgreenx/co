//! The news of the tasks a member runs that the owner has not been told, named to it as its turn ends.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use co_core::daemon::Route;
use co_core::{Body, Conclusion, DecisionId, MANAGER, NewsNamed, TaskId, WordId};
use co_ledger::decisions::Ledger;
use co_store::roster::Member;
use co_store::task::{Task, Tasks as _, Telling};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::company::{Company, CompanyError};

/// So long a piece of news stays news: what is older the owner reads on his page.
const FRESH: SignedDuration = SignedDuration::from_hours(24);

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
    /// The task in whose talk each of the owner's words stands: a decision he gave there he knows of.
    pub talk: &'a BTreeMap<WordId, TaskId>,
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
    /// The owner's decisions recorded for it.
    pub decisions: Vec<DecisionId>,
}

impl TaskNews {
    /// What `task` has new since the owner was last told of it, or `member` last heard of it, and since `from`.
    fn of(task: &Task, member: &str, from: Timestamp, ledger: &Ledger, talk: &BTreeMap<WordId, TaskId>) -> TaskNews {
        let told = task.events.iter().filter(|event| match &event.body {
            Body::Told(_) => true,
            Body::NewsNamed(named) => named.member == member,
            _ => false,
        });
        let since = told.map(|event| Timestamp::from(event.at)).fold(from, Timestamp::max);
        let mut news = TaskNews {
            task: task.id.clone(),
            title: task.title.clone(),
            ..TaskNews::default()
        };
        for event in task.events.iter().filter(|event| Timestamp::from(event.at) > since) {
            let (items, item) = match &event.body {
                Body::StepTaken(taken) => (&mut news.steps, &taken.step),
                Body::Finished(finished) if finished.dropped.is_none() => (&mut news.rows, &finished.row),
                Body::Deployed(deployed) if deployed.how == Conclusion::Success => (&mut news.live, &deployed.name),
                _ => continue,
            };
            // A step taken again, or a version deployed twice, is named once.
            if !items.contains(item) {
                items.push(item.clone());
            }
        }
        let own_talk = |word: WordId| talk.get(&word).is_some_and(|of| of.as_str() == task.id);
        let mut decisions: Vec<DecisionId> = ledger
            .newest()
            .into_iter()
            .filter(|decision| decision.task.as_deref() == Some(task.id.as_str()))
            .filter(|decision| Timestamp::from(decision.at) > since)
            .filter(|decision| !decision.word.as_ref().is_some_and(|word| own_talk(word.id)))
            .map(|decision| decision.id)
            .collect();
        decisions.sort();
        news.decisions = decisions;
        news
    }

    /// Whether it holds nothing.
    fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.rows.is_empty() && self.live.is_empty() && self.decisions.is_empty()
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
            decisions,
        } = self;
        let decisions: Vec<String> = decisions.iter().map(DecisionId::to_string).collect();
        let parts = [
            ("step", "steps", steps, "taken"),
            ("row", "rows", rows, "done"),
            ("", "", live, "live"),
            ("decision", "decisions", &decisions, "recorded"),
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
    /// the member has it. Only for a member the company names news to: a task's team lead, else its manager; none of a
    /// task kept back from every chat or one the page never shows.
    pub fn untold(&self, looking: &Looking<'_>) -> Result<Option<News>, CompanyError> {
        let Looking {
            member,
            hidden,
            talk,
            now,
        } = *looking;
        if !self.config.routing.news.serves(&member.name) {
            return Ok(None);
        }
        let roster = self.staff()?;
        let store = self.store.as_ref();
        let ledger = Ledger::of(store)?;
        let listing = store.tasks()?;
        let from = now.checked_sub(FRESH).unwrap_or(Timestamp::MIN);
        let runs = |task: &&Task| match task.lead(&roster.fired) {
            Some(lead) => lead == member.session,
            None => member.role == MANAGER,
        };
        let tasks: Vec<TaskNews> = listing
            .iter()
            .filter(|task| task.open())
            .filter(|task| task.telling != Some(Telling::KeptBack) && !hidden.contains(&task.id))
            .filter(runs)
            .map(|task| TaskNews::of(task, &member.session, from, &ledger, talk))
            .filter(|news| !news.is_empty())
            .collect();
        Ok((!tasks.is_empty()).then_some(News { tasks }))
    }

    /// Records that its member has `news`, so none of it is named to that member again.
    pub fn news_reached(&mut self, news: GivenNews) -> Result<(), CompanyError> {
        let GivenNews { member, tasks, .. } = news;
        let store = self.store;
        store.write(|write| {
            for task in &tasks {
                let named = NewsNamed { member: member.clone() };
                self.append(write, task, named.into(), None)?;
            }
            Ok::<_, CompanyError>(())
        })?;
        Ok(())
    }
}
