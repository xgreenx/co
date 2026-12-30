//! Requests nobody goes on with: an open pull request whose author is off or has left the staff, and that asks something
//! of that author: changes to answer, its self-review, a conflict, a failed check, or a draft to end. Who leads its task
//! hears of it once, and decides whether another member goes on with it or it closes.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Decision,
    MANAGER,
    PrState,
    PullRequestRef,
    StaffLimits,
};
use co_github::{
    Answers,
    Carry,
    CarryError,
    Ci,
    Known,
    MergeState,
    MergeStatus,
    github::GitHub,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_store::{
    Mover,
    index::Index,
    raised::TaskQuestions,
    roster::Roster,
    settings::Settings,
    task::{
        Of,
        Task,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    PassError,
    RETRY,
    Tell,
};

/// How often the duty looks.
const PACE: Duration = Duration::from_secs(60 * 60);

/// The duty: one pass an hour over the open requests.
pub struct Authorless<G> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The log that holds the open questions.
    pub sends: WatcherSends,
    /// Who is off.
    pub settings: Settings,
    /// GitHub, which tells how each request stands.
    pub github: Arc<G>,
    /// The commits' parents, by which a merge of the base carries a verdict.
    pub known: Known,
    /// Whether the last pass left a request unread, as its account's limit was used up.
    pub unread: bool,
}

/// The requests told of and still without their author, by link, each with that author's session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AuthorlessTold(BTreeMap<String, String>);

/// An open request whose author is off or has left.
struct Orphan {
    task: Task,
    pr: PullRequestRef,
    /// Its author's session.
    author: String,
    /// The author's name, and what became of it.
    gone: String,
    /// Who decides on it.
    lead: String,
    /// Whether its task is paused or an open question holds it.
    rests: bool,
}

impl Orphan {
    /// Those of `index`, each once, by the task it belongs to.
    fn all(
        index: &Index,
        roster: &Roster,
        limits: &StaffLimits,
        questions: &TaskQuestions,
    ) -> Vec<Orphan> {
        let gone = roster.gone(limits);
        let mut orphans = Vec::new();
        for task in index.open() {
            for (pr, author) in task.unsettled_pr_links() {
                let author = task.member_id(author);
                // A person outside the company wrote it, and its member only follows it.
                if !gone.has(author) || task.outside.contains_key(pr) {
                    continue;
                }
                let owner = index.task_of(&pr.into()).ok().flatten();
                if owner.is_none_or(|owner| owner.id != task.id) {
                    continue;
                }
                let state = match roster.fired.contains(author) {
                    true => "has left the staff",
                    false => "is off",
                };
                orphans.push(Orphan {
                    pr: pr.clone(),
                    author: author.to_owned(),
                    gone: format!("{} {state}", task.name_of(author, roster)),
                    lead: task.lead(&gone).unwrap_or(MANAGER).to_owned(),
                    rests: task.paused.is_some() || questions.blocks(task, pr),
                    task: task.clone(),
                });
            }
        }
        orphans
    }

    /// What it asks of its author, as GitHub tells its merge `state` and its checks at `now`.
    fn asks(
        &self,
        state: &MergeState,
        ci: Option<&Ci>,
        carry: &mut Carry<'_>,
        now: At,
    ) -> Result<Vec<&'static str>, CarryError> {
        if state.state != PrState::Open {
            return Ok(Vec::new());
        }
        let mut asks = Vec::new();
        let mut turns = self.task.turns(carry);
        let turn = turns.turn(&self.pr)?;
        if let Some(turn) =
            turn.filter(|turn| matches!(turn.mover(now), Some(Mover::Author(_))))
        {
            let reviews = turns.reviews(&self.pr, turn.sha.as_ref())?;
            let changes = reviews
                .values()
                .any(|verdict| verdict.decision == Decision::Changes);
            asks.push(match changes {
                true => "its changes wait for an answer",
                false => "its self-review is missing",
            });
        }
        if state.asks_changes() {
            asks.push("GitHub shows changes requested");
        }
        match state.status {
            MergeStatus::Draft => asks.push("it is a draft"),
            MergeStatus::Dirty => asks.push("it conflicts with its base"),
            MergeStatus::Behind => asks.push("its base has to be merged in"),
            MergeStatus::Clean
            | MergeStatus::Unstable
            | MergeStatus::Blocked
            | MergeStatus::Unknown => {}
        }
        if ci.is_some_and(Ci::red) {
            asks.push("a check failed");
        }
        Ok(asks)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Authorless<G> {
    const NAME: &'static str = "authorless";
    const EVERY: Duration = PACE;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = AuthorlessTold;
    type Error = PassError;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.unread.then(|| now + RETRY)
    }

    fn pass(
        &mut self,
        told: &mut AuthorlessTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.unread = false;
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self
            .sends
            .room
            .read(|mailroom| mailroom.questions().of(&ids));
        let mut orphans = self.staff.read(|index, roster| {
            Orphan::all(index, roster, &self.settings.now().limits, &questions)
        })?;
        told.0.retain(|link, author| {
            let still = |orphan: &Orphan| {
                orphan.author == *author && orphan.pr.to_string() == *link
            };
            orphans.iter().any(still)
        });
        orphans.retain(|orphan| {
            !orphan.rests && !told.0.contains_key(&orphan.pr.to_string())
        });
        if orphans.is_empty() {
            return Ok(Vec::new());
        }
        let prs: Vec<PullRequestRef> =
            orphans.iter().map(|orphan| orphan.pr.clone()).collect();
        let (states, unread) =
            Answers::past_limit(self.github.merge_states(&prs), &prs)?.apart();
        let (checks, unchecked) =
            Answers::past_limit(self.github.checks(&prs), &prs)?.apart();
        self.unread = !(unread.is_empty() && unchecked.is_empty());
        let mut carry = Carry::new(&*self.github, self.known.clone(), Carry::monotonic());
        carry.expect(&prs.iter().collect::<Vec<_>>());
        let mut lines: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for orphan in orphans {
            if let Some(error) = unread.why(&orphan.pr).or(unchecked.why(&orphan.pr)) {
                tracing::warn!(pr = %orphan.pr, %error, "authorless: the request was not read, so it stays untold");
                continue;
            }
            let Some(state) = states.get(&orphan.pr) else {
                tracing::warn!(pr = %orphan.pr, "authorless: GitHub did not tell the request");
                continue;
            };
            let asks = match orphan.asks(
                state,
                checks.get(&orphan.pr),
                &mut carry,
                now.into(),
            ) {
                Ok(asks) => asks,
                Err(error) => {
                    tracing::warn!(pr = %orphan.pr, %error, "authorless: whose turn the request is is not known");
                    continue;
                }
            };
            if asks.is_empty() {
                continue;
            }
            let Orphan {
                task,
                pr,
                author,
                gone,
                lead,
                ..
            } = orphan;
            let row = match task.rows_of(&pr, Of::Any) {
                [] => String::new(),
                [row] => format!(" row `{row}`"),
                rows => format!(" rows `{}`", rows.join("`, `")),
            };
            let line = format!("- {}{row}, {pr}: {}.", task.id, asks.join(", "));
            lines.entry((lead, gone)).or_default().push(line);
            told.0.insert(pr.to_string(), author);
        }
        let tells = lines.into_iter().map(|((lead, gone), lines)| {
            let text = format!(
                "**{gone}, and nobody goes on with what it wrote:**\n{}\nGive each to another member, who goes on from its \
                 branch and links it again, or close it. This comes once.",
                lines.join("\n")
            );
            Tell::act(lead, text, Wake::Now)
        });
        Ok(tells.collect())
    }
}
