//! `take`, `finish`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `pr`, `block` and `resolve`: task
//! actions on a task's members, plan rows, route, steps, verdicts, PRs and blockers.

#[macro_use]
mod handed;

mod action;
mod apart;
mod assign;
pub(crate) mod brief;
pub mod design;
mod diff;
mod finish;
mod first;
mod form;
mod hand;
mod hand_up;
mod handover;
mod helped;
mod hold;
mod join;
mod judged_by;
pub(crate) mod land;
mod latest;
mod leave;
mod link;
mod look;
mod merge;
mod open;
mod own_words;
mod pass;
mod plan;
mod point;
mod push;
pub(crate) mod reply;
mod resolve;
mod rounds;
mod route;
mod row_code;
mod row_lines;
mod says;
pub(crate) mod seat;
pub(crate) mod shape;
mod state;
mod step;
mod summary;
mod tag;
mod take;
pub mod theirs;
mod unassign;
mod unhold;
mod verdict;

use std::{
    collections::BTreeSet,
    convert::Infallible,
    fmt,
    io::{
        self,
        Write,
    },
    process::ExitCode,
    slice,
    str::FromStr,
};

use clap::Subcommand;
use co_core::{
    Decision,
    MANAGER,
    NamesChange,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
    TaskId,
    Verdict,
    WATCHER,
    daemon::ask,
};
use co_github::PullRequest;
use co_ledger::ConsentError;
use co_lints::Linted;
use co_messages::{
    envelope::{
        Kind,
        Outgoing,
        SendRoute,
        SentTo,
    },
    msg::taken::TakenRoute,
    queue::{
        Item,
        QueueCheck,
        Resolve,
        ResolveRoute,
        ReviewAsk,
    },
};
use co_review::{
    answers::{
        AskedAt,
        ToldAuthor,
    },
    at_rest::MovesRoute,
    company::{
        Assignment,
        Company,
        Took,
    },
    finish::Closed,
    next_piece::{
        PieceAsk,
        PieceRoute,
    },
    own_piece::ActOn,
    plan::{
        Changed,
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
    Plan,
    Row,
    called::called,
    order::Subtask,
    roster::{
        Roster,
        Session,
    },
    spec::{
        SERVES_NONE,
        Spec,
    },
    store::Store,
    task::{
        Named as _,
        Task,
        TaskFile,
        Tasks as _,
        Voice,
    },
};
use co_watch::event::ApprovedRoute;

pub use action::ActionArgs;
pub use apart::ApartArgs;
pub use assign::AssignArgs;
pub use design::DesignArgs;
pub use diff::DiffArgs;
pub use finish::FinishArgs;
pub use first::FirstArgs;
pub use form::Forms;
pub use hand::{
    HandArgs,
    Step,
    Writes,
};
pub use hand_up::HandUpArgs;
pub use handover::HandoverArgs;
pub use helped::HelpedArgs;
pub use hold::HoldArgs;
pub(crate) use join::Taking;
pub use join::{
    JoinArgs,
    Reached,
};
pub use land::LandArgs;
pub use latest::WordsArgs;
pub use leave::LeaveArgs;
pub use link::LinkArgs;
pub use look::LookArgs;
pub use merge::MergeArgs;
pub use open::OpenArgs;
pub use pass::PassArgs;
pub use plan::PlanArgs;
pub use point::PointArgs;
pub use push::{
    Landing,
    PushArgs,
    Pushing,
};
pub use reply::{
    Replies,
    ReplyArgs,
    ReplyAsk,
    ReplyRoute,
};
pub use resolve::ResolveArgs;
pub use route::RouteArgs;
pub use says::SaysArgs;
pub use seat::{
    SeatArgs,
    SeatLeaveArgs,
};
pub use shape::{
    LookTurns,
    ShapeArgs,
    Today,
};
pub use state::StateArgs;
pub use step::StepArgs;
pub use summary::SummaryArgs;
pub use tag::TagArgs;
pub(crate) use take::OpenedRow;
pub use take::TakeArgs;
pub use theirs::{
    LetsIn,
    TheirsArgs,
    TheirsAsk,
    TheirsRoute,
};
pub use unassign::UnassignArgs;
pub use unhold::UnholdArgs;
pub use verdict::{
    Leaves,
    ReviewsIn,
    VerdictArgs,
    VerdictReads,
};

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        ledger::decision::PutDifferences,
        msg::{
            ANSWER,
            Print,
            Sent,
        },
        question::BlockArgs,
        slack::news::ThreadRows,
    },
};

handed! {
    /// `assign`, `take`, `finish`, `unassign`, `handover`, `plan`, `route`, `step`, `verdict`, `change`, `pr`, `block` and
    /// `resolve`: task actions, each variant a command of its own level.
    pub enum CompanyArgs {
        #[command(flatten)]
        Forward(ForwardArgs),
        Verdict(VerdictArgs),
        #[command(subcommand)]
        Change(ChangeArgs),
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
    /// `action`, `assign`, `take`, `unassign`, `handover`, `plan`, `route`, `summary` and `step`: forward steps on a task.
    pub enum ForwardArgs {
        Action(ActionArgs),
        Assign(AssignArgs),
        Take(TakeArgs),
        Finish(FinishArgs),
        Leave(Box<LeaveArgs>),
        Look(LookArgs),
        Shape(ShapeArgs),
        Unassign(UnassignArgs),
        Handover(HandoverArgs),
        Plan(Box<PlanArgs>),
        Route(RouteArgs),
        Point(PointArgs),
        Summary(SummaryArgs),
        Step(StepArgs),
    }
}

handed! {
    /// A change of a task: a branch that its reviewers read, by its number.
    pub enum ChangeArgs {
        Open(OpenArgs),
        Take(SeatArgs),
        Leave(SeatLeaveArgs),
        Merge(LandArgs),
    }
}

handed! {
    /// A PR of a task.
    pub enum PrArgs {
        Design(DesignArgs),
        Diff(DiffArgs),
        #[command(visible_alias = "check")]
        State(StateArgs),
        Merge(MergeArgs),
        Push(PushArgs),
        Hand(HandArgs),
        Link(LinkArgs),
        Join(JoinArgs),
        Tag(TagArgs),
        Pass(PassArgs),
        Helped(HelpedArgs),
        Take(SeatArgs),
        Leave(SeatLeaveArgs),
        First(FirstArgs),
        Apart(ApartArgs),
        Says(SaysArgs),
        Words(WordsArgs),
        Reply(ReplyArgs),
        Theirs(TheirsArgs),
        Hold(HoldArgs),
        Unhold(UnholdArgs),
        HandUp(HandUpArgs),
    }
}

/// The asks for a review of a PR which the reviewer's verdict there answers: its author's and the watcher's.
struct Asked<'a> {
    task: &'a Task,
    pr: &'a PullRequestRef,
    /// Who hears of the verdict at the end of the round, where that brings it.
    hears: Option<&'a str>,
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
        self.post(&Outgoing {
            address: member.to_owned(),
            text,
            kind,
            about: None,
        })
    }

    fn post(&self, outgoing: &Outgoing) -> Result<SentTo, Refusal> {
        Ok(ask::<SendRoute>(self.daemon()?, outgoing, ANSWER)?)
    }

    /// Sends `outgoing`. Answers who got it with which message.
    pub(crate) fn deliver(&self, outgoing: &Outgoing) -> Result<String, Refusal> {
        self.post(outgoing).map(|sent| sent.receipt())
    }

    /// Sends `text` to `member` as `kind`. Answers who got it with which message.
    pub(crate) fn tell(
        &self,
        member: &str,
        text: String,
        kind: Kind,
    ) -> Result<String, Refusal> {
        self.send(member, text, kind).map(|sent| sent.receipt())
    }
}

/// Rows of a task that a message is about; none of them where it is about the task alone.
struct Rows<'t> {
    task: &'t Task,
    rows: &'t [String],
}

impl<'t> Rows<'t> {
    /// `task` alone.
    fn none(task: &'t Task) -> Rows<'t> {
        Rows { task, rows: &[] }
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

    /// Sends `text` as `kind` to the [`Post::reader`] of `rows`.
    fn tell_piece(
        &mut self,
        co: &Company<'_>,
        rows: Rows<'_>,
        text: String,
        kind: Kind,
    ) -> Result<(), Refusal> {
        let me = rows.task.member_id(&co.session.id);
        let reader = Post::reader(co, rows)?;
        self.tell_reader(me, &reader, text, kind)
    }

    /// Sends `text` as `kind` to `reader`; a caller `me` who is that one reads it in this command's output.
    fn tell_reader(
        &mut self,
        me: &str,
        reader: &str,
        text: String,
        kind: Kind,
    ) -> Result<(), Refusal> {
        match reader == me {
            true => self.out.print(format_args!("{text}\n")),
            false => self.tell(reader, text, kind),
        }
    }

    /// Where a word about `rows` of `task` is read: at the first open one that is not the caller's, or by the lead who has it;
    /// else by the task's lead.
    fn reader(
        co: &Company<'_>,
        Rows { task, rows }: Rows<'_>,
    ) -> Result<String, Refusal> {
        let me = task.member_id(&co.session.id);
        let plan = co.store.plan(&task.id)?;
        let roster = co.store.roster()?;
        let at = rows.iter().find_map(|row| {
            let open = plan.open_row(row)?;
            match task.holder(&open, &roster) {
                Some(holder) if holder.session == me => None,
                _ => Some(task.reader_of(&open, &format!("{}/{row}", task.id), &roster)),
            }
        });
        if let Some(at) = at {
            return Ok(at);
        }
        Ok(task.lead(&co.gone()?).unwrap_or(MANAGER).to_owned())
    }

    /// Tells in a notice that `row` of `task` is over, which was `member`'s: that member where they lead work, else the task's
    /// lead. A worker is written to at open rows alone, so the caller reads who was not told, and how to reach them.
    fn tell_over(
        &mut self,
        co: &Company<'_>,
        task: &Task,
        (row, member): (&Subtask, &str),
        text: String,
    ) -> Result<(), Refusal> {
        let roster = co.store.roster()?;
        let staffed = roster.by_session(member);
        let is_lead =
            staffed.is_some_and(|one| [MANAGER, TEAM_LEAD].contains(&one.role.as_str()));
        if is_lead || task.heads().any(|head| head == member) {
            return self.tell(member, text, Kind::Notice);
        }
        let name = staffed
            .map(|one| one.name.as_str())
            .or_else(|| task.names.get(member).map(String::as_str))
            .unwrap_or(member);
        self.out.print(format_args!(
            "{name} was not told that {row} is over: a row that is over takes no message. If their chat still works on it, open \
             the row again, `co msg send {row}`, and end it once they have answered.\n"
        ))?;
        self.tell_piece(co, Rows::none(task), text, Kind::Notice)
    }

    /// Prompts whoever goes on with the open request `pr`, at the row that it is for, with `text`; else the lead of its task,
    /// or the manager where no open task links it.
    fn tell_author(
        &mut self,
        co: &Company<'_>,
        pr: &PullRequestRef,
        text: String,
    ) -> Result<(), Refusal> {
        let tasks = co.store.tasks()?;
        let linked = tasks.iter().rows_for(pr).next();
        match linked {
            Some((task, rows)) => {
                self.tell_piece(co, Rows { task, rows }, text, Kind::Prompt)
            }
            None => self.tell(MANAGER, text, Kind::Prompt),
        }
    }

    /// Sends `text` to `member`, an action, a team lead or the manager, as `kind` and prints who got it.
    fn tell(&mut self, member: &str, text: String, kind: Kind) -> Result<(), Refusal> {
        let sent = self.place.send(member, text, kind)?;
        self.out.print(Sent {
            address: member,
            sent: &sent,
        })
    }

    /// Ends each open ask `asked` holds with `verdict` and prints which it settled. The ask is marked taken where the daemon
    /// tells its sender: of `changes` at the end of the round, of an approve once the last one came. In a notice its sender
    /// gets `changes` that no round brings them, and an approve of what `reviewer` had asked to change, which asks for a
    /// note. The watcher reads no answer, so its ask is marked too.
    fn answer(
        &mut self,
        asked: &Asked<'_>,
        reviewer: &str,
        verdict: &Verdict,
    ) -> Result<(), Refusal> {
        let mut text = format!("{}: {}", asked.task.id, Recorded(asked.task, verdict));
        let corrected =
            asked
                .task
                .corrected(asked.pr, Voice::of(reviewer, verdict), &verdict.role);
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
            let is_told = match verdict.decision {
                Decision::Approve => !corrected,
                Decision::Changes => {
                    asked.hears == Some(asked.task.member_id(&review.sender))
                }
            };
            if review.sender == WATCHER || is_told {
                ask::<TakenRoute>(self.place.daemon()?, &id, ANSWER)?;
            } else {
                let answer = Resolve::Re {
                    item: id,
                    to: review.sender,
                    text: text.trim_end().to_owned(),
                    notice: true,
                    ask: None,
                    files: Vec::new(),
                    about: None,
                };
                ask::<ResolveRoute>(self.place.daemon()?, &answer, ANSWER)?;
            }
            self.out.print(format_args!(
                "settled: ask {id} from {from}; if it asks more than this review, answer that too\n",
            ))?;
        }
        Ok(())
    }

    /// Briefs the lead who joined `task` by `assignment` with an ask, and tells each other team lead of the task in a notice. A
    /// worker reads what the task is with the row that they take. The assignment has landed, so a message that fails is only said.
    fn joined(&mut self, co: &Company<'_>, task: &Task, assignment: &Assignment<'_>) {
        let Assignment {
            task_id,
            member,
            name,
            ..
        } = *assignment;
        let role = task.members.get(member).map_or("", String::as_str);
        if [MANAGER, TEAM_LEAD].contains(&role) {
            let briefed = co
                .brief(task_id, member, None)
                .map_err(Refusal::from)
                .and_then(|brief| self.tell(member, brief.text, brief.kind));
            Post::landed(briefed, format!("the brief to {member} on {}", task.id));
        }
        for lead in task.team_leads().filter(|lead| *lead != member) {
            let text = format!("{name} joined {} as {}.", task.id, called(role));
            Post::landed(
                self.tell(lead, text, Kind::Notice),
                format!("the notice to {lead} that {name} joined {}", task.id),
            );
        }
    }

    /// Tells the task's lead that `taker`, by the staff's name, took a row that named another member.
    fn taken(
        &mut self,
        co: &Company<'_>,
        took: &Took,
        taker: &str,
    ) -> Result<(), Refusal> {
        let Took { task, row, .. } = took;
        let staff = co.store.roster()?;
        let was = row.taken_from().and_then(|name| staff.member(name));
        let Some(named) = was.filter(|member| member.session != taker) else {
            return Ok(());
        };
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
        let text = format!(
            "{}: {label} took row {}{with}. It named {}.",
            task.id,
            row.id(),
            named.name
        );
        self.tell_piece(co, Rows::none(task), text, Kind::Notice)
    }

    /// Tells `member`, whose pull request was linked to `id`, the free rows where it has none left to start, once for
    /// its rows; one who leads `id` hears nothing. The link has landed, so a failure is only said.
    fn last_row(&mut self, co: &mut Company<'_>, id: &TaskId, member: &str) {
        let told = self.tell_last_row(co, id, member);
        Post::landed(
            told,
            format!("the word to {member} that it has no row left on {id}"),
        );
    }

    fn tell_last_row(
        &mut self,
        co: &mut Company<'_>,
        id: &TaskId,
        member: &str,
    ) -> Result<(), Refusal> {
        let task = co.store.load(id.as_str())?;
        let writer = Writer::of(&task, &co.session);
        if writer.leads && writer.session == member {
            return Ok(());
        }
        if !co.last_row(id, member)? {
            return Ok(());
        }
        self.tell_free(
            co,
            format!("{id}: no other row of yours is left to work on."),
        )
    }

    /// Prints `first` and the free rows that the caller can take now, `first` alone to one put to rest.
    fn tell_free(&mut self, co: &Company<'_>, first: String) -> Result<(), Refusal> {
        let roster = co.store.roster()?;
        let Some(standing) = roster.by_session(&co.session.id) else {
            return Ok(());
        };
        if roster.rest_of(&standing.name).is_some() {
            return self.out.print(format_args!("{first}\n"));
        }
        // The log has it that this was said, whatever the free rows come to.
        self.out.print(format_args!("{first}"))?;
        let moves = ask::<MovesRoute>(self.place.daemon()?, &(), ANSWER)?;
        let free = co.free_rows(standing, &moves)?;
        self.out.print(format_args!(" {free}\n"))
    }

    /// Records which rows of `task`'s plan `pr` is for, each of `named` or the linker's only open one, and says them.
    fn rows_of(
        &mut self,
        co: &mut Company<'_>,
        task: &TaskId,
        pr: &impl NamesChange,
        named: Vec<OpenRow>,
    ) -> Result<(), Refusal> {
        if named.is_empty() {
            return self.row_of(co, task, pr, None);
        }
        named
            .into_iter()
            .try_for_each(|row| self.row_of(co, task, pr, Some(row)))
    }

    /// Records that `pr` repairs `mended`, says for which rows it is so, and tells the lead of its task. The link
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
            let text = format!("{pr} mends {merged}, for {rows} of {task}.");
            let told = co
                .store
                .load(task.as_str())
                .map_err(Refusal::from)
                .and_then(|task| {
                    self.tell_piece(co, Rows::none(&task), text, Kind::Notice)
                });
            Post::landed(told, format!("the notice that {pr} mends {merged}"));
        }
        Ok(())
    }

    /// Records which row of `task`'s plan `pr` is for, `named` or the linker's only open one, and says it, or asks for it.
    fn row_of(
        &mut self,
        co: &mut Company<'_>,
        task: &TaskId,
        pr: &impl NamesChange,
        named: Option<OpenRow>,
    ) -> Result<(), Refusal> {
        let row = &co.row_of(task, pr, named)?;
        self.out.print(RowLine {
            task,
            change: &pr.name(),
            row,
        })?;
        if let RowOfPr::Taken(taken) = row {
            let staff = co.store.roster()?;
            let member = staff.by_session(&co.session.id);
            let rows = [&taken.row].into_iter().chain(&taken.joined).map(Row::id);
            self.place.given_rows(co.store, member, task, rows);
            self.puts_points(co, task, taken.row.id())?;
            // Its member answered the points by themself already, with the link.
            self.out.print(co.word_told(task, [taken.row.id()])?)?;
            self.taken(co, taken, taken.task.member_id(&co.session.id))?;
        }
        Ok(())
    }

    /// Asks the owner about each point that `row` of `task`, taken just now, builds otherwise than he said, and says so. The
    /// row is taken whether or not he could be asked.
    fn puts_points(
        &mut self,
        co: &mut Company<'_>,
        task: &TaskId,
        row: &str,
    ) -> Result<(), Refusal> {
        match co.put_points(task, row, self.place, false) {
            Ok(put) => self.out.print(put),
            Err(why) => self.out.print(format_args!(
                "{task}/{row}: the owner was not asked about what it changes ({why}). It rests until `co point {task} {row} \
                 \"<point>=<answer>\"` asks him.\n"
            )),
        }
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
        if let Some(by_hand) = linted.by_hand() {
            self.out.print(format_args!(
                "look at these by hand in {request}, which no lint tries:\n{by_hand}"
            ))?;
        }
        Ok(Some(linted))
    }

    /// Prints the route `url`'s link gave `task`, which had none, and tells its team leads, else its managers, but
    /// `linker`, how its manager sets another. The link has landed, so a message that fails is only said.
    fn routed(
        &mut self,
        task: &Task,
        url: &impl NamesChange,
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
        for member in task.leading(|member| member != linker) {
            Post::landed(
                self.tell(member, text.clone(), Kind::Notice),
                format!("the notice to {member} that {url} routed {id}"),
            );
        }
        Ok(())
    }

    /// Prints what the author of the request at `at` is asked, and tells the task's leads, but the author, of the points of
    /// the owner that wait for his yes now. The managers hear of each question from the daemon.
    fn asked(
        &mut self,
        co: &Company<'_>,
        at: AskedAt<'_>,
        told: &ToldAuthor,
    ) -> Result<(), Refusal> {
        self.out.print(&told.text)?;
        for left in &told.left {
            self.out.print(format_args!("{left}\n"))?;
        }
        if told.changed.is_empty() {
            return Ok(());
        }
        let changed: String = told
            .changed
            .iter()
            .map(|point| format!("\n- {point}"))
            .collect();
        let pr = at.pr;
        let text = format!(
            "**{pr} would build a part of what the owner asked for otherwise. It is not approved before he says yes:**\
             {changed}"
        );
        self.out.print(format_args!("{text}\n"))?;
        let task = co.store.load(at.task_id)?;
        let author = task.member_id(&co.session.id);
        let leads = task.leads_at_work(&co.gone()?).into_iter();
        for lead in leads.filter(|lead| *lead != author) {
            Post::landed(
                self.tell(lead, text.clone(), Kind::Notice),
                format!("the notice to {lead} of what {pr} changes"),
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
        if let Some(takes_over) = planned.takes_over() {
            self.out.print(format_args!("{id}: {takes_over}\n"))?;
        }
        for (row, pr) in &planned.audits {
            self.out.print(format_args!(
                "{pr}, the design of {id}/{row}, has a seat for a security auditor too now: the row names what one reads.\n"
            ))?;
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
        if !featureless.is_empty()
            && (!spec.features().is_empty() || co.asks_before_code())
        {
            let text = format!(
                "{id}: rows {} say nothing of a feature: name in the column `feature` the one each builds, or \
                 `{SERVES_NONE}` where it builds nothing of the owner's. What the owner asked for reaches a pull request by the feature of its row alone.",
                featureless.join(", ")
            );
            self.out.print(format_args!("{text}\n"))?;
            // A lead that writes the plan has read it here.
            if task.role_of(&co.session) != Some(TEAM_LEAD) {
                let writer = task.member_id(&co.session.id);
                let leads = task.leads_at_work(&co.gone()?).into_iter();
                for lead in leads.filter(|lead| *lead != writer) {
                    Post::landed(
                        self.tell(lead, text.clone(), Kind::Notice),
                        format!("the notice to {lead} of rows without a feature"),
                    );
                }
            }
        }
        let undone = planned.undone(&task, &Roster::of(co.store)?);
        self.out.print(
            undone
                .iter()
                .map(|line| format!("{id}: {line}\n"))
                .collect::<String>(),
        )?;
        let tasks = co.store.tasks()?.tasks;
        let astray = planned.astray(&task, &tasks);
        self.out.print(
            astray
                .iter()
                .map(|line| format!("{id}: {line}\n"))
                .collect::<String>(),
        )?;
        let bonds = co.bonds_told(&tasks, id, planned)?;
        self.out.print(
            bonds
                .iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>(),
        )?;
        // The rows of a merged design stand as it has them, so their lead says it afterwards.
        if let Some(rows) = co.unshared(id, (&planned.before, &planned.after))? {
            self.out.print(format_args!("{rows}\n"))?;
        }
        self.tell_thread_left(co, &task, planned)?;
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
        if !planned.worded.is_empty() {
            let tell = |notice: &Outgoing| self.place.deliver(notice);
            let put = PutDifferences {
                store: co.store.reading(),
                build: co.build,
                tell: &tell,
                daemon: self.place.daemon(),
                task: None,
            };
            let put = put.put(&planned.worded, &planned.differs)?;
            self.out.print(put)?;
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

    /// Says that a row whose end the thread of a message of `task` waits for is open no more in the plan, where nothing ended
    /// it: to the writer, and to the managers, who name another.
    fn tell_thread_left(
        &mut self,
        co: &Company<'_>,
        task: &Task,
        planned: &Planned,
    ) -> Result<(), Refusal> {
        let [before, after] =
            [&planned.before, &planned.after].map(|text| Plan::from(text.as_str()));
        let left: Vec<&str> = ThreadRows::all(task)
            .flat_map(|rows| rows.waiting().collect::<Vec<_>>())
            .filter(|row| before.open_row(row).is_some() && after.open_row(row).is_none())
            .collect();
        if left.is_empty() {
            return Ok(());
        }
        let text = format!(
            "{0}: {1} is open no more in the plan, and the thread in Slack of its message waits for its \
             end: `co task thread {0}/<row>` names the row that does the work now.",
            task.id,
            left.join(", ")
        );
        self.out.print(format_args!("{text}\n"))?;
        if task.role_of(&co.session) != Some(MANAGER) {
            Post::landed(
                self.tell(MANAGER, text, Kind::Notice),
                format!("the notice that the thread of {} has no row", task.id),
            );
        }
        Ok(())
    }

    /// Says at each row that the `plan.md` write of the task `id` added or changed, for each member that it names but the
    /// writer: the brief when the row is new to that member, else the cells that changed. Nobody but a lead is written to about
    /// a row that is over, so the writer reads how to reach its worker. A brief that fails is only said.
    fn brief_changed(
        &mut self,
        co: &Company<'_>,
        id: &TaskId,
        planned: &Planned,
    ) -> Result<(), Refusal> {
        let task = co.store.load(id.as_str())?;
        for changed in planned.changed(&task, task.member_of(&co.session)) {
            let Changed {
                member,
                change,
                new,
            } = changed;
            let row = change.row.id().to_owned();
            let words = match new {
                true => co
                    .brief(id, &member, Some(vec![change.row.clone()]))
                    .map(|brief| (brief.text, brief.kind))
                    .map_err(Refusal::from),
                false => Ok((co.row_changed(&task, &change), Kind::Notice)),
            };
            let sent = words.and_then(|(text, kind)| match change.row.ended() {
                true => {
                    let row = Subtask {
                        task: id.clone(),
                        row,
                    };
                    self.tell_over(co, &task, (&row, &member), text)
                }
                false => {
                    let rows = Rows {
                        task: &task,
                        rows: slice::from_ref(&row),
                    };
                    self.tell_piece(co, rows, text, kind)
                }
            });
            Post::landed(sent, format!("the brief to {member} on {id}"));
        }
        Ok(())
    }

    /// Asks the writer, in a line of this command's output, for a note and the clean-up of each row of theirs that the write
    /// ended as done, with the free ones where they have no row to work on now ([`Post::tell_free`]). Of another's row the
    /// lead of its task hears.
    fn rows_ended(
        &mut self,
        co: &mut Company<'_>,
        id: &TaskId,
        closed: &Closed,
    ) -> Result<(), Refusal> {
        let roster = co.store.roster()?;
        let ended = &closed.ended;
        if ended.is_empty() {
            return Ok(());
        }
        let now = co
            .after_ended(id, ended, closed.questions.clone())
            .or_else(|error| {
                let what = format!("the record that a member has no row left on {id}");
                Post::landed(Err(error.into()), what);
                co.each_now(&roster)
            })?;
        let task = co.store.load(id.as_str())?;
        for ended in ended {
            let text = format!("{id} {ended}");
            let goes_on = now.get(&ended.member).is_some_and(|now| !now.rests());
            if ended.member == co.session.id && ended.question.is_counted() {
                self.place.leaves_more();
            }
            match (ended.member == co.session.id, goes_on) {
                (true, true) => self.out.print(format_args!("{text}\n"))?,
                (true, false) => self.tell_free(co, text)?,
                (false, _) => {
                    let name = roster
                        .by_session(&ended.member)
                        .map_or(ended.member.as_str(), |member| &member.name);
                    let text = format!("{name}'s {text}");
                    self.tell_piece(co, Rows::none(&task), text, Kind::Notice)?
                }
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
        Writer {
            session: session.to_owned(),
            leads: task.heads().any(|head| head == session),
        }
    }
}

/// The line `co verdict` prints for what it recorded.
struct Recorded<'a>(&'a Task, &'a Verdict);

impl fmt::Display for Recorded<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Recorded(task, verdict) = self;
        write!(f, "recorded: {}", called(verdict.role.as_str()))?;
        if !verdict.name.is_empty() {
            write!(f, " ({})", verdict.name)?;
        }
        write!(
            f,
            " {} on {}",
            verdict.decision,
            verdict.subject.of(*task).first()
        )?;
        if let Some(sha) = &verdict.sha {
            write!(f, " at {sha}")?;
        }
        f.write_str(&Verdict::claims(&verdict.checks))?;
        f.write_str(verdict.basis())?;
        if let Some(limit) = &verdict.beside {
            write!(
                f,
                "\nbeside the seats, so it fills no place and holds no merge: its writer {limit}"
            )?;
        }
        writeln!(f)
    }
}
