//! The question about the design of a request, as the daemon asks it.

use std::{
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_callers::Files;
use co_core::{
    ChangeName,
    Clock as _,
    Env,
    Home,
    PullRequestRef,
    Refusal,
    Sha,
    ShapeAsked,
    System,
    SystemClock,
    TaskId,
};
use co_github::{
    Copies,
    Gh,
    GitHub as _,
};
use co_review::{
    company::{
        Company,
        CompanyError,
    },
    shape::{
        Asks,
        Looked,
        ShapeToml,
        ToldInCall,
    },
};
use co_store::{
    settings::Settings,
    store::Store,
    task::Tasks as _,
};
use co_usage::Jobs;
use co_watch::{
    calls::{
        Design,
        KnowsDesigns,
        WaitsForDesign,
    },
    designasks::{
        AsksDesigns,
        Came,
        Unwritten,
    },
};

use crate::cmd::company::shape::{
    FreshArchitect,
    LookTurns,
};

/// What the tasks say of the questions about the design of the requests.
pub struct ToldDesigns {
    /// The tasks.
    pub store: Arc<Store>,
    /// The settings that stand.
    pub settings: Settings,
    /// Whether this daemon asks them: a copy's never does, and no seat of it waits for an answer.
    pub asks: bool,
}

impl ToldDesigns {
    fn read(
        &self,
        task: &str,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<Design, CompanyError> {
        let task = self.store.shared(task)?;
        if let Some(told) = ToldInCall::of(&task, pr, head) {
            return Ok(Design::Told(told.to_string()));
        }
        let set = self.settings.now();
        let company = Company::watcher(&set.config, &set.build, &*self.store);
        let asks = self.asks && company.asks_about(&task, pr)? == Asks::Daemon;
        Ok(match asks {
            true => Design::Waits,
            false => Design::Unasked,
        })
    }
}

impl KnowsDesigns for ToldDesigns {
    fn design(&self, task: &str, pr: &PullRequestRef, head: &Sha) -> Design {
        self.read(task, pr, head).unwrap_or_else(|error| {
            tracing::warn!(%error, %pr, "co daemon: what was asked about a design did not read: its architect is called without it");
            Design::Unasked
        })
    }
}

/// Asks an architect with an empty memory, which reads the files of a request in a folder of their own.
pub struct FreshAsks {
    /// The tasks.
    pub store: Arc<Store>,
    /// The settings that stand.
    pub settings: Settings,
    /// Tells where a request stands.
    pub github: Arc<Gh>,
    /// Hold its files.
    pub copies: Arc<Copies>,
    /// Where what each session's jobs spent is counted.
    pub jobs: Jobs,
    /// Keep a member from asking about a request meanwhile.
    pub turns: LookTurns,
    /// The company's checkout.
    pub main: PathBuf,
    /// Whose claude it is.
    pub home: Home,
    /// The environment that claude is started from.
    pub env: Env,
}

impl FreshAsks {
    /// The answer about the code of `of` as GitHub shows it now, or why none came; none of both where the task holds one about
    /// that commit. `at` gets the commit as soon as it is known.
    fn asked(
        &self,
        of: &WaitsForDesign,
        at: &mut Option<Sha>,
    ) -> Result<Option<ShapeAsked>, Refusal> {
        let WaitsForDesign { pr, task, author } = of;
        let set = self.settings.now();
        let company = Company::watcher(&set.config, &set.build, &*self.store);
        let settings = ShapeToml::of(&set.build)
            .map_err(Refusal::of)?
            .ok_or_else(|| Refusal::new("no settings say what is asked"))?;
        let loaded = self.store.shared(task).map_err(Refusal::of)?;
        let row = company
            .row_to_ask(&loaded, pr)?
            .ok_or_else(|| Refusal::new("no row says in plain words what it gives"))?;
        let pull = self
            .github
            .pull_request(Some(&pr.to_string()), Some(&pr.repo), &self.main)
            .map_err(Refusal::of)?;
        let head = pull.head_sha;
        *at = Some(head.clone());
        let id: TaskId = task.parse().map_err(Refusal::of)?;
        if company.looked_at(&id, &row, (pr, &head))?.is_some() {
            return Ok(None);
        }
        let base = pull
            .base_sha
            .ok_or_else(|| Refusal::new("GitHub tells no base commit"))?;
        let folder = tempfile::tempdir()
            .map_err(|error| Refusal::new(format!("no folder for its files: {error}")))?;
        let lay = |git: &Path| {
            let files = Files {
                clone: git,
                commit: &head,
                runner: &System::default(),
            };
            files.lay_to_read(folder.path())
        };
        let (laid, files) = self
            .copies
            .reading(&pr.repo, (&base, &head), |git, _, compare| {
                (lay(git), compare.files.clone())
            })
            .map_err(Refusal::of)?;
        laid?;
        if files.is_empty() {
            return Err(Refusal::new("it changes nothing beside its base"));
        }
        let looked = Looked::Code {
            pr,
            head: &head,
            files: &files,
        };
        let posed = company.pose(&settings, &id, &row, looked)?;
        let ended = FreshArchitect {
            main: &self.main,
            home: &self.home,
            env: &self.env,
            settings: &settings,
        }
        .asked(posed.text, folder.path())?;
        if let Some(spent) = &ended.spent {
            // The answer is paid for: it is told and kept all the same.
            if let Err(error) = self.jobs.add(author, &spent.job(SystemClock.now())) {
                tracing::warn!(%error, %pr, "co daemon: `co usage` does not count a question about a design");
            }
        }
        Ok(Some(ShapeAsked {
            row: posed.row,
            pr: Some(ChangeName::from(pr.clone()).into()),
            head: Some(head.clone()),
            seconds: ended.seconds,
            answer: ended.answer,
            failed: ended.failed,
        }))
    }

    /// The row of `of` that a question is about; its first one where none says what it gives.
    fn row(&self, of: &WaitsForDesign) -> Result<String, CompanyError> {
        let set = self.settings.now();
        let company = Company::watcher(&set.config, &set.build, &*self.store);
        let task = self.store.shared(&of.task)?;
        Ok(company.row_to_ask(&task, &of.pr)?.unwrap_or_default())
    }
}

impl AsksDesigns for FreshAsks {
    fn ask(&self, of: &WaitsForDesign) -> Came {
        let mut head = None;
        let waits = || {
            tracing::info!(pr = %of.pr, "co daemon: a member's question about it runs, its answer is waited for");
            Ok(())
        };
        let came = self.turns.take(&of.pr, waits).and_then(|turn| {
            let asked = self.asked(of, &mut head)?;
            Ok(asked.map_or(Came::Stood, |asked| {
                Came::Asked(Unwritten {
                    asked,
                    turn: Some(turn),
                })
            }))
        });
        came.unwrap_or_else(|error| {
            tracing::warn!(%error, pr = %of.pr, "co daemon: the question about a design was not asked");
            let asked = ShapeAsked {
                head,
                ..self.unanswered(of, &error.to_string())
            };
            Came::Asked(Unwritten { asked, turn: None })
        })
    }

    fn unanswered(&self, of: &WaitsForDesign, why: &str) -> ShapeAsked {
        ShapeAsked {
            row: self.row(of).unwrap_or_default(),
            pr: Some(ChangeName::from(of.pr.clone()).into()),
            head: None,
            seconds: 0,
            answer: None,
            failed: Some(why.to_owned()),
        }
    }

    fn note(&self, of: &WaitsForDesign, asked: &ShapeAsked) -> Result<(), Refusal> {
        let set = self.settings.now();
        let mut company = Company::watcher(&set.config, &set.build, &*self.store);
        let id: TaskId = of.task.parse().map_err(Refusal::of)?;
        let asked = company.without_credentials(asked.clone());
        Ok(company.note_shape(&id, asked)?)
    }
}
