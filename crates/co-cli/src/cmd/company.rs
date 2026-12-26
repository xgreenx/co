//! `take`, `finish`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `pr`, `block` and `resolve`: task
//! actions on a task's members, plan rows, route, steps, verdicts, PRs and blockers.

#[macro_use]
mod handed;
mod assign;
mod diff;
mod finish;
mod first;
mod handover;
mod hold;
mod join;
mod leave;
mod link;
mod look;
mod merge;
mod plan;
mod push;
mod resolve;
mod route;
mod seat;
mod state;
mod step;
mod tag;
mod take;
mod unassign;
mod unhold;
mod verdict;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    fmt,
    io::{
        self,
        Write,
    },
    path::PathBuf,
    process::ExitCode,
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use clap::Subcommand;
use co_command::ghapp::{
    AppConfig,
    handed::ByDaemon,
};
use co_core::{
    Build,
    Config,
    Decision,
    MANAGER,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
    TaskId,
    Verdict,
    WATCHER,
    daemon::{
        Socket,
        ask,
    },
};
use co_github::{
    Carry,
    DaemonReads,
    Gh,
    Git,
    Lent,
    LoginFile as _,
    MainRow,
    PullRequest,
};
use co_ledger::{
    ConsentError,
    stages::{
        self,
        Stages,
        StagesRoute,
    },
};
use co_lints::Linted;
use co_messages::{
    envelope::{
        Kind,
        Outgoing,
        SendRoute,
        SentTo,
    },
    msg::taken::TakenRoute,
    question,
    queue::{
        HeldPr,
        HoldsRoute,
        Item,
        QueueCheck,
        Resolve,
        ResolveRoute,
        ReviewAsk,
    },
};
use co_review::{
    company::{
        Assignment,
        Company,
        CompanyError,
        Took,
    },
    finish::Closed,
    holds::{
        Holds,
        TellsStages,
    },
    last_row::{
        AfterEnded,
        LastRow,
    },
    next_piece::{
        PieceAsk,
        PieceRoute,
    },
    plan::{
        HandFile,
        Planned,
    },
    pr_row::{
        Mended,
        OpenRow,
        RowLine,
        RowOfPr,
    },
    split::Needs,
};
use co_store::{
    called::called,
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        Roster,
        Session,
    },
    spec::Spec,
    store::{
        ReadStore,
        Store,
    },
    task::{
        Task,
        TaskFile,
        Tasks as _,
    },
};
use co_watch::{
    event::ApprovedRoute,
    ownlogin::Refused,
};

pub use assign::AssignArgs;
pub use diff::DiffArgs;
pub use finish::FinishArgs;
pub use first::FirstArgs;
pub use handover::HandoverArgs;
pub use hold::HoldArgs;
pub use join::JoinArgs;
pub use leave::LeaveArgs;
pub use link::LinkArgs;
pub use look::LookArgs;
pub use merge::MergeArgs;
pub use plan::PlanArgs;
pub use push::{
    Landing,
    PushArgs,
    Pushing,
};
pub use resolve::ResolveArgs;
pub use route::RouteArgs;
pub use seat::SeatArgs;
pub use state::StateArgs;
pub use step::StepArgs;
pub use tag::TagArgs;
pub use take::TakeArgs;
pub use unassign::UnassignArgs;
pub use unhold::UnholdArgs;
pub use verdict::{
    VerdictArgs,
    VerdictReads,
};

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        msg::{
            ANSWER,
            Print,
            Sent,
        },
        question::BlockArgs,
        reading::AppReads,
    },
    main_head::MainHead,
};

handed! {
    /// `assign`, `take`, `finish`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `pr`, `block` and `resolve`:
    /// task actions, each variant a command of its own level.
    pub enum CompanyArgs {
        #[command(flatten)]
        Forward(ForwardArgs),
        Verdict(VerdictArgs),
        #[command(subcommand)]
        Pr(PrArgs),
        Block(BlockArgs),
        Resolve(ResolveArgs),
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

handed! {
    /// `assign`, `take`, `unassign`, `handover`, `plan`, `route` and `step`: forward steps on a task.
    pub enum ForwardArgs {
        Assign(AssignArgs),
        Take(TakeArgs),
        Finish(FinishArgs),
        Leave(Box<LeaveArgs>),
        Look(LookArgs),
        Unassign(UnassignArgs),
        Handover(HandoverArgs),
        Plan(PlanArgs),
        Route(RouteArgs),
        Step(StepArgs),
    }
}

handed! {
    /// A PR of a task.
    pub enum PrArgs {
        Diff(DiffArgs),
        #[command(visible_alias = "check")]
        State(StateArgs),
        Merge(MergeArgs),
        Push(PushArgs),
        Link(LinkArgs),
        Join(JoinArgs),
        Tag(TagArgs),
        Take(SeatArgs),
        First(FirstArgs),
        Hold(HoldArgs),
        Unhold(UnholdArgs),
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

impl TellsStages for &crate::Company<'_> {
    fn stages(&self) -> Option<Stages> {
        crate::Company::stages(self, None).ok()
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
        let asked = ask::<StagesRoute>(
            self.daemon()?,
            &stages::Ask {
                task: task.cloned(),
            },
            STAGES,
        );
        asked.map_err(|e| {
            Refusal::new(format!(
                "how far the subtasks are is not known yet, so ask again in a minute: {e}"
            ))
        })
    }

    /// [`crate::Company::acting`] with the verdicts that count, for a record that a merge judges again.
    pub(crate) fn judging<'s>(
        &'s self,
        store: &'s Store,
    ) -> Result<Company<'s>, Refusal> {
        Ok(Company {
            carry: Box::new(self.carry()?.map(Lent::lenient)),
            ..self.acting(store)?
        })
    }

    /// [`Company::acting`] for who only looks.
    pub(crate) fn looking(&self) -> Result<Company<'_, ReadStore>, Refusal> {
        self.over(&**self.reader()?)
    }

    /// [`crate::Company::looking`] for a look that decides nothing: without the daemon's answer it is shown all the same,
    /// under a line that says which earlier verdicts are not known.
    pub(crate) fn showing(&self) -> Result<Company<'_, ReadStore>, Refusal> {
        Ok(Company {
            carry: Box::new(self.carry()?.map(Lent::lenient)),
            ..self.looking()?
        })
    }

    /// [`crate::Company::looking`] with the verdicts that count.
    pub(crate) fn reviewing(&self) -> Result<Company<'_, ReadStore>, Refusal> {
        Ok(Company {
            carry: Box::new(self.carry()?),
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
            stages: Box::new(self),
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

    /// The company's App: the daemon hands out its tokens.
    pub(crate) fn app(&self) -> ByDaemon<Socket, Build> {
        let socket = self.socket().inspect_err(
            |error| tracing::debug!(%error, "co: no daemon to ask for a token"),
        );
        ByDaemon {
            daemon: socket.ok().cloned(),
            own: self.build().clone(),
        }
    }

    /// GitHub for a member's command: read as the App where that shows all, else by the daemon, which holds the owner's
    /// login.
    pub(crate) fn github(&self) -> Result<DaemonReads<Socket, Gh>, Refusal> {
        let named = AppConfig::named(self.build());
        let daemon = self
            .socket()
            .inspect_err(|error| tracing::debug!(%error, "co: no daemon to read GitHub"));
        Ok(DaemonReads {
            app: self.owners_github()?.app_alone(),
            // A company without an App has no accounts whose repositories the daemon could read for a member.
            daemon: daemon.ok().filter(|_| named).cloned(),
            open: (!self.env().login_closed())
                .then(|| self.owners_github())
                .transpose()?,
        })
    }

    /// GitHub through the main checkout's own `gh`, never a member's shim, read as the App where it is installed and on
    /// the owner's login for the rest: for what acts on that login, and for what no member's session starts.
    pub(crate) fn owners_github(&self) -> Result<Gh, Refusal> {
        let reads = AppReads {
            build: self.build().clone(),
            app: Arc::new(self.app()),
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
    pub(crate) fn pr_states(&self) -> Result<Option<DaemonReads<Socket, Gh>>, Refusal> {
        match self.copy_folder() {
            Some(_) => Ok(None),
            None => self.github().map(Some),
        }
    }

    /// Which earlier verdicts count at a PR's commit, as the daemon tells it; none on a `CO_STORE` folder, whose PRs
    /// GitHub does not hold.
    pub(crate) fn carry(&self) -> Result<Option<Lent<'_>>, Refusal> {
        Ok(match self.copy_folder() {
            Some(_) => None,
            None => Some(Lent::new(self.daemon()?, Carry::monotonic())),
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
        let wrote = |member: &str| {
            author.is_some_and(|author| author == self.task.member_id(member))
        };
        ask.pr == *self.pr
            && (wrote(&ask.sender) || ask.sender == WATCHER && !wrote(reviewer))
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

    fn write_note_tasks(
        &self,
        store: &Store,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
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
        planned
            .iter()
            .try_for_each(|planned| post.planned(&co, id, planned))
    }
}

impl crate::Company<'_> {
    /// Sends `text` to `member`, a session id, as `kind`: who got it and whose session rang.
    fn send(&self, member: &str, text: String, kind: Kind) -> Result<SentTo, Refusal> {
        let outgoing = Outgoing {
            address: member.to_owned(),
            text,
            kind,
            no_deadline: false,
            merge: None,
        };
        Ok(ask::<SendRoute>(self.daemon()?, &outgoing, ANSWER)?)
    }

    /// Sends `text` to `member` as `kind`. Answers who got it with which message.
    pub(crate) fn tell(
        &self,
        member: &str,
        text: String,
        kind: Kind,
    ) -> Result<String, Refusal> {
        let sent = self.send(member, text, kind)?;
        let names: Vec<&str> = sent.to.iter().map(|to| to.name.as_str()).collect();
        Ok(format!("{} with {}", names.join(", "), sent.id))
    }
}

/// The messages a write sends as the caller's own over `msg.send`, once it landed: each rings a live session and
/// waits in a down one's inbox. What came of them is printed to `out`.
struct Post<'p, 'c> {
    place: &'p crate::Company<'c>,
    out: &'p mut dyn Write,
}

impl Post<'_, '_> {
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
        let sent = self.place.send(member, text, kind)?;
        self.out.print(Sent {
            address: member,
            sent: &sent,
        })
    }

    /// Ends each open ask `asked` holds with `verdict` and prints which it settled. Its sender gets a `changes` in a
    /// notice, and so an approve of what `reviewer` had asked to change, which asks for a note; any other approve marks
    /// the ask taken, since the daemon tells of the last one. The watcher reads no answer, so its ask is marked too.
    fn answer(
        &mut self,
        asked: &Asked<'_>,
        reviewer: &str,
        verdict: &Verdict,
    ) -> Result<(), Refusal> {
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
            if review.sender == WATCHER
                || (verdict.decision == Decision::Approve && !corrected)
            {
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
            task_id,
            member,
            name,
            ..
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

    /// Tells the task's team leads but `taker`, else its managers, as `co`'s staff names them, that `taker` took
    /// `row`, and the member it named, where that is another.
    fn taken(
        &mut self,
        co: &Company<'_>,
        took: &Took,
        taker: &str,
    ) -> Result<(), Refusal> {
        let Took { task, row, .. } = took;
        let staff = co.store.roster()?;
        let label = staff
            .by_session(taker)
            .map(|member| member.name.as_str())
            .or_else(|| task.names.get(taker).map(String::as_str))
            .filter(|name| !name.is_empty())
            .unwrap_or(taker);
        let with = took
            .with()
            .map(|with| format!(", and with it {with}"))
            .unwrap_or_default();
        let text = format!("{}: {label} took row {}{with}.", task.id, row.id());
        let above = Post::above(task, &staff, taker);
        for member in &above {
            self.tell(member, text.clone(), Kind::Notice)?;
        }
        let was = row.taken_from().and_then(|name| staff.member(name));
        let named = was.map(|member| member.session.as_str());
        if let Some(member) =
            named.filter(|member| *member != taker && !above.contains(member))
        {
            self.tell(member, format!("{text} It named you."), Kind::Notice)?;
        }
        Ok(())
    }

    /// The team leads of `task` but `writer`, else its managers, without those who have left.
    fn above<'t>(task: &'t Task, roster: &Roster, writer: &str) -> Vec<&'t str> {
        let holding = |role: &str| -> Vec<&'t str> {
            let members = task.members.iter().filter(|(member, held)| {
                *held == role && *member != writer && roster.left(member).is_none()
            });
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
    fn last_row(
        &mut self,
        co: &mut Company<'_>,
        id: &TaskId,
        member: &str,
        ended: &[String],
    ) {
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
        let writer = Writer::of(&task, &co.session);
        if writer.leads && writer.session == member {
            return Ok(());
        }
        let Some(last) = co.last_row(id, member, ended)? else {
            return Ok(());
        };
        // One whose rows ended hears the free ones with that.
        if ended.is_empty() {
            self.tell_free(
                co,
                member,
                format!("{id}: no other row of yours is left to work on."),
            )?;
        }
        let roster = co.store.roster()?;
        self.notify_last_row(&task, &roster, &writer, &last)
    }

    /// Prints `last` for a writer who leads `task`, else notifies its leads or managers.
    fn notify_last_row(
        &mut self,
        task: &Task,
        roster: &Roster,
        writer: &Writer,
        last: &LastRow,
    ) -> Result<(), Refusal> {
        let text = format!("{}: {last}", task.id);
        if writer.leads {
            return self.out.print(format_args!("{text}\n"));
        }
        for lead in Post::above(task, roster, &writer.session) {
            self.tell(lead, text.clone(), Kind::Notice)?;
        }
        Ok(())
    }

    /// Tells `member` `first` and the free rows it can take now, or with none the merged pull requests to read, which
    /// wakes it; the writer reads it as a line of this
    /// command's output.
    fn tell_free(
        &mut self,
        co: &Company<'_>,
        member: &str,
        first: String,
    ) -> Result<(), Refusal> {
        let roster = co.store.roster()?;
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

    /// Records that `pr` repairs `mended`, says for which rows it is so, and tells the author of the merged one. The link
    /// has landed, so a message that fails is only said.
    fn mends(
        &mut self,
        co: &mut Company<'_>,
        task: &TaskId,
        pr: &PullRequestRef,
        mended: &Mended,
    ) -> Result<(), Refusal> {
        let new = co.mends(task, pr, mended)?;
        let (merged, rows) = (&mended.pr, mended.rows.join(", "));
        self.out.print(format_args!(
            "{pr} mends {merged}, and is for {rows} as that was.\n"
        ))?;
        if new && mended.author != co.session.id {
            let text = format!("{pr} mends your {merged}, for {rows} of {task}.");
            Post::landed(
                self.tell(&mended.author, text, Kind::Notice),
                format!("the notice to {}", mended.author),
            );
        }
        Ok(())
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
        self.out
            .print(format_args!("{}", RowLine { task, pr, row }))?;
        if let RowOfPr::Taken(taken) = row {
            self.taken(co, taken, taken.task.member_id(&co.session.id))?;
        }
        Ok(())
    }

    /// Prints each question of `read` about entries that need a yes before the merge. The link has landed, so what was
    /// not read is only said.
    fn unagreed(
        &mut self,
        read: Result<Vec<String>, ConsentError>,
    ) -> Result<(), Refusal> {
        match read {
            Ok(questions) => questions
                .iter()
                .try_for_each(|question| self.out.print(format_args!("{question}\n"))),
            Err(error) => self.out.print(format_args!(
                "whether something in it needs a yes before it merges is not known: {error}\n"
            )),
        }
    }

    /// Prints the places of `pr` that the lints refuse, which keep it a draft, and gives all that the lints say. The link
    /// has landed, so a daemon that doesn't tell is only said.
    fn linted(&mut self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        let read = self.place.linted(pr);
        let (linted, rules) =
            match read.and_then(|read| Ok((read, self.place.lint_rules()?))) {
                Ok((Some(linted), rules)) => (linted, rules),
                Ok((None, _)) => return Ok(None),
                Err(why) => {
                    self.out
                        .print(format_args!("the lints did not look at it: {why}\n"))?;
                    return Ok(None);
                }
            };
        let request = &pr.reference;
        if let Some(refused) = linted.refused(&rules) {
            self.out.print(format_args!(
                "{request} stays a draft until each of these is mended:\n{refused}"
            ))?;
        }
        if let Some(unread) = linted.unread() {
            self.out.print(format_args!(
                "the lints did not read all of {request}:\n{unread}"
            ))?;
        }
        Ok(Some(linted))
    }

    /// Prints the route `url`'s link gave `task`, which had none, and tells its team leads, else its managers, but
    /// `linker`, how its manager sets another. The link has landed, so a message that fails is only said.
    fn routed(
        &mut self,
        task: &Task,
        url: &PullRequestRef,
        linker: &str,
    ) -> Result<(), Refusal> {
        let Some(route) = &task.route else {
            return Ok(());
        };
        let id = &task.id;
        let keys = route
            .answers
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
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
    fn planned(
        &mut self,
        co: &Company<'_>,
        id: &TaskId,
        planned: &Planned,
    ) -> Result<(), Refusal> {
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
        let spec: Spec = co
            .store
            .text(id.as_str(), TaskFile::Spec)?
            .parse()
            .unwrap_or_default();
        if !featureless.is_empty() && !spec.features().is_empty() {
            self.out.print(format_args!(
                "{id}: rows {} say nothing of a feature: name in the column `feature` the one each builds, or `–` \
                 for none.\n",
                featureless.join(", ")
            ))?;
        }
        let undone = planned.undone(&task, &Roster::of(co.store)?);
        self.out.print(
            undone
                .iter()
                .map(|line| format!("{id}: {line}\n"))
                .collect::<String>(),
        )?;
        let astray = planned.astray(&task, &co.store.tasks()?.tasks);
        self.out.print(
            astray
                .iter()
                .map(|line| format!("{id}: {line}\n"))
                .collect::<String>(),
        )?;
        self.brief_changed(co, id, planned)?;
        if !planned.owes.is_empty() {
            let asks =
                co.asks_split(id, &planned.owes, (&planned.before, &planned.after));
            let told = format_args!(
                "The rows stand, and the next write of the plan answers:\n{asks}\n"
            );
            self.out.print(told)?;
        } else if co.config.routing.asks_split {
            self.out.print(Needs::of(&planned.before, &planned.after))?;
        }
        for apart in co.apart(id, planned)? {
            self.out.print(apart)?;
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
    fn brief_changed(
        &mut self,
        co: &Company<'_>,
        id: &TaskId,
        planned: &Planned,
    ) -> Result<(), Refusal> {
        let task = co.store.load(id.as_str())?;
        for changed in planned.changed(&task, task.member_of(&co.session)) {
            let sent = match changed.new {
                true => co
                    .brief(id, &changed.member, Some(&changed.whole()))
                    .map_err(Refusal::from)
                    .and_then(|text| self.tell(&changed.member, text, Kind::Ask)),
                false => self.tell(
                    &changed.member,
                    co.rows_changed(&task, &changed.rows),
                    Kind::Notice,
                ),
            };
            Post::landed(sent, format!("the brief to {} on {id}", changed.member));
        }
        Ok(())
    }

    /// Asks each owner of a row the write ended as done for a note and its clean-up, in a notice, or in a line of this
    /// command's output for the writer. One with no row to work on now hears the free ones too ([`Post::tell_free`]), and
    /// the leads of one left without a row hear it.
    fn rows_ended(
        &mut self,
        co: &mut Company<'_>,
        id: &TaskId,
        closed: &Closed,
    ) -> Result<(), Refusal> {
        let roster = co.store.roster()?;
        let ended = closed.planned.ended(&roster);
        if ended.is_empty() {
            return Ok(());
        }
        let task = &closed.task;
        let writer = Writer::of(task, &co.session);
        let skip_last = writer.leads.then_some(writer.session.as_str());
        let after = co
            .after_ended(id, &ended, skip_last, closed.questions.clone())
            .or_else(|error| {
                let what = format!(
                    "the word to the leads of {id} that a member has no row left"
                );
                Post::landed(Err(error.into()), what);
                let busy = co.busy(&roster)?;
                Ok::<_, CompanyError>(AfterEnded {
                    busy,
                    last: BTreeMap::new(),
                })
            })?;
        for ended in ended {
            let text = format!("{id} {ended}");
            match (
                after.busy.contains_key(&ended.member),
                ended.member == co.session.id,
            ) {
                (false, _) => self.tell_free(co, &ended.member, text)?,
                (true, true) => self.out.print(format_args!("{text}\n"))?,
                (true, false) => self.tell(&ended.member, text, Kind::Notice)?,
            }
            if let Some(last) = after.last.get(&ended.member) {
                let told = self.notify_last_row(task, &roster, &writer, last);
                Post::landed(
                    told,
                    format!(
                        "the word to the leads of {id} that {} has no row left",
                        ended.member
                    ),
                );
            }
        }
        Ok(())
    }
}

/// The member of a task that a command writes for.
struct Writer {
    /// Its session as the task names it, else its own.
    session: String,
    /// Whether it leads or manages the task.
    leads: bool,
}

impl Writer {
    fn of(task: &Task, session: &Session) -> Writer {
        let session = task.member_of(session).unwrap_or(&session.id);
        let role = task.members.get(session).map(String::as_str);
        Writer {
            session: session.to_owned(),
            leads: matches!(role, Some(TEAM_LEAD | MANAGER)),
        }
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
