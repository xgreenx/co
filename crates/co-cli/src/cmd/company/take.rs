//! `co take`: a free row taken, or the list of those that are free.

use std::{
    fmt,
    process::ExitCode,
    slice,
    str::FromStr,
};

use clap::{
    ArgMatches,
    Args,
    FromArgMatches,
    error::ErrorKind,
};
use co_core::{
    AnsweredPoint,
    Beginning as _,
    ChangeName,
    Left,
    MANAGER,
    NamesChange as _,
    PointId,
    PullRequestRef,
    PushRef,
    QuestionId,
    Refusal,
    Routing,
    TakeSaid,
    TaskId,
    company::OWNER,
    daemon::ask,
};
use co_ledger::{
    needs::Question,
    times::Times,
};
use co_messages::{
    envelope::StandsRoute,
    msg::decisions::{
        DecisionsAsk,
        DecisionsRoute,
    },
    queue::QueueCheck,
};
use co_review::{
    at_rest::MovesRoute,
    company::{
        self,
        Took,
    },
    design::Behind,
    free::FreeRoute,
    state::{
        OpenRequest,
        OpenRequestsRoute,
    },
    summary::SummaryOf,
    wanted::Wanted,
};
use co_session::shown::ShownCall;
use co_store::{
    Row,
    action::{
        Act,
        Action,
        NamedAction,
    },
    called::{
        self,
        called,
    },
    large_row::ReadByHand,
    order::Subtask,
    raised::{
        Answer,
        TaskQuestions,
        TellsQuestions,
    },
    roster::Roster,
    store::Store,
    task::{
        Task,
        Tasks as _,
    },
};
use co_watch::alsochanged::{
    AlsoChangedRoute,
    NamedFiles,
};

use super::{
    Post,
    own_words::ToldOnce,
    row_code::RowCode,
    row_lines::RowLines,
};
use crate::{
    Checked,
    Command,
    Company,
    Context,
    Output,
    about::About,
    cmd::{
        daemon::questions::TakeResearchRoute,
        hook::longrun::KeepsChat,
        msg::{
            ANSWER,
            Print,
        },
        plan_row::StepsTold,
    },
};

/// What a take names first.
#[derive(Clone, Debug)]
enum Named {
    /// The task whose rows follow.
    Task(TaskId),
    /// A research where a question waits.
    Research(Action),
}

impl FromStr for Named {
    type Err = <TaskId as FromStr>::Err;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.parse::<Action>() {
            Ok(action) if matches!(action.act, Act::Research(_)) => {
                Ok(Named::Research(action))
            }
            _ => text.parse().map(Named::Task),
        }
    }
}

/// The words that say what is taken.
#[derive(Debug, Args)]
struct TakeWords {
    /// The task; or a research, `developer/research/T-0001/Menu`, whose waiting questions you answer in this conversation. Your
    /// chat goes there by itself once nothing runs in its background.
    id: Option<Named>,
    /// The row's short name, the first word of its first cell; where rows share it, more of the cell's first words.
    row: Vec<String>,
}

/// What they name.
#[derive(Debug)]
enum What {
    /// Nothing: the free rows are listed.
    Free,
    /// A row of a task, by one word of its name or more.
    Row(TaskId, Vec<String>),
    /// A research where a question waits.
    Research(Action),
}

impl TryFrom<TakeWords> for What {
    type Error = clap::Error;

    fn try_from(words: TakeWords) -> Result<Self, clap::Error> {
        let TakeWords { id, row } = words;
        match id {
            None => Ok(What::Free),
            Some(Named::Task(id)) if row.is_empty() => Err(clap::Error::raw(
                ErrorKind::MissingRequiredArgument,
                format!("name the row of {id} too; `co take` alone lists the free ones"),
            )),
            Some(Named::Task(id)) => Ok(What::Row(id, row)),
            Some(Named::Research(research)) if row.is_empty() => {
                Ok(What::Research(research))
            }
            Some(Named::Research(research)) => Err(clap::Error::raw(
                ErrorKind::UnknownArgument,
                format!(
                    "{research} is taken by itself: leave out `{}`",
                    row.join(" ")
                ),
            )),
        }
    }
}

impl FromArgMatches for What {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        TakeWords::from_arg_matches(matches)?.try_into()
    }

    fn update_from_arg_matches(
        &mut self,
        matches: &ArgMatches,
    ) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Args for What {
    fn augment_args(command: clap::Command) -> clap::Command {
        TakeWords::augment_args(command)
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        TakeWords::augment_args_for_update(command)
    }
}

/// How many characters of the plan's line of a row before it a take prints.
const BEFORE: usize = 900;

/// Take an open plan row whose owner cell reads `free (<your role>)` or names you; with no row, list the free ones
/// you can take now. With one that you have, print again what its take said.
#[derive(Debug, Args)]
pub struct TakeArgs {
    #[command(flatten)]
    what: What,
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
    /// What of your own broke live: its mend goes before the piece you have in work.
    #[arg(long, value_name = "what", requires = "row")]
    mend: Option<String>,
    /// The open row of yours whose request these go into. Without it they are your next piece of work, which goes
    /// on in its own conversation where the chat is exchanged and this one holds another.
    #[arg(long, value_name = "row", requires = "row")]
    joins: Option<String>,
    /// How you build a point of the owner that a row names, once for each: `P-0001.2=as asked`,
    /// `P-0001.2=changed: <what>; why: <why>` or `P-0001.2=in <row>: <why>`.
    #[arg(long = "point", value_name = "point=answer", requires = "row")]
    points: Vec<AnsweredPoint>,
    /// Why you leave the free row to others, which the task's team lead reads where nobody takes it: takes nothing.
    #[arg(long, value_name = "why", requires = "row", conflicts_with_all = ["with", "alone", "because", "whole", "mend", "joins", "points"])]
    not: Option<String>,
}

impl Command for TakeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    /// The rows it takes; the list of the free ones is about none.
    fn about(&self) -> Option<About> {
        let What::Row(id, row) = &self.what else {
            return None;
        };
        let rows = row.first().into_iter().chain(&self.with);
        Some(About::default().rows(rows).within(id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let TakeArgs {
            what,
            with,
            alone,
            because,
            whole,
            mend,
            joins,
            points,
            not,
        } = self;
        let place = &ctx.company;
        let out = &mut *ctx.out;
        let (id, row) = match what {
            What::Row(id, row) => (id, row),
            What::Free => {
                let free = ask::<FreeRoute>(place.daemon()?, &(), ANSWER)?;
                out.print(format_args!("{free}\n"))?;
                return Ok(ExitCode::SUCCESS);
            }
            What::Research(research) => {
                ask::<TakeResearchRoute>(place.daemon()?, &research, ANSWER)?;
                let owed = place.owed_at(&NamedAction::Key(research.clone()))?;
                out.print(format_args!(
                    "{research} is yours, in this conversation. What nobody read there comes to you with your next step: \
                     answer each with `co msg send <who asks> --re <id>`.\n{owed}"
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
        };
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        if let Some(why) = not {
            let words = row.join(" ");
            let row =
                co.pass(&id, &words.split_whitespace().collect::<Vec<_>>(), &why)?;
            out.print(format_args!("{id} {}: left to others.\n", row.id()))?;
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(stands) = ask::<StandsRoute>(place.daemon()?, &(), ANSWER)? {
            return Err(Refusal::new(format!(
                "a stopped member takes no row: {stands}"
            )));
        }
        let roster = Roster::of(&**store)?;
        let said = TakeSaid {
            alone,
            because,
            whole,
            mend,
            joins,
        };
        let now: Vec<PointId> = points.iter().map(|said| said.point).collect();
        let alone_named = row.join(" ");
        let taken =
            match with.is_empty() && said == TakeSaid::default() && points.is_empty() {
                true => co.has_taken(&id, &alone_named)?,
                false => None,
            };
        let again = taken.is_some();
        let wanted = Wanted {
            rows: [alone_named].into_iter().chain(with).collect(),
            said,
            points,
            moves: ask::<MovesRoute>(place.daemon()?, &(), ANSWER)?,
        };
        let took = match taken {
            Some(taken) => taken,
            None => co.take(&id, wanted)?,
        };
        for gone in &took.gone {
            out.print(format_args!("Left out: {}\n", gone.reason()))?;
        }
        let Took { task, row, .. } = &took;
        // Rows that go on in another conversation are taken again in it.
        if !took.anew {
            let rows = [row].into_iter().chain(&took.joined).map(Row::id);
            // The conversation of a row that is taken again is that of all it was taken with.
            let own = task.row_takes.get(row.id()).map(|take| &take.name);
            let piece = task.piece_of(row.id()).into_iter().filter(|one| {
                again && task.row_takes.get(*one).map(|take| &take.name) == own
            });
            let member = roster.by_session(&co.session.id);
            place.given_rows(store, member, &id, rows.chain(piece));
        }
        for row in [row].into_iter().chain(&took.joined) {
            let mut post = Post {
                place,
                out: &mut *out,
            };
            post.puts_points(&mut co, &id, row.id())?;
        }
        let taker = task.member_of(&co.session).unwrap_or(&co.session.id);
        let what = format!("the message that {} row {} is taken", task.id, row.id());
        if took.anew {
            let rows: Vec<&str> =
                [row].into_iter().chain(&took.joined).map(Row::id).collect();
            out.print(format_args!("{id}: {} is yours.\n", rows.join(", ")))?;
            let session = &co.session.id;
            if let Some(ahead) = co.next_row(&roster, session)? {
                out.print(format_args!("{}\n", ahead.ends_turn()))?;
            }
            let keeps = KeepsChat::told_by(place.daemon()?, ANSWER);
            if let Some(keeps) = &keeps {
                out.print(format_args!("{keeps}\n"))?;
            }
            if !again {
                Post::landed(Post { place, out }.taken(&co, &took, taker), what);
            }
            if keeps.is_none() {
                place.note_last_act();
            }
            return Ok(ExitCode::SUCCESS);
        }
        let rows = [row].into_iter().chain(&took.joined);
        let role = roster.by_session(&co.session.id);
        let lines = RowLines::of(place, task, (role, rows));
        let told = Told {
            place,
            store,
            id: &id,
            roster: &roster,
            took: &took,
            now: &now,
            lines: &lines,
        };
        let (own_words, _) = told.prints(&co, out)?;
        own_words.is_told();
        lines.are_told();
        // They come as a message.
        if let Err(why) =
            ask::<DecisionsRoute>(place.daemon()?, &DecisionsAsk::New, ANSWER)
        {
            out.print(format_args!(
                "{OWNER}'s decisions were not read ({why}): `co decision list {} --row {}`\n",
                task.id,
                row.id()
            ))?;
        }
        if !again {
            Post::landed(Post { place, out }.taken(&co, &took, taker), what);
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// A take as it opens a row in a chat.
pub(crate) struct OpenedRow {
    /// The command, with what it prints of all the rows of the piece.
    pub(crate) call: ShownCall,
    /// The open requests of these.
    pub(crate) requests: Vec<PullRequestRef>,
    /// What prints the code of their files; none where they name none.
    pub(crate) code: Option<RowCode>,
}

impl TakeArgs {
    /// `co take` of the row `of`, which the member of `place` has already, for a chat that it is laid into. It only reads. None
    /// where the member has it no more, or where it goes on in another conversation.
    pub(crate) fn opened(
        (place, store): (&Company<'_>, &Store),
        of: &Subtask,
    ) -> Result<Option<OpenedRow>, Refusal> {
        let co = place.acting(store)?;
        let Some(took) = co.at_home(&of.task, &of.row)? else {
            return Ok(None);
        };
        let roster = Roster::of(&**store)?;
        let mut out = Vec::new();
        let told = Told {
            place,
            store,
            id: &of.task,
            roster: &roster,
            took: &took,
            now: &[],
            lines: &RowLines::default(),
        };
        let (_, code) = told.prints(&co, &mut out)?;
        let call = ShownCall {
            command: format!("co take {} {}", of.task, of.row),
            printed: String::from_utf8(out).map_err(Refusal::of)?,
        };
        let requests = took.requests().into_iter();
        let requests = requests.filter_map(|change| change.pull_request().cloned());
        Ok(Some(OpenedRow {
            call,
            requests: requests.collect(),
            code,
        }))
    }

    /// Writes down that the conversation of `place` was given the piece of the row `of`, once it holds what opens that.
    pub(crate) fn landed(
        (place, store): (&Company<'_>, &Store),
        of: &Subtask,
    ) -> Result<(), Refusal> {
        let co = place.acting(store)?;
        if let Some(took) = co.at_home(&of.task, &of.row)? {
            let roster = Roster::of(&**store)?;
            let rows = [&took.row].into_iter().chain(&took.joined).map(Row::id);
            let member = roster.by_session(&co.session.id);
            place.given_rows(store, member, &of.task, rows.clone());
            ToldOnce::of(place, co.own_words(&took.task, rows)).is_told();
        }
        Ok(())
    }
}

/// What a member reads of the rows that it took.
struct Told<'t> {
    place: &'t Company<'t>,
    store: &'t Store,
    /// Their task.
    id: &'t TaskId,
    roster: &'t Roster,
    took: &'t Took,
    /// The points that this take itself answered.
    now: &'t [PointId],
    /// What the rules say at the rows; nothing where the daemon lays them beside the take.
    lines: &'t RowLines,
}

impl Told<'_> {
    /// Prints it, and writes nothing down: what the owner said is noted once the conversation holds it. What prints the code of
    /// the rows' files stands last, and is given too.
    fn prints(
        &self,
        co: &company::Company<'_>,
        out: &mut dyn Output,
    ) -> Result<(ToldOnce, Option<RowCode>), Refusal> {
        let Told {
            place,
            store,
            id,
            roster,
            took,
            now,
            lines,
        } = *self;
        let Took { task, row, .. } = took;
        let taker = task.member_of(&co.session).unwrap_or(&co.session.id);
        let questions = Question::open(store, &[task])?;
        let asked = TellsQuestions::of(place, slice::from_ref(id)).ok();
        let changes = took.requests();
        let requests: Vec<PullRequestRef> = changes
            .iter()
            .filter_map(|change| change.pull_request().cloned())
            .collect();
        let mut open = Vec::new();
        if !requests.is_empty() {
            match ask::<OpenRequestsRoute>(place.daemon()?, &requests, ANSWER) {
                Ok(known) => open = known,
                // The row is taken, and the links of its requests stand below.
                Err(why) => out.print(format_args!(
                    "How far its open requests are is not known: {why}\n"
                ))?,
            }
        }
        out.print(BeforeCode {
            taker,
            task,
            row,
            roster,
            routing: &co.config.routing,
            questions: &questions,
            asked: asked.as_ref(),
            changes: &changes,
            open: &open,
        })?;
        let limits = place.build().limits().map_err(Refusal::of)?;
        for row in [row].into_iter().chain(&took.joined) {
            for before in row.rows_before(id) {
                // The row is taken, whatever the plan of the one before is.
                let line = match store.plan(before.task.as_str()) {
                    Ok(plan) => plan
                        .every()
                        .iter()
                        .find(|row| row.id() == before.row)
                        .map_or_else(
                            || "its plan has no such row".to_owned(),
                            |before| called::row(&before.line).beginning(BEFORE),
                        ),
                    Err(why) => format!("its plan was not read: {why}"),
                };
                out.print(format_args!(
                    "{id}/{} was to wait for {before}: {line}\n",
                    row.id()
                ))?;
            }
            let by_hand = ReadByHand::of(&limits, task, row);
            let row = Subtask {
                task: id.clone(),
                row: row.id().to_owned(),
            };
            if let Some(summary) = SummaryOf::of(task, &row) {
                out.print(format_args!("Its summary, {summary}\n"))?;
            }
            // Those that nobody read come with the next hook.
            out.print(place.owed_at(&NamedAction::Row(row.clone()))?)?;
            for agreed in co.agreed(task, &row.row)? {
                if !now.contains(&agreed.said.answered.point) {
                    out.print(format_args!("- {agreed}\n"))?;
                }
            }
            // Its member answered the points by themself already, here or as the design was written.
            out.print(co.word_told(id, [row.row.as_str()])?)?;
            if let Some(by_hand) = by_hand {
                out.print(format_args!("{by_hand}\n"))?;
            }
            if let Some(design) = task.design_behind(&row.row) {
                let task = id.as_str();
                let behind = Behind { task, design };
                let is = match design.of == row.row {
                    true => "has a design, which leaves it one piece".to_owned(),
                    false => format!("is a part of the design of {}", design.of),
                };
                out.print(format_args!(
                    "{row} {is}: {behind}, merged in {}. Read it first; where the code proves it wrong, say so in your \
                     request.\n",
                    design.url
                ))?;
            }
            match co.steps_of(&row) {
                Ok(steps) if steps.all() == 0 => out.print(format_args!(
                    "{row} has no steps yet. Write how it is built: `co plan steps {row} --body-file -`, a line \
                     each. `co` marks those that begin with `request:`, `merged:` or `live:` itself.\n"
                ))?,
                Ok(steps) => out.print(StepsTold {
                    row: &row,
                    steps: &steps,
                })?,
                // The row is taken, whatever its steps are.
                Err(why) => out.print(format_args!("{row}: its steps are not known: {why}\n"))?,
            }
        }
        let rows = [row].into_iter().chain(&took.joined).map(Row::id);
        let own_words = ToldOnce::of(place, co.own_words(task, rows));
        own_words.print(out)?;
        match Times::of(co.build) {
            Ok(times) => {
                if let Some(times) = times {
                    out.print(times.given([row].into_iter().chain(&took.joined)))?;
                }
            }
            // The rows are taken, whatever their time is.
            Err(why) => {
                out.print(format_args!("The time for this is not known: {why}\n"))?
            }
        }
        for row in [row].into_iter().chain(&took.joined) {
            out.print(co.asks_words(task, row)?)?;
        }
        if let Some(with) = took.with() {
            out.print(format_args!(
                "With it you took {with}: one branch, one pull request, one commit for each row.\n"
            ))?;
            for row in &took.joined {
                out.print(format_args!("{}\n", called::row(&row.line)))?;
            }
        }
        let begun = NamedFiles::of(task, [row].into_iter().chain(&took.joined), taker);
        if !begun.files.is_empty() {
            match ask::<AlsoChangedRoute>(place.daemon()?, &begun, ANSWER) {
                Ok(also) => out.print(also)?,
                // The rows are taken, whoever changes their files.
                Err(why) => out.print(format_args!(
                    "Who else changes functions of these files is not known: {why}\n"
                ))?,
            }
        }
        lines.print(out)?;
        let rows = [row].into_iter().chain(&took.joined);
        let code = RowCode::of((task, rows), (&changes, &open), place.home()?.co());
        if let Some(code) = &code {
            out.print(format_args!("The code of these files: {code}\n"))?;
        }
        Ok((own_words, code))
    }
}

/// What the reviews of a row's open request still ask of whoever goes on with it, of whatever round; nothing for a request
/// that nobody but its author reviewed.
struct StillAsked<'a> {
    task: &'a Task,
    change: &'a ChangeName,
}

impl fmt::Display for StillAsked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let StillAsked { task, change } = self;
        let open = task.kept_findings(*change);
        let in_words = task.asking_in_words(*change);
        for one in &open {
            let by = task.reviewer(&one.raised.by, one.verdict);
            writeln!(f, "Open finding of {by}, given {}:", one.raised.at)?;
            writeln!(f, "{}", one.tags.listed(one.raised.finding))?;
            if let Some(answer) = task.answer_to(*change, one) {
                writeln!(f, "   its author says: {answer}")?;
            }
        }
        for one in &in_words {
            let by = task.reviewer(one.member, one.verdict);
            writeln!(
                f,
                "{by} asks for changes in words, given {}: they stand in the request's thread.",
                one.at
            )?;
        }
        let is_reviewed = || {
            let author = task.self_reviewer(*change);
            let thread = task.thread(&change.subject());
            thread.iter().any(|entry| {
                let by = task.member_id(&entry.event.session);
                entry.verdict().is_some() && author != Some(by)
            })
        };
        if open.is_empty() && in_words.is_empty() && is_reviewed() {
            writeln!(f, "Its reviews leave no finding open.")?;
        }
        Ok(())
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
    /// The open requests of all rows that were taken together.
    changes: &'a [&'a ChangeName],
    /// How far these are, as far as the daemon knows them.
    open: &'a [OpenRequest],
}

impl BeforeCode<'_> {
    /// How far `left`'s member came with the row, where the work stands and how each question it waited for ended.
    fn left(&self, f: &mut fmt::Formatter<'_>, left: &Left) -> fmt::Result {
        let Left {
            because,
            back,
            handed_on,
            ..
        } = left;
        let sums_left = self.task.sums_left(self.row.id());
        let name = &left.name;
        match (because, back) {
            (Some(why), _) if sums_left => {
                writeln!(f, "{name} had it and {why}; its summary stands below.")?
            }
            (Some(why), _) => {
                writeln!(f, "{name} had it and {why}. What `co` knows of the work:")?
            }
            (None, Some(back)) => writeln!(f, "{name} gave it back: {back}")?,
            (None, None) if sums_left => {
                writeln!(f, "{name} let it go; its summary stands below.")?
            }
            (None, None) => writeln!(f, "{name} let it go:")?,
        }
        // The summary is its member's; what `co` found of the work stands beside it.
        if !sums_left || because.is_some() {
            for (what, said) in left.parts() {
                writeln!(f, "  {what}: {said}")?;
            }
        }
        if let Some(PushRef { repo, branch }) = &left.branch {
            writeln!(f, "  Branch: {branch} of {repo}")?;
        }
        for (request, name) in handed_on.of(self.task) {
            let request = request.first();
            match self.task.self_reviewer(&*request) == Some(self.taker) {
                true => writeln!(
                    f,
                    "  {request} is yours now: push to its branch, answer what is open there, and give your self-review."
                )?,
                false => writeln!(f, "  {name} was named to go on with {request}.")?,
            }
        }
        for waits in &left.waits {
            let id = waits
                .split_whitespace()
                .next()
                .and_then(|id| id.parse::<QuestionId>().ok());
            let answer = id.and_then(|id| self.asked?.answer(&id));
            match (answer, self.asked) {
                (Some(Answer::Chosen { words, .. } | Answer::Words(words)), _) => {
                    writeln!(f, "  {waits}, answered: {words}")?
                }
                (Some(Answer::Wordless), _) => {
                    writeln!(f, "  {waits}: answered, with no words kept")?
                }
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
            .map(|(member, _)| {
                task.names
                    .get(member)
                    .map_or(member.as_str(), String::as_str)
            })
            .collect();
        if names.is_empty() {
            let staff = self
                .roster
                .members()
                .iter()
                .filter(|member| member.role == role);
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
        writeln!(
            f,
            "{}: you took row {}, working in {working}.",
            task.id,
            self.row.id()
        )?;
        writeln!(f, "{}", called::row(&self.row.line))?;
        for role in task.route.iter().flat_map(|route| &route.agree) {
            writeln!(f, "Agrees the route: {}", self.holders(role))?;
        }
        let mut groups: Vec<Vec<String>> = Vec::new();
        for group in repos
            .iter()
            .flat_map(|repo| self.routing.review_groups(repo.as_str(), &self.row.paths()))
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
        for request in self.changes.iter().copied() {
            let known = self
                .open
                .iter()
                .find(|one| request.pull_request() == Some(&one.request));
            match known {
                Some(open) => writeln!(f, "Open request: {open}")?,
                None => writeln!(f, "Open request: {request}")?,
            }
            let asked = StillAsked {
                task,
                change: request,
            };
            write!(f, "{asked}")?;
        }
        for question in self.questions {
            writeln!(f, "Open question: {}", question.what)?;
        }
        writeln!(
            f,
            "Ask whoever the row needs before code; {OWNER}'s questions go through the {}.",
            called(MANAGER)
        )
    }
}
