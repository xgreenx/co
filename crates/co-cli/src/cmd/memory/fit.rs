//! `memory fit`: the program of one look. What it knows of the company it reads on its standard input, and what it asks a model goes
//! to one without a tool.

use std::{
    collections::HashMap,
    io::{
        self,
        Read as _,
        Write,
    },
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Clock as _,
    Env,
    GitDir,
    Home,
    Refusal,
    Repo,
    RunError,
    System,
    SystemClock,
    company::places,
};
use co_memory::{
    described::{
        By,
        Measure,
        Passages,
    },
    finder::fit::{
        Answered,
        Cause,
        Helpers,
        Look,
        Lost,
        Mind,
        Question,
        Readable,
        Unanswered,
    },
};
use co_staff::agent::{
    AgentError,
    Cents,
    Job,
    Model,
    Spent,
};
use co_usage::Fault;

use crate::{
    Context,
    cmd::{
        daemon::described::Vectors,
        msg::Print,
    },
};

/// How long a model has to end once its time is over: less than what its way has left to tell the rest.
const GRACE: Duration = Duration::from_millis(500);

/// The models and the search of one look.
struct Beside {
    home: Home,
    env: Env,
    vectors: Vectors,
    /// The log of what the questions spent.
    jobs: PathBuf,
}

impl Beside {
    /// What failed by `cause` and cost nothing.
    fn failed(cause: Cause) -> Unanswered {
        Unanswered {
            lost: Lost::Failed(cause),
            dollars: 0.0,
        }
    }

    /// How a question is lost by `error`, whose own words may quote the conversation.
    fn lost(error: &AgentError) -> Lost {
        Lost::Failed(match error {
            AgentError::Run(RunError::Timeout { .. }) => return Lost::Late,
            AgentError::Empty
            | AgentError::Folder { .. }
            | AgentError::Private(_)
            | AgentError::Unwritten(_)
            | AgentError::Run(RunError::Spawn { .. }) => Cause::Start,
            AgentError::Run(_) | AgentError::Unanswered { .. } => Cause::Silent,
            AgentError::Failed { fault, .. } => match fault {
                Fault::SignIn => Cause::SignIn,
                Fault::Model => Cause::Model,
                Fault::Money => Cause::Money,
                Fault::Limit => Cause::Limit,
                Fault::Service => Cause::Service,
                Fault::Other => Cause::Error,
            },
        })
    }

    /// Has `co usage` count what a question `spent`. It is paid for, so its answer goes on where this fails.
    fn counts(&self, spent: &Spent) {
        if let Err(error) = spent.job(SystemClock.now()).add_to(&self.jobs) {
            tracing::warn!(%error, "co memory fit: `co usage` does not count a question");
        }
    }
}

impl Helpers for Beside {
    fn ask(&self, question: &Question) -> Result<Answered, Unanswered> {
        let (model, effort) = match &question.mind {
            Mind::Quick => (Model::Search, "low"),
            // One name for each look, and the program ends with it.
            Mind::Strong(name) => (Model::Named(name.clone().leak()), "medium"),
        };
        let most = Cents(question.mind.most());
        let job = Job::of_text(question.asks.clone(), model)
            .map_err(|_| Beside::failed(Cause::Start))?
            .unnamed_system(question.long.clone())
            .effort(effort)
            .within(question.within)
            .at_most(most);
        let job = match question.schema {
            Some(schema) => job.schema(schema),
            None => job.at_once(),
        };
        // It stays in this program's process group, with which the daemon ends it.
        let runner = System { grace: GRACE };
        let answer = job.answer(&runner, &self.home, &self.env);
        let spent = match &answer {
            Ok(answer) => Some(&answer.spent),
            Err(error) => error.spent(),
        };
        if let Some(spent) = spent {
            self.counts(spent);
        }
        let answer = answer.map_err(|error| Unanswered {
            lost: Beside::lost(&error),
            dollars: match &error {
                // It never told, so it may have cost all.
                AgentError::Unanswered { .. } => f64::from(most.0) / 100.0,
                error => f64::from(error.cents(most).0) / 100.0,
            },
        })?;
        Ok(Answered {
            dollars: answer.spent.tokens.usd,
            text: answer.text,
        })
    }

    fn nearest(
        &self,
        texts: &[Readable],
        lines: &[(Measure, String)],
        most: usize,
    ) -> Result<Vec<Vec<(usize, f32)>>, Unanswered> {
        let passages = Passages::beside(
            texts.iter().map(|one| (one.text.clone(), one.when.clone())),
        )
        .only(&[By::Situation, By::Moment]);
        let near = self.vectors.beside(passages).map_err(|error| {
            tracing::warn!(%error, "co memory fit: the search does not open");
            Beside::failed(Cause::Search)
        })?;
        let places: HashMap<&str, usize> = texts
            .iter()
            .enumerate()
            .map(|(place, one)| (one.text.id.as_str(), place))
            .collect();
        let found = lines.iter().map(|(measure, line)| {
            let candidates = near.by(*measure, line, most, |_| true);
            let candidates = candidates.map_err(|_| Beside::failed(Cause::Search))?;
            let places = candidates.iter().filter_map(|candidate| {
                let place = places.get(candidate.text.id.as_str())?;
                Some((*place, candidate.score))
            });
            Ok(places.collect())
        });
        found.collect()
    }

    fn repository(&self, path: &str) -> Option<Repo> {
        let path = match path.strip_prefix("~/") {
            Some(below) => self.home.path().join(below),
            None => PathBuf::from(path),
        };
        // A file that is gone, or not yet there, would be beside those of its folder.
        let there = path.ancestors().find(|path| path.exists())?;
        let meta = there.metadata().ok()?;
        if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
            return None;
        }
        GitDir::of(there)?.repository(places(), &self.home)
    }
}

impl Context<'_> {
    /// Prints what bears on the step that stands on standard input.
    pub(crate) fn fits(&mut self) -> Result<(), Refusal> {
        let mut given = Vec::new();
        io::stdin()
            .lock()
            .read_to_end(&mut given)
            .map_err(Refusal::of)?;
        let look: Look = serde_json::from_slice(&given).map_err(Refusal::of)?;
        let home = self.company.home()?.clone();
        let helpers = Beside {
            vectors: Vectors::of(self.company.build(), &home, &look.folder)?,
            jobs: look.jobs.clone(),
            env: self.company.env().clone(),
            home,
        };
        let fitting = look.fitting(Arc::new(helpers), &SystemClock);
        let fitting = serde_json::to_string(&fitting).map_err(Refusal::of)?;
        let out: &mut dyn Write = self.out;
        out.print(format_args!("{fitting}\n"))
    }
}
