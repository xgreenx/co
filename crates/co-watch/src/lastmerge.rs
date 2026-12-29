//! The last looks: a row whose requests are all merged is done, and somebody else looks beside it whether it works.
//!
//! Each pass compares the merged rows with the looks in the tasks' logs and opens each that is missing, so a merge that
//! nobody heard of has its look too. Where steps that build something are open, the builder is asked once whether more is
//! to come, unless a member set a later look at the row; and where rows wait for this one that nobody took, which of them
//! its requests built already. No answer in ten minutes is a no to both, and until then the row is open, so nobody is
//! offered what waits for it. A look is ripe while what serves holds each merge of its repository, and at once for a
//! repository of which nothing is known to serve.
//!
//! A ripe look is given to one member at rest, the oldest look first: never to one that ever took the row or has a look,
//! release operators and assistants before developers, and of those whoever was given one longest ago. It is theirs from
//! then on, by a line of the task's log, and the next pass tells them. A look that nobody settled in an hour goes to the
//! next at rest, and whoever had it hears so; where there is none, it stays and is reminded of each hour. One that waits is
//! given once it can be seen. Nobody hears of a look that is not ripe, of a row that the owner's stop or a person holds,
//! and before the day that a member set for a later look.
//!
//! The team lead hears once of each merged design of an open row, with the command that writes its rows into the plan.

use std::{
    cell::{
        LazyCell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    io,
    mem,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    ChangeName,
    DEVELOPER,
    LookOpened,
    PullRequestRef,
    RELEASE_OPERATOR,
    Refusal,
    Sha,
    TaskId,
    Whole as _,
};
use co_github::{
    Answers,
    GitHub,
    GitHubError,
};
use co_ledger::Reminders;
use co_messages::{
    members::KeptStaff,
    messages::record::{
        Matter,
        Wake,
    },
    msg::notices::WatcherSends,
};
use co_store::{
    Plan,
    Row,
    order::Subtask,
    roster::{
        Hold,
        Member,
    },
    stamp::UtcDay as _,
    steps::RowSteps,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        LastLook,
        LookWait,
        Looker,
        Of,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
    program::{
        Program,
        Served,
        Serving,
    },
};

/// The duty's name.
pub const NAME: &str = "last-merge";

/// How often the rows are read with no change of a task, at least: a plan that did not read is read again.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long the builder has to say that more is to come.
const ANSWER: SignedDuration = SignedDuration::from_mins(10);
/// How long the word of a builder that more is to come stands with no further merge.
const LATER: SignedDuration = SignedDuration::from_hours(24);
/// How long after a pass that found nobody at rest for a look the next one asks again.
const NOBODY: SignedDuration = SignedDuration::from_mins(3);
/// How long a member has for a look, and how long after a reminder the next one comes.
const AGAIN: SignedDuration = SignedDuration::from_hours(1);
/// The role that helps the manager.
const ASSISTANT: &str = "assistant";

/// Writes the looks into the tasks' logs, and tells who is at rest.
pub trait Looks: Send + 'static {
    /// Ends the row of `task` that is `opened`, whose requests are all merged, and opens its look, each unless that is so
    /// already. Answers what the members hear of the end; nothing where the row was over before.
    fn open(&self, task: &TaskId, opened: LookOpened) -> Result<Vec<Tell>, Refusal>;

    /// Ends the look at `row` of `task`, which works by what was `seen`.
    fn close(&self, task: &TaskId, row: &str, seen: String) -> Result<(), Refusal>;

    /// Gives the look at `row` of `task` to `member`, in place of `from`, who has it; none where nobody has. Answers who
    /// has it from now on, as the task's log says.
    fn give(
        &self,
        task: &TaskId,
        row: &str,
        member: &Member,
        from: Option<&Looker>,
    ) -> Result<Looker, Refusal>;

    /// The members of the staff that have nothing to do now.
    fn at_rest(&self) -> Result<Vec<Member>, Refusal>;
}

/// The ripe looks that nobody has, the oldest first, as the last pass left them.
#[derive(Debug, Default)]
pub struct RipeLooks(Mutex<Vec<Subtask>>);

impl RipeLooks {
    /// The looks.
    pub fn free(&self) -> Vec<Subtask> {
        self.0.lock().whole().clone()
    }

    /// Leaves `looks` in place of those before.
    pub fn leave(&self, looks: Vec<Subtask>) {
        *self.0.lock().whole() = looks;
    }

    /// Whether looks are given to members of the role of `member`.
    pub fn are_for(member: &Member) -> bool {
        member.role == DEVELOPER || RipeLooks::come_first(member)
    }

    /// Whether `member` gets a look before a developer does.
    fn come_first(member: &Member) -> bool {
        [RELEASE_OPERATOR, ASSISTANT].contains(&&*member.role)
    }
}

/// The duty: one pass at each change of a task.
pub struct LastMerge<G, L> {
    /// The staff, whose tasks the pass reads.
    staff: Arc<KeptStaff>,
    /// The store, whose plans it reads.
    store: Arc<ReadStore>,
    /// Takes an ask back.
    sends: WatcherSends,
    /// Tells each merge's commit.
    github: Arc<G>,
    /// Tells what serves, which may change between two passes.
    serving: Arc<dyn Serving>,
    /// Writes the looks.
    looks: L,
    /// What it leaves for who comes to rest.
    ripe: Arc<RipeLooks>,
    /// The commit of each merge that a pass asked for: it never changes.
    merges: HashMap<PullRequestRef, Sha>,
    /// When the last pass has something to do again.
    due: Option<Timestamp>,
}

/// Which rows of a task a merge is told by.
pub(crate) struct MergedRows<'t> {
    task: &'t Task,
    /// The owner's stop.
    hold: Option<&'t Hold>,
}

impl<'t> MergedRows<'t> {
    /// Those of `task`, under the owner's `hold`.
    pub(crate) fn of(task: &'t Task, hold: Option<&'t Hold>) -> MergedRows<'t> {
        MergedRows { task, hold }
    }

    /// Whether the owner's hold stops `row`.
    fn held(&self, row: &Row) -> bool {
        self.hold.is_some_and(|hold| hold.stops(self.task, row))
    }

    /// Whether somebody took `row`.
    fn taken(&self, row: &Row) -> bool {
        row.taker().is_some() && self.task.take_of(row).is_some()
    }

    /// Whether `row` waits for its last merge and for no person.
    fn opens(row: &Row) -> bool {
        row.open() && row.on_hold().is_none()
    }

    /// The names of those in `plan` whose row the merge of `pr` at `at` leaves with each request merged: the pass then
    /// asks them whether more is to come, or tells them that the row is done. A row without a state cell has no such end.
    pub(crate) fn owners(
        &self,
        plan: &Plan,
        pr: &PullRequestRef,
        at: At,
    ) -> BTreeSet<String> {
        let name = ChangeName::from(pr.clone());
        let merged = self.task.merged_rows(Some((&name, at)));
        let told = plan.every().iter().filter(|row| {
            let mut requests = merged.get(row.id()).into_iter().flatten();
            MergedRows::opens(row)
                && row.state.is_some()
                && !self.held(row)
                && requests.any(|(one, _)| self.task.is_one(*one, &name))
        });
        told.filter_map(|row| Some(self.task.take_of(row)?.name.clone()))
            .collect()
    }
}

/// What was said of the merged rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LastMergeTold {
    /// To whom looks were given.
    #[serde(default, rename = "offered")]
    given: Given,
    /// Of each row alone, by task and row, beside `offered`: so earlier versions wrote it.
    #[serde(flatten)]
    rows: BTreeMap<String, BTreeMap<String, Said>>,
}

impl LastMergeTold {
    /// Where it keeps what was said of the merged design of `row`, beside what was said of the row's own work.
    fn design_of(row: &str) -> String {
        format!("design of {row}")
    }

    /// The asks that stand open, each once.
    fn texts(&self) -> BTreeSet<&str> {
        let said = self.rows.values().flat_map(BTreeMap::values);
        said.map(|said| said.text.as_str())
            .filter(|text| !text.is_empty())
            .collect()
    }
}

/// To whom looks were given.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Given {
    /// None: a version that offered free looks to everybody reads no record without them.
    #[serde(default)]
    looks: BTreeSet<Subtask>,
    /// Each member that was given one, with when it last was. Earlier versions kept here who heard of free ones.
    heard: BTreeMap<String, At>,
}

/// What was said of one row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Said {
    /// The merged requests it was about.
    merged: BTreeSet<ChangeName>,
    /// The ask that stands open to whoever has the look; to the builder, where an earlier version asked.
    #[serde(default)]
    text: String,
    /// When the builder was asked whether more is to come.
    #[serde(default)]
    asked: Option<At>,
    /// When whoever has the look was last reminded.
    #[serde(default)]
    reminded: Option<At>,
    /// Since when the member has the look that was told of it.
    #[serde(default)]
    told: Option<At>,
}

/// A merged row at one pass.
struct Merged<'p> {
    task: &'p Arc<Task>,
    subtask: Subtask,
    row: &'p Row,
    requests: BTreeSet<ChangeName>,
    /// Reads the steps of a task's rows, for a row that has something to say of them.
    steps: &'p dyn Fn(&Arc<Task>) -> Option<Arc<RowSteps>>,
    /// Which rows wait for a row, read once for all of them.
    behind: &'p dyn Fn(&Subtask) -> Vec<Subtask>,
    now: Timestamp,
}

/// A look that a member at rest may get.
struct Ripe<'p> {
    merged: Merged<'p>,
    look: &'p LastLook,
    /// Who has it for an hour already, and what was said to them; none where nobody has it.
    holder: Option<(&'p Looker, Option<Said>)>,
}

/// What only the builder of a merged row knows: whether more is to come, and what else its requests built.
struct Question {
    subtask: Subtask,
    requests: BTreeSet<ChangeName>,
    /// Its part of the message to the builder.
    words: String,
}

/// What a pass gathers.
#[derive(Default)]
struct Round {
    said: LastMergeTold,
    tells: Vec<Tell>,
    /// The questions of this pass, by the builder that they go to.
    questions: BTreeMap<String, Vec<Question>>,
    /// The asks that go out again with the same words.
    renewed: BTreeSet<String>,
    due: Option<Timestamp>,
    /// The names of the members put to rest.
    resting: BTreeSet<String>,
    /// Who is at rest, once a look asked.
    at_rest: Option<Vec<Member>>,
    /// The ripe looks that found nobody at rest.
    free: Vec<Subtask>,
}

impl Round {
    /// Tells `lead` of the merged designs of `row`, once for the same ones.
    fn design(
        &mut self,
        task: &Task,
        row: &Row,
        lead: Option<&str>,
        told: &LastMergeTold,
    ) {
        let of_row = |(pr, rows): &(&ChangeName, &[String])| {
            rows.iter().any(|one| one == row.id()) && task.merged(*pr)
        };
        let merged = task
            .requests_with_rows(Of::Design)
            .filter(of_row)
            .map(|(pr, _)| pr.clone());
        let merged: BTreeSet<ChangeName> = merged.collect();
        let (Some(last), Some(lead)) = (task.merged_design(row.id()), lead) else {
            return;
        };
        let (id, name) = (&task.id, LastMergeTold::design_of(row.id()));
        let before = told.rows.get(id).and_then(|rows| rows.get(&name));
        let said = match before.filter(|said| said.merged == merged) {
            Some(said) => said.clone(),
            None => {
                let text = format!(
                    "**The design of row `{row}` of {id} is merged:** {last}\n`bin/co plan split {id}/{row}` puts the rows of its \
                     `rows.md` into the plan in the place of `{row}`. A design without that file leaves the row one piece.",
                    row = row.id()
                );
                self.tells.push(Tell::owed(lead, &text, Wake::Now));
                Said {
                    merged,
                    text,
                    ..Said::default()
                }
            }
        };
        self.said
            .rows
            .entry(id.clone())
            .or_default()
            .insert(name, said);
    }

    /// The pass has something to do again at `at`.
    fn wakes(&mut self, at: Timestamp) {
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// Who is at rest, read once.
    fn at_rest(&mut self, looks: &impl Looks) -> &[Member] {
        self.at_rest.get_or_insert_with(|| {
            looks.at_rest().unwrap_or_else(|error| {
                tracing::warn!(%error, "co_watch::lastmerge: who is at rest did not read");
                Vec::new()
            })
        })
    }

    fn keeps(&mut self, merged: &Merged<'_>, said: Said) {
        let task = self.said.rows.entry(merged.task.id.clone()).or_default();
        task.insert(merged.row.id().to_owned(), said);
    }

    /// Asks each builder about all its rows in one message: a notice, since no answer is one too, so nobody's turn waits
    /// for it.
    fn asks(&mut self, now: Timestamp) {
        for (builder, questions) in mem::take(&mut self.questions) {
            let words: String = questions.iter().map(|one| one.words.as_str()).collect();
            let text = format!(
                "{words}No answer for a row in ten minutes is a no: you are done with it, and somebody else looks whether it \
                 works."
            );
            let tell = Tell::notice(builder, text, Wake::Now);
            // A message about several rows is of the first.
            let first = questions.first().map(|one| one.subtask.clone());
            self.tells.push(match first {
                Some(first) => tell.of(Matter::Row(first)),
                None => tell,
            });
            self.wakes(now + ANSWER);
            for one in questions {
                let said = Said {
                    merged: one.requests,
                    asked: Some(now.into()),
                    ..Said::default()
                };
                let Subtask { task, row } = one.subtask;
                let task = self.said.rows.entry(task.into()).or_default();
                task.insert(row, said);
            }
        }
    }

    /// Gives each of the `ripe` looks, the oldest first, to a member at rest that has none, and tells them; `before` is to whom looks were
    /// given.
    fn gives(
        &mut self,
        mut ripe: Vec<Ripe<'_>>,
        before: &Given,
        looks: &impl Looks,
        now: Timestamp,
    ) {
        self.said.given.clone_from(before);
        if ripe.is_empty() {
            return;
        }
        ripe.sort_by_key(|one| one.look.opened);
        let mut takers = self.at_rest(looks).to_vec();
        takers.retain(RipeLooks::are_for);
        takers.sort_by_key(|one| {
            (
                !RipeLooks::come_first(one),
                before.heard.get(&one.session).copied(),
            )
        });
        for Ripe {
            merged,
            look,
            holder,
        } in ripe
        {
            let from = holder.as_ref().map(|(holder, _)| *holder);
            let has = |one: &Member| from.is_some_and(|from| from.member == one.session);
            let next = takers
                .iter()
                .position(|one| !has(one) && !merged.built_by(one));
            let Some(next) = next else {
                match holder {
                    Some((holder, said)) => merged.reminds(look, holder, said, self),
                    None => {
                        self.free.push(merged.subtask);
                        self.wakes(now + NOBODY);
                    }
                }
                continue;
            };
            let Subtask { task, row } = &merged.subtask;
            let given = match looks.give(task, row, &takers[next], from) {
                Ok(given) => given,
                Err(error) => {
                    tracing::warn!(%task, row, %error, "co_watch::lastmerge: a look is given at the next pass");
                    self.wakes(now + NOBODY);
                    if let Some((_, Some(said))) = holder {
                        self.keeps(&merged, said);
                    }
                    continue;
                }
            };
            let member = takers.remove(next);
            if let Some(from) = from {
                let text = format!(
                    "**The last look at row `{row}` of {task} left you:** nobody settled it in an hour, so {} has it now. You \
                     have nothing to do there.",
                    member.name
                );
                let wake = match self.resting.contains(&from.name) {
                    true => Wake::Ride,
                    false => Wake::Now,
                };
                self.tells.push(Tell::notice(&from.member, text, wake));
            }
            self.said.given.heard.insert(member.session, now.into());
            merged.has(look, &given, None, self);
        }
    }
}

impl Merged<'_> {
    fn links(&self) -> String {
        self.requests.iter().map(|pr| format!("- {pr}\n")).collect()
    }

    /// Its builder's name; `Somebody` where nobody has the row.
    fn builder(&self) -> &str {
        self.task
            .take_of(self.row)
            .map_or("Somebody", |take| take.name.as_str())
    }

    /// Whether `member` ever took the row.
    fn built_by(&self, member: &Member) -> bool {
        self.task.built_by(self.row, &member.session, &member.name)
    }

    /// What there is to see, as lines: its builder said it with a request, else the row's last step does.
    fn sight(&self) -> String {
        if let Some(look) = self.task.look_of(self.row.id()) {
            return format!(
                "  How to see it: {}\n  It has to show: {}\n",
                look.how, look.shows
            );
        }
        let steps = (self.steps)(self.task);
        let last = steps
            .as_ref()
            .and_then(|steps| steps.of_row(self.row.id())?.iter().last());
        last.map_or(String::new(), |last| {
            format!("  What to see: {}\n", last.text)
        })
    }

    /// The first open step that builds something.
    fn to_build(&self) -> Option<String> {
        let steps = (self.steps)(self.task)?;
        let step = steps.of_row(self.row.id())?.to_build()?;
        Some(step.text.to_string())
    }

    /// Its part of the question to the builder, `step` being the first open one that builds something and `behind` the rows
    /// that wait for this one; none where there is nothing to ask.
    fn question(&self, step: Option<&str>, behind: &[Subtask]) -> Option<String> {
        if step.is_none() && behind.is_empty() {
            return None;
        }
        let Subtask { task, row } = &self.subtask;
        let mut words = format!(
            "Each request linked for your row `{row}` of {task} is merged:\n{}",
            self.links()
        );
        if let Some(step) = step {
            words += &format!(
                "Is more to come there? This step is open: {step}\n\
                 Yes: `bin/co look later {task} {row} \"<what comes>\"`, and the row stays yours.\n"
            );
        }
        if !behind.is_empty() {
            let names: Vec<String> = behind.iter().map(ToString::to_string).collect();
            words += &format!(
                "Have they built one of these too, which wait for it? {}\n\
                 Yes: `bin/co look built {task} {row} <row>...` with each that is built whole. It ends with your requests, and \
                 nobody begins it.\n",
                names.join(", ")
            );
        }
        Some(words)
    }

    /// What `holder` is told of the look, which is theirs: at first, or as a reminder.
    fn yours(&self, look: &LastLook, holder: &Looker, first: bool) -> String {
        let Subtask { task, row } = &self.subtask;
        let opens = match first {
            true => format!(
                "**A last look is yours: `{row}` of {task}.** {} built it, and what serves holds it. See live, in some 15 minutes, \
                 whether it works. In an hour it goes to the next member at rest.",
                self.builder()
            ),
            false => format!(
                "**The last look at row `{row}` of {task} is yours since {}.**",
                holder.at
            ),
        };
        let left = self.task.parts_left(self.row);
        let options = left.options();
        let parts = match left.is_empty() {
            true => String::new(),
            false => format!(
                "Say what you saw of each part; one `--seen` may answer for several, as `1,3-5=<what it showed>`. One without a \
                 word goes to the row's team lead:\n{left}"
            ),
        };
        let waits = look.waits.as_ref();
        let waits =
            waits.map_or(String::new(), |waits| format!("It waited for: {waits}\n"));
        format!(
            "{opens}\n{}{}{parts}{waits}\
             - It works: `bin/co look works {task} {row} \"<what, where, what it showed>\"{options}` ends the look.\n\
             - It does not: `bin/co look fails {task} {row} \"<what you saw>\"` opens the row for anybody.\n\
             - Nothing to see yet: `bin/co look waits {task} {row} \"<for what>\" --at <time>`, or `--event \"<what has to \
             happen>\"`, and you are free of it.",
            self.links(),
            self.sight()
        )
    }

    /// Tells `holder` once of the `look` that it was given, and wakes the duty when its hour is over.
    fn has(
        &self,
        look: &LastLook,
        holder: &Looker,
        before: Option<Said>,
        round: &mut Round,
    ) {
        round.wakes(Timestamp::from(holder.at) + AGAIN);
        // What was said to another that had the look before is taken back.
        let before = before.filter(|said| said.told.is_none_or(|told| told == holder.at));
        let mut said = before.unwrap_or_default();
        said.merged.clone_from(&self.requests);
        if holder.given && said.told != Some(holder.at) {
            let text = self.yours(look, holder, true);
            let of = Matter::Row(self.subtask.clone());
            round
                .tells
                .push(Tell::owed(&holder.member, &text, Wake::Now).of(of));
            round.renewed.insert(text.clone());
            said.told = Some(holder.at);
            said.text = text;
        }
        round.keeps(self, said);
    }

    /// Opens the look, once the builder does not say that more is to come; `before` is what was said of the same merges.
    /// Where a member `set` a later look at the row, the builder is not asked whether more is to come.
    fn opens(
        &self,
        before: Option<Said>,
        set: bool,
        looks: &impl Looks,
        round: &mut Round,
    ) {
        let row = self.row.id();
        let Some(opened) = self.task.opens_look(row, self.requests.clone()) else {
            return;
        };
        let later = self.task.later.get(row);
        let later = later.filter(|later| later.requests == self.requests);
        let until = later.map(|later| Timestamp::from(later.at) + LATER);
        if let Some(until) = until.filter(|until| *until > self.now) {
            return round.wakes(until);
        }
        let behind = (self.behind)(&self.subtask);
        // Once its word ran out, the builder is asked anew.
        let asked = before
            .and_then(|said| Some((said.asked?, said)))
            .filter(|(asked, _)| later.is_none_or(|later| *asked > later.at));
        let asked = match asked {
            _ if set && behind.is_empty() => None,
            Some((asked, said)) => {
                let ends = Timestamp::from(asked) + ANSWER;
                if ends > self.now {
                    round.wakes(ends);
                    return round.keeps(self, said);
                }
                Some(said)
            }
            None => {
                let step = if set { None } else { self.to_build() };
                if let (Some(words), Some(take)) = (
                    self.question(step.as_deref(), &behind),
                    self.task.take_of(self.row),
                ) {
                    let question = Question {
                        subtask: self.subtask.clone(),
                        requests: self.requests.clone(),
                        words,
                    };
                    let its = round.questions.entry(take.name.clone()).or_default();
                    return its.push(question);
                }
                None
            }
        };
        match looks.open(&self.subtask.task, opened) {
            Ok(tells) => round.tells.extend(tells),
            Err(error) => {
                tracing::warn!(task = %self.subtask.task, row, %error, "co_watch::lastmerge: a look is opened at the next pass");
                // The builder had its time to answer: the next pass does not ask again.
                if let Some(said) = asked {
                    round.keeps(self, said);
                }
            }
        }
    }

    /// Reminds `holder` of `look` each hour, but while it was put to rest.
    fn reminds(
        &self,
        look: &LastLook,
        holder: &Looker,
        before: Option<Said>,
        round: &mut Round,
    ) {
        let last = before.as_ref().and_then(|said| said.reminded);
        let last = last.filter(|last| *last > holder.at);
        let next = Timestamp::from(last.unwrap_or(holder.at)) + AGAIN;
        let mut said = before.unwrap_or_default();
        said.merged.clone_from(&self.requests);
        if round.resting.contains(&holder.name) {
            round.wakes(self.now + AGAIN);
        } else if next <= self.now {
            let text = self.yours(look, holder, false);
            let of = Matter::Row(self.subtask.clone());
            round
                .tells
                .push(Tell::owed(&holder.member, &text, Wake::Now).of(of));
            round.renewed.insert(text.clone());
            said.reminded = Some(self.now.into());
            said.text = text;
            round.wakes(self.now + AGAIN);
        } else {
            round.wakes(next);
        }
        round.keeps(self, said);
    }
}

impl<G: GitHub + Send + Sync + 'static, L: Looks> Duty for LastMerge<G, L> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = NAME;
    const EVERY: Duration = EVERY;
    type Told = LastMergeTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn next(&self, _now: Timestamp) -> Option<Timestamp> {
        self.due
    }

    fn pass(
        &mut self,
        told: &mut LastMergeTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let (tasks, hold, names, resting, gone) = self.staff.read(|index, roster| {
            let names = roster.members().iter().map(|one| one.name.clone());
            let rests = |name: &String| roster.rest_of(name).is_some();
            (
                index.shared(),
                roster.hold.clone(),
                names.clone().collect::<BTreeSet<_>>(),
                names.filter(rests).collect(),
                roster.gone(&self.sends.settings.now().limits),
            )
        })?;
        let mut round = Round {
            resting,
            ..Round::default()
        };
        let mut rows = Vec::new();
        for task in tasks.iter().filter(|task| task.open()) {
            if !task
                .requests_with_rows(Of::Design)
                .any(|(pr, _)| task.merged(pr))
            {
                continue;
            }
            let plan = match self.store.plan(&task.id) {
                Ok(plan) => plan,
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co_watch::lastmerge: a plan did not read, so nobody hears of its designs");
                    continue;
                }
            };
            let held =
                |row: &Row| hold.as_ref().is_some_and(|hold| hold.stops(task, row));
            let lead = task.lead(&gone);
            for row in plan.open_rows().iter().filter(|row| !held(row)) {
                round.design(task, row, lead, told);
            }
        }
        for task in tasks.iter() {
            match self.rows(task, hold.as_ref()) {
                Ok(own) => {
                    rows.extend(own.into_iter().map(|(row, prs)| (task, row, prs)))
                }
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co_watch::lastmerge: a plan did not read");
                    if let Some(said) = told.rows.get(&task.id) {
                        round.said.rows.insert(task.id.clone(), said.clone());
                    }
                }
            }
        }
        let merged = rows.iter().flat_map(|(task, _, requests)| {
            requests.iter().filter_map(|name| task.shown_by(name))
        });
        let waiting = self.waiting(&merged.collect())?;
        let days = if rows.is_empty() {
            BTreeSet::new()
        } else {
            self.later_days(now)?
        };
        // One task's take long to work out, and many of its rows ask after a new version.
        let read = RefCell::<HashMap<String, Option<Arc<RowSteps>>>>::default();
        let steps = |task: &Arc<Task>| {
            let mut read = read.borrow_mut();
            let steps = read.entry(task.id.clone());
            steps
                .or_insert_with(|| self.steps(task, &tasks).map(Arc::new))
                .clone()
        };
        // Most passes ask no builder, and then no plan is read for it.
        let waits = LazyCell::new(|| self.waits_of(&tasks));
        let behind = |row: &Subtask| waits.get(row).cloned().unwrap_or_default();
        let mut ripe = Vec::new();
        for (task, row, requests) in &rows {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let subtask = Subtask {
                task: id.clone(),
                row: row.id().to_owned(),
            };
            let before = told.rows.get(&task.id).and_then(|rows| rows.get(row.id()));
            let before = before.filter(|said| said.merged == *requests).cloned();
            let merged = Merged {
                task,
                subtask: subtask.clone(),
                row,
                requests: requests.clone(),
                steps: &steps,
                behind: &behind,
                now,
            };
            let Some(look) = task.open_look(row.id()) else {
                merged.opens(before, days.contains(&subtask), &self.looks, &mut round);
                continue;
            };
            if !row.ended() && row.state.is_some() {
                let merged = LookOpened {
                    row: row.id().to_owned(),
                    requests: look.requests.clone().into(),
                };
                match self.looks.open(&id, merged) {
                    Ok(tells) => round.tells.extend(tells),
                    Err(error) => {
                        tracing::warn!(task = %id, row = row.id(), %error, "co_watch::lastmerge: a merged row is done at the next pass")
                    }
                }
            }
            let mut merges = requests.iter().filter_map(|name| task.shown_by(name));
            if merges.any(|pr| waiting.contains(pr)) || days.contains(&subtask) {
                continue;
            }
            if row.builds() == Some(false) {
                let seen = "it changes no program, so there is nothing to look at";
                if let Err(error) = self.looks.close(&id, row.id(), seen.to_owned()) {
                    tracing::warn!(task = %id, row = row.id(), %error, "co_watch::lastmerge: a row that changes no program stays open");
                }
                continue;
            }
            let holder = look.holder.as_ref().filter(|one| names.contains(&one.name));
            match holder {
                Some(holder) if Timestamp::from(holder.at) + AGAIN > now => {
                    merged.has(look, holder, before, &mut round);
                    continue;
                }
                Some(_) => {}
                None => {
                    let due = look.waits.as_ref().map(LookWait::due);
                    if let Some(due) = due.filter(|due| *due > now) {
                        round.wakes(due);
                        continue;
                    }
                }
            }
            ripe.push(Ripe {
                merged,
                look,
                holder: holder.map(|holder| (holder, before)),
            });
        }
        round.asks(now);
        round.gives(ripe, &told.given, &self.looks, now);
        self.ripe.leave(mem::take(&mut round.free));
        // One text stands at each of the rows that it asks about, and stays open while one of them has it.
        let stand = round.said.texts();
        for text in told.texts() {
            if !stand.contains(text) || round.renewed.contains(text) {
                self.sends.take_back(text)?;
            }
        }
        self.due = round.due;
        *told = round.said;
        Ok(round.tells)
    }
}

impl<G: GitHub, L: Looks> LastMerge<G, L> {
    /// The duty over the store of `staff`, whose looks wait for what is `serving`.
    pub fn new(
        staff: Arc<KeptStaff>,
        sends: WatcherSends,
        github: Arc<G>,
        serving: Arc<dyn Serving>,
        looks: L,
    ) -> LastMerge<G, L> {
        LastMerge {
            store: Arc::clone(staff.store()),
            staff,
            sends,
            github,
            serving,
            looks,
            ripe: Arc::default(),
            merges: HashMap::new(),
            due: None,
        }
    }

    /// This duty, which leaves in `ripe` the looks that found nobody at rest.
    pub fn leaving(self, ripe: Arc<RipeLooks>) -> LastMerge<G, L> {
        LastMerge { ripe, ..self }
    }

    /// The rows of `task` whose requests are all merged, each with those: the open ones that somebody took, and the done ones
    /// whose look is open. None that the owner's `hold` or a person holds.
    fn rows(
        &self,
        task: &Task,
        hold: Option<&Hold>,
    ) -> Result<Vec<(Row, BTreeSet<ChangeName>)>, StoreError> {
        let merged = match task.open() {
            true => task.merged_rows(None),
            false => BTreeMap::new(),
        };
        if merged.is_empty() && task.looked_rows().next().is_none() {
            return Ok(Vec::new());
        }
        let requests = |row: &Row| -> Option<BTreeSet<ChangeName>> {
            if row.ended() {
                return Some(task.open_look(row.id())?.requests.clone());
            }
            let merged = merged.get(row.id())?.iter().map(|(pr, _)| (*pr).clone());
            MergedRows::opens(row).then(|| merged.collect())
        };
        let plan = self.store.plan(&task.id)?;
        let rows = MergedRows::of(task, hold);
        let whose = plan
            .every()
            .iter()
            .filter(|row| !rows.held(row) && (rows.taken(row) || row.ended()));
        Ok(whose
            .filter_map(|row| Some((row.clone(), requests(row)?)))
            .collect())
    }

    /// The open rows of `tasks` that nobody took, by each row that they wait for.
    fn waits_of(&self, tasks: &[Arc<Task>]) -> BTreeMap<Subtask, Vec<Subtask>> {
        let mut behind = BTreeMap::<Subtask, Vec<Subtask>>::new();
        for task in tasks.iter().filter(|task| task.open()) {
            let (Ok(id), Ok(plan)) =
                (task.id.parse::<TaskId>(), self.store.plan(&task.id))
            else {
                tracing::warn!(task = %task.id, "co_watch::lastmerge: a plan did not read, so no builder is asked about its rows");
                continue;
            };
            let free = plan
                .every()
                .iter()
                .filter(|row| !row.ended() && row.taker().is_none());
            for row in free {
                let one = Subtask {
                    task: id.clone(),
                    row: row.id().to_owned(),
                };
                for other in row.rows_before(&id) {
                    behind.entry(other).or_default().push(one.clone());
                }
            }
        }
        behind
    }

    /// The rows that a member set a later look at, for a day still to come.
    fn later_days(&self, now: Timestamp) -> Result<BTreeSet<Subtask>, PassError> {
        let today = now.utc_day();
        let reminders = Reminders::of(&*self.store)?;
        let looks = reminders.looks();
        let to_come = looks
            .into_iter()
            .filter(|(reminder, _)| reminder.due.date() > today);
        Ok(to_come.map(|(_, look)| look.row.clone()).collect())
    }

    /// The steps of the rows of `task`, one of `tasks`; none where they do not read.
    fn steps(&self, task: &Arc<Task>, tasks: &[Arc<Task>]) -> Option<RowSteps> {
        match RowSteps::among(&*self.store, task, tasks) {
            Ok(steps) => Some(steps),
            Err(error) => {
                tracing::warn!(task = %task.id, %error, "co_watch::lastmerge: the steps did not read");
                None
            }
        }
    }

    /// Those of the merges `prs` that do not serve yet, as the programs that serve now hold them. Where the history of one
    /// does not read, the merges of its repository wait for the next pass, and those of the others are told.
    fn waiting(
        &mut self,
        prs: &BTreeSet<&PullRequestRef>,
    ) -> Result<BTreeSet<PullRequestRef>, PassError> {
        let Served { programs, unread } = self.serving.now();
        if let Some(error) = &unread {
            tracing::warn!(%error, "co_watch::lastmerge: what else serves is not known, so other merges wait");
        }
        let others = prs.iter().filter(|pr| !programs.contains_key(&pr.repo));
        let mut waiting: BTreeSet<PullRequestRef> = others
            .filter(|_| unread.is_some())
            .map(|pr| (*pr).clone())
            .collect();
        let mut failed = BTreeSet::new();
        let named: Vec<(&PullRequestRef, &Arc<dyn Program>)> = prs
            .iter()
            .filter_map(|pr| Some((*pr, programs.get(&pr.repo)?)))
            .collect();
        let unknown = named.iter().map(|(pr, _)| *pr);
        let unknown = unknown.filter(|pr| !self.merges.contains_key(*pr));
        self.look_up(&unknown.cloned().collect::<Vec<_>>())?;
        for (pr, program) in named {
            let commit = self.merges.get(pr);
            let commit = commit.filter(|_| !failed.contains(&pr.repo));
            let serves = commit.map(|commit| program.holds(commit)).transpose();
            let serves = serves.unwrap_or_else(|error| {
                tracing::warn!(repo = %pr.repo, %error, "co_watch::lastmerge: what serves does not read, so its merges wait");
                failed.insert(&pr.repo);
                None
            });
            if serves != Some(true) {
                waiting.insert(pr.clone());
            }
        }
        Ok(waiting)
    }

    /// Looks up the commits of the merges `prs`. One that GitHub does not tell yet, as just after the merge, is asked about
    /// at the next pass.
    fn look_up(&mut self, prs: &[PullRequestRef]) -> Result<(), GitHubError> {
        if prs.is_empty() {
            return Ok(());
        }
        let (settled, unread) =
            Answers::past_limit(self.github.settlements(prs), prs)?.apart();
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::lastmerge: they are asked about at the next pass");
        }
        let commits = prs.iter().filter_map(|pr| {
            let commit = settled.get(pr)?.commit.clone()?;
            Some((pr.clone(), commit))
        });
        self.merges.extend(commits);
        Ok(())
    }
}
