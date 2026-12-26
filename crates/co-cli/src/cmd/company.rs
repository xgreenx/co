//! `take`, `finish`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `pr`, `block` and `resolve`: task
//! actions on a task's members, plan rows, route, steps, verdicts, PRs and blockers.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use crate::cmd::settings::head::HeadCheck;
use clap::{Args, Subcommand};
use co_core::company::{OWNER, REPOSITORY};
use co_core::daemon::ask;
use co_core::{
    Acts, Body, Config, Decision, DecisionId, Left, MANAGER, PullRequestRef, PushRef, QuestionId, Refusal, RoleKey,
    Routing, SECURITY_AUDITOR, Sha, ShortSha, Subject, System, TEAM_LEAD, TakeSaid, TaskId, Verdict, WATCHER,
};
use co_github::{AskAgain, Carry, Gh, Git, GitHub, GitReads, Known, MainRow, SecondLook};
use co_ledger::needs::Question;
use co_ledger::stages::{self, Stages, StagesRoute};
use co_ledger::times::Times;
use co_ledger::{Consent, ConsentError};
use co_messages::envelope::{Kind, MessageId, Outgoing, Received, SendRoute, Sender, SentTo, ShowRoute, StandsRoute};
use co_messages::messages::record::{IdError, MergeLine};
use co_messages::msg::decisions::{DecisionsAsk, DecisionsRoute};
use co_messages::msg::taken::TakenRoute;
use co_messages::question;
use co_messages::question::Whom;
use co_messages::queue::{
    HeldPr, HoldPr, HoldRoute, HoldsRoute, Item, MergeLinesRoute, QueueCheck, Resolve, ResolveRoute, ReviewAsk, Stop,
    UnholdRoute,
};
use co_review::answers::{AskedAt, GivenAnswers, Ring};
use co_review::change::Checkout;
use co_review::company::{Assignment, Company, Took};
use co_review::decided::WholeTask;
use co_review::diff::DiffAsk;
use co_review::findings::Findings;
use co_review::finish::{Done, Finish, How, LiveLook, MetAnswer, Part, Proof};
use co_review::handed::Others;
use co_review::holds::Holds;
use co_review::leave::{HowFar, Leaving};
use co_review::link::{Link, LinkedFrom, Linking};
use co_review::live::{Live, Reads};
use co_review::merge::{Attempt, MergeRequest, Merged, Merging, Reading, Trunk};
use co_review::new_features::NewFeatures;
use co_review::next_piece::{PieceAsk, PieceRoute};
use co_review::plan::{HandFile, Planned, Rewrite};
use co_review::pr_row::{OpenRow, RowLine, RowOfPr};
use co_review::split::{Needs, SplitAnswer};
use co_review::state::StateRoute;
use co_review::verdict::{Judgment, Word};
use co_review::wanted::Wanted;
use co_store::Row;
use co_store::called::{self, called};
use co_store::order::Subtask;
use co_store::raised::{Answer, RaisedId, Stands, TaskQuestions, TellsQuestions};
use co_store::roster::{Directory, Roster};
use co_store::spec::Spec;
use co_store::steps::RowLists;
use co_store::store::{ReadStore, Store};
use co_store::task::{Carries, CarryError, Step, Task, TaskFile, Tasks, Who};
use co_watch::calls::{CallsRoute, TakeRoute};
use co_watch::conflicts::given::{GivenRoute, Landed};
use co_watch::event::{ApprovedRoute, GitHubEvent, GitHubRoute};
use co_watch::leftapprovals::LeftApprovals;
use co_watch::ownlogin::Refused;
use thiserror::Error;

use crate::about::About;
use crate::cmd::doers::CompanyDoers;
use crate::cmd::msg::{ANSWER, BodyFile, Print, Sent};
use crate::cmd::plan_row::{PlanPart, PlanRowArgs, PlanStepsArgs, StepsTold};
use crate::cmd::question::{AskArgs, BlockArgs};
use crate::cmd::reading::AppReads;
use crate::main_head::MainHead;
use crate::row_runs::QueueRuns;
use crate::{Checked, Command, Context};

/// `assign`, `take`, `finish`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `pr`, `block` and `resolve`:
/// task actions, each variant a command of its own level.
#[derive(Debug, Subcommand)]
pub enum CompanyArgs {
    /// `assign`, `take`, `unassign`, `handover`, `plan`, `route` and `step`: forward steps on a task.
    #[command(flatten)]
    Forward(ForwardArgs),
    /// Record this session's role verdict, which answers the PR author's open ask for that review.
    Verdict(VerdictArgs),
    /// A PR of a task.
    #[command(subcommand)]
    Pr(PrArgs),
    /// Ask a question that holds its task: until the answer the task has no other move. For the rest it is `co ask`.
    Block(BlockArgs),
    /// Record the decision on a blocker `B1`; a question, `Q-0001`, takes `co answer`.
    Resolve(ResolveArgs),
}

/// `assign`, `take`, `unassign`, `handover`, `plan`, `route` and `step`: forward steps on a task.
#[derive(Debug, Subcommand)]
pub enum ForwardArgs {
    /// Give a session a role on a task (manager).
    Assign {
        /// The task.
        id: TaskId,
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
    /// Take an open plan row whose owner cell reads `free (<your role>)` or names you; with no row, list the free ones
    /// you can take now and the merged pull requests that nobody has read since.
    Take {
        /// The task.
        #[arg(requires = "row")]
        id: Option<TaskId>,
        /// The row's short name, the first word of its first cell; where rows share it, more of the cell's first words.
        row: Vec<String>,
        /// Another row to take with it, once for each. One that is gone meanwhile is left out.
        #[arg(long, requires = "row")]
        with: Vec<String>,
        /// Why no other free row goes with it, where co names some that fit: it gives the rows you name alone then.
        #[arg(long, requires = "row")]
        alone: Option<String>,
        /// Why you take several rows that go past the points you should have in work.
        #[arg(long, requires = "row")]
        because: Option<String>,
        /// Why nobody else can do a part of a row of more than three points now.
        #[arg(long, requires = "row")]
        whole: Option<String>,
        /// Why you leave the free row to others, which the task's team lead reads where nobody takes it: takes nothing.
        #[arg(long, value_name = "why", requires = "row", conflicts_with_all = ["with", "alone", "because", "whole"])]
        not: Option<String>,
    },
    /// End a plan row of yours: it reads `done`, and the rows that waited for it can start. The task's team lead or
    /// manager may end any row, or give one up.
    Finish {
        /// The task.
        id: TaskId,
        /// The row's short name, the first word of its first cell; where rows share it, more of the cell's first words.
        #[arg(required = true)]
        row: Vec<String>,
        /// What the row leaves, once each: a merged pull request, another link, a file, a message or a decision. Without
        /// one it is the merged pull requests linked for the row, and those its owner linked for none since the take.
        #[arg(long = "result", value_name = "link|file|M-id|P-id")]
        results: Vec<Proof>,
        /// What was seen of it live, in one line: what you ran or looked at, where, and what it showed. A row that
        /// changes a program does not end without it.
        #[arg(long, value_name = "what, where, what it showed")]
        seen: Option<LiveLook>,
        /// How the sentences of the row's text stand, by the numbers `co finish` prints without it: `1,3-5=done`, or
        /// `2=<row>` for the open row that has it now, one of another task as `T-0001/Menu`. A row ends once each is
        /// answered for.
        #[arg(long = "part", value_name = "numbers=done|row")]
        parts: Vec<Part>,
        /// What you say of each thing that went wrong, by the numbers `co finish` prints without it: `1=N-0001` for a
        /// note you wrote on it, `1=fault <what is broken or missing>` for the list of gripes, or `1=once <why it was a
        /// single case>`.
        #[arg(long = "met", value_name = "number=note|fault what|once why")]
        met: Vec<MetAnswer>,
        /// Give the row up (team lead or manager): the rows that wait for it wait on.
        #[arg(long = "drop", requires = "because", conflicts_with_all = ["results", "seen", "parts", "met"])]
        dropped: bool,
        /// Why it is given up.
        #[arg(long, requires = "dropped")]
        because: Option<String>,
    },
    /// Let go of a row you took, with how far you came and a question it waits for: the row's owner cell reads again
    /// what your take replaced, and once the question is answered the row is offered, first to you. Name the clone
    /// of the work, pushed, with --clone: the one who goes on reads its branch; or say --no-clone.
    Leave(Box<LeaveArgs>),
    /// End one member's role on a running task (manager).
    Unassign {
        /// The task.
        id: TaskId,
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
    /// Write a task's plan.md, discovery.md, threat-model.md or spec.md whole (its manager or team lead), or its intake.md, the
    /// owner's words (its manager). `co plan row` writes one row of plan.md without the rest, and `co plan steps` the steps
    /// in which a row is built.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Plan {
        /// The task.
        #[arg(required = true)]
        id: Option<TaskId>,
        /// plan.md, discovery.md, threat-model.md, intake.md or spec.md, the features.
        #[arg(required = true)]
        file: Option<HandFile>,
        /// The whole text; - reads standard input.
        #[arg(long, required_unless_present = "features")]
        body_file: Option<BodyFile>,
        /// The text the body was built from: a copy of `.tasks/<id>/<file>` saved before the body was written.
        #[arg(long, required_unless_present = "features")]
        base_file: Option<BaseFile>,
        /// With spec.md: a file of new features, each written with the row of the plan that builds it.
        #[arg(long, conflicts_with_all = ["body_file", "base_file", "same"])]
        features: Option<PathBuf>,
        /// With spec.md: a feature whose sentence this text only words anew, so what was built of it still counts. Any
        /// other changed sentence asks for something new.
        #[arg(long, value_delimiter = ',')]
        same: Vec<String>,
        /// With a write that opens rows of the plan or splits them anew: why no other split delivers sooner in solid
        /// quality. Without it the command prints what it counts in the plan and what to answer.
        #[arg(long)]
        split_file: Option<BodyFile>,
        /// With plan.md: the steps in which its rows are built, each row's name on a line and below it its steps, each
        /// behind `- `. `co plan steps` writes those of one row.
        #[arg(long, conflicts_with = "features")]
        steps_file: Option<BodyFile>,
        /// What else to write.
        #[command(subcommand)]
        part: Option<PlanPart>,
    },
    /// Record the triage answers (manager).
    Route {
        /// The task.
        id: TaskId,
        /// Comma-separated keys answered yes; the rest are no.
        #[arg(long, default_value = "")]
        yes: Keys,
    },
    /// Move the task to its next step (manager, team lead).
    Step {
        /// The task.
        id: TaskId,
        /// The step it moves to.
        step: Step,
        /// With done: closes a stopped or finished task from any step; after `stopped: …` nobody is
        /// asked what they learned.
        #[arg(long, default_value = "")]
        note: String,
    },
}

/// `co resolve`: the decision on a blocker of the task's own log; a question takes `co answer`.
#[derive(Debug, Args)]
pub struct ResolveArgs {
    /// The task.
    id: TaskId,
    /// The blocker, B1, B2, ….
    blocker: String,
    /// The decision.
    decision: String,
}

impl Command for CompanyArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            CompanyArgs::Forward(args) => args.queue(),
            CompanyArgs::Verdict(args) => args.queue(),
            CompanyArgs::Pr(args) => args.queue(),
            CompanyArgs::Block(args) => args.queue(),
            CompanyArgs::Resolve(args) => args.queue(),
        }
    }

    fn passes(&self, item: &Item) -> bool {
        match self {
            CompanyArgs::Forward(args) => args.passes(item),
            CompanyArgs::Verdict(args) => args.passes(item),
            CompanyArgs::Pr(args) => args.passes(item),
            CompanyArgs::Block(args) => args.passes(item),
            CompanyArgs::Resolve(args) => args.passes(item),
        }
    }

    fn about(&self) -> Option<About> {
        match self {
            CompanyArgs::Forward(args) => args.about(),
            CompanyArgs::Verdict(args) => args.about(),
            CompanyArgs::Pr(args) => args.about(),
            CompanyArgs::Block(_) | CompanyArgs::Resolve(_) => None,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            CompanyArgs::Forward(args) => checked.hand(ctx, args),
            CompanyArgs::Verdict(args) => checked.hand(ctx, args),
            CompanyArgs::Pr(args) => checked.hand(ctx, args),
            CompanyArgs::Block(args) => checked.hand(ctx, args),
            CompanyArgs::Resolve(args) => checked.hand(ctx, args),
        }
    }
}

/// `co leave`: the question a row waits for, and how far its member came.
#[derive(Debug, Args)]
pub struct LeaveArgs {
    /// The question the row waits for, about its row: `T-0001/Menu`.
    #[command(flatten)]
    ask: AskArgs,
    /// How far you came.
    #[command(flatten)]
    summary: SummaryArgs,
    /// Where the work stands.
    #[command(flatten)]
    work: WorkArgs,
}

/// Where the work of a row let go stands: a clone, whose pushed branch the one who goes on reads, or nowhere.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct WorkArgs {
    /// the clone of the work, all of it committed and pushed
    #[arg(long, value_name = "folder")]
    clone: Option<PathBuf>,
    /// the work has no clone: the summary says where it stands
    #[arg(long)]
    no_clone: bool,
}

/// How far a member came with a row it lets go, each part for the one who goes on with it.
#[derive(Debug, Args)]
pub struct SummaryArgs {
    /// What is done, and where: the branch, the request, the files.
    #[arg(long)]
    done: String,
    /// What is left, the next step first.
    #[arg(long)]
    left: String,
    /// What was tried and failed.
    #[arg(long)]
    tried: String,
    /// What only you know of it.
    #[arg(long)]
    known: String,
    /// What each answer to the question changes.
    #[arg(long)]
    changes: String,
}

impl From<SummaryArgs> for HowFar {
    fn from(args: SummaryArgs) -> HowFar {
        let SummaryArgs {
            done,
            left,
            tried,
            known,
            changes,
        } = args;
        HowFar {
            done,
            left,
            tried,
            known,
            changes,
        }
    }
}

impl Command for ForwardArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    /// The rows it takes, writes or ends; a step on a whole task waits on each unread message.
    fn about(&self) -> Option<About> {
        match self {
            ForwardArgs::Take { row, with, .. } if !row.is_empty() => {
                Some(About::default().rows(row.first().into_iter().chain(with)))
            }
            ForwardArgs::Finish { row, .. } => Some(About::default().rows(row.first())),
            ForwardArgs::Plan {
                part: Some(PlanPart::Row(PlanRowArgs { row, .. }) | PlanPart::Steps(PlanStepsArgs { row, .. })),
                ..
            } => Some(About::default().rows([&row.row])),
            _ => None,
        }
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
                Post { place, out }.joined(&co, &task, &assignment);
            }
            ForwardArgs::Take { id: None, .. } => {
                let roster = Roster::of(&**store)?;
                let member = co.standing(&roster)?;
                out.print(format_args!("{}\n", co.free_rows(member)?))?;
                let unread = co.unread_merges(member)?;
                if !unread.0.is_empty() {
                    out.print(format_args!("{unread}\n"))?;
                }
            }
            ForwardArgs::Take {
                id: Some(id),
                row,
                with,
                alone,
                because,
                whole,
                not,
            } => {
                if let Some(why) = not {
                    let words = row.join(" ");
                    let row = co.pass(&id, &words.split_whitespace().collect::<Vec<_>>(), &why)?;
                    out.print(format_args!("{id} {}: left to others.\n", row.id()))?;
                    return Ok(ExitCode::SUCCESS);
                }
                if let Some(stands) = ask::<StandsRoute>(place.daemon()?, &(), ANSWER)? {
                    return Err(Refusal::new(format!("a stopped member takes no row: {stands}")));
                }
                let roster = Roster::of(&**store)?;
                let wanted = Wanted {
                    rows: [row.join(" ")].into_iter().chain(with).collect(),
                    said: TakeSaid { alone, because, whole },
                };
                let took = co.take(&id, wanted)?;
                for gone in &took.gone {
                    out.print(format_args!("Left out: {}\n", gone.reason()))?;
                }
                let Took { task, row, .. } = &took;
                let questions = Question::open(store, &[task])?;
                let asked = TellsQuestions::of(place, std::slice::from_ref(&id)).ok();
                let taker = task.member_of(&co.session).unwrap_or(&co.session.id);
                out.print(BeforeCode {
                    taker,
                    task,
                    row,
                    roster: &roster,
                    routing: &co.config.routing,
                    questions: &questions,
                    asked: asked.as_ref(),
                    decided: &co.decided_for_all(task),
                })?;
                for row in [row].into_iter().chain(&took.joined) {
                    let row = Subtask {
                        task: id.clone(),
                        row: row.id().to_owned(),
                    };
                    match co.steps_of(&row) {
                        Ok(steps) if steps.all() == 0 => out.print(format_args!(
                            "{row} has no steps yet. Write how it is built: `co plan steps {row} --body-file -`, a line \
                             each. `co` marks those that begin with `request:`, `merged:` or `live:` itself.\n"
                        ))?,
                        Ok(steps) => out.print(StepsTold { row: &row, steps: &steps })?,
                        // The row is taken, whatever its steps are.
                        Err(why) => out.print(format_args!("{row}: its steps are not known: {why}\n"))?,
                    }
                }
                match Times::of(co.build) {
                    Ok(times) => {
                        if let Some(times) = times {
                            out.print(times.given([row].into_iter().chain(&took.joined)))?;
                        }
                    }
                    // The rows are taken, whatever their time is.
                    Err(why) => out.print(format_args!("The time for this is not known: {why}\n"))?,
                }
                if let Some(with) = took.with() {
                    out.print(format_args!(
                        "With it you took {with}: one branch, one pull request, one commit for each row.\n"
                    ))?;
                    for row in &took.joined {
                        out.print(format_args!("{}\n", called::row(&row.line)))?;
                    }
                }
                // They come as a message.
                if let Err(why) = ask::<DecisionsRoute>(place.daemon()?, &DecisionsAsk::New, ANSWER) {
                    out.print(format_args!(
                        "{OWNER}'s decisions were not read ({why}): `co decision list {} --row {}`\n",
                        task.id,
                        row.id()
                    ))?;
                }
                let what = format!("the message that {} row {} is taken", task.id, row.id());
                Post::landed(Post { place, out }.taken(&co, &took, taker), what);
            }
            ForwardArgs::Finish {
                id,
                row,
                results,
                seen,
                parts,
                met,
                dropped: _,
                because,
            } => {
                let folder = std::env::current_dir().map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
                let results: Vec<Proof> = results.into_iter().map(|one| one.from_folder(&folder)).collect();
                for result in &results {
                    if let Proof::Message(message) = result {
                        ask::<ShowRoute>(place.daemon()?, message, ANSWER)?;
                    }
                }
                let runs = QueueRuns::of(place.home()?.clone());
                let done = Done {
                    results: &results,
                    seen: seen.as_ref(),
                    parts: &parts,
                    met: &met,
                    runs: Some(&runs),
                };
                let how = because.as_deref().map_or(How::Done(done), How::Dropped);
                let github = place.pr_states()?;
                let finish = co.finish(&id, &row.join(" "), how, github.as_ref())?;
                out.print(&finish)?;
                if let Finish::Closed(closed) = finish {
                    let ended = Post { place, out }.rows_ended(&mut co, &id, &closed.planned);
                    Post::landed(ended, format!("the messages that rows of {id} are done"));
                    Post { place, out }.next_piece()?;
                }
            }
            ForwardArgs::Leave(leave) => {
                let LeaveArgs { mut ask, summary, work } = *leave;
                let Some(row) = ask.about.row.clone() else {
                    return Err(Refusal::new(format!(
                        "name the row you let go with its task: co leave {}/<row> \"<question>\" ...",
                        ask.about.task
                    )));
                };
                let id = ask.about.task.clone();
                let named = row.to_string();
                let leaving = Leaving::of(summary.into())?;
                let leaving = match work.clone {
                    Some(folder) => leaving.from_clone(&folder, &System::default())?,
                    None => leaving,
                };
                co.may_leave(&id, &named)?;
                let asked = TellsQuestions::of(place, std::slice::from_ref(&id))?;
                let mine = asked
                    .asked(id.as_str())
                    .find_map(|raised| match (&raised.id, &raised.stands) {
                        (RaisedId::Question(question), Stands::Open { asker, what, .. })
                            if *asker == co.session.id && *what == ask.what =>
                        {
                            Some(*question)
                        }
                        _ => None,
                    });
                let question = match mine {
                    Some(question) => question,
                    None => {
                        if !ask.needs.contains(&Whom::Row(row.clone())) {
                            ask.needs.push(Whom::Row(row));
                        }
                        ask.put(place.daemon()?, false)?.id
                    }
                };
                let (_, row) = co.leave(&id, &named, leaving.waiting(&question))?;
                out.print(format_args!(
                    "{id} row {} is let go; it waits for {question}, then it is offered, first to you.\n",
                    row.id()
                ))?;
                let roster = Roster::of(&**store)?;
                let member = co.standing(&roster)?;
                out.print(format_args!("{}\n", co.free_rows(member)?))?;
                Post { place, out }.next_piece()?;
            }
            ForwardArgs::Unassign { id, member } => {
                let said = co.unassign(&id, &member)?;
                out.print(format_args!("{said}\n"))?;
            }
            ForwardArgs::Handover { old, new } => {
                // The user database's home, where `co` reads its own session: `HOME` points at no records of a
                // command's choosing.
                let moved = co.handover(&old, &new, &crate::Company::user_records()?)?;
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
                features,
                same,
                split_file,
                steps_file,
                part,
            } => {
                match part {
                    Some(PlanPart::Row(row)) => {
                        let (id, planned) = row.write(&mut co)?;
                        place.tell_planned(out, store, &id, &[planned])?;
                        return Ok(ExitCode::SUCCESS);
                    }
                    Some(PlanPart::Steps(steps)) => {
                        out.print(steps.told(&mut co)?)?;
                        return Ok(ExitCode::SUCCESS);
                    }
                    None => {}
                }
                let (Some(id), Some(file)) = (id, file) else {
                    return Err(Refusal::new("name the task and the file"));
                };
                let split = split_file.map(|file| file.read()).transpose()?;
                let split = split.as_deref().map_or(SplitAnswer::Missing, SplitAnswer::Given);
                let RowLists(steps) = steps_file
                    .as_ref()
                    .map(BodyFile::parsed)
                    .transpose()?
                    .unwrap_or_default();
                let planned = match (features, body_file, base_file) {
                    (Some(features), _, _) if file == HandFile::Spec => {
                        co.plan_features(&id, &NewFeatures::read(&features)?, split)?
                    }
                    (None, Some(body_file), Some(base_file)) => {
                        let (text, base) = (body_file.read()?, base_file.read()?);
                        vec![co.plan(&Rewrite {
                            task_id: &id,
                            file,
                            text: &text,
                            base: Some(&base),
                            same: &same,
                            split,
                            steps: &steps,
                        })?]
                    }
                    _ => {
                        return Err(Refusal::new(
                            "`--features` goes with spec.md; any other text needs --body-file and --base-file.",
                        ));
                    }
                };
                place.tell_planned(out, store, &id, &planned)?;
            }
            ForwardArgs::Route { id, yes } => {
                let task = co.route(id.as_str(), &yes.set())?;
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
                co.step(id.as_str(), step, &note)?;
                if step == Step::Done {
                    let unbuilt = Company::unbuilt(&**store, &id)?;
                    if !unbuilt.is_empty() {
                        out.print(format_args!(
                            "{id} is closed with features that no row built: {}. Each still wanted goes to an open \
                             task, by `co plan <task> spec.md --features <file>`.\n",
                            unbuilt.join(", ")
                        ))?;
                    }
                }
            }
        }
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

    /// Its pull request; a verdict on a release, a push or a route waits on each unread message.
    fn about(&self) -> Option<About> {
        match &self.subject {
            Subject::PullRequest(pr) => Some(About::requests([pr])),
            Subject::Release(_) | Subject::Push(_) | Subject::Route => None,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let reads = VerdictReads {
            github: &github,
            carry: place.carry(&github)?,
        };
        self.record(place, place.store(&checked)?, reads, &mut *ctx.out)?;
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
    /// The task's questions as the mailroom tells them, with their answers; none where it did not answer.
    asked: Option<&'a TaskQuestions>,
    /// What the owner decided for the whole task.
    decided: &'a WholeTask,
}

impl BeforeCode<'_> {
    /// How far `left`'s member came with the row, where the work stands and how each question it waited for ended.
    fn left(&self, f: &mut fmt::Formatter<'_>, left: &Left) -> fmt::Result {
        let Left {
            done,
            left: rest,
            tried,
            known,
            changes,
            because,
            ..
        } = left;
        match because {
            Some(why) => writeln!(f, "{} had it and {why}. What `co` knows of the work:", left.name)?,
            None => writeln!(f, "{} let it go:", left.name)?,
        }
        let parts = [
            ("Done", done),
            ("Left", rest),
            ("Tried and failed", tried),
            ("Known from the work", known),
            ("What each answer changes", changes),
        ];
        for (what, said) in parts.iter().filter(|(_, said)| !said.is_empty()) {
            writeln!(f, "  {what}: {said}")?;
        }
        if let Some(PushRef { repo, branch }) = &left.branch {
            writeln!(f, "  Branch: {branch} of {repo}")?;
        }
        for waits in &left.waits {
            let id = waits
                .split_whitespace()
                .next()
                .and_then(|id| id.parse::<QuestionId>().ok());
            let answer = id.and_then(|id| self.asked?.answer(&id));
            match (answer, self.asked) {
                (Some(Answer::Words(words)), _) => writeln!(f, "  {waits}, answered: {words}")?,
                (Some(Answer::Wordless), _) => writeln!(f, "  {waits}: answered, with no words kept")?,
                (Some(Answer::TakenBack), _) => writeln!(f, "  {waits}: taken back")?,
                (None, Some(_)) => writeln!(f, "  {waits}: not answered")?,
                (None, None) => writeln!(f, "  {waits}: its answer was not read")?,
            }
        }
        Ok(())
    }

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
            true => format!("{} (nobody yet)", called(role)),
            false => format!("{} ({})", called(role), names.join(", ")),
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
        writeln!(f, "{}", called::row(&self.row.line))?;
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
        if let Some(left) = task.row_lefts.get(self.row.id()) {
            self.left(f, left)?;
        }
        let requests = task.unsettled_links().map(|(request, _)| request);
        for request in requests.filter(|request| task.rows_of(request).iter().any(|row| row == self.row.id())) {
            writeln!(f, "Open request: {request}")?;
        }
        for question in self.questions {
            writeln!(f, "Open question: {}", question.what)?;
        }
        write!(f, "{}", self.decided)?;
        writeln!(
            f,
            "Ask whoever the row needs before code; {OWNER}'s questions go through the {}.",
            called(MANAGER)
        )
    }
}

/// `co verdict`: this session's verdict in its role on a PR, a release, a push or the route.
#[derive(Debug, Args)]
pub struct VerdictArgs {
    /// The task.
    pub id: TaskId,
    /// PR link, `release:<owner/repo>@<tag>`, `push:<owner/repo>@<branch>`, or `route`.
    pub subject: Subject,
    /// approve or changes; none with --findings, which holds it. With neither, a pull request's reviewer reads the
    /// questions of its role, and no verdict is recorded.
    pub decision: Option<Decision>,
    /// The judged commit, full 40 characters.
    #[arg(long)]
    pub sha: Option<Sha>,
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
    /// What you say of each thing that your reviews missed, by the numbers that `co` printed after your last verdict:
    /// `1=N-0001` for a note you wrote on it, `1=fault <what is broken or missing>` for the list of gripes, or
    /// `1=once <why it was a single case>`.
    #[arg(long = "met", value_name = "number=note|fault what|once why")]
    pub met: Vec<MetAnswer>,
}

/// What a verdict reads on GitHub.
pub struct VerdictReads<'g, G> {
    /// Answers for the PR's live head.
    pub github: &'g G,
    /// Tells which earlier verdicts a merge of the PR's base carried; none where the store is a copy.
    pub carry: Option<Carry<'g>>,
}

impl VerdictArgs {
    /// The questions of this session's role about `pr` at its head, before a verdict on it; none where the settings hold
    /// none for a reviewer.
    fn before(
        &self,
        place: &crate::Company<'_>,
        store: &Store,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Option<String>, Refusal> {
        let head = github
            .pull_request(Some(&pr.to_string()), None, Path::new("."))?
            .head_sha;
        if let Some(sha) = self.sha.as_ref().filter(|sha| **sha != head) {
            return Err(Refusal::new(format!("{pr} is at {head}, not at {sha}.")));
        }
        let at = AskedAt {
            task_id: self.id.as_str(),
            pr,
            sha: &head,
        };
        Ok(place
            .acting(store)?
            .ask_reviewer(github, at, self.on_behalf.as_deref())?)
    }

    /// Records the verdict as [`VerdictArgs::write`] does, and prints then what the member's earlier reviews missed, which
    /// its next verdict answers for.
    pub fn record(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        self.write(place, store, reads, out)?;
        // The verdict is recorded: a question that can't be read holds nothing up.
        if let Ok(overlooked) = place.acting(store)?.overlooked() {
            out.print(overlooked)?;
        }
        Ok(())
    }

    /// Records the verdict through `store` as `place`'s session, reading GitHub through `reads`, and prints what it
    /// recorded. On a linked PR it prints the thread, then sends the round's findings back to the developer once every
    /// seat has answered the head, or tells the team lead the approvals are complete, and names whom the writer wakes.
    fn write(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let VerdictReads { github, carry } = reads;
        let typed = match &self.findings {
            Some(path) => Some(Findings::load(path).map_err(|e| Refusal::new(format!("--findings {e}")))?),
            None => None,
        };
        let text = self.body_file.as_ref().map(BodyFile::read).transpose()?;
        let pr = match &self.subject {
            Subject::PullRequest(pr) => Some(pr),
            Subject::Release(_) | Subject::Push(_) | Subject::Route => None,
        };
        let bare = self.decision.is_none() && typed.is_none() && text.is_none();
        if let Some(pr) = pr
            && bare
            && self.note.is_empty()
            && self.checks.0.is_empty()
            && let Some(asked) = self.before(place, store, github, pr)?
        {
            return out.print(asked);
        }
        let mut words = Vec::new();
        for id in typed.iter().flat_map(Findings::decided) {
            let named = id
                .parse::<MessageId>()
                .map_err(|e| Refusal::new(format!("--findings: decided: {e}")))?;
            let Received { at, message, .. } = ask::<ShowRoute>(place.daemon()?, &named, ANSWER)?;
            let Sender::Member(from) = message.envelope.sender else {
                return Err(Refusal::new(format!(
                    "{id} is from no member: name the {:#}'s message",
                    called(TEAM_LEAD)
                )));
            };
            words.push(Word {
                id: id.to_owned(),
                from,
                at,
                text: message.text,
            });
        }
        let config = place.config()?;
        let mut co = Company {
            carry: Box::new(carry),
            ..place.acting(store)?
        };
        let live = match (pr, &self.sha) {
            (Some(pr), Some(sha)) => {
                let reads = Reads {
                    github,
                    config,
                    approvals: &co.stored_reviews(github),
                };
                Live::read(&reads, pr, Some(sha))
            }
            _ => None,
        };
        let judgment = Judgment {
            task_id: self.id.as_str(),
            subject: &self.subject,
            decision: self.decision,
            sha: self.sha.as_ref(),
            checks: &self.checks.0,
            note: &self.note,
            on_behalf: self.on_behalf.as_deref(),
            name: &self.name,
            text: text.as_deref(),
            live: live.as_ref(),
            typed: typed.as_ref(),
            words: &words,
            judged: &[],
            clone: self.clone.as_deref(),
        };
        let weighed = co.weigh(github, &judgment)?;
        if let Some(Ring { member, text }) = weighed.rings {
            let rung = Post { place, out }.tell(&member, text, Kind::Prompt);
            Post::landed(rung, format!("telling {member}"));
        }
        if let Some(refused) = weighed.refused {
            return Err(refused);
        }
        co.judge_reviews(&self.id, &self.met)?;
        let task = co.verdict(&Judgment {
            judged: &weighed.judged,
            ..judgment
        })?;
        let recorded = task
            .verdicts()
            .next_back()
            .ok_or_else(|| Refusal::new(format!("{} holds no verdict", task.id)))?;
        out.print(Recorded(recorded.body))?;
        out.print(&weighed.said)?;
        let Some(pr) = pr else {
            return Ok(());
        };
        let member = task.member_id(recorded.session);
        out.print(Others::on(&task, pr, member, &recorded.body.role))?;
        let times = task.verdict_times(pr, member, &recorded.body.role);
        if let [.., found, _] = times.as_slice() {
            for word in &words {
                out.print(format_args!(
                    "left open by {}\n",
                    word.said(&task, task.judge(pr), pr, *found)
                ))?;
            }
        }
        if !task.prs.contains_key(pr) {
            return Ok(());
        }
        let roster = Roster::of(store)?;
        let written = Written {
            task: &task,
            pr,
            thread: store.root().join(&task.id).join(Task::thread_path(pr)),
            roster: &roster,
        };
        out.print(format_args!("thread: {}\n", written.thread.display()))?;
        let mut post = Post { place, out };
        // A verdict at any other commit leaves the head without a review, so the ask for one stays open.
        let at_head = live.as_ref().is_some_and(|live| self.sha.as_ref() == Some(&live.head));
        if at_head {
            let asked = Asked { task: &task, pr };
            Post::landed(
                post.answer(&asked, task.member_id(recorded.session), recorded.body),
                format!("the answer to the ask for a review of {pr}"),
            );
        }
        // The verdict is recorded: what fails from here on is only said, so nobody gives it a second time.
        let round = written.round(co.carry.as_mut(), &mut post);
        Post::landed(round, format!("telling whose move {pr} is"));
        Ok(())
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
    #[command(visible_alias = "check")]
    State {
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: PullRequestRef,
    },
    /// Take a review: the seat of this PR that is open to your role, or without a link the one that has waited longest.
    /// It prints what the ask says that you get for it, and your verdict ends that ask. A second time, for a review of
    /// yours that takes longer, it keeps the seat for as long again.
    Take {
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: Option<PullRequestRef>,
    },
    /// How many pull requests stand in each half of the lot of build/questions.toml, and how many of each a review
    /// asked for changes, once both halves are full.
    Halves,
    /// Merge PRs of a task (an owner of the merge gate): those the merge lines you name ask for, each on its own, or
    /// one at the head you name. Each merges by its repo's method in build/approvals.toml as origin/main has it now, a
    /// joint request by a merge commit, and its merge answers its line. It stops on what the repo's people wrote since
    /// the last approval, a reviewer's changes and a failed or running check, until --read names the moment it printed:
    /// what came since stops it again. It stops always at a moved head, a conflict, a person's changes request, a base
    /// that is not the default branch, while that file or build/routing.toml does not read there, or for a change it
    /// leaves to the owner unless --decision names the owner's recorded yes, while a member holds it or a request that
    /// its description links and its head joins, and for every PR while the owner's stop of all work stands. It names
    /// the reviews the change needs and lacks, and each test run build/approvals.toml asks for its files whose words no
    /// merge line given holds, and merges. An unread message holds it that names one of them or its row, or no request and
    /// no row at all, or whose sender is a manager, a team lead or a security auditor; another is shown first.
    Merge(MergeArgs),
    /// Link a PR to a task as its author, from the checkout of its branch; on the task that links it already, in the
    /// place of a member who linked it wrongly. An outside author's PR links from a detached checkout at its head too.
    Link {
        /// The task.
        id: TaskId,
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: PullRequestRef,
        /// The checkout's commit, with --branch, as a harness member's client reads them inside its sandbox; read from
        /// the working folder otherwise.
        #[arg(long)]
        head: Option<Sha>,
        /// The checkout's branch, empty when detached; goes with --head.
        #[arg(long, requires = "head")]
        branch: Option<String>,
        /// The row of the task's plan it is for, once for each of several, in place of those named before; your only open
        /// row there without it. The link takes it for you.
        #[arg(long)]
        row: Vec<String>,
        /// Your answers to the questions the link printed, a JSON file of the list it printed; - reads standard input.
        #[arg(long)]
        answers: Option<BodyFile>,
        /// Print the questions past the limit too.
        #[arg(long)]
        all: bool,
    },
    /// Add an importance's review groups to a PR, by what it touches (team lead): security for auth, proofs, keys or
    /// outside input; design for several modules or a public interface; performance for a hot path or a limit table.
    Tag {
        /// The PR.
        url: PullRequestRef,
        /// An importance of build/routing.toml.
        importance: String,
        /// Take the tag back: its review groups leave the PR.
        #[arg(long)]
        off: bool,
    },
    /// Keep a PR from merging, at this head and every later one, until you or the manager let it go: for a finding that
    /// comes after its approvals. A second hold of yours takes the first one's place.
    Hold {
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: PullRequestRef,
        /// Why it must not merge, for whoever is refused the merge.
        #[arg(long)]
        reason: String,
    },
    /// Let a PR go that you hold; the manager ends every hold on it.
    Unhold {
        /// https://github.com/<owner>/<repo>/pull/<n>
        url: PullRequestRef,
    },
}

/// `co pr diff`: the PR and the clone it reads.
#[derive(Debug, Args)]
pub struct DiffArgs {
    /// PR link.
    pr: PullRequestRef,
    /// A clone of the PR's repository holding its head; default: the current directory.
    #[arg(long, default_value = ".")]
    clone: PathBuf,
    /// Only the change since the head of your own last typed verdict on the PR, while your since-reads in a row
    /// stay at most 3 and within 30% of the PR's patch; past that, or with no such verdict, the whole change under a
    /// line that says why.
    #[arg(long)]
    since: bool,
    /// Manager only: the position of the subagent it runs, whose verdicts `--since` and the printed findings
    /// follow.
    #[arg(long = "for")]
    on_behalf: Option<String>,
}

/// `co pr merge`: which PRs, at which heads.
#[derive(Debug, Args)]
pub struct MergeArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, for a PR without a merge line.
    #[arg(required_unless_present = "re")]
    url: Option<PullRequestRef>,
    /// With a link: the head to merge, in full.
    #[arg(long, required_unless_present = "re")]
    at: Option<Sha>,
    /// With a link: it is a joint request, which merges by a merge commit. A merge line says so itself.
    #[arg(long)]
    joint: bool,
    /// The merge lines, `M-…`, whose PRs merge at the heads they name.
    #[arg(long, num_args = 1.., value_parser = MergeArgs::line)]
    re: Vec<MessageId>,
    /// You read what an earlier call stopped on: the moment that call printed, with the decision it showed, for one PR a
    /// call. What came since stops the merge again, and so does another decision.
    #[arg(long, value_name = "MOMENT[,DECISION]")]
    read: Option<Reading>,
    /// The decision that records the owner's yes to a merge that is the owner's, for one PR a call; a manager's alone.
    /// One that does not link the PR stops the merge until --read, and one for a single act has to link it.
    #[arg(long)]
    decision: Option<DecisionId>,
    /// The merged PR that this one takes back, by the owner's yes that --decision names. A check that failed or still
    /// runs doesn't stop it then, where git's own revert of that merge gives the same files.
    #[arg(long, value_name = "URL", requires = "decision")]
    reverts: Option<PullRequestRef>,
    /// What this PR mends on the red main branch it goes into, for one PR a call. Without it nothing merges there while
    /// the newest run that tells is red, where the branch's row in build/runs.toml says `stops_merges`.
    #[arg(long, value_name = "WHAT IS RED")]
    mends: Option<String>,
}

/// A word that names no merge line.
#[derive(Debug, Error)]
enum MergeLineError {
    /// It is a pull request's link.
    #[error("{}", MergeArgs::EITHER)]
    Link,
    /// It is no message's id.
    #[error(transparent)]
    Id(IdError),
}

impl MergeArgs {
    /// The roles whose word may be that nothing merges, whichever request it names.
    const HEEDED: [&str; 3] = [MANAGER, TEAM_LEAD, SECURITY_AUDITOR];
    /// Which of a merge line and a link to leave out.
    const EITHER: &str = "a merge line names its pull request and head itself. Leave out the link and --at, or leave out \
                          --re and merge `co pr merge <PR link> --at <head>`";

    /// The merge line `word` names; a link is refused with what to leave out.
    fn line(word: &str) -> Result<MessageId, MergeLineError> {
        word.parse::<MessageId>()
            .map_err(|why| match word.parse::<PullRequestRef>() {
                Ok(_) => MergeLineError::Link,
                Err(_) => MergeLineError::Id(why),
            })
    }

    /// The merges asked, each once, `lines` holding the merge lines of the ids named; and why an id gives none.
    pub fn requests(&self, lines: &[MergeLine]) -> (Vec<MergeRequest>, Vec<Refusal>) {
        let MergeArgs {
            url,
            at,
            joint,
            re,
            read,
            decision,
            reverts,
            mends: _,
        } = self;
        if !re.is_empty() && (url.is_some() || at.is_some()) {
            return (Vec::new(), vec![Refusal::new(format!("{}.", MergeArgs::EITHER))]);
        }
        if *joint && !re.is_empty() {
            let refusal = Refusal::new(
                "--joint goes with a PR link: a merge line carries the mark itself, sent as `co msg send <manager> \
                 --merge <PR link> --sha <head> --joint`. For a line sent without it: `co pr merge <PR link> --at <head> \
                 --joint`.",
            );
            return (Vec::new(), vec![refusal]);
        }
        let named = url.clone().zip(at.clone()).map(|(pr, sha)| MergeRequest {
            pr,
            sha,
            joint: *joint,
            unnamed: None,
            read: *read,
            decision: *decision,
            reverts: reverts.clone(),
        });
        let mut requests: Vec<MergeRequest> = named.into_iter().collect();
        let mut refused = Vec::new();
        for &id in re {
            let Some(line) = lines.iter().find(|line| line.id == id) else {
                refused.push(Refusal::new(format!(
                    "{id} is no merge line, or its PR merged already."
                )));
                continue;
            };
            let Ok(sha) = line.sha.parse() else {
                let (pr, sha) = (&line.pr, &line.sha);
                refused.push(Refusal::new(format!(
                    "{id} names no full commit of {pr}: {sha}. Merge it as `co pr merge {pr} --at <head>`."
                )));
                continue;
            };
            let request = MergeRequest {
                pr: line.pr.clone(),
                sha,
                joint: line.joint,
                unnamed: line.unnamed.clone(),
                read: *read,
                decision: *decision,
                reverts: reverts.clone(),
            };
            match requests.iter_mut().find(|same| same.is(&request)) {
                Some(same) => same.joined(request.unnamed),
                None => requests.push(request),
            }
        }
        (requests, refused)
    }

    /// Merges each PR asked in `co`, printing where each stood and the merges through `post`; refused with why each of
    /// the others did not merge. The daemon hears of each merge at once and answers its line.
    fn act(self, co: &mut Company<'_>, post: Post<'_, '_>, github: &Arc<Gh>) -> Result<(), Refusal> {
        if self.read.is_some() && self.re.len() > 1 {
            return Err(Refusal::new(
                "--read is for what one PR stopped on: name its merge line alone.",
            ));
        }
        if self.decision.is_some() && self.re.len() > 1 {
            return Err(Refusal::new(
                "--decision is the owner's yes to one PR: name its merge line alone.",
            ));
        }
        if self.mends.is_some() && self.re.len() > 1 {
            return Err(Refusal::new("--mends is what one PR mends: name its merge line alone."));
        }
        let lines = match self.re.is_empty() {
            true => Vec::new(),
            false => ask::<MergeLinesRoute>(post.place.daemon()?, &self.re, ANSWER)?,
        };
        let (requests, mut refused) = self.requests(&lines);
        let Post { place, out } = post;
        let approvals = &co.config.approvals;
        let doers = CompanyDoers::installed(github, co.build, approvals, &place.records_home()?, &place.state_dir()?)?;
        let mains = place.mains().or_else(|why| {
            out.print(format_args!("whether a main branch is red is not known: {why}\n"))?;
            Ok::<_, Refusal>(Vec::new())
        })?;
        let checkout = place.main_checkout()?;
        let head = HeadCheck {
            repository: &REPOSITORY,
            checkout: &checkout,
            home: place.home()?,
            env: place.env(),
        };
        let by = Merging {
            github: &**github,
            acting: &doers,
            acts: Acts::installed(co.build)?,
            again: AskAgain::default(),
            trunk: Trunk {
                mains: &mains,
                mends: self.mends.as_deref(),
            },
            files: Some(&head),
        };
        // Ahead of every look: a merge may not go by an approval that an earlier run left.
        let left = LeftApprovals {
            acting: &doers,
            repos: by.acts.approves_as_owner(),
        };
        let tasks = co.store.as_ref().tasks()?.tasks;
        let mut unknown = Vec::new();
        for looked in left.take_back(&tasks) {
            out.print(&looked)?;
            if looked.taken.is_err() {
                unknown.push(looked.pr);
            }
        }
        let (unread, requests): (Vec<_>, Vec<_>) =
            requests.into_iter().partition(|request| unknown.contains(&&request.pr));
        refused.extend(unread.iter().map(|request| {
            Refusal::new(format!(
                "{} is not merged while GitHub doesn't tell what approval stands there.",
                request.pr
            ))
        }));
        let out = RefCell::new(out);
        // What it says stops no merge, nor does a line that can't be written.
        let before = |request: &MergeRequest, how| {
            let landed = Landed {
                pr: request.pr.clone(),
                head: request.sha.clone(),
                how,
            };
            let given = place
                .daemon()
                .and_then(|daemon| Ok(ask::<GivenRoute>(daemon, &landed, ANSWER)?));
            let said = given.map_or_else(
                |why| format!("which open requests this merge gives a conflict is not known: {why}\n"),
                |given| given.to_string(),
            );
            let _ = out.borrow_mut().print(said);
        };
        for Attempt { request, state, merged } in co.merge(by, &requests, before) {
            let mut out = out.borrow_mut();
            if let Some(state) = state {
                out.print(state)?;
            }
            let MergeRequest { pr, sha, .. } = request;
            match merged {
                Ok(Merged {
                    method,
                    by,
                    unnamed,
                    yes,
                    approved,
                    trunk,
                    files,
                }) => {
                    for line in unnamed.into_iter().chain(files).chain(trunk) {
                        out.print(format_args!("{line}\n"))?;
                    }
                    let login = by.map(|login| format!(", as {login}")).unwrap_or_default();
                    if approved {
                        out.print(format_args!("approved {pr} at {sha} from {OWNER}'s account\n"))?;
                    }
                    out.print(format_args!("merged {pr} at {sha} by {method}{login}\n"))?;
                    if let Some(yes) = yes {
                        out.print(format_args!("{yes}\n"))?;
                    }
                }
                Err(why) => {
                    refused.push(why);
                    continue;
                }
            }
            let news = GitHubEvent::merged(pr, sha);
            if let Err(e) = ask::<GitHubRoute>(place.daemon()?, &news, ANSWER) {
                out.print(format_args!(
                    "its merge line is answered once GitHub reports the merge: {e}\n"
                ))?;
            }
        }
        match refused.is_empty() {
            true => Ok(()),
            false => {
                let why: Vec<String> = refused.iter().map(Refusal::to_string).collect();
                Err(Refusal::new(why.join("\n")))
            }
        }
    }
}

impl Command for PrArgs {
    /// `state` and `halves` read, and `diff` does but for the questions it puts; merging, linking, tagging a PR and letting it go step forward; holding it is a stop.
    fn queue(&self) -> QueueCheck {
        match self {
            // It records which questions it put, and waits on nothing.
            PrArgs::Diff(_) | PrArgs::Take { .. } => QueueCheck::Resolve,
            PrArgs::State { .. } | PrArgs::Halves => QueueCheck::Read,
            PrArgs::Merge(_) | PrArgs::Link { .. } | PrArgs::Tag { .. } | PrArgs::Unhold { .. } => QueueCheck::Forward,
            PrArgs::Hold { .. } => QueueCheck::Stop(Stop::Hold),
        }
    }

    /// A merge waits only on a message its merger has not read, which may say that the PR must not merge.
    fn passes(&self, item: &Item) -> bool {
        matches!(self, PrArgs::Merge(_)) && !matches!(item, Item::Unread { .. })
    }

    fn about(&self) -> Option<About> {
        match self {
            PrArgs::Merge(MergeArgs { url, re, reverts, .. }) => Some(
                About::requests(url.iter().chain(reverts))
                    .lines(re)
                    .heeding(MergeArgs::HEEDED),
            ),
            PrArgs::Link { url, row, .. } => Some(About::requests([url]).rows(row)),
            PrArgs::Tag { url, .. } | PrArgs::Unhold { url } => Some(About::requests([url])),
            PrArgs::Diff(_) | PrArgs::State { .. } | PrArgs::Take { .. } | PrArgs::Halves | PrArgs::Hold { .. } => None,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        if matches!(self, PrArgs::Merge(_)) && place.copy_folder().is_some() {
            return Err(Refusal::new(
                "a merge reads the company's own store, never a CO_STORE folder.",
            ));
        }
        let github = Arc::new(place.github()?.with_reserve());
        let cwd = std::env::current_dir().map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let merged = match self {
            PrArgs::Merge(_) => Some(place.gated()?),
            _ => None,
        };
        let config = match &merged {
            Some(config) => config,
            None => place.config()?,
        };
        let acting = || {
            Ok(Company {
                config,
                carry: Box::new(place.carry(github.as_ref())?),
                ..place.acting(place.store(&checked)?)?
            })
        };
        let out = &mut *ctx.out;
        self.act(acting, Post { place, out }, &github, &cwd)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl PrArgs {
    /// Runs it, one that writes in what `acting` gives, reading the PR through `github` from the checkout in the folder `cwd`, and sending its messages
    /// through `post`, which prints too.
    fn act<'c>(
        self,
        acting: impl FnOnce() -> Result<Company<'c>, Refusal>,
        mut post: Post<'_, '_>,
        github: &Arc<Gh>,
        cwd: &Path,
    ) -> Result<(), Refusal> {
        match self {
            PrArgs::Diff(diff) => {
                let co = post.place.reviewing(github.as_ref())?;
                post.out.print(diff.diff(&co, acting, github.as_ref(), cwd)?)?;
            }
            PrArgs::State { url } => {
                // Without the daemon, or where it does not keep all of it, GitHub tells.
                let kept = post
                    .place
                    .daemon()
                    .and_then(|daemon| Ok(ask::<StateRoute>(daemon, &url, ANSWER)?));
                match kept {
                    Ok(Some(kept)) => post.out.print(kept)?,
                    Ok(None) | Err(_) => {
                        let mut co = post.place.reviewing(github.as_ref())?;
                        post.out.print(co.stands(github.as_ref(), &url)?)?;
                    }
                }
                // Without the daemon nobody is called.
                let seats = post
                    .place
                    .daemon()
                    .and_then(|daemon| Ok(ask::<CallsRoute>(daemon, &url, ANSWER)?));
                for seat in seats.unwrap_or_default() {
                    post.out.print(format_args!("{seat}\n"))?;
                }
            }
            PrArgs::Take { url } => {
                let ask = ask::<TakeRoute>(post.place.daemon()?, &url, ANSWER)?;
                post.out.print(format_args!("yours: {ask}\n"))?;
            }
            PrArgs::Halves => post.out.print(post.place.looking()?.halves()?)?,
            PrArgs::Merge(merge) => merge.act(&mut acting()?, post, github)?,
            PrArgs::Link {
                id,
                url,
                head,
                branch,
                row,
                answers,
                all,
            } => {
                let answers = answers.as_ref().map(BodyFile::read).transpose()?;
                let answers: Option<GivenAnswers> = answers
                    .map(|text| text.parse())
                    .transpose()
                    .map_err(|e| Refusal::new(format!("--answers {e}")))?;
                let co = &mut acting()?;
                let open = row.iter().map(|one| Ok(co.open_row(&id, one)?.beside(&row)));
                let rows = open.collect::<Result<Vec<OpenRow>, Refusal>>()?;
                let linking = co.may_link(id.as_str(), &url)?;
                if linking == Linking::Again {
                    post.out
                        .print(format_args!("{url} is linked to {id} already, by you.\n"))?;
                    post.rows_of(co, &id, &url, rows)?;
                    if answers.is_some() || co.asks_authors()? {
                        let sha = github.pull_request(Some(&url.to_string()), None, cwd)?.head_sha;
                        let at = AskedAt {
                            task_id: id.as_str(),
                            pr: &url,
                            sha: &sha,
                        };
                        let asked = co.ask_author(github.as_ref(), at, answers.as_ref(), all)?;
                        post.out.print(asked)?;
                    }
                    post.unagreed(Consent::questions(co.build, github.as_ref(), &url, id.as_str()))?;
                    return Ok(());
                }
                let named = |branch: String| Some(branch).filter(|branch| !branch.is_empty());
                let from = match head {
                    Some(head) => LinkedFrom {
                        branch: branch.and_then(named),
                        head: Some(head),
                    },
                    None => {
                        let git = post.place.git()?;
                        LinkedFrom {
                            branch: named(git.current_branch(cwd)?),
                            head: git.commit(cwd, "HEAD")?,
                        }
                    }
                };
                let pr = github.pull_request(Some(&url.to_string()), None, cwd)?;
                let default = if co.base_rule(&pr) {
                    Some(github.repo_default_branch(&pr.reference.repo)?)
                } else {
                    None
                };
                let linked = Link {
                    files: github.changed_files(&pr)?,
                    default,
                    pr,
                    from,
                };
                let sha = linked.pr.head_sha.clone();
                let linked = co.link(id.as_str(), &linked)?;
                let task = &linked.task;
                if linked.routed {
                    let linker = task.member_of(&co.session).unwrap_or(&co.session.id);
                    post.routed(task, &url, linker)?;
                }
                post.rows_of(co, &id, &url, rows)?;
                let author = co.session.id.clone();
                post.last_row(co, &id, &author, &[]);
                if let Linking::Corrects(before) = linking {
                    let name = |member: &str| task.names.get(member).cloned().unwrap_or_else(|| member.to_owned());
                    let (was, author) = (name(&before), name(task.member_id(&co.session.id)));
                    post.out.print(format_args!(
                        "{url} is linked to {id} by you now, no longer by {was}: a verdict {was} gave there does not \
                         count; it records its review again.\n"
                    ))?;
                    let text = format!(
                        "{id}: {author} is the author of {url} now, in your place, and a verdict you gave there does \
                         not count. If you review it, record your review again. If you wrote it, give no verdict: run \
                         `co pr link {id} {url}` from the checkout of its branch before {author} self-reviews it."
                    );
                    Post::landed(
                        post.tell(&before, text, Kind::Notice),
                        format!("the notice to {before}"),
                    );
                }
                let at = AskedAt {
                    task_id: id.as_str(),
                    pr: &url,
                    sha: &sha,
                };
                let asked = co.ask_author(github.as_ref(), at, answers.as_ref(), all)?;
                post.out.print(asked)?;
                post.unagreed(Consent::questions(co.build, github.as_ref(), &url, id.as_str()))?;
            }
            PrArgs::Hold { url, reason } => {
                let hold = HoldPr { pr: url, reason };
                ask::<HoldRoute>(post.place.daemon()?, &hold, ANSWER)?;
                let pr = &hold.pr;
                post.out.print(format_args!(
                    "held {pr}, at every head, until you or the {} run co pr unhold {pr}\n",
                    called(MANAGER)
                ))?;
            }
            PrArgs::Unhold { url } => {
                for hold in ask::<UnholdRoute>(post.place.daemon()?, &url, ANSWER)? {
                    post.out.print(format_args!("let go: {hold}\n"))?;
                }
            }
            PrArgs::Tag { url, importance, off } => {
                let mut co = acting()?;
                let task = match off {
                    true => co.untag(&url, &importance)?,
                    false => co.tag(&url, &importance)?,
                };
                post.out.print(Tagged { url: &url, task: &task })?;
            }
        }
        Ok(())
    }
}

impl DiffArgs {
    /// The PR's change as `co pr diff` prints it, the PR read from `github` in the folder `cwd`, and behind it the
    /// questions its reader has to answer with a verdict, recorded in what `acting` gives. Why they were not put stands
    /// there in their place: the change is read all the same.
    pub fn diff<'c>(
        self,
        co: &Company<'_, ReadStore>,
        acting: impl FnOnce() -> Result<Company<'c>, Refusal>,
        github: &impl GitHub,
        cwd: &Path,
    ) -> Result<String, Refusal> {
        let DiffArgs {
            pr,
            clone,
            since,
            on_behalf,
        } = self;
        let pull = github.pull_request(Some(&pr.to_string()), None, cwd)?;
        let asked = DiffAsk {
            pr: &pull,
            clone: &Checkout::at(clone),
            since,
            on_behalf: on_behalf.as_deref(),
        };
        let change = co.diff(&asked)?;
        // The change is read all the same where what it is for does not read.
        let change = match co.handed(&asked) {
            Ok(Some(handed)) => handed + &change,
            Ok(None) => change,
            Err(why) => format!("what this change is for did not read: {why}\n{change}"),
        };
        let put = acting().and_then(|co| Ok(co.ask_reader(github, &pull, on_behalf.as_deref())?));
        Ok(match put {
            Ok(None) => change,
            // Whoever sees the top of a long change alone knows of them too.
            Ok(Some(questions)) => {
                format!("your verdict answers the questions at the end of this\n{change}\n{questions}")
            }
            Err(why) => format!("{change}\nthe questions of your role were not put: {why}\n"),
        })
    }
}

/// What `co pr tag` prints: the tags the PR carries after the write.
struct Tagged<'t> {
    url: &'t PullRequestRef,
    task: &'t Task,
}

impl fmt::Display for Tagged<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tags = self.task.tags.get(self.url).map(|tags| tags.join(", "));
        writeln!(
            f,
            "{} tagged: {}",
            self.url,
            tags.filter(|t| !t.is_empty()).as_deref().unwrap_or("none")
        )
    }
}

/// How long a command waits for the stages, which it prints beside its own lines: the daemon has them at once, unless it
/// hangs.
const STAGES: Duration = Duration::from_secs(1);

/// The holds as the daemon tells them.
struct Told<'c, 'a>(&'c crate::Company<'a>);

impl Holds for Told<'_, '_> {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        let asked = ask::<HoldsRoute>(self.0.daemon()?, &vec![pr.clone()], ANSWER);
        asked.map_err(|e| Refusal::new(format!("cannot tell whether {pr} is held: {e}")))
    }
}

impl TellsQuestions for crate::Company<'_> {
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        let asked = ask::<question::RaisedRoute>(self.daemon()?, &tasks.to_vec(), ANSWER);
        asked.map_err(|e| Refusal::new(format!("cannot tell the open questions: {e}")))
    }
}

impl crate::Company<'_> {
    /// The company co-review acts on: this call's config, build and session over `store`. It carries no earlier
    /// verdicts, which only a verdict and a PR's commands read; the status.md each other write leaves asks the carry
    /// about none.
    pub(crate) fn acting<'s>(&'s self, store: &'s Store) -> Result<Company<'s>, Refusal> {
        self.over(store)
    }

    /// How far each open row of `task` is, or of every open task without one, as the daemon tells it.
    pub(crate) fn stages(&self, task: Option<&TaskId>) -> Result<Stages, Refusal> {
        let asked = ask::<StagesRoute>(self.daemon()?, &stages::Ask { task: task.cloned() }, STAGES);
        asked.map_err(|e| {
            Refusal::new(format!(
                "how far the subtasks are is not known yet, so ask again in a minute: {e}"
            ))
        })
    }

    /// [`Company::acting`] for who only looks.
    pub(crate) fn looking(&self) -> Result<Company<'_, ReadStore>, Refusal> {
        self.over(&**self.reader()?)
    }

    /// [`crate::Company::looking`] with the verdicts that count read from `github`.
    pub(crate) fn reviewing<'s>(&'s self, github: &'s Gh) -> Result<Company<'s, ReadStore>, Refusal> {
        Ok(Company {
            carry: Box::new(self.carry(github)?),
            ..self.looking()?
        })
    }

    fn over<'s, S>(&'s self, store: &'s S) -> Result<Company<'s, S>, Refusal> {
        Ok(Company {
            config: self.config()?,
            build: self.build(),
            store,
            session: self.session()?.clone(),
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Told(self)),
            questions: Box::new(self),
        })
    }

    /// This call's config with the merge gate as origin/main holds it: what decides a merge.
    pub(crate) fn gated(&self) -> Result<Config, Refusal> {
        MainHead::of(self.env(), &self.main_checkout()?).gated(self.config()?)
    }

    /// The main branches whose checks are watched, as origin/main holds them.
    fn mains(&self) -> Result<Vec<MainRow>, Refusal> {
        let checkout = self.main_checkout()?;
        let main = MainHead::of(self.env(), &checkout);
        main.mains(&main.pin()?)
    }

    /// GitHub through the main checkout's own `gh`, never a member's shim, read as the App where it is installed.
    pub(crate) fn github(&self) -> Result<Gh, Refusal> {
        let reads = AppReads {
            build: self.build().clone(),
            refused: Refused::default(),
        };
        Ok(reads.github(self.real_tool("gh")?))
    }

    /// A checkout through the main checkout's own `git`, never a member's shim.
    pub(crate) fn git(&self) -> Result<Git, Refusal> {
        Ok(Git::new(self.real_tool("git")?))
    }

    /// The program `name` the main checkout finds past the company's shims.
    fn real_tool(&self, name: &str) -> Result<PathBuf, Refusal> {
        Ok(self.env().real_tool(name, &self.main_checkout()?))
    }

    /// The GitHub a read of PR states asks: none on a `CO_STORE` folder, whose PRs GitHub does not hold.
    pub(crate) fn pr_states(&self) -> Result<Option<Gh>, Refusal> {
        match self.copy_folder() {
            Some(_) => Ok(None),
            None => self.github().map(Some),
        }
    }

    /// Which earlier verdicts count at a PR's commit for the turns and notices: those a merge of its base
    /// carried, as `github` tells them and the gate counts them; none on a `CO_STORE` folder.
    pub(crate) fn carry<'g>(&self, github: &'g impl GitHub) -> Result<Option<Carry<'g>>, Refusal> {
        Ok(match self.copy_folder() {
            Some(_) => None,
            None => {
                let carry = Carry::new(github, Known::home(self.home()?), Carry::monotonic());
                Some(carry.looking(SecondLook::of(self.build()).map_err(Refusal::of)?))
            }
        })
    }
}

/// The asks for a review of a PR which the reviewer's verdict there answers: its author's and the watcher's.
struct Asked<'a> {
    task: &'a Task,
    pr: &'a PullRequestRef,
}

impl Asked<'_> {
    /// Whether `ask`, one of `reviewer`'s, is one: about this PR, from the member that linked it, or from the watcher
    /// to another member. What the watcher asks of the author is no review.
    fn holds(&self, ask: &ReviewAsk, reviewer: &str) -> bool {
        let author = self.task.prs.get(self.pr);
        let wrote = |member: &str| author.is_some_and(|author| author == self.task.member_id(member));
        ask.pr == *self.pr && (wrote(&ask.sender) || ask.sender == WATCHER && !wrote(reviewer))
    }
}

impl crate::Company<'_> {
    /// Writes a plan row for each live note a program could take the place of, into the plan of the task `notes.toml`
    /// names; nothing where the file names none. The note is live, so a failure is
    /// only said: the next note that goes live writes the row.
    pub(crate) fn note_tasks(&self, store: &Store, out: &mut dyn Write) {
        Post::landed(
            self.write_note_tasks(store, out),
            "the plan row of a note a program could take the place of".to_owned(),
        );
    }

    fn write_note_tasks(&self, store: &Store, out: &mut dyn Write) -> Result<(), Refusal> {
        let co = self.acting(store)?;
        let Some(id) = co.build.notes_task()? else {
            return Ok(());
        };
        let id: TaskId = id.parse().map_err(Refusal::from)?;
        let planned = co.note_tasks(id.as_str())?;
        out.print(planned.diff())?;
        let mut post = Post { place: self, out };
        post.brief_changed(&co, &id, &planned)?;
        Ok(())
    }
}

impl crate::Company<'_> {
    /// Prints to `out` what `planned` did to the hand files of `id` in `store`, and tells the members a changed row names.
    pub(crate) fn tell_planned(
        &self,
        out: &mut dyn Write,
        store: &Store,
        id: &TaskId,
        planned: &[Planned],
    ) -> Result<(), Refusal> {
        let co = self.acting(store)?;
        let mut post = Post { place: self, out };
        planned.iter().try_for_each(|planned| post.planned(&co, id, planned))
    }
}

/// The messages a write sends as the caller's own over `msg.send`, once it landed: each rings a live session and
/// waits in a down one's inbox. What came of them is printed to `out`.
struct Post<'p, 'c> {
    place: &'p crate::Company<'c>,
    out: &'p mut dyn Write,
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

    /// Prints the piece the caller, who ended a row or let one go, starts next, where there is one to name.
    fn next_piece(&mut self) -> Result<(), Refusal> {
        match ask::<PieceRoute>(self.place.daemon()?, &PieceAsk::Ended, ANSWER) {
            Ok(Some(piece)) => self.out.print(format_args!("{}\n", piece.line)),
            Ok(None) => Ok(()),
            Err(error) => {
                tracing::warn!(%error, "no next piece was named");
                Ok(())
            }
        }
    }

    /// Tells the daemon that `pr` was approved.
    fn approved(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        Ok(ask::<ApprovedRoute>(self.place.daemon()?, pr, ANSWER)?)
    }

    /// Sends `text` to `member` as `kind` and prints who got it.
    fn tell(&mut self, member: &str, text: String, kind: Kind) -> Result<(), Refusal> {
        let sent = self.send(member, text, kind)?;
        self.out.print(Sent {
            address: member,
            sent: &sent,
        })
    }

    /// Ends each open ask `asked` holds with `verdict` and prints which it settled. Its sender gets a `changes` in a
    /// notice, and so an approve of what `reviewer` had asked to change, which asks for a note; any other approve marks
    /// the ask taken, since the daemon tells of the last one. The watcher reads no answer, so its ask is marked too.
    fn answer(&mut self, asked: &Asked<'_>, reviewer: &str, verdict: &Verdict) -> Result<(), Refusal> {
        let mut text = format!("{}: {}", asked.task.id, Recorded(verdict));
        let corrected = asked.task.corrected(asked.pr, reviewer, &verdict.role);
        if corrected {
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
            if !asked.holds(&review, reviewer) {
                continue;
            }
            if review.sender == WATCHER || (verdict.decision == Decision::Approve && !corrected) {
                ask::<TakenRoute>(self.place.daemon()?, &id, ANSWER)?;
            } else {
                let answer = Resolve::Re {
                    item: id,
                    to: review.sender,
                    text: text.trim_end().to_owned(),
                    notice: true,
                    ask: false,
                    files: Vec::new(),
                };
                ask::<ResolveRoute>(self.place.daemon()?, &answer, ANSWER)?;
            }
            self.out.print(format_args!(
                "settled: ask {id} from {from}; if it asks more than this review, answer that too\n",
            ))?;
        }
        Ok(())
    }

    /// Briefs the member who joined `task` by `assignment` with an ask, and tells each other team lead of the task in a
    /// notice. The assignment has landed, so a message that fails is only said.
    fn joined(&mut self, co: &Company<'_>, task: &Task, assignment: &Assignment<'_>) {
        let Assignment {
            task_id, member, name, ..
        } = *assignment;
        let briefed = co
            .brief(task_id, member, None)
            .map_err(Refusal::from)
            .and_then(|text| self.tell(member, text, Kind::Ask));
        Post::landed(briefed, format!("the brief to {member} on {}", task.id));
        let role = task.members.get(member).map_or("", String::as_str);
        let leads = task
            .members
            .iter()
            .filter(|(lead, held)| *held == TEAM_LEAD && *lead != member);
        for (lead, _) in leads {
            let text = format!("{name} joined {} as {}.", task.id, called(role));
            Post::landed(
                self.tell(lead, text, Kind::Notice),
                format!("the notice to {lead} that {name} joined {}", task.id),
            );
        }
    }

    /// Tells the task's team leads but `taker`, else its managers, as `co`'s directory names them, that `taker` took
    /// `row`, and the member it named, where that is another.
    fn taken(&mut self, co: &Company<'_>, took: &Took, taker: &str) -> Result<(), Refusal> {
        let Took { task, row, .. } = took;
        let directory = Directory::load(co.store)?;
        let with = took
            .with()
            .map(|with| format!(", and with it {with}"))
            .unwrap_or_default();
        let text = format!("{}: {} took row {}{with}.", task.id, directory.label(taker), row.id());
        let above = Post::above(task, &directory, taker);
        for member in &above {
            self.tell(member, text.clone(), Kind::Notice)?;
        }
        let staff = Roster::of(co.store)?;
        let was = row.taken_from().and_then(|name| staff.member(name));
        let named = was.map(|member| member.session.as_str());
        if let Some(member) = named.filter(|member| *member != taker && !above.contains(member)) {
            self.tell(member, format!("{text} It named you."), Kind::Notice)?;
        }
        Ok(())
    }

    /// The team leads of `task` but `writer`, else its managers, without those who have left.
    fn above<'t>(task: &'t Task, directory: &Directory, writer: &str) -> Vec<&'t str> {
        let holding = |role: &str| -> Vec<&'t str> {
            let members = task
                .members
                .iter()
                .filter(|(member, held)| *held == role && *member != writer && !directory.former.contains_key(*member));
            members.map(|(member, _)| member.as_str()).collect()
        };
        let leads = holding(TEAM_LEAD);
        match leads.is_empty() {
            true => holding(MANAGER),
            false => leads,
        }
    }

    /// Tells the team leads of `id`, else its managers, that `member` has no row left to start, once for its rows: in
    /// a notice, or in a line of this command's output for a lead who writes. The write before it has landed, so a
    /// failure is only said.
    fn last_row(&mut self, co: &mut Company<'_>, id: &TaskId, member: &str, ended: &[String]) {
        let told = self.tell_last_row(co, id, member, ended);
        Post::landed(
            told,
            format!("the word to the leads of {id} that {member} has no row left"),
        );
    }

    fn tell_last_row(
        &mut self,
        co: &mut Company<'_>,
        id: &TaskId,
        member: &str,
        ended: &[String],
    ) -> Result<(), Refusal> {
        let task = co.store.load(id.as_str())?;
        let writer = task.member_of(&co.session).unwrap_or(&co.session.id).to_owned();
        let leads = matches!(task.members.get(&writer).map(String::as_str), Some(TEAM_LEAD | MANAGER));
        if leads && writer == member {
            return Ok(());
        }
        let Some(last) = co.last_row(id, member, ended)? else {
            return Ok(());
        };
        // One whose rows ended hears the free ones with that.
        if ended.is_empty() {
            self.tell_free(co, member, format!("{id}: no other row of yours is left to work on."))?;
        }
        let text = format!("{id}: {last}");
        if leads {
            return self.out.print(format_args!("{text}\n"));
        }
        for lead in Post::above(&task, &Directory::load(co.store)?, &writer) {
            self.tell(lead, text.clone(), Kind::Notice)?;
        }
        Ok(())
    }

    /// Tells `member` `first` and the free rows it can take now, or with none the merged pull requests to read, which
    /// wakes it; the writer reads it as a line of this
    /// command's output.
    fn tell_free(&mut self, co: &Company<'_>, member: &str, first: String) -> Result<(), Refusal> {
        let roster = Roster::of(co.store)?;
        let Some(standing) = roster.by_session(member) else {
            return Ok(());
        };
        let free = co.free_rows(standing)?;
        let mut text = format!("{first} {free}");
        if free.0.is_empty() {
            let unread = co.unread_merges(standing)?;
            if !unread.0.is_empty() {
                text += &format!("\n{unread}");
            }
        }
        match (member == co.session.id, free.0.is_empty()) {
            (true, _) => self.out.print(format_args!("{text}\n")),
            (false, true) => self.tell(member, text, Kind::Notice),
            (false, false) => self.tell(member, text, Kind::Offer),
        }
    }

    /// Records which rows of `task`'s plan `pr` is for, each of `named` or the linker's only open one, and says them.
    fn rows_of(
        &mut self,
        co: &mut Company<'_>,
        task: &TaskId,
        pr: &PullRequestRef,
        named: Vec<OpenRow>,
    ) -> Result<(), Refusal> {
        if named.is_empty() {
            return self.row_of(co, task, pr, None);
        }
        named
            .into_iter()
            .try_for_each(|row| self.row_of(co, task, pr, Some(row)))
    }

    /// Records which row of `task`'s plan `pr` is for, `named` or the linker's only open one, and says it, or asks for it.
    fn row_of(
        &mut self,
        co: &mut Company<'_>,
        task: &TaskId,
        pr: &PullRequestRef,
        named: Option<OpenRow>,
    ) -> Result<(), Refusal> {
        let row = &co.row_of(task, pr, named)?;
        self.out.print(format_args!("{}", RowLine { task, pr, row }))?;
        if let RowOfPr::Taken(taken) = row {
            self.taken(co, taken, taken.task.member_id(&co.session.id))?;
        }
        Ok(())
    }

    /// Prints each question of `read` about entries that need a yes before the merge. The link has landed, so what was
    /// not read is only said.
    fn unagreed(&mut self, read: Result<Vec<String>, ConsentError>) -> Result<(), Refusal> {
        match read {
            Ok(questions) => questions
                .iter()
                .try_for_each(|question| self.out.print(format_args!("{question}\n"))),
            Err(error) => self.out.print(format_args!(
                "whether something in it needs a yes before it merges is not known: {error}\n"
            )),
        }
    }

    /// Prints the route `url`'s link gave `task`, which had none, and tells its team leads, else its managers, but
    /// `linker`, how its manager sets another. The link has landed, so a message that fails is only said.
    fn routed(&mut self, task: &Task, url: &PullRequestRef, linker: &str) -> Result<(), Refusal> {
        let Some(route) = &task.route else {
            return Ok(());
        };
        let id = &task.id;
        let keys = route.answers.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
        let text = format!(
            "{id}: linking {url} routed it as {name}, every triage answer no, as no {manager} routed it; its {manager} sets \
             its own route before learning with `co route {id} --yes <keys>` ({keys}).",
            name = route.name,
            manager = called(MANAGER)
        );
        self.out.print(format_args!("{text}\n"))?;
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
                self.tell(member, text.clone(), Kind::Notice),
                format!("the notice to {member} that {url} routed {id}"),
            );
        }
        Ok(())
    }

    /// A message `what` sent after its write landed: one that fails is only said, so the member does not rerun the
    /// write.
    fn landed(sent: Result<(), Refusal>, what: String) {
        if let Err(e) = sent {
            writeln!(io::stderr(), "co: {what} failed: {e}").ok();
        }
    }

    /// Prints what the write `planned` did to the hand file of `id` and what its rows still lack, and tells the members
    /// that a changed row names.
    fn planned(&mut self, co: &Company<'_>, id: &TaskId, planned: &Planned) -> Result<(), Refusal> {
        let (diff, file) = (planned.diff(), planned.file);
        match diff.is_empty() {
            true => self
                .out
                .print(format_args!("{id}: {} holds this text\n", file.name()))?,
            false => self.out.print(&diff)?,
        }
        let noted = planned.noted_free();
        if !noted.is_empty() {
            self.out.print(format_args!(
                "{id}: rows {} have notes in a free owner cell, so neither `co take` nor the offer reaches \
                 them; make each cell bare `free (<role>)` at your next write.\n",
                noted.join(", ")
            ))?;
        }
        let unordered = planned.unordered();
        if !unordered.is_empty() {
            self.out.print(format_args!(
                "{id}: rows {} stand in a table without the column `after`, so each may start now: `co` reads \
                 an order there alone.\n",
                unordered.join(", ")
            ))?;
        }
        if file != HandFile::Plan || diff.is_empty() {
            return Ok(());
        }
        let task = co.store.load(id.as_str())?;
        let featureless = planned.featureless();
        let spec: Spec = co.store.text(id.as_str(), TaskFile::Spec)?.parse().unwrap_or_default();
        if !featureless.is_empty() && !spec.features().is_empty() {
            self.out.print(format_args!(
                "{id}: rows {} say nothing of a feature: name in the column `feature` the one each builds, or `–` \
                 for none.\n",
                featureless.join(", ")
            ))?;
        }
        let undone = planned.undone(&task, &Roster::of(co.store)?);
        self.out
            .print(undone.iter().map(|line| format!("{id}: {line}\n")).collect::<String>())?;
        let astray = planned.astray(&task, &co.store.tasks()?.tasks);
        self.out
            .print(astray.iter().map(|line| format!("{id}: {line}\n")).collect::<String>())?;
        self.brief_changed(co, id, planned)?;
        if !planned.owes.is_empty() {
            let asks = co.asks_split(id, &planned.owes, (&planned.before, &planned.after));
            let told = format_args!("The rows stand, and the next write of the plan answers:\n{asks}\n");
            self.out.print(told)?;
        } else if co.config.routing.asks_split {
            self.out.print(Needs::of(&planned.before, &planned.after))?;
        }
        for (row, step) in &planned.lost {
            self.out.print(format_args!(
                "{id}: no longer a step of {row}, and its mark went with it: {}\n",
                step.text
            ))?;
        }
        for (row, steps) in co.steps_left(id, planned)? {
            self.out.print(format_args!(
                "{id}: row {row} goes on no more under this name, and its steps stay behind, {steps} done. Where another row \
                 goes on with it, `co plan steps` of that one takes them over with the one line `from {id}/{row}`:\n"
            ))?;
            for step in steps.iter() {
                let done = if step.mark.is_some() { " (done)" } else { "" };
                self.out.print(format_args!("- {}{done}\n", step.text))?;
            }
        }
        Ok(())
    }

    /// Tells each member of the task `id` but the writer that a row the `plan.md` write added or changed names, with
    /// those rows: its brief, an ask, when a row is new to it, else a notice. A brief that fails is only said.
    fn brief_changed(&mut self, co: &Company<'_>, id: &TaskId, planned: &Planned) -> Result<(), Refusal> {
        let task = co.store.load(id.as_str())?;
        for changed in planned.changed(&task, task.member_of(&co.session)) {
            let sent = match changed.new {
                true => co
                    .brief(id, &changed.member, Some(&changed.whole()))
                    .map_err(Refusal::from)
                    .and_then(|text| self.tell(&changed.member, text, Kind::Ask)),
                false => self.tell(&changed.member, co.rows_changed(&task, &changed.rows), Kind::Notice),
            };
            Post::landed(sent, format!("the brief to {} on {id}", changed.member));
        }
        Ok(())
    }

    /// Asks each owner of a row the write ended as done for a note and its clean-up, in a notice, or in a line of this
    /// command's output for the writer. One with no row to work on now hears the free ones too ([`Post::tell_free`]), and
    /// the leads of one left without a row hear it.
    fn rows_ended(&mut self, co: &mut Company<'_>, id: &TaskId, planned: &Planned) -> Result<(), Refusal> {
        let roster = Roster::of(co.store)?;
        let ended = planned.ended(&roster);
        if ended.is_empty() {
            return Ok(());
        }
        let busy = co.busy(&roster)?;
        for ended in ended {
            let text = format!("{id} {ended}");
            match (busy.contains_key(&ended.member), ended.member == co.session.id) {
                (false, _) => self.tell_free(co, &ended.member, text)?,
                (true, true) => self.out.print(format_args!("{text}\n"))?,
                (true, false) => self.tell(&ended.member, text, Kind::Notice)?,
            }
            self.last_row(co, id, &ended.member, &ended.rows);
        }
        Ok(())
    }
}

/// The line `co verdict` prints for what it recorded.
struct Recorded<'a>(&'a Verdict);

impl fmt::Display for Recorded<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = self.0;
        write!(f, "recorded: {}", called(verdict.role.as_str()))?;
        if !verdict.name.is_empty() {
            write!(f, " ({})", verdict.name)?;
        }
        write!(f, " {} on {}", verdict.decision, verdict.subject)?;
        if let Some(sha) = &verdict.sha {
            write!(f, " at {sha}")?;
        }
        f.write_str(&Verdict::claims(&verdict.checks))?;
        if let Some(limit) = &verdict.beside {
            write!(
                f,
                "\nbeside the seats, so it fills no place and holds no merge: its writer {limit}"
            )?;
        }
        writeln!(f)
    }
}

/// A task's PR just after a write on it: whom the round sends its findings back to, the team lead the write completed
/// the approvals for, and whom the writer wakes.
struct Written<'t> {
    task: &'t Task,
    pr: &'t PullRequestRef,
    /// The PR's thread in the task's folder.
    thread: PathBuf,
    roster: &'t Roster,
}

impl Written<'_> {
    /// The task as it stood before the event at `index`, read with the same carry.
    fn before(&self, index: usize) -> Result<Task, Refusal> {
        Task::fold(&self.task.id, self.task.events[..index].to_vec()).map_err(Refusal::from)
    }

    /// Tells whose move the PR is after the write: its developer once every seat answered, and the daemon of an approve,
    /// which tells the author once every review is in and CI passed; then prints whom the writer wakes. A verdict beside
    /// the seats moves nobody.
    fn round(&self, carry: &mut dyn Carries<Error = CarryError>, post: &mut Post<'_, '_>) -> Result<(), Refusal> {
        let last = self.task.verdicts().next_back();
        if last.is_some_and(|given| given.body.beside.is_some()) {
            return self.untold(post.out);
        }
        let sent_back = self.send_back(carry).or_else(|e| {
            self.untold(post.out)?;
            Err(e)
        });
        let told = match sent_back? {
            Some((to, text)) => match post.tell(&to, text, Kind::Prompt) {
                Ok(()) => vec![to],
                Err(e) => {
                    // The developer finds the findings in the thread, which `co next` names.
                    Post::landed(Err(e), format!("the message to {to} that changes are asked"));
                    Vec::new()
                }
            },
            None => {
                if last.is_some_and(|given| given.body.decision == Decision::Approve) {
                    Post::landed(
                        post.approved(self.pr),
                        format!("the word to the author of {} once every review is in", self.pr),
                    );
                }
                Vec::new()
            }
        };
        self.notify(carry, &told, post.out)
    }

    /// Says that the PR's developer did not hear of the `changes` just recorded, and how the writer tells it; nothing
    /// after another verdict, or the developer's own.
    fn untold(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let Some(verdict) = self.task.verdicts().next_back() else {
            return Ok(());
        };
        let writer = self.task.member_id(verdict.session);
        let developer = self.task.developer(self.pr, &self.roster.fired);
        if let Some(to) = developer.filter(|to| *to != writer && verdict.body.decision == Decision::Changes) {
            let label = self.label(to);
            out.print(format_args!(
                "{to} ({label}) was not told of your changes: write to it with `co msg send {to} --body-file -`\n"
            ))?;
        }
        Ok(())
    }

    /// Once every seat has answered the head, the PR's developer and the prompt naming the PR, the head,
    /// each reviewer that asked for changes there and the thread, so no reviewer sends its findings itself: on
    /// another member's `changes` with no seat left to answer, or on the answer that left none while a `changes`
    /// stands. None while the team lead's approve at the head rules on them, and for the author's own verdict.
    fn send_back(&self, carry: &mut dyn Carries<Error = CarryError>) -> Result<Option<(String, String)>, Refusal> {
        let (task, pr) = (self.task, self.pr);
        let Some(index) = task.events.iter().rposition(|e| matches!(e.body, Body::Verdict(_))) else {
            return Ok(None);
        };
        let event = &task.events[index];
        let Body::Verdict(verdict) = &event.body else {
            return Ok(None);
        };
        let writer = task.member_id(&event.session);
        if task.self_reviewer(pr) == Some(writer) || !task.turns(carry).unanswered(pr)?.is_empty() {
            return Ok(None);
        }
        if verdict.decision != Decision::Changes && self.before(index)?.turns(carry).unanswered(pr)?.is_empty() {
            return Ok(None);
        }
        let entries = task.thread(&pr.into());
        let sha = Task::head(&entries);
        let mut turns = task.turns(carry);
        let lead = turns.reviews(pr, sha)?.get(task.judge(pr)).map(|lead| lead.decision);
        if lead == Some(Decision::Approve) {
            return Ok(None);
        }
        let ballots = turns.ballots(&pr.into(), sha, None)?;
        let objecting = turns.objectors(pr, sha, None)?;
        let Some(to) = task.developer(pr, &self.roster.fired) else {
            return Ok(None);
        };
        if objecting.iter().all(|(member, _)| *member == to) {
            return Ok(None);
        }
        let by: Vec<String> = objecting
            .iter()
            .map(|(member, role)| {
                let given = ballots.get(&(*member, *role)).map_or("", |v| v.name.as_str());
                self.reviewer(member, &RoleKey::from(*role), given)
            })
            .collect();
        let text = format!(
            "{}: {} asked for changes on {pr} at {}; every seat has answered it, so fold them into one push.\n\
             Findings: {}",
            task.id,
            by.join(", "),
            sha.map_or("", Sha::as_str),
            self.thread.display()
        );
        Ok(Some((to.to_owned(), text)))
    }

    /// A reviewer as a message names one: its position, and the name its verdict was `signed` with, else the task's
    /// name for `member`.
    fn reviewer(&self, member: &str, role: &RoleKey, signed: &str) -> String {
        let name = Some(signed)
            .filter(|name| !name.is_empty())
            .or_else(|| self.task.names.get(member).map(String::as_str))
            .filter(|name| !name.is_empty());
        match name {
            Some(name) => format!("{} ({name})", called(role.as_str())),
            None => called(role.as_str()).to_string(),
        }
    }

    /// `member`'s name on the task, else its role there, else its staff name, else its id.
    fn label<'m>(&'m self, member: &'m str) -> &'m str {
        let labels = [
            self.task.names.get(member).map(String::as_str),
            self.task.members.get(member).map(String::as_str),
            self.roster.by_session(member).map(|staff| staff.name.as_str()),
        ];
        let mut named = labels.into_iter().flatten().filter(|label| !label.is_empty());
        named.next().unwrap_or(member)
    }

    /// Whom the writer wakes with one SendMessage, and the words; the thread is the record. A standing team
    /// lead the turn names is on no task, so its staff name labels it. A PR merged or closed wakes no one, nor does one
    /// whose reviews are all in: the daemon tells its author. `told` were messaged already.
    fn notify(
        &self,
        carry: &mut dyn Carries<Error = CarryError>,
        told: &[String],
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let (task, pr) = (self.task, self.pr);
        let Some(turn) = task.turns(carry).turn(pr)? else {
            return Ok(());
        };
        if turn.who == Who::Merge {
            return Ok(());
        }
        let settled = task.settled.contains_key(pr);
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
        let short = turn.sha.as_ref().map_or("", ShortSha::short_sha);
        for member in wake.into_iter().filter(|member| !told.iter().any(|t| t == member)) {
            let label = self.label(member);
            out.print(format_args!(
                "notify {member} ({label}): your turn: {} at {short}\n",
                self.thread.display()
            ))?;
        }
        Ok(())
    }
}
