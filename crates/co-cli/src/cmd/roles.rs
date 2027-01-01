//! `roles`: sync the pinned personality, compose the role agents, check them, print session and review briefs.

use std::{
    cell::OnceCell,
    env,
    fmt,
    fs,
    io::{
        self,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Build,
    GitDir,
    HOST_SESSION,
    Headed as _,
    MANAGER,
    MemberName,
    PullRequestRef,
    Refusal,
    Sha,
    System,
    TaskId,
};
use co_github::{
    Git,
    GitReads,
    PinState,
};
use co_messages::queue::QueueCheck;
use co_review::company::Pin;
use co_roles::roles::{
    Catalog,
    Checkout,
    Compose,
    EXPORT,
    Folders,
    Member,
    Members,
    Pass,
    Personality,
    PinStateError,
    PinStates,
    Pins,
    Reviewer,
    Roles,
    Served,
    TaskPin,
};
use co_store::{
    called::called,
    roster::Roster,
    task::Tasks,
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    NO,
    cmd::msg::Print,
    main_head::MainHead,
};

/// The variable `bin/co` sets to the checkout it runs from, whose role files `co roles` serves.
pub(crate) const CHECKOUT: &str = "CO_CHECKOUT";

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
        #[arg(long, requires = "task")]
        pin: Option<Pin>,
        /// The task that keeps --pin.
        #[arg(long)]
        task: Option<String>,
    },
    /// Serve your own role card at main's head and print its path.
    Card {
        /// Print the card in place of its path, without the head that describes it for a listing: the same text for
        /// every member of the role.
        #[arg(long)]
        text: bool,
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
        work: Option<MemberName>,
    },
    /// Write .claude/agents/<role>.md from build/roles.toml and its pin, in the company checkout you stand in.
    Gen,
    /// Fail when an export, a task's prompts or .claude/agents/ are wrong in the company checkout you stand in.
    Check,
    /// Print a file of a personality commit, inside or outside the working set.
    Show {
        /// The file's path in the personality repository.
        path: String,
        /// The personality commit (default: this checkout's).
        #[arg(long)]
        personality: Option<Sha>,
    },
    /// Print the session brief for a role.
    Brief {
        /// The role's key.
        role: String,
        /// Task id: `T-` and its number.
        #[arg(long)]
        task: TaskId,
        /// The session's name, also its clone folder.
        #[arg(long)]
        name: String,
        /// The member it reports to (default: the task's member in the position docs/org.md gives, else the manager).
        #[arg(long, value_name = "NAME")]
        reports: Option<String>,
        /// The PR, alert, repo or plan row the member works on.
        #[arg(long)]
        about: Option<String>,
        /// The session the brief starts.
        #[command(flatten)]
        session: SessionArgs,
    },
    /// Print the brief for one review of a ready PR.
    Review {
        /// The PR's full link.
        pr: PullRequestRef,
        /// The reviewing session's name.
        #[arg(long)]
        name: String,
        /// The role that reviews: reviewer (peer review; the developer where the company has none), or a role whose
        /// position reviews in flow step 8.
        #[arg(long)]
        lens: Option<String>,
        /// The session the brief starts.
        #[command(flatten)]
        session: SessionArgs,
    },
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
    pin: Pin,
}

/// The checkout an action works on, where the caller stands in another one than its `bin/co`.
enum Reads {
    /// The one the caller stands in.
    Own,
    /// That of its `bin/co`, which it names on standard error: its output is read or handed on as a whole.
    Named,
    /// That of its `bin/co`.
    Started,
}

impl CatalogAction {
    fn reads(&self) -> Reads {
        match self {
            CatalogAction::Gen | CatalogAction::Check => Reads::Own,
            CatalogAction::Show { .. }
            | CatalogAction::Brief { .. }
            | CatalogAction::Review { .. } => Reads::Named,
            CatalogAction::Sync { .. }
            | CatalogAction::Card { .. }
            | CatalogAction::Release { .. } => Reads::Started,
        }
    }
}

impl Command for RolesArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let RolesArgs::Roles { command } = self;
        let root = ctx.company.checkout();
        let merged = Merged {
            company: &ctx.company,
            git: OnceCell::new(),
        };
        let command = match command {
            Action::Hook => {
                let printed = Roles::hook(
                    &root,
                    &|root, commit| merged.pin_state(root, commit),
                    None,
                );
                ctx.out.print(printed)?;
                return Ok(ExitCode::SUCCESS);
            }
            Action::Catalog(command) => command,
        };
        let own = || {
            env::current_dir()
                .map(|folder| ctx.company.checkout_at(&folder))
                .map_err(|e| Run::refuse(format_args!("no working folder: {e}")))
        };
        let root = match command.reads() {
            Reads::Own => {
                let root = own()?;
                ctx.out
                    .print(format_args!("company checkout: {}\n", root.display()))?;
                root
            }
            Reads::Named => {
                let own = own()?;
                if own.canonicalize().ok() != root.canonicalize().ok() {
                    let (read, own) = (root.display(), own.display());
                    let told = format!(
                        "co roles: this reads {read}; for {own}, where you stand, run {own}/bin/co"
                    );
                    writeln!(io::stderr(), "{told}").ok();
                }
                root
            }
            Reads::Started => root,
        };
        let catalog =
            Catalog::load(&Build::at(root.join("build"))).map_err(Run::refuse)?;
        let personality =
            Personality::new(&root, catalog.texts.clone(), None).map_err(Run::refuse)?;
        let run = Run {
            company: &ctx.company,
            merged: &merged,
            root: &root,
            catalog: &catalog,
            personality: &personality,
        };
        run.action(command, &mut *ctx.out)
    }
}

/// The checkout's answer on whether a task pin is merged, its reader built on the first
/// question: a serve with nothing new
/// asks none, and starts no git.
struct Merged<'r, 'c> {
    company: &'r Company<'c>,
    git: OnceCell<Git>,
}

impl Merged<'_, '_> {
    fn pin_state(&self, root: &Path, commit: &Sha) -> Result<PinState, PinStateError> {
        let git = match self.git.get() {
            Some(git) => git,
            None => {
                let git = self.company.git().map_err(PinStateError::NoClient)?;
                self.git.get_or_init(|| git)
            }
        };
        Ok(git.pin_state(root, commit)?)
    }
}

/// One `roles` call: its checkout, the catalog there and its personality.
struct Run<'r, 'c> {
    company: &'r Company<'c>,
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
            store: self.company.reader()?,
            catalog: self.catalog,
            called: self
                .merged
                .company
                .build()
                .role_names()
                .map_err(Run::refuse)?,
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

    fn action(
        &self,
        action: CatalogAction,
        out: &mut dyn Write,
    ) -> Result<ExitCode, Refusal> {
        match action {
            CatalogAction::Sync { pin, task: task_id } => self.sync(pin, task_id, out),
            CatalogAction::Card { text } => self.card(text, out),
            CatalogAction::Release { task, work } => {
                let folders = Folders {
                    work: self.company.home()?.work(),
                    runner: &System::default(),
                };
                let removed = self
                    .members()?
                    .release(self.root, task.as_deref(), work.as_ref(), &folders)
                    .map_err(Run::refuse)?;
                if let Some(removed) = removed {
                    out.print(format_args!("removed {}\n", removed.display()))?;
                }
                if let Some(task) = &task {
                    self.drop_stale(task, out)?;
                    let states =
                        |root: &Path, commit: &Sha| self.merged.pin_state(root, commit);
                    self.roles(&states).serve(Pass::New).map_err(Run::refuse)?;
                }
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Gen => {
                self.personality.sync().map_err(Run::refuse)?;
                for path in self
                    .compose()
                    .write(self.personality)
                    .map_err(Run::refuse)?
                {
                    out.print(format_args!("wrote {path}\n"))?;
                }
                Ok(ExitCode::SUCCESS)
            }
            CatalogAction::Check => {
                let states =
                    |root: &Path, commit: &Sha| self.merged.pin_state(root, commit);
                let problems = self
                    .roles(&states)
                    .check(self.catalog)
                    .map_err(Run::refuse)?;
                if problems.is_empty() {
                    out.print(format_args!(
                        "exports, task prompts and {} agents match their pins\n",
                        self.catalog.roles.len()
                    ))?;
                    return Ok(ExitCode::SUCCESS);
                }
                let lines: String =
                    problems.iter().map(|line| format!("{line}\n")).collect();
                out.print(format_args!(
                    "{lines}Fix: co roles sync; if .claude/agents/ differs, co roles gen and commit it.\n"
                ))?;
                Ok(ExitCode::from(NO))
            }
            CatalogAction::Show { path, personality } => {
                let other = personality
                    .map(|commit| self.personality.of_commit(commit))
                    .transpose()
                    .map_err(Run::refuse)?;
                let at = other.as_ref().unwrap_or(self.personality);
                at.sync().map_err(Run::refuse)?;
                out.print(at.read(&path).map_err(Run::refuse)?)?;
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
                let members = self.members()?;
                let role = self
                    .catalog
                    .role(members.called.key(&role).unwrap_or(&role))
                    .map_err(Run::refuse)?;
                let task = members.store.load(task_id.as_str()).map_err(Run::refuse)?;
                let states =
                    |root: &Path, commit: &Sha| self.merged.pin_state(root, commit);
                let pin = self
                    .pins(&states)
                    .of(session.pin.commit(), Some(&task))
                    .map_err(Run::refuse)?;
                pin.require(&[&role.key]).map_err(Run::refuse)?;
                let manager = self.manager(session.manager)?;
                let reports = members
                    .superior(role, &task, &name, reports.as_deref())
                    .map_err(Run::refuse)?
                    .unwrap_or_else(|| manager.clone());
                let member = Member {
                    task: task_id.as_str(),
                    name: &name,
                    manager: &manager,
                    reports: &reports,
                    runs: session.runs,
                    about: about.as_deref(),
                    pin: pin.commit.as_str(),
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
                let peer = self.catalog.peer();
                let names = self
                    .merged
                    .company
                    .build()
                    .role_names()
                    .map_err(Run::refuse)?;
                let lens = lens.as_deref().unwrap_or(peer);
                let role = self
                    .catalog
                    .reviewer(names.key(lens).unwrap_or(lens))
                    .map_err(Run::refuse)?;
                let listing = self.company.reader()?.tasks().map_err(Run::refuse)?;
                let states =
                    |root: &Path, commit: &Sha| self.merged.pin_state(root, commit);
                let pin = self
                    .pins(&states)
                    .of(session.pin.commit(), listing.task_of(&(&pr).into()))
                    .map_err(Run::refuse)?;
                pin.require(&[&role.key, peer]).map_err(Run::refuse)?;
                let manager = self.manager(session.manager)?;
                let personality = pin.personality().map_err(Run::refuse)?;
                let reviewer = Reviewer {
                    pr: &pr.to_string(),
                    name: &name,
                    manager: &manager,
                    runs: session.runs,
                    pin: pin.commit.as_str(),
                    personality: personality.name.as_str(),
                };
                out.print(
                    self.compose()
                        .review(role, &reviewer)
                        .map_err(Run::refuse)?,
                )?;
                Ok(ExitCode::SUCCESS)
            }
        }
    }

    /// Keeps `pin` for `task_id` when given ([`Run::keep`]); with no pin, compares every export and prompts folder with
    /// its commit and replaces what differs. Exits 1 on a problem, one being a pin without the
    /// prompt of the member it is synced for.
    fn sync(
        &self,
        pin: Option<Pin>,
        task_id: Option<String>,
        out: &mut dyn Write,
    ) -> Result<ExitCode, Refusal> {
        let served = match pin.zip(task_id) {
            Some((pin, task_id)) => {
                let mut served = self.keep(pin.commit(), &task_id, out)?;
                let role = self.synced(&task_id)?;
                let lacks = role
                    .and_then(|role| TaskPin::new(self.root, pin.commit()).lacks(&role));
                served.problems.extend(lacks);
                served
            }
            None => {
                let states =
                    |root: &Path, commit: &Sha| self.merged.pin_state(root, commit);
                self.roles(&states)
                    .serve(Pass::Verify)
                    .map_err(Run::refuse)?
            }
        };
        let mut lines: Vec<String> = served
            .changed
            .iter()
            .chain(&served.problems)
            .cloned()
            .collect();
        let kept = Checkout(self.root.clone()).kept().map_err(Run::refuse)?;
        lines.extend(kept.keys().filter_map(|commit| {
            let pin = TaskPin::new(self.root, commit);
            pin.written().then(|| {
                format!(
                    "{EXPORT}/{commit}.agents/ holds the prompts of task pin {}",
                    pin.short()
                )
            })
        }));
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        out.print(text)?;
        Ok(match served.problems.is_empty() {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }

    /// Serves the prompts of main's head for the standing member whose session asks, and prints the path of its card
    /// there, or the card itself where `text` asks for that. Refused for a session of nobody on the staff, and where the
    /// head has no such card.
    fn card(&self, text: bool, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        let roster = Roster::of(&**self.company.reader()?).map_err(Run::refuse)?;
        let member = roster
            .by_session(&self.company.session()?.id)
            .ok_or_else(|| {
                Run::refuse(
                    "your session is no standing member's: your brief names your card",
                )
            })?;
        let head = MainHead::of(self.company.env(), self.root).pin()?;
        let commit: Sha = head.parse().map_err(Run::refuse)?;
        let mut stderr = io::stderr();
        let mut problems = self.keep(&commit, &member.name, &mut stderr)?.problems;
        let pin = TaskPin::new(self.root, &commit);
        problems.extend(pin.lacks(&member.role));
        let card = pin.card(&member.role);
        // A pin that failed to serve has no folder, and its reason stands among the problems.
        if !card.is_file() {
            return Err(Run::refuse(problems.join("\n")));
        }
        for problem in problems {
            writeln!(stderr, "co roles: {problem}").ok();
        }
        match text {
            true => {
                let card = fs::read_to_string(&card)
                    .map_err(|why| Run::refuse(format!("{}: {why}", card.display())))?;
                out.print(card.past_head())?;
            }
            false => out.print(format_args!("{}\n", card.display()))?,
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Keeps the pin `commit` for `name`, a task or a standing member, and serves what is new. A pin it already keeps and
    /// that is served starts no git; a new one drops the keep lines no open task or standing member names.
    fn keep(
        &self,
        commit: &Sha,
        name: &str,
        out: &mut dyn Write,
    ) -> Result<Served, Refusal> {
        let states = |root: &Path, commit: &Sha| self.merged.pin_state(root, commit);
        let keeps = Checkout(self.root.clone())
            .keeps_only(commit, name)
            .map_err(Run::refuse)?;
        if !keeps || TaskPin::new(self.root, commit).served().is_none() {
            let task = self.members()?.task(name).map_err(Run::refuse)?;
            self.pins(&states)
                .keep(commit, name, task.as_ref())
                .map_err(Run::refuse)?;
            self.drop_stale(name, out)?;
        }
        self.roles(&states).serve(Pass::New).map_err(Run::refuse)
    }

    /// The role of the member a sync for `name`, a task or a standing member, serves; none where the store knows none.
    fn synced(&self, name: &str) -> Result<Option<String>, Refusal> {
        let members = self.members()?;
        let task = members.task(name).map_err(Run::refuse)?;
        let session = self
            .company
            .session()
            .ok()
            .map(|session| session.id.as_str());
        members
            .synced(name, task.as_ref(), session)
            .map_err(Run::refuse)
    }

    /// The manager's session: `--manager`, else this Claude Code session's.
    fn manager(&self, given: Option<String>) -> Result<String, Refusal> {
        given
            .or_else(|| {
                self.company
                    .var(HOST_SESSION)
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .ok_or_else(|| {
                Run::refuse(format!(
                    "no {} session id: pass --manager local_…",
                    called(MANAGER)
                ))
            })
    }
}

impl Company<'_> {
    /// The company checkout whose `bin/co` started this call, which `CO_CHECKOUT` names; else the one this binary
    /// was built from.
    pub(crate) fn checkout(&self) -> PathBuf {
        match self.var(CHECKOUT) {
            Some(root) => PathBuf::from(root),
            None => self.build().checkout(),
        }
    }

    /// The checkout of the company's repository that holds `folder`; for a folder outside one, [`Company::checkout`].
    fn checkout_at(&self, folder: &Path) -> PathBuf {
        let started = self.checkout();
        match (GitDir::of(folder), GitDir::of(&started)) {
            (Some(here), Some(company)) if here.same_repository(&company) => {
                here.checkout().to_path_buf()
            }
            _ => started,
        }
    }
}
