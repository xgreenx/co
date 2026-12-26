//! The real docker with a member's words, in co's own place.

use std::{
    env,
    os::unix::process::CommandExt as _,
    process::{
        self,
        Command,
    },
    time::Duration,
};

use co_core::{
    CommandRunner as _,
    Done,
    Env,
    Refusal,
    System,
    daemon::ask,
};
use co_docker::{
    DockerRules,
    DockerWords,
    Ground,
    Holder,
    LookRoute,
    RunOptions,
    Starter,
};
use co_run::PastBuilds as _;
use co_store::{
    store::ReadStore,
    task::Tasks as _,
};

use super::LOOK;
use crate::{
    Company,
    cmd::{
        hook::repaired::ShellToml,
        roles::CHECKOUT,
    },
};

/// How long docker may take to print its help, which asks no machine: only a docker that hangs takes so long, however busy
/// the machine is.
const HELP: Duration = Duration::from_secs(60);

/// Docker's words, on their way to it.
pub(crate) struct Started<'c, 'e> {
    pub(crate) words: DockerWords,
    pub(crate) company: &'c Company<'e>,
}

impl Started<'_, '_> {
    /// Becomes docker, so its input, its output, its signals and its exit code are its own; returns only why it did not.
    pub(crate) fn go(self) -> Refusal {
        self.become_docker()
            .unwrap_or_else(|why| Refusal::new(format!("co docker: {why}")))
    }

    fn become_docker(self) -> Result<Refusal, Refusal> {
        let Env(env) = Env::current().without_builds();
        self.words.here().map_err(Refusal::of)?;
        let DockerWords(words) = match self.words.starts() {
            Some(_) => self.container(&Env(env.clone()))?,
            None => self.words,
        };
        // `bin/co` set the variable for this call alone.
        let error = Command::new("docker")
            .args(words)
            .env_clear()
            .envs(env)
            .env_remove(CHECKOUT)
            .exec();
        Ok(Refusal::new(format!("docker does not start: {error}")))
    }

    /// The words that start a container, with whose it is.
    fn container(&self, env: &Env) -> Result<DockerWords, Refusal> {
        let build = self.company.build();
        if let Some(rules) = DockerRules::of(build)? {
            let help = co_core::Command::new(
                ["docker", "run", "--help"].map(str::to_owned),
                HELP,
            )
            .env(env.clone());
            let help = System::default()
                .run(&help)
                .and_then(Done::checked)
                .map_err(Refusal::of)?;
            let folder = env::current_dir().map_err(|error| {
                Refusal::new(format!("the folder you are in: {error}"))
            })?;
            let ground = Ground {
                rules: &rules,
                home: self.company.home()?.path(),
                folder: &folder,
            };
            let options = RunOptions::of(&String::from_utf8_lossy(&help.stdout));
            self.words.mounts(&options, &ground).map_err(Refusal::of)?;
        }
        let labels = ShellToml::of(build)?.container;
        Ok(match self.starter()? {
            Some(starter) => self.words.clone().of_member(&starter, labels.as_ref()),
            None => self.words.clone(),
        })
    }

    /// Who starts it; none where no member does.
    fn starter(&self) -> Result<Option<Starter>, Refusal> {
        let store = self.company.reader()?;
        let member = match self.company.staff_member(store) {
            Some(member) => Some(member.name),
            None => self.company.manager(store)?,
        };
        let Some(member) = member else {
            return Ok(None);
        };
        let task = match self.held(&member) {
            Some(task) => Some(task),
            None => Taker(&member).task(store)?,
        };
        Ok(Some(Starter {
            task,
            member,
            start: format!(
                "{}-{}",
                self.company.now().strftime("%H%M%S"),
                process::id()
            ),
        }))
    }

    /// The task that `member` holds the machine for, the one held longest from now where it is several; none without a
    /// hold, or while the daemon does not say.
    fn held(&self, member: &str) -> Option<String> {
        let stands = ask::<LookRoute>(self.company.daemon().ok()?, &(), LOOK).ok()?;
        let holds = stands
            .holds
            .into_iter()
            .filter_map(|hold| match hold.holder {
                Holder::Member { name, task } if name.as_str() == member => {
                    Some((hold.until, task))
                }
                _ => None,
            });
        holds
            .max_by_key(|(until, _)| *until)
            .map(|(_, task)| task.to_string())
    }
}

/// A member, by the name its takes hold.
pub(crate) struct Taker<'m>(pub(crate) &'m str);

impl Taker<'_> {
    /// The open task of the row it took last and has not ended; none where it has none.
    pub(crate) fn task(&self, store: &ReadStore) -> Result<Option<String>, Refusal> {
        let unread = |error: &dyn std::error::Error| {
            Refusal::new(format!("whose test a container is: {error}"))
        };
        let tasks = store.tasks().map_err(|error| unread(&error))?;
        let mut last = None;
        for task in tasks.iter().filter(|task| task.open()) {
            if !task.row_takes.values().any(|take| take.name == self.0) {
                continue;
            }
            let rows = store
                .plan(&task.id)
                .map_err(|error| unread(&error))?
                .unfinished();
            let taken = rows.iter().filter_map(|row| row.taken_in(&task.row_takes));
            let at = taken
                .filter(|take| take.name == self.0)
                .map(|take| take.at)
                .max();
            last = last.max(at.map(|at| (at, task.id.clone())));
        }
        Ok(last.map(|(_, task)| task))
    }
}
