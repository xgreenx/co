//! `roles`: sync the pinned personality, compose the role agents, check them, print session and review briefs.

use std::cell::OnceCell;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use co_core::{Build, Refusal};
use co_github::{Gh, GitHub, PinState};
use co_ledger::lessons::Table;
use co_messages::queue::QueueCheck;
use co_roles::roles::{
    Catalog, Checkout, Compose, EXPORT, FOLDER, Lessons, Member, Members, Pass, Personality, PinStateError, PinStates,
    Pins, Reviewer, Roles, TaskPin, rules,
};
use co_store::task::{TaskFile, Tasks};
use jiff::civil::Date;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Company, Context};

/// The variable `bin/co` sets to the checkout it runs from, whose role files `co roles` serves.
pub(crate) const CHECKOUT: &str = "CO_CHECKOUT";
/// The variable naming the Claude Code session a brief's manager defaults to.
const HOST_SESSION: &str = "CLAUDE_CODE_HOST_SESSION_ID";

/// `roles`: role cards and their exports.
#[derive(Debug, Subcommand)]
pub enum RolesArgs {
    /// Sync the pinned personality, compose the role agents, check them, print session and review briefs.
    Roles {
        /// What it does.
        #[command(subcommand)]
        command: Action,
    },
}

/// What `roles` does.
#[derive(Debug, Subcommand)]
pub enum Action {
    /// SessionStart: sync, then check; tells the session only what changed or is wrong.
    Hook,
    /// Every other action, on the catalog of this checkout.
    #[command(flatten)]
    Catalog(CatalogAction),
}

/// What `roles` does with this checkout's catalog loaded.
#[derive(Debug, Subcommand)]
pub enum CatalogAction {
    /// Serve this checkout's personality and every task pin it keeps, with its prompts.
    Sync {
        /// Also keep this task pin: the company commit in the task's intake.
        #[arg(long)]
        pin: Option<String>,
        /// The task that keeps --pin.
        #[arg(long)]
        task: Option<String>,
    },
    /// Drop a finished task's pins, remove a session's work folder; refuses while the member holds another open task
    /// or the folder keeps unsaved work.
    #[command(group = clap::ArgGroup::new("what").required(true).multiple(true))]
    Release {
        /// Drop the pins this task or session kept in this checkout.
        #[arg(long, group = "what")]
        task: Option<String>,
        /// Remove the work folder of NAME with its worktrees.
        #[arg(long, value_name = "NAME", group = "what")]
        work: Option<String>,
    },
    /// Write .claude/agents/<role>.md from build/roles.toml and this checkout's pin.
    Gen,
    /// Fail when an export, a task's prompts, .claude/agents/ or the lessons are wrong.
    Check,
    /// How far the pin trails the personality repository's main, from GitHub.
    Outdated,
    /// Company lessons: a digest for the owner, a task's lessons to curate, or the check of `knowledge/roles/`.
    Lessons {
        /// Which lessons.
        #[command(flatten)]
        which: LessonsArgs,
        /// The owner's rule files (`*.jsonl`) the check compares lessons with.
        #[arg(long, value_name = "GLOB", requires = "check")]
        rules: Vec<String>,
    },
    /// Print a file of a personality commit, inside or outside the working set.
    Show {
        /// The file's path in the personality repository.
        path: String,
        /// The personality commit (default: this checkout's).
        #[arg(long)]
        personality: Option<String>,
    },
    /// Print the session brief for a role.
    Brief {
        /// The role's key.
        role: String,
        /// Task id: `T-` and its number.
        #[arg(long)]
        task: String,
        /// The session's name, also its clone folder.
        #[arg(long)]
        name: String,
        /// The member it reports to (default: the task's member in the position docs/org.md gives, else the manager).
        #[arg(long, value_name = "NAME")]
        reports: Option<String>,
        /// The PR, alert, repo or plan row the member works on.
        #[arg(long, default_value = "")]
        about: String,
        /// The session the brief starts.
        #[command(flatten)]
        session: SessionArgs,
    },
    /// Print the brief for one review of a ready PR.
    Review {
        /// The PR's full link.
        pr: String,
        /// The reviewing session's name.
        #[arg(long)]
        name: String,
        /// The role that reviews: reviewer (peer review), or a role whose position reviews in flow step 8.
        #[arg(long, default_value = "reviewer")]
        lens: String,
        /// The session the brief starts.
        #[command(flatten)]
        session: SessionArgs,
    },
}

/// Which lessons `roles lessons` prints.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct LessonsArgs {
    /// Lessons added and retired since this date, by role.
    #[arg(long, value_name = "YYYY-MM-DD")]
    since: Option<Date>,
    /// Each lesson of a task with its nearest lessons and the owner's rules.
    #[arg(long, value_name = "ID")]
    task: Option<String>,
    /// Check `knowledge/roles/` alone, against `--rules`: the export's rules are not read.
    #[arg(long)]
    check: bool,
}

/// The session a brief starts.
#[derive(Debug, Args)]
pub struct SessionArgs {
    /// The manager's session id (default: this session's).
    #[arg(long)]
    manager: Option<String>,
    /// Agent runs the member may spend.
    #[arg(long, default_value_t = 10)]
    runs: u32,
    /// The task's pin: the company commit in its intake.
    #[arg(long)]
    pin: String,
}

impl Command for RolesArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let RolesArgs::Roles { command } = self;
        let root = ctx.company.checkout();
        let merged = Merged {
            company: &ctx.company,
            gh: OnceCell::new(),
        };
        let command = match command {
            Action::Hook => {
                let printed = Roles::hook(&root, &|root, commit| merged.pin_state(root, commit), None);
                ctx.out.print(printed)?;
                return Ok(ExitCode::SUCCESS);
            }
            Action::Catalog(command) => command,
        };
        let catalog = Catalog::load(&Build::at(root.join("build"))).map_err(Run::refuse)?;
        let personality = Personality::new(&root, catalog.pin.clone(), None);
        let run = Run {
            company: &ctx.company,
            checked: &checked,
            merged: &merged,
            root: &root,
            catalog: &catalog,
            personality: &personality,
        };
        run.action(command, &mut *ctx.out)
    }
}

/// GitHub's answer on whether a task pin is merged, its client built on the first question: a serve with nothing new
/// asks none, and starts no git.
struct Merged<'r, 'c> {
    company: &'r Company<'c>,
    gh: OnceCell<Gh>,
}

impl Merged<'_, '_> {
    fn pin_state(&self, root: &Path, commit: &str) -> Result<PinState, PinStateError> {
        let gh = match self.gh.get() {
            Some(gh) => gh,
            None => {
                let gh = self.company.github().map_err(PinStateError::NoClient)?;
                self.gh.get_or_init(|| gh)
            }
        };
        Ok(gh.pin_state(root, commit)?)
    }
}

/// One `roles` call: its checkout, the catalog there and its personality.
struct Run<'r, 'c> {
    company: &'r Company<'c>,
    checked: &'r Checked<RolesArgs>,
    merged: &'r Merged<'r, 'c>,
    root: &'r PathBuf,
    catalog: &'r Catalog,
    personality: &'r Personality,
}

impl Run<'_, '_> {
    fn refuse(e: impl fmt::Display) -> Refusal {
        Refusal::new(format!("roles: {e}"))
    }

    fn roles<'g>(&'g self, pin_state: PinStates<'g>) -> Roles<'g> {
        Roles {
            root: self.root,
            personality: self.personality,
            pin_state,
        }
    }

    fn pins<'g>(&'g self, pin_state: PinStates<'g>) -> Pins<'g> {
        Pins {
            root: self.root,
            pin_state,
        }
    }

    fn members(&self) -> Result<Members<'_>, Refusal> {
        Ok(Members {
            store: self.company.store(self.checked)?,
            catalog: self.catalog,
        })
    }

    /// Drops the keep lines no open task or standing member names, `keeping` aside, and says how many went.
    fn drop_stale(&self, keeping: &str, out: &mut dyn Write) -> Result<(), Refusal> {
        let names = self.members()?.alive().map_err(Run::refuse)?;
        let checkout = Checkout(self.root.clone());
        let dropped = checkout
            .retain(|task| task == keeping || names.contains(task))
            .map_err(Run::refuse)?;
        if !dropped.is_empty() {
            out.print(format_args!(
                "dropped {} keep lines no open task or standing member names\n",
                dropped.len()
            ))?;
        }
        Ok(())
    }

    fn compose(&self) -> Compose<'_> {
        Compose {
            root: self.root,
            catalog: self.catalog,
        }
    }

    fn action(&self, action: CatalogAction, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        match action {
            CatalogAction::Sync { pin, task: task_id } => self.sync(pin, task_id, out),
            CatalogAction::Release { task, work } => {
                let folder = self.company.home()?.work();
                let removed = self
                    .members()?
                    .release(self.root, task.as_deref(), work.as_deref(), &folder)
                    .map_err(Run::refuse)?;
                if let Some(removed) = removed {
                    out.print(format_args!("removed {}\n", removed.display()))?;
                }
                if let Some(task) = &task {
                    self.drop_stale(task, out)?;
                    let states = |root: &Path, commit: &str| self.merged.pin_state(root, commit);
                    self.roles(&states).serve(Pass::New).map_err(Run::refuse)?;
                }
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Gen => {
                self.personality.sync().map_err(Run::refuse)?;
                for path in self.compose().write(self.personality).map_err(Run::refuse)? {
                    out.print(format_args!("wrote {path}\n"))?;
                }
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Check => {
                let states = |root: &Path, commit: &str| self.merged.pin_state(root, commit);
                let approvals = &self.company.config()?.approvals;
                let problems = self
                    .roles(&states)
                    .check(self.catalog, approvals)
                    .map_err(Run::refuse)?;
                if problems.is_empty() {
                    out.print(format_args!(
                        "exports, task prompts, {} agents and the lessons match their pins\n",
                        self.catalog.roles.len()
                    ))?;
                    return Ok(ExitCode::SUCCESS);
                }
                let lines: String = problems.iter().map(|line| format!("{line}\n")).collect();
                out.print(format_args!(
                    "{lines}Fix: co roles sync; if .claude/agents/ differs, co roles gen and commit it.\n"
                ))?;
                Ok(ExitCode::FAILURE)
            }
            CatalogAction::Show { path, personality } => {
                let other = personality.map(|commit| self.personality.at(&commit));
                let at = other.as_ref().unwrap_or(self.personality);
                at.sync().map_err(Run::refuse)?;
                out.print(at.read(&path).map_err(Run::refuse)?)?;
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Outdated => self.outdated(out),
            CatalogAction::Lessons {
                which: LessonsArgs { check: true, .. },
                rules: globs,
            } => {
                let owners = rules(&globs).map_err(Run::refuse)?;
                let approvals = &self.company.config()?.approvals;
                let problems = Lessons(self.root)
                    .check(self.catalog, approvals, &owners)
                    .map_err(Run::refuse)?;
                if problems.is_empty() {
                    out.print(format_args!("{FOLDER}/: no problems\n"))?;
                    return Ok(ExitCode::SUCCESS);
                }
                out.print(problems.iter().map(|line| format!("{line}\n")).collect::<String>())?;
                Ok(ExitCode::FAILURE)
            }
            CatalogAction::Lessons {
                which: LessonsArgs { since: Some(since), .. },
                ..
            } => {
                let digest = Lessons(self.root).digest(&since.to_string());
                out.print(digest.map_err(Run::refuse)?)?;
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Lessons {
                which: LessonsArgs { task, .. },
                ..
            } => {
                let id = task.unwrap_or_default();
                let text = self
                    .company
                    .store(self.checked)?
                    .text(&id, TaskFile::Lessons)
                    .map_err(Run::refuse)?;
                let states = |root: &Path, commit: &str| self.merged.pin_state(root, commit);
                let owners = self.roles(&states).owner_rules().map_err(Run::refuse)?;
                let rows = Table::from(text.as_str());
                let lessons = Lessons(self.root);
                out.print(
                    lessons
                        .candidates(self.catalog, rows.lessons(), &owners)
                        .map_err(Run::refuse)?,
                )?;
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Brief {
                role,
                task: task_id,
                name,
                reports,
                about,
                session,
            } => {
                let role = self.catalog.role(&role).map_err(Run::refuse)?;
                let members = self.members()?;
                let task = members.store.load(&task_id).map_err(Run::refuse)?;
                let states = |root: &Path, commit: &str| self.merged.pin_state(root, commit);
                let pin = self.pins(&states).of(&session.pin, Some(&task)).map_err(Run::refuse)?;
                pin.require(&[&role.key]).map_err(Run::refuse)?;
                let manager = self.manager(session.manager)?;
                let reports = members
                    .superior(role, &task, &name, reports.as_deref())
                    .map_err(Run::refuse)?
                    .unwrap_or_else(|| manager.clone());
                let member = Member {
                    task: &task_id,
                    name: &name,
                    manager: &manager,
                    reports: &reports,
                    runs: session.runs,
                    about: &about,
                    pin: &pin.commit,
                };
                out.print(self.compose().brief(role, &member).map_err(Run::refuse)?)?;
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Review {
                pr,
                name,
                lens,
                session,
            } => {
                let role = self.catalog.reviewer(&lens).map_err(Run::refuse)?;
                let listing = self.company.store(self.checked)?.tasks().map_err(Run::refuse)?;
                let states = |root: &Path, commit: &str| self.merged.pin_state(root, commit);
                let pin = self
                    .pins(&states)
                    .of(&session.pin, listing.task_of(&pr))
                    .map_err(Run::refuse)?;
                pin.require(&[&role.key, "reviewer"]).map_err(Run::refuse)?;
                let manager = self.manager(session.manager)?;
                let personality = pin.personality().map_err(Run::refuse)?;
                let reviewer = Reviewer {
                    pr: &pr,
                    name: &name,
                    manager: &manager,
                    runs: session.runs,
                    pin: &pin.commit,
                    personality: &personality,
                };
                out.print(self.compose().review(role, &reviewer).map_err(Run::refuse)?)?;
                Ok(ExitCode::SUCCESS)
            }
        }
    }

    /// Keeps `pin` for `task_id` when given, then serves what is new; with no pin, compares every export and prompts
    /// folder with its commit and replaces what differs. A pin the task already keeps and serves reads no store and
    /// starts no git; a new one drops the keep lines no open task or standing member names. Exits 1 on a problem.
    fn sync(&self, pin: Option<String>, task_id: Option<String>, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        let states = |root: &Path, commit: &str| self.merged.pin_state(root, commit);
        let pass = match pin {
            Some(_) => Pass::New,
            None => Pass::Verify,
        };
        if let Some(pin) = pin {
            let Some(task_id) = task_id else {
                return Err(Run::refuse("--pin needs --task, the task that keeps it"));
            };
            let keeps = Checkout(self.root.clone())
                .keeps_only(&pin, &task_id)
                .map_err(Run::refuse)?;
            if !keeps || TaskPin::new(self.root, &pin).served().is_none() {
                let task = self.members()?.task(&task_id).map_err(Run::refuse)?;
                self.pins(&states)
                    .keep(&pin, &task_id, task.as_ref())
                    .map_err(Run::refuse)?;
                self.drop_stale(&task_id, out)?;
            }
        }
        let served = self.roles(&states).serve(pass).map_err(Run::refuse)?;
        let mut lines: Vec<String> = served.changed.iter().chain(&served.problems).cloned().collect();
        let kept = Checkout(self.root.clone()).kept().map_err(Run::refuse)?;
        lines.extend(kept.keys().map(|commit| {
            let pin = TaskPin::new(self.root, commit);
            format!(
                "{EXPORT}/{commit}.agents/ holds the prompts of task pin {}",
                pin.short()
            )
        }));
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        out.print(text)?;
        Ok(match served.problems.is_empty() {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }

    /// How far the pin trails the personality's main, and which loaded files the commits since change.
    fn outdated(&self, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        let (ahead, files) = self.personality.behind().map_err(Run::refuse)?;
        let short = self.catalog.pin.short();
        if ahead == 0 {
            out.print(format_args!("pin {short} is {}'s main\n", self.personality.pin.repo))?;
            return Ok(ExitCode::SUCCESS);
        }
        let loaded = self.compose().loaded();
        let mut changed: Vec<&String> = files.iter().filter(|f| loaded.contains(*f)).collect();
        changed.sort();
        let of_them = match changed.is_empty() {
            true => String::new(),
            false => {
                let names: Vec<&str> = changed.iter().map(|f| f.as_str()).collect();
                format!(", of them loaded at start: {}", names.join(", "))
            }
        };
        out.print(format_args!(
            "main is {ahead} commits ahead of the pin {short}; {} files changed{of_them}.\nA bump applies to new \
             tasks; open ones keep their pin: build/roles.md.\n",
            files.len()
        ))?;
        Ok(ExitCode::SUCCESS)
    }

    /// The manager's session: `--manager`, else this Claude Code session's.
    fn manager(&self, given: Option<String>) -> Result<String, Refusal> {
        given
            .or_else(|| self.company.var(HOST_SESSION).map(|s| s.to_string_lossy().into_owned()))
            .ok_or_else(|| Run::refuse("no manager session id: pass --manager local_…"))
    }
}

impl Company<'_> {
    /// The company checkout whose `bin/co` started this call, which `CO_CHECKOUT` names; else the one this binary
    /// was built from.
    pub(crate) fn checkout(&self) -> PathBuf {
        match self.var(CHECKOUT) {
            Some(root) => PathBuf::from(root),
            None => self.build().path().join(".."),
        }
    }
}
