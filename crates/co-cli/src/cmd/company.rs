//! `take`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `pr`, `block`, `resolve`, `lessons` and
//! `curate`: task actions on a task's members, plan rows, route, steps, verdicts, PRs, blockers and lessons.

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Arc;

use clap::{Args, Subcommand};
use co_core::company::OWNER;
use co_core::daemon::ask;
use co_core::{
    Body, CompanySession, Decision, DecisionId, Home, MANAGER, PullRequestRef, Refusal, Routing, Row, SessionRecords,
    System, SystemClock, TEAM_LEAD, Verdict,
};
use co_github::{Carry, Gh, GitHub, GitHubError, Known, Merger};
use co_ledger::decisions::Ledger;
use co_ledger::needs::Question;
use co_messages::envelope::{Kind, Outgoing, SendRoute, SentTo, StandsRoute};
use co_messages::members::KeptStaff;
use co_messages::queue::{Item, QueueCheck, Resolve, ResolveRoute, ReviewAsk, Stop};
use co_review::change::Checkout;
use co_review::company::{Assignment, Company};
use co_review::diff::DiffAsk;
use co_review::findings::Findings;
use co_review::link::{self, Link, Linking};
use co_review::live::Live;
use co_review::merge::MergeRequest;
use co_review::plan::{Freed, HandFile, Planned, Rewrite};
use co_review::verdict::Judgment;
use co_staff::card::RECENT_ASK;
use co_store::roster::{Directory, Member, Roster};
use co_store::store::Store;
use co_store::task::{Carries, Entry, NoCarry, Step, Task, TaskFile, Tasks};
use co_watch::ring::Processes;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use crate::cmd::memory::intake::Intake;
use crate::cmd::msg::ring::Machine;
use crate::cmd::msg::{ANSWER, BodyFile, Print, Sent};
use crate::{Checked, Command, Context};

/// `assign`, `take`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `pr`, `block`, `resolve`, `lessons`
/// and `curate`: task actions, each variant a command of its own level.
#[derive(Debug, Subcommand)]
pub enum CompanyArgs {
    /// `assign`, `take`, `unassign`, `handover`, `plan`, `curate`, `route` and `step`: forward steps on a task.
    #[command(flatten)]
    Forward(ForwardArgs),
    /// Record a task's lessons at its close: one `trigger | lesson | evidence` row each, a note's id, or `none`.
    /// Lessons go to lessons.md and to memory.
    Lessons(LessonsArgs),
    /// Record this session's role verdict, which answers the PR author's open ask for that review.
    Verdict(VerdictArgs),
    /// A PR of a task.
    #[command(subcommand)]
    Pr(PrArgs),
    /// Record a blocker; co addresses it by the escalation chain.
    Block(BlockArgs),
    /// Record the decision on a blocker.
    Resolve(ResolveArgs),
}

/// `assign`, `take`, `unassign`, `handover`, `plan`, `curate`, `route` and `step`: forward steps on a task.
#[derive(Debug, Subcommand)]
pub enum ForwardArgs {
    /// Give a session a role on a task (manager).
    Assign {
        /// The task.
        id: String,
        /// The role.
        role: String,
        /// The session: a local_… id from the desktop app, or a headless session's id.
        session: String,
        /// The session's name; its clones live under <clones>/<name>/.
        #[arg(long)]
        name: String,
        /// The one repo this member works for; a code owner names one.
        #[arg(long, value_name = "owner/name")]
        repo: Option<String>,
        /// A peer developer: the name of the member whose PRs it reviews.
        #[arg(long)]
        reviews: Option<String>,
    },
    /// Take an open plan row whose owner cell reads `free (<your role>)`.
    Take {
        /// The task.
        id: String,
        /// The row's short name, the first word of its first cell; where rows share it, more of the cell's first words.
        #[arg(required = true, num_args = 1..)]
        row: Vec<String>,
    },
    /// End one member's role on a running task (manager).
    Unassign {
        /// The task.
        id: String,
        /// The member's session id or name.
        member: String,
    },
    /// End an old manager session's place on the open tasks a new one manages too (manager).
    Handover {
        /// The manager session that leaves, local_… or a headless session id.
        old: String,
        /// The session that manages each of its open tasks.
        new: String,
    },
    /// Write a task's plan.md, discovery.md or threat-model.md whole (its manager or team lead), or its intake.md, the
    /// owner's words (its manager).
    Plan {
        /// The task.
        id: String,
        /// plan.md, discovery.md, threat-model.md or intake.md.
        file: HandFile,
        /// The whole text; - reads standard input.
        #[arg(long)]
        body_file: BodyFile,
        /// The text the body was built from: a copy of `.tasks/<id>/<file>` saved before the body was written.
        #[arg(long)]
        base_file: BaseFile,
    },
    /// Mark rows of a task's lessons.md (its manager or team lead).
    Curate {
        /// The task.
        id: String,
        /// The marks, `<row> <mark>` per line; - reads standard input.
        #[arg(long)]
        body_file: BodyFile,
    },
    /// Record the triage answers (manager).
    Route {
        /// The task.
        id: String,
        /// Comma-separated keys answered yes; the rest are no.
        #[arg(long, default_value = "")]
        yes: Keys,
    },
    /// Move the task to its next step (manager, team lead).
    Step {
        /// The task.
        id: String,
        /// The step it moves to.
        step: Step,
        /// With done: closes a stopped or finished task from any step; `stopped: …` writes `none` lessons for
        /// members who left.
        #[arg(long, default_value = "")]
        note: String,
    },
}

/// `co lessons`: this session's rows of a task's lessons.md. It resolves the queue item a closed task's owed row
/// opens, so the item never refuses it.
#[derive(Debug, Args)]
pub struct LessonsArgs {
    /// The task.
    id: String,
    /// The rows, one `trigger | lesson | evidence`, a note's id or `none` per line; - reads standard input.
    #[arg(long)]
    body_file: BodyFile,
    /// Manager only: the position of a subagent it ran.
    #[arg(long = "for")]
    on_behalf: Option<String>,
    /// With --for: the subagent's name, shown in its rows.
    #[arg(long, default_value = "")]
    name: String,
}

/// `co block`: a blocker of a task.
#[derive(Debug, Args)]
pub struct BlockArgs {
    /// The task.
    id: String,
    /// What blocks.
    what: String,
    /// An option to choose from; once per option.
    #[arg(long = "option")]
    options: Vec<String>,
    /// The option this session recommends.
    #[arg(long)]
    recommend: String,
    /// The escalation topic whose owner it goes to, instead of the role's chain.
    #[arg(long)]
    topic: Option<String>,
}

/// `co resolve`: the decision on a blocker.
#[derive(Debug, Args)]
pub struct ResolveArgs {
    /// The task.
    id: String,
    /// The blocker, B1, B2, ….
    blocker: String,
    /// The decision.
    decision: String,
}

impl Command for CompanyArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            CompanyArgs::Forward(args) => args.queue(),
            CompanyArgs::Lessons(args) => args.queue(),
            CompanyArgs::Verdict(args) => args.queue(),
            CompanyArgs::Pr(args) => args.queue(),
            CompanyArgs::Block(args) => args.queue(),
            CompanyArgs::Resolve(args) => args.queue(),
        }
    }

    fn settles(&self, item: &Item, company: &crate::Company<'_>) -> bool {
        match self {
            CompanyArgs::Verdict(args) => args.settles(item, company),
            _ => false,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            CompanyArgs::Forward(args) => checked.hand(ctx, args),
            CompanyArgs::Lessons(args) => checked.hand(ctx, args),
            CompanyArgs::Verdict(args) => checked.hand(ctx, args),
            CompanyArgs::Pr(args) => checked.hand(ctx, args),
            CompanyArgs::Block(args) => checked.hand(ctx, args),
            CompanyArgs::Resolve(args) => checked.hand(ctx, args),
        }
    }
}

impl Command for ForwardArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out: &mut dyn Write = &mut *ctx.out;
        match self {
            ForwardArgs::Assign {
                id,
                role,
                session,
                name,
                repo,
                reviews,
            } => {
                let assignment = Assignment {
                    task_id: &id,
                    role: &role,
                    member: &session,
                    name: &name,
                    repo: repo.as_deref(),
                    reviews: reviews.as_deref(),
                };
                let task = co.assign(&assignment)?;
                Post { place }.joined(&co, &task, &session, &name, out);
            }
            ForwardArgs::Take { id, row } => {
                if let Some(stands) = ask::<StandsRoute>(place.daemon()?, &(), ANSWER)? {
                    return Err(Refusal::new(format!("a stopped member takes no row: {stands}")));
                }
                let roster = Roster::of(store).map_err(|e| Refusal::new(e.to_string()))?;
                let (task, row) = co.take(&id, &row.join(" "))?;
                let questions = Question::open(store, &[&task]).map_err(|e| Refusal::new(e.to_string()))?;
                let taker = task.member_of(&co.session).unwrap_or(&co.session.id);
                out.print(BeforeCode {
                    taker,
                    task: &task,
                    row: &row,
                    roster: &roster,
                    routing: &co.config.routing,
                    questions: &questions,
                })?;
                let what = format!("the message that {} row {} is taken", task.id, row.id());
                Post::landed(Post { place }.taken(&co, &task, &row, taker, out), what);
            }
            ForwardArgs::Unassign { id, member } => {
                let task = store.load(&id).map_err(|e| Refusal::new(e.to_string()))?;
                let named = task
                    .names
                    .iter()
                    .find(|(session, name)| **session == member || **name == member);
                let gone = named
                    .map_or(member.as_str(), |(session, _)| session.as_str())
                    .to_owned();
                let (said, planned) = co.unassign(&id, &member)?;
                out.print(format_args!("{said}\n"))?;
                Post { place }.offer_freed(&co, &id, &planned, Some(&gone), out);
            }
            ForwardArgs::Handover { old, new } => {
                // The user database's home, where `co` reads its own session: `HOME` points at no records of a
                // command's choosing.
                let user = Home::of_user().map_err(|e| Refusal::new(format!("no home folder: {e}")))?;
                let moved = co.handover(&old, &new, &SessionRecords(user.claude_sessions()))?;
                match moved.is_empty() {
                    true => out.print(format_args!("{old} manages no open task\n"))?,
                    false => out.print(moved.iter().map(|line| format!("{line}\n")).collect::<String>())?,
                }
            }
            ForwardArgs::Plan {
                id,
                file,
                body_file,
                base_file,
            } => {
                let (text, base) = (body_file.read()?, base_file.read()?);
                let rewrite = Rewrite {
                    task_id: &id,
                    file,
                    text: &text,
                    base: Some(&base),
                };
                let planned = co.plan(&rewrite)?;
                let diff = planned.diff();
                match diff.is_empty() {
                    true => out.print(format_args!("{id}: {} holds this text\n", file.name()))?,
                    false => out.print(&diff)?,
                }
                let noted = planned.noted_free();
                if !noted.is_empty() {
                    out.print(format_args!(
                        "{id}: rows {} have notes in a free owner cell, so neither `co take` nor the offer reaches \
                         them; make each cell bare `free (<role>)` at your next write.\n",
                        noted.join(", ")
                    ))?;
                }
                let today = place.now().to_zoned(TimeZone::UTC).date();
                let dated = planned.dated(today);
                out.print(dated.iter().map(|line| format!("{id}: {line}\n")).collect::<String>())?;
                if file == HandFile::Plan && !diff.is_empty() {
                    let post = Post { place };
                    post.brief_changed(&co, &id, &planned, out)?;
                    post.offer_freed(&co, &id, &planned, None, out);
                    let ended = post.rows_ended(&co, &id, &planned, out);
                    Post::landed(ended, format!("the messages that rows of {id} are done"));
                }
            }
            ForwardArgs::Curate { id, body_file } => {
                let marked = co.curate(&id, &body_file.read()?)?;
                out.print(marked.iter().map(|row| format!("{id} {row}\n")).collect::<String>())?;
            }
            ForwardArgs::Route { id, yes } => {
                let task = co.route(&id, &yes.set())?;
                let route = task
                    .route
                    .as_ref()
                    .ok_or_else(|| Refusal::new(format!("{id} holds no route")))?;
                let agree = match route.agree.is_empty() {
                    true => String::new(),
                    false => format!(", agreement from {}", route.agree.join(", ")),
                };
                out.print(format_args!("{}: {}{agree}\n", task.id, route.name))?;
            }
            ForwardArgs::Step { id, step, note } => {
                let ready = co.to_curate(&id)?.is_some();
                co.step(&id, step, &note)?;
                if !ready {
                    let what = format!("the message to the curator that {id}'s lessons are in");
                    Post::landed(Post { place }.lessons_in(&co, &id, out), what);
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl Command for LessonsArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let co = place.acting(store)?;
        let out: &mut dyn Write = &mut *ctx.out;
        let id = &self.id;
        let added = co.lessons(id, &self.body_file.read()?, self.on_behalf.as_deref(), &self.name)?;
        let file = store.root().join(id).join(TaskFile::Lessons.name());
        out.print(format_args!(
            "{id}: {} lessons rows written to {}\n",
            added.len(),
            file.display()
        ))?;
        if !added.is_empty() {
            let what = format!("the message to the curator that {id}'s lessons are in");
            Post::landed(Post { place }.lessons_in(&co, id, out), what);
            let sent = Intake::live(place).and_then(|live| {
                live.map(|intake| {
                    let text = store
                        .text(id, TaskFile::Lessons)
                        .map_err(|e| Refusal::new(e.to_string()))?;
                    intake.lessons(id, &text, &added)
                })
                .transpose()
            });
            Intake::said("lessons", sent);
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl Command for BlockArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Block)
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let mut co = place.acting(place.store(&checked)?)?;
        let BlockArgs {
            id,
            what,
            options,
            recommend,
            topic,
        } = self;
        let task = co.block(&id, &what, &options, &recommend, topic.as_deref())?;
        let blocker = task
            .blockers
            .values()
            .last()
            .ok_or_else(|| Refusal::new(format!("{id} holds no blocker")))?;
        ctx.out
            .print(format_args!("{} to {}\n", blocker.body.id, blocker.body.to))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Command for ResolveArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let mut co = place.acting(place.store(&checked)?)?;
        co.resolve(&self.id, &self.blocker, &self.decision)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Command for VerdictArgs {
    /// A `changes` stops the work it judges; an approve, a route agreement and a release or push verdict step forward.
    fn queue(&self) -> QueueCheck {
        let typed = || {
            let findings = Findings::load(self.findings.as_deref()?).ok()?;
            Some(findings.decision())
        };
        match self.decision.or_else(typed) {
            Some(Decision::Changes) => QueueCheck::Stop(Stop::Changes),
            Some(Decision::Approve) | None => QueueCheck::Forward,
        }
    }

    /// The author's ask for this review, which the verdict answers once recorded at the PR's live head. One that cannot
    /// be told stays open.
    fn settles(&self, item: &Item, company: &crate::Company<'_>) -> bool {
        let Item::Ask { review: Some(ask), .. } = item else {
            return false;
        };
        if self.subject.parse().ok() != Some(ask.pr.clone()) {
            return false;
        }
        let Ok(store) = company.reader() else {
            return false;
        };
        store.load(&self.id).is_ok_and(|task| {
            let asked = Asked {
                task: &task,
                pr: &ask.pr,
            };
            asked.holds(ask)
        })
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?;
        self.record(place, place.store(&checked)?, &github, &mut *ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// The file `co plan --base-file` names: the text the body was built from, a copy of the task's file saved before the
/// body was written.
#[derive(Clone, Debug)]
pub struct BaseFile(BodyFile);

impl FromStr for BaseFile {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<BaseFile, Infallible> {
        BodyFile::from_str(text).map(BaseFile)
    }
}

impl BaseFile {
    /// The text it holds; standard input, which carries the body, is refused.
    fn read(&self) -> Result<String, Refusal> {
        match &self.0 {
            BodyFile::Stdin => Err(Refusal::new(
                "--base-file names a file, not standard input: save a copy of `.tasks/<task>/<file>` to one first.",
            )),
            BodyFile::Path(path) => fs::read_to_string(path)
                .map_err(|e| Refusal::new(format!("cannot read --base-file {}: {e}.", path.display()))),
        }
    }
}

/// Comma-separated keys, `co route --yes`'s and `co verdict --checks`', in order, blanks dropped.
#[derive(Clone, Debug, Default)]
pub struct Keys(pub Vec<String>);

impl FromStr for Keys {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Keys, Infallible> {
        let keys = text.split(',').map(str::trim).filter(|key| !key.is_empty());
        Ok(Keys(keys.map(str::to_owned).collect()))
    }
}

impl Keys {
    /// The keys as a set.
    fn set(&self) -> BTreeSet<String> {
        self.0.iter().cloned().collect()
    }
}

/// What a member that took a row reads before code: the row and its repos, who agrees the task's route and who
/// reviews the files the row names in those repos, by role with the members holding it, and the task's questions to
/// the owner still open.
struct BeforeCode<'a> {
    task: &'a Task,
    row: &'a Row,
    roster: &'a Roster,
    routing: &'a Routing,
    /// The taker's member id on the task.
    taker: &'a str,
    /// The task's open questions to the owner.
    questions: &'a [Question],
}

impl BeforeCode<'_> {
    /// `role` with the task's members holding it, else the staff's, else `nobody yet`.
    fn holders(&self, role: &str) -> String {
        let task = self.task;
        let mut names: Vec<&str> = task
            .members
            .iter()
            .filter(|(_, held)| *held == role)
            .map(|(member, _)| task.names.get(member).map_or(member.as_str(), String::as_str))
            .collect();
        if names.is_empty() {
            let staff = self.roster.members().iter().filter(|member| member.role == role);
            names = staff.map(|member| member.name.as_str()).collect();
        }
        match names.is_empty() {
            true => format!("{role} (nobody yet)"),
            false => format!("{role} ({})", names.join(", ")),
        }
    }
}

impl fmt::Display for BeforeCode<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let task = self.task;
        let repos = task.scopes.get(self.taker).unwrap_or(&task.repos);
        let working = match repos.is_empty() {
            true => "no repo: ask the lead to name it".to_owned(),
            false => repos.join(", "),
        };
        writeln!(f, "{}: you took row {}, working in {working}.", task.id, self.row.id())?;
        writeln!(f, "{}", self.row.line)?;
        for role in task.route.iter().flat_map(|route| &route.agree) {
            writeln!(f, "Agrees the route: {}", self.holders(role))?;
        }
        let mut groups: Vec<Vec<String>> = Vec::new();
        for group in repos
            .iter()
            .flat_map(|repo| self.routing.review_groups(repo, &self.row.paths()))
        {
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        for group in groups {
            let held: Vec<String> = group.iter().map(|role| self.holders(role)).collect();
            writeln!(f, "Reviews: {}", held.join(" and "))?;
        }
        for question in self.questions {
            writeln!(f, "Open question: {}", question.what)?;
        }
        writeln!(
            f,
            "Ask whoever the row needs before code; {OWNER}'s questions go through the manager."
        )
    }
}

/// `co verdict`: this session's verdict in its role on a PR, a release, a push or the route.
#[derive(Debug, Args)]
pub struct VerdictArgs {
    /// The task.
    pub id: String,
    /// PR link, `release:<owner/repo>@<tag>`, `push:<owner/repo>@<branch>`, or `route`.
    pub subject: String,
    /// approve or changes; none with --findings, which holds it.
    pub decision: Option<Decision>,
    /// The judged commit, full 40 characters.
    #[arg(long)]
    pub sha: Option<String>,
    /// Comma-separated checks that passed.
    #[arg(long, default_value = "")]
    pub checks: Keys,
    /// The verdict's note.
    #[arg(long, default_value = "")]
    pub note: String,
    /// The verdict's thread message as Markdown, written with it; - reads standard input.
    #[arg(long)]
    pub body_file: Option<BodyFile>,
    /// A review as typed fields, a JSON file: its decision, findings, components and judgement of your own last
    /// changes, at the live head.
    #[arg(long)]
    pub findings: Option<PathBuf>,
    /// With --findings reading `since`: a clone holding the PR's head and the head of your own last verdict, where co
    /// measures the change since.
    #[arg(long)]
    pub clone: Option<PathBuf>,
    /// Manager only: the position of a subagent it ran.
    #[arg(long = "for")]
    pub on_behalf: Option<String>,
    /// With --for: the subagent's name, shown in the thread entry.
    #[arg(long, default_value = "")]
    pub name: String,
}

impl VerdictArgs {
    /// Records the verdict through `store` as `place`'s session, reading `github` for the PR's live head and for the
    /// verdicts a merge of its base carried, and prints what it recorded. On a linked PR it prints the thread,
    /// then sends the round's findings back to the developer once every seat has answered the head, or tells the team
    /// lead the approvals are complete, and names whom the writer wakes.
    pub fn record(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        github: &impl GitHub,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let typed = match &self.findings {
            Some(path) => Some(Findings::load(path).map_err(|e| Refusal::new(format!("--findings {e}")))?),
            None => None,
        };
        let text = self.body_file.as_ref().map(BodyFile::read).transpose()?;
        let pr = match self.subject.starts_with("https://") {
            true => Some(
                self.subject
                    .parse::<PullRequestRef>()
                    .map_err(|e| Refusal::new(e.to_string()))?,
            ),
            false => None,
        };
        let subject = pr
            .as_ref()
            .map_or_else(|| self.subject.clone(), PullRequestRef::to_string);
        let config = place.config()?;
        let live = match (&pr, &self.sha) {
            (Some(pr), Some(sha)) => Live::read(github, config, pr, Some(sha)),
            _ => None,
        };
        let mut co = Company {
            carry: place.carry(github)?,
            ..place.acting(store)?
        };
        let task = co.verdict(&Judgment {
            task_id: &self.id,
            subject: &subject,
            decision: self.decision,
            sha: self.sha.as_deref(),
            checks: &self.checks.0,
            note: &self.note,
            on_behalf: self.on_behalf.as_deref(),
            name: &self.name,
            text: text.as_deref(),
            live: live.as_ref(),
            typed: typed.as_ref(),
            clone: self.clone.as_deref(),
        })?;
        let recorded = task
            .verdicts
            .last()
            .ok_or_else(|| Refusal::new(format!("{} holds no verdict", task.id)))?;
        out.print(Recorded(&recorded.body))?;
        if pr.is_none() || !task.prs.contains_key(&subject) {
            return Ok(());
        }
        let thread = Task::thread_path(&subject).unwrap_or_default();
        let roster = Roster::of(store).map_err(|e| Refusal::new(e.to_string()))?;
        let written = Written {
            task: &task,
            url: &subject,
            thread: store.root().join(&task.id).join(thread),
            roster: &roster,
        };
        out.print(format_args!("thread: {}\n", written.thread.display()))?;
        let post = Post { place };
        // A verdict at any other commit leaves the head without a review, so the ask for one stays open.
        let at_head = live.as_ref().is_some_and(|live| self.sha.as_ref() == Some(&live.head));
        if let Some(pr) = pr.as_ref().filter(|_| at_head) {
            let asked = Asked { task: &task, pr };
            Post::landed(
                post.answer(&asked, task.member_id(&recorded.session), &recorded.body, out),
                format!("the answer to the ask for a review of {pr}"),
            );
        }
        let carry = co.carry.as_mut();
        let told = match written.send_back(carry)? {
            Some((to, text)) => match post.tell(&to, text, Kind::Prompt, out) {
                Ok(()) => vec![to],
                Err(e) => {
                    // The developer finds the findings in the thread, which `co next` names.
                    Post::landed(Err(e), format!("the message to {to} that changes are asked"));
                    Vec::new()
                }
            },
            None => written.tell_leads(carry, &post, out)?,
        };
        written.notify(carry, &told, out)
    }
}

/// `co pr`: a PR of a task.
#[derive(Debug, Subcommand)]
pub enum PrArgs {
    /// The PR's change as a seat reviews it: its base, head, merge base, files and diff from a clone, and none
    /// of its title, description or thread.
    Diff(DiffArgs),
    /// Where a PR stands, in one short block: state, head, base, whether it merges now, checks, each reviewer's last
    /// verdict and the head it judged, and what people of the repo wrote since the last push.
    State {
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: PullRequestRef,
    },
    /// Merge a PR of a task at the head you name (an owner of the merge gate), by its repo's method in
    /// build/approvals.toml. It stops until --read on what the repo's people wrote since the last approval, a
    /// reviewer's changes, a failed or running check and a change of .github/ or CODEOWNERS; and always at a moved
    /// head, on a hold, a conflict, a person's changes request, a base that is not the default branch, or in a repo
    /// the owner merges.
    Merge {
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: PullRequestRef,
        /// The head to merge, in full.
        #[arg(long)]
        at: String,
        /// You read what a call without it stopped on.
        #[arg(long)]
        read: bool,
    },
    /// Link a PR to a task as its author, from the checkout of its branch; on the task that links it already, in the
    /// place of a member who linked it wrongly. An outside author's PR links from a detached checkout at its head too.
    Link {
        /// The task.
        id: String,
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: PullRequestRef,
        /// The checkout's commit, with --branch, as a harness member's client reads them inside its sandbox; read from
        /// the working folder otherwise.
        #[arg(long)]
        head: Option<String>,
        /// The checkout's branch, empty when detached; goes with --head.
        #[arg(long, default_value = "")]
        branch: String,
    },
    /// Hold an approved PR back from its merge until another PR settles (team lead, manager): a landing order across
    /// repos or onto a base only the owner retargets, which stacking one branch on the other cannot express.
    Hold {
        /// The task.
        id: String,
        /// The PR held back.
        url: PullRequestRef,
        /// The PR that lands first; an open task links it.
        #[arg(long)]
        until: PullRequestRef,
    },
    /// Add an importance's review groups to a PR, by what it touches (team lead): security for auth, proofs, keys or
    /// outside input; design for several modules or a public interface; performance for a hot path or a limit table.
    Tag {
        /// The PR.
        url: PullRequestRef,
        /// An importance of build/routing.toml.
        importance: String,
    },
    /// Take back a tag: its importance's review groups leave the PR (team lead).
    Untag {
        /// The PR.
        url: PullRequestRef,
        /// A tag the PR carries.
        importance: String,
    },
}

/// `co pr diff`: the PR and the clone it reads.
#[derive(Debug, Args)]
pub struct DiffArgs {
    /// PR link.
    pr: String,
    /// A clone of the PR's repository holding its head; default: the current directory.
    #[arg(long, default_value = ".")]
    clone: PathBuf,
    /// Only the change since the head of your own last typed verdict on the PR, while your since-reads in a row
    /// stay at most 3 and within 30% of the PR's patch.
    #[arg(long)]
    since: bool,
    /// Manager only: the position of the subagent it runs, whose verdicts `--since` and the printed findings
    /// follow.
    #[arg(long = "for")]
    on_behalf: Option<String>,
}

impl Command for PrArgs {
    /// `diff` and `state` read; merging, linking, holding and tagging a PR step forward.
    fn queue(&self) -> QueueCheck {
        match self {
            PrArgs::Diff(_) | PrArgs::State { .. } => QueueCheck::Read,
            PrArgs::Merge { .. }
            | PrArgs::Link { .. }
            | PrArgs::Hold { .. }
            | PrArgs::Tag { .. }
            | PrArgs::Untag { .. } => QueueCheck::Forward,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        if matches!(self, PrArgs::Merge { .. }) && place.var(crate::COMPANY_TASKS).is_some() {
            return Err(Refusal::new(
                "a merge reads the company's own store, never a COMPANY_TASKS folder.",
            ));
        }
        let github = place.github()?;
        let cwd = std::env::current_dir().map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let mut co = Company {
            carry: place.carry(&github)?,
            ..place.acting(place.store(&checked)?)?
        };
        self.act(&mut co, Post { place }, &github, &cwd, &mut *ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl PrArgs {
    /// Runs it in `co`, reading the PR and the checkout in the folder `cwd` through `github` and sending its messages
    /// through `post`; what it prints goes to `out`.
    fn act(
        self,
        co: &mut Company<'_>,
        post: Post<'_, '_>,
        github: &(impl GitHub + Merger),
        cwd: &Path,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let read = |e: GitHubError| Refusal::new(e.to_string());
        match self {
            PrArgs::Diff(diff) => out.print(diff.diff(co, github, cwd)?)?,
            PrArgs::State { url } => out.print(co.state(github, &url)?)?,
            PrArgs::Merge { url, at, read } => {
                let state = co.state(github, &url)?;
                out.print(&state)?;
                let request = MergeRequest {
                    pr: &url,
                    sha: &at,
                    read,
                };
                let mergeable = co.mergeable(github, request, &state)?;
                let method = mergeable.method();
                mergeable.merge(github)?;
                out.print(format_args!("merged {url} at {at} by {method}\n"))?;
            }
            PrArgs::Link { id, url, head, branch } => {
                let linking = co.may_link(&id, &url)?;
                if linking == Linking::Again {
                    out.print(format_args!("{url} is linked to {id} already, by you.\n"))?;
                    return Ok(());
                }
                let checkout = match head {
                    Some(head) => link::Checkout { branch, head },
                    None if !branch.is_empty() => return Err(Refusal::new("--branch goes with --head")),
                    None => link::Checkout {
                        branch: github.current_branch(cwd).map_err(read)?,
                        head: github.commit(cwd, "HEAD").map_err(read)?.unwrap_or_default(),
                    },
                };
                let pr = github.pull_request(Some(&url.to_string()), None, cwd).map_err(read)?;
                let default = if co.base_rule(&pr) {
                    github.repo_default_branch(pr.reference.repo.as_str()).map_err(read)?
                } else {
                    String::new()
                };
                let linked = Link {
                    files: github.changed_files(&pr).map_err(read)?,
                    default,
                    pr,
                    checkout,
                };
                let linked = co.link(&id, &linked)?;
                let task = &linked.task;
                if linked.routed {
                    let linker = task.member_of(&co.session).unwrap_or(&co.session.id);
                    post.routed(task, &url, linker, out)?;
                }
                if let Linking::Corrects(before) = linking {
                    let name = |member: &str| task.names.get(member).cloned().unwrap_or_else(|| member.to_owned());
                    let (was, author) = (name(&before), name(task.member_id(&co.session.id)));
                    out.print(format_args!(
                        "{url} is linked to {id} by you now, no longer by {was}: a verdict {was} gave there does not \
                         count; it records its review again.\n"
                    ))?;
                    let text = format!(
                        "{id}: {author} is the author of {url} now, in your place, and a verdict you gave there does \
                         not count. If you review it, record your review again. If you wrote it, give no verdict: run \
                         `co pr link {id} {url}` from the checkout of its branch before {author} self-reviews it."
                    );
                    Post::landed(
                        post.tell(&before, text, Kind::Notice, out),
                        format!("the notice to {before}"),
                    );
                }
            }
            PrArgs::Hold { id, url, until } => {
                let task = co.hold(&id, &url, &until)?;
                let then = task
                    .holds
                    .get(&url.to_string())
                    .map_or(until.to_string(), String::clone);
                out.print(format_args!("{url} waits on {then}\n"))?;
            }
            PrArgs::Tag { url, importance } => {
                let task = co.tag(&url, &importance)?;
                out.print(Tagged { url: &url, task: &task })?;
            }
            PrArgs::Untag { url, importance } => {
                let task = co.untag(&url, &importance)?;
                out.print(Tagged { url: &url, task: &task })?;
            }
        }
        Ok(())
    }
}

impl DiffArgs {
    /// The PR's change as `co pr diff` prints it, the PR read from `github` in the folder `cwd`.
    pub fn diff(self, co: &Company<'_>, github: &impl GitHub, cwd: &Path) -> Result<String, Refusal> {
        let DiffArgs {
            pr,
            clone,
            since,
            on_behalf,
        } = self;
        let pull = github
            .pull_request(Some(&pr), None, cwd)
            .map_err(|e| Refusal::new(e.to_string()))?;
        let asked = DiffAsk {
            pr: &pull,
            clone: &Checkout::at(clone),
            since,
            on_behalf: on_behalf.as_deref(),
        };
        Ok(co.diff(&asked)?)
    }
}

/// What `co pr tag` and `untag` print: the tags the PR carries after the write.
struct Tagged<'t> {
    url: &'t PullRequestRef,
    task: &'t Task,
}

impl fmt::Display for Tagged<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tags = self.task.tags.get(&self.url.to_string()).map(|tags| tags.join(", "));
        writeln!(
            f,
            "{} tagged: {}",
            self.url,
            tags.filter(|t| !t.is_empty()).as_deref().unwrap_or("none")
        )
    }
}

impl crate::Company<'_> {
    /// The company co-review acts on: this call's config, build and session over `store`. It carries no earlier
    /// verdicts, which only a verdict and a PR's commands read; the status.md each other write leaves asks the carry
    /// about none.
    fn acting<'s>(&'s self, store: &'s Store) -> Result<Company<'s>, Refusal> {
        Ok(Company {
            config: self.config()?,
            build: self.build(),
            store,
            session: self.session()?.clone(),
            carry: Box::new(NoCarry),
        })
    }

    /// GitHub through the main checkout's own `gh` and `git`, never a member's shims.
    pub(crate) fn github(&self) -> Result<Gh, Refusal> {
        let main = self
            .build()
            .main_checkout(&System::default())
            .map_err(|e| Refusal::new(format!("no main checkout: {e}")))?;
        let real = self.env().clone().real();
        let tool = |name: &str| real.which_real(name, &main).unwrap_or_else(|| PathBuf::from(name));
        Ok(Gh::new(tool("gh"), tool("git")))
    }

    /// The GitHub a read of PR states asks: none on a `COMPANY_TASKS` folder, whose PRs GitHub does not hold.
    pub(crate) fn pr_states(&self) -> Result<Option<Gh>, Refusal> {
        match self.var(crate::COMPANY_TASKS) {
            Some(_) => Ok(None),
            None => self.github().map(Some),
        }
    }

    /// Which earlier verdicts count at a PR's commit for the turns and notices: those a merge of its base
    /// carried, as `github` tells them and the gate counts them; none on a `COMPANY_TASKS` folder.
    pub(crate) fn carry<'g>(&self, github: &'g impl GitHub) -> Result<Box<dyn Carries + 'g>, Refusal> {
        Ok(match self.var(crate::COMPANY_TASKS) {
            Some(_) => Box::new(NoCarry),
            None => Box::new(Carry::new(github, Known::home(self.home()?), Carry::monotonic())),
        })
    }
}

/// The asks of a PR's author for a review of it, which the reviewer's verdict there answers.
struct Asked<'a> {
    task: &'a Task,
    pr: &'a PullRequestRef,
}

impl Asked<'_> {
    /// Whether `ask` is one: about this PR, from the member that linked it.
    fn holds(&self, ask: &ReviewAsk) -> bool {
        let author = self.task.prs.get(&self.pr.to_string());
        ask.pr == *self.pr && author.is_some_and(|author| author == self.task.member_id(&ask.sender))
    }
}

impl crate::Company<'_> {
    /// Writes a plan row for each live note a program could take the place of, into the plan of the task `notes.toml`
    /// names, and offers it as any freed row; nothing where the file names none. The note is live, so a failure is
    /// only said: the next note that goes live writes the row.
    pub(crate) fn note_tasks(&self, store: &Store, out: &mut dyn Write) {
        Post::landed(
            self.write_note_tasks(store, out),
            "the plan row of a note a program could take the place of".to_owned(),
        );
    }

    fn write_note_tasks(&self, store: &Store, out: &mut dyn Write) -> Result<(), Refusal> {
        let co = self.acting(store)?;
        let Some(id) = co.build.notes_task().map_err(|e| Refusal::new(e.to_string()))? else {
            return Ok(());
        };
        let planned = co.note_tasks(&id)?;
        out.print(planned.diff())?;
        let post = Post { place: self };
        post.brief_changed(&co, &id, &planned, out)?;
        post.offer_freed(&co, &id, &planned, None, out);
        Ok(())
    }
}

/// The messages a write sends as the caller's own over `msg.send`, once it landed: each rings a live session and
/// waits in a down one's inbox.
struct Post<'p, 'c> {
    place: &'p crate::Company<'c>,
}

impl Post<'_, '_> {
    /// Sends `text` to `member`, a session id, as `kind`: who got it and whose session rang.
    fn send(&self, member: &str, text: String, kind: Kind) -> Result<SentTo, Refusal> {
        let outgoing = Outgoing {
            address: member.to_owned(),
            text,
            kind,
            no_deadline: false,
            merge: None,
        };
        Ok(ask::<SendRoute>(self.place.daemon()?, &outgoing, ANSWER)?)
    }

    /// Sends `text` to `member` as `kind` and prints who got it.
    fn tell(&self, member: &str, text: String, kind: Kind, out: &mut dyn Write) -> Result<(), Refusal> {
        let sent = self.send(member, text, kind)?;
        out.print(Sent {
            address: member,
            sent: &sent,
        })
    }

    /// Answers each open ask `asked` holds with `verdict`, in a notice to its sender, and prints which it settled. An
    /// approve of what `reviewer` had asked to change also asks for a note.
    fn answer(&self, asked: &Asked<'_>, reviewer: &str, verdict: &Verdict, out: &mut dyn Write) -> Result<(), Refusal> {
        let mut text = format!("{}: {}", asked.task.id, Recorded(verdict));
        if asked.task.corrected(&asked.pr.to_string(), reviewer, &verdict.role) {
            text.push_str("Would one line have saved this round? `co memory propose`");
        }
        for item in self.place.queue()? {
            let Item::Ask {
                id,
                from,
                review: Some(review),
                ..
            } = item
            else {
                continue;
            };
            if !asked.holds(&review) {
                continue;
            }
            let answer = Resolve::Re {
                item: id,
                to: review.sender,
                text: text.trim_end().to_owned(),
                notice: true,
            };
            ask::<ResolveRoute>(self.place.daemon()?, &answer, ANSWER)?;
            out.print(format_args!(
                "settled: ask {id} from {from}; if it asks more than this review, answer that too\n",
                from = from.0
            ))?;
        }
        Ok(())
    }

    /// Briefs `member`, who joined `task` under `name`, with an ask, and tells each other team lead of the task in a
    /// notice. The assignment has landed, so a message that fails is only said.
    fn joined(&self, co: &Company<'_>, task: &Task, member: &str, name: &str, out: &mut dyn Write) {
        let briefed = co
            .brief(&task.id, member, None)
            .map_err(Refusal::from)
            .and_then(|text| self.tell(member, text, Kind::Ask, out));
        Post::landed(briefed, format!("the brief to {member} on {}", task.id));
        let role = task.members.get(member).map_or("", String::as_str);
        let leads = task
            .members
            .iter()
            .filter(|(lead, held)| *held == TEAM_LEAD && *lead != member);
        for (lead, _) in leads {
            let text = format!("{name} joined {} as {role}.", task.id);
            Post::landed(
                self.tell(lead, text, Kind::Notice, out),
                format!("the notice to {lead} that {name} joined {}", task.id),
            );
        }
    }

    /// Tells the task's team leads but `taker`, else its managers, as `co`'s directory names them, that `taker` took
    /// `row`.
    fn taken(&self, co: &Company<'_>, task: &Task, row: &Row, taker: &str, out: &mut dyn Write) -> Result<(), Refusal> {
        let directory = Directory::load(co.store).map_err(|e| Refusal::new(e.to_string()))?;
        let holding = |role: &str| -> Vec<&str> {
            let members = task
                .members
                .iter()
                .filter(|(member, held)| *held == role && *member != taker && !directory.former.contains_key(*member));
            members.map(|(member, _)| member.as_str()).collect()
        };
        let leads = holding(TEAM_LEAD);
        let to = match leads.is_empty() {
            true => holding(MANAGER),
            false => leads,
        };
        for member in to {
            let text = format!("{}: {} took row {}.", task.id, directory.label(taker), row.id());
            self.tell(member, text, Kind::Notice, out)?;
        }
        Ok(())
    }

    /// Prints the route `url`'s link gave `task`, which had none, and tells its team leads, else its managers, but
    /// `linker`, how its manager sets another. The link has landed, so a message that fails is only said.
    fn routed(&self, task: &Task, url: &PullRequestRef, linker: &str, out: &mut dyn Write) -> Result<(), Refusal> {
        let Some(route) = &task.route else {
            return Ok(());
        };
        let id = &task.id;
        let keys = route.answers.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
        let text = format!(
            "{id}: linking {url} routed it as {name}, every triage answer no, as no manager routed it; its manager sets \
             its own route before learning with `co route {id} --yes <keys>` ({keys}).",
            name = route.name
        );
        out.print(format_args!("{text}\n"))?;
        let holding = |role: &str| -> Vec<&str> {
            let members = task
                .members
                .iter()
                .filter(|(member, held)| *held == role && *member != linker);
            members.map(|(member, _)| member.as_str()).collect()
        };
        let leads = holding(TEAM_LEAD);
        let to = match leads.is_empty() {
            true => holding(MANAGER),
            false => leads,
        };
        for member in to {
            Post::landed(
                self.tell(member, text.clone(), Kind::Notice, out),
                format!("the notice to {member} that {url} routed {id}"),
            );
        }
        Ok(())
    }

    /// Tells who marks the lessons of the task `id` that they are in, once nobody owes a row: in a line of its own
    /// output when the writer marks them.
    fn lessons_in(&self, co: &Company<'_>, id: &str, out: &mut dyn Write) -> Result<(), Refusal> {
        let Some(found) = co.to_curate(id)? else {
            return Ok(());
        };
        let text = format!(
            "{id}: its lessons are in, {} to mark: `co roles lessons --task {id}`, then `co curate {id} --body-file -`.",
            found.waiting
        );
        let task = co.store.load(id).map_err(|e| Refusal::new(e.to_string()))?;
        match task.member_of(&co.session) == Some(found.curator.as_str()) {
            true => out.print(format_args!("{text}\n")),
            false => self.tell(&found.curator, text, Kind::Notice, out),
        }
    }

    /// A message `what` sent after its write landed: one that fails is only said, so the member does not rerun the
    /// write.
    fn landed(sent: Result<(), Refusal>, what: String) {
        if let Err(e) = sent {
            writeln!(io::stderr(), "co: {what} failed: {e}").ok();
        }
    }

    /// Tells each member of the task `id` but the writer that a row the `plan.md` write added or changed names, with
    /// those rows: its brief, an ask, when a row is new to it, else a notice. A brief that fails is only said.
    fn brief_changed(&self, co: &Company<'_>, id: &str, planned: &Planned, out: &mut dyn Write) -> Result<(), Refusal> {
        let task = co.store.load(id).map_err(|e| Refusal::new(e.to_string()))?;
        for changed in planned.changed(&task, task.member_of(&co.session)) {
            let sent = match changed.new {
                true => co
                    .brief(id, &changed.member, Some(&changed.rows))
                    .map_err(Refusal::from)
                    .and_then(|text| self.tell(&changed.member, text, Kind::Ask, out)),
                false => co
                    .rows_changed(&task, &changed.rows)
                    .map_err(Refusal::from)
                    .and_then(|text| self.tell(&changed.member, text, Kind::Notice, out)),
            };
            Post::landed(sent, format!("the brief to {} on {id}", changed.member));
        }
        Ok(())
    }

    /// Asks each owner of a row the write closed as done for a note and its clean-up, and names the rows free for it:
    /// in a notice, or in a line of this command's output for the writer.
    fn rows_ended(&self, co: &Company<'_>, id: &str, planned: &Planned, out: &mut dyn Write) -> Result<(), Refusal> {
        let unread = |e: &dyn fmt::Display| Refusal::new(e.to_string());
        let task = co.store.load(id).map_err(|e| unread(&e))?;
        let roster = Roster::of(co.store).map_err(|e| unread(&e))?;
        let limits = co.build.limits().map_err(|e| unread(&e))?;
        for ended in planned.ended(&task, &roster, &limits) {
            let text = format!("{id} {ended}");
            match ended.member == co.session.id {
                true => out.print(format_args!("{text}\n"))?,
                false => self.tell(&ended.member, text, Kind::Notice, out)?,
            }
        }
        Ok(())
    }

    /// Offers each row the write turned `free (<role>)` to every standing member whose `co take` accepts it, but the
    /// writer, `gone` an unassign removed, a member busy with an open PR or a taken open row ([`Company::busy`]), and
    /// a member a person stopped or its usage limit paused, naming the row and its take line; a row citing a
    /// decision the owner took in the last [`ASKED`] goes first, its offer opening with [`RECENT_ASK`] and the ids. A
    /// row that reaches nobody is said in a line. Every idle taker hears each row it may take. The plan has landed, so a
    /// failure is only said.
    fn offer_freed(&self, co: &Company<'_>, id: &str, planned: &Planned, gone: Option<&str>, out: &mut dyn Write) {
        let offered = self.offers(co, id, planned, gone, out);
        Post::landed(offered, format!("the messages that {id}'s rows are free"));
    }

    fn offers(
        &self,
        co: &Company<'_>,
        id: &str,
        planned: &Planned,
        gone: Option<&str>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let unread = |e: &dyn fmt::Display| Refusal::new(e.to_string());
        let roster = Roster::of(co.store).map_err(|e| unread(&e))?;
        let task = co.store.load(id).map_err(|e| unread(&e))?;
        let skip: Vec<&str> = [co.session.id.as_str()].into_iter().chain(gone).collect();
        let limits = co.build.limits().map_err(|e| unread(&e))?;
        let freed = planned.freed(&task, &roster, || Post::asked(co.store), &skip, &limits);
        if freed.is_empty() {
            return Ok(());
        }
        let github = self.place.pr_states()?;
        let busy = co
            .busy(&roster, github.as_ref().map(|gh| gh as &dyn GitHub))
            .map_err(|e| unread(&e))?;
        let home = self.place.home()?;
        // The staff only reads, so it takes the read-only store whatever the command writes through `co`.
        let kept = Arc::new(KeptStaff::of(Arc::clone(self.place.reader()?)));
        let machine = Machine::of(home.clone(), kept, Arc::new(SystemClock));
        let cuts = machine.cuts();
        let paused = roster.pauses(Timestamp::now());
        let stood = |member: &Member| {
            busy.contains(&member.session)
                || paused.contains_key(member.session.as_str())
                || match member.session.parse::<CompanySession>() {
                    Ok(session) => cuts.cut(&session),
                    Err(_) => true,
                }
        };
        for one in &freed {
            let (row, free_for) = (one.row.id(), &one.free_for);
            for over in &one.passed_over {
                out.print(format_args!("{id} row {row} passes over {over}.\n"))?;
            }
            let takers: Vec<&Member> = match &one.takers {
                Err(why) => {
                    out.print(format_args!(
                        "{id} row {row} is free for a {free_for}, and `co take` refuses it to anyone: {why}\n"
                    ))?;
                    continue;
                }
                Ok(takers) => takers.iter().filter(|member| !stood(member)).collect(),
            };
            if takers.is_empty() {
                out.print(format_args!(
                    "{id} row {row} is free for a {free_for}, and no standing Claude Code member can take it: send it \
                     to one.\n"
                ))?;
                continue;
            }
            let text = Offered {
                task_id: id,
                freed: one,
                co: &home.co(),
            }
            .to_string();
            for member in takers {
                let sent = self.tell(&member.session, text.clone(), Kind::Offer, out);
                Post::landed(
                    sent,
                    format!("the message that {id} row {row} is free to {}", member.name),
                );
            }
        }
        Ok(())
    }

    /// The ids of the decisions the owner took in the last [`ASKED`], with those they replaced. A ledger that does not
    /// read marks no offer and is said, since the offers matter more than their order.
    fn asked(store: &Store) -> BTreeSet<DecisionId> {
        let now = Timestamp::now();
        match Ledger::of(store) {
            Ok(ledger) => ledger.said_between(now.checked_sub(ASKED).unwrap_or(Timestamp::MIN), now),
            Err(e) => {
                writeln!(
                    io::stderr(),
                    "co: the offers carry no mark of {OWNER}'s asks, as the decision ledger does not read: {e}"
                )
                .ok();
                BTreeSet::new()
            }
        }
    }
}

/// How long a decision the owner took marks the offers of the rows citing it as a recent ask.
const ASKED: SignedDuration = SignedDuration::from_hours(24);

/// The offer of a freed row: the owner's recent asks it cites, then the row, its role and its take line, then the row
/// as written.
struct Offered<'a> {
    task_id: &'a str,
    freed: &'a Freed,
    /// The `co` a take line names.
    co: &'a Path,
}

impl fmt::Display for Offered<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (task, row) = (self.task_id, &self.freed.row);
        if !self.freed.asks.is_empty() {
            let asks: Vec<String> = self.freed.asks.iter().map(ToString::to_string).collect();
            write!(f, "{RECENT_ASK} ({}): ", asks.join(", "))?;
        }
        write!(
            f,
            "{task} row {} is free for a {}: run `{} take {task} {}`.\n{}",
            row.id(),
            self.freed.free_for,
            self.co.display(),
            row.id(),
            row.line
        )
    }
}

/// The line `co verdict` prints for what it recorded.
struct Recorded<'a>(&'a Verdict);

impl fmt::Display for Recorded<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = self.0;
        write!(f, "recorded: {}", verdict.role)?;
        if !verdict.name.is_empty() {
            write!(f, " ({})", verdict.name)?;
        }
        write!(f, " {} on {}", verdict.decision, verdict.subject)?;
        if let Some(sha) = verdict.sha.as_deref().filter(|sha| !sha.is_empty()) {
            write!(f, " at {sha}")?;
        }
        if !verdict.checks.is_empty() {
            write!(f, ", checks {}", verdict.checks.join(", "))?;
        }
        writeln!(f)
    }
}

/// A task's PR just after a write on it: whom the round sends its findings back to, the team lead the write completed
/// the approvals for, and whom the writer wakes.
struct Written<'t> {
    task: &'t Task,
    url: &'t str,
    /// The PR's thread in the task's folder.
    thread: PathBuf,
    roster: &'t Roster,
}

impl Written<'_> {
    /// The task as it stood before the event at `index`, read with the same carry.
    fn before(&self, index: usize) -> Result<Task, Refusal> {
        Task::fold(&self.task.id, self.task.events[..index].to_vec()).map_err(|e| Refusal::new(e.to_string()))
    }

    /// Once every seat has answered the head, the PR's developer and the prompt naming the PR, the head,
    /// each reviewer that asked for changes there and the thread, so no reviewer sends its findings itself: on
    /// another member's `changes` with no seat left to answer, or on the answer that left none while a `changes`
    /// stands. None while the team lead's approve at the head rules on them, and for the author's own verdict.
    fn send_back(&self, carry: &mut dyn Carries) -> Result<Option<(String, String)>, Refusal> {
        let (task, url) = (self.task, self.url);
        let Some(index) = task.events.iter().rposition(|e| matches!(e.body, Body::Verdict(_))) else {
            return Ok(None);
        };
        let event = &task.events[index];
        let Body::Verdict(verdict) = &event.body else {
            return Ok(None);
        };
        let writer = task.member_id(&event.session);
        if task.self_reviewer(url) == Some(writer) || !task.turns(carry).unanswered(url).is_empty() {
            return Ok(None);
        }
        if verdict.decision != Decision::Changes && self.before(index)?.turns(carry).unanswered(url).is_empty() {
            return Ok(None);
        }
        let entries = task.thread(url);
        let sha = Task::head(&entries);
        let mut turns = task.turns(carry);
        let lead = turns.reviews(url, sha).get(TEAM_LEAD).map(|lead| lead.decision);
        if lead == Some(Decision::Approve) {
            return Ok(None);
        }
        let ballots = turns.ballots(url, sha, None);
        let objecting = turns.objectors(url, sha, None);
        let Some(to) = task.developer(url, &self.roster.fired) else {
            return Ok(None);
        };
        if objecting.iter().all(|(member, _)| *member == to) {
            return Ok(None);
        }
        let by: Vec<String> = objecting
            .iter()
            .map(|(member, role)| {
                let given = ballots.get(&(*member, *role)).map_or("", |v| v.name.as_str());
                self.reviewer(member, role, given)
            })
            .collect();
        let text = format!(
            "{}: {} asked for changes on {url} at {}; every seat has answered it, so fold them into one push.\n\
             Findings: {}",
            task.id,
            by.join(", "),
            sha.unwrap_or_default(),
            self.thread.display()
        );
        Ok(Some((to.to_owned(), text)))
    }

    /// A reviewer as a message names one: its position, and the name its verdict was `signed` with, else the task's
    /// name for `member`.
    fn reviewer(&self, member: &str, role: &str, signed: &str) -> String {
        let name = Some(signed)
            .filter(|name| !name.is_empty())
            .or_else(|| self.task.names.get(member).map(String::as_str))
            .filter(|name| !name.is_empty());
        match name {
            Some(name) => format!("{role} ({name})"),
            None => role.to_owned(),
        }
    }

    /// The approvals `lead` has not seen, those after its own last verdict in `entries`, as a sentence that names
    /// each reviewer once and the thread; empty for none.
    fn unseen(&self, entries: &[Entry<'_>], lead: &str) -> String {
        let task = self.task;
        let own = |entry: &Entry<'_>| entry.verdict().is_some() && task.member_id(&entry.event.session) == lead;
        let Some(last) = entries.iter().rposition(own) else {
            return String::new();
        };
        let mut by = Vec::new();
        for entry in entries.iter().skip(last) {
            let approved = entry
                .verdict()
                .is_some_and(|verdict| verdict.decision == Decision::Approve);
            let name = self.reviewer(task.member_id(&entry.event.session), entry.role(), entry.name());
            if approved && !own(entry) && !by.contains(&name) {
                by.push(name);
            }
        }
        match by.is_empty() {
            true => String::new(),
            false => format!(
                " Given since your own verdict, by {}: read them in {}.",
                by.join(", "),
                self.thread.display()
            ),
        }
    }

    /// When the write completed the PR's required approvals, tells its team lead, but the writer, as the watcher
    /// does; who was told. The write has landed, so a message that fails is only said: `co needs` lists the PR once
    /// nothing happened on it for a while.
    fn tell_leads(
        &self,
        carry: &mut dyn Carries,
        post: &Post<'_, '_>,
        out: &mut dyn Write,
    ) -> Result<Vec<String>, Refusal> {
        let (task, url) = (self.task, self.url);
        let entries = task.thread(url);
        let Some(last) = entries.last() else {
            return Ok(Vec::new());
        };
        let index = task
            .events
            .iter()
            .position(|event| std::ptr::eq(event, last.event))
            .unwrap_or(task.events.len());
        if !task.turns(carry).complete(url) || self.before(index)?.turns(carry).complete(url) {
            return Ok(Vec::new());
        }
        let mut turns = task.turns(carry);
        let sha = turns.turn(url).and_then(|turn| turn.sha).unwrap_or_default();
        let short: String = sha.chars().take(7).collect();
        let writer = task.member_id(&last.event.session);
        let mut told = Vec::new();
        let leads = turns.leads(url).into_iter();
        for member in leads.filter(|member| *member != writer && !self.roster.fired.contains(*member)) {
            let unseen = self.unseen(&entries, member);
            let text = format!(
                "{}: {url} at {short}: every required approval is in.{unseen} The merge step is yours, with no word of \
                 the manager.",
                task.id
            );
            match post.tell(member, text, Kind::Notice, out) {
                Ok(()) => told.push(member.to_owned()),
                Err(e) => {
                    let what = "the message to the team lead that every required approval is in";
                    Post::landed(Err(e), what.to_owned());
                    break;
                }
            }
        }
        Ok(told)
    }

    /// Whom the writer wakes with one SendMessage, and the words; the thread is the record. A standing team
    /// lead the turn names is on no task, so its staff name labels it. A PR merged or closed wakes no one. `told` were
    /// messaged already.
    fn notify(&self, carry: &mut dyn Carries, told: &[String], out: &mut dyn Write) -> Result<(), Refusal> {
        let (task, url) = (self.task, self.url);
        let Some(turn) = task.turns(carry).turn(url) else {
            return Ok(());
        };
        let settled = task.settled.contains_key(url);
        let wake: Vec<&str> = match (turn.notify.is_empty(), settled) {
            (false, _) => turn.notify.iter().map(String::as_str).collect(),
            (true, true) => Vec::new(),
            (true, false) => task
                .members
                .iter()
                .filter(|(_, role)| *role == MANAGER)
                .map(|(member, _)| member.as_str())
                .collect(),
        };
        if settled {
            out.print(format_args!("{}: no one to wake\n", turn.who))?;
        }
        let short: String = turn.sha.as_deref().unwrap_or_default().chars().take(7).collect();
        for member in wake.into_iter().filter(|member| !told.iter().any(|t| t == member)) {
            let staff = self.roster.by_session(member).map(|staff| staff.name.as_str());
            let label = [
                task.names.get(member).map(String::as_str),
                task.members.get(member).map(String::as_str),
                staff,
            ]
            .into_iter()
            .flatten()
            .find(|label| !label.is_empty())
            .unwrap_or(member);
            out.print(format_args!(
                "notify {member} ({label}): your turn: {} at {short}\n",
                self.thread.display()
            ))?;
        }
        Ok(())
    }
}
