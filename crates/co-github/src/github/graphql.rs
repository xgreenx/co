//! The GraphQL fragments co asks for many PRs at once, one aliased `repository` per PR, and the answers they read
//! into.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::time::Duration;

use co_core::{At, Conclusion, PrState, PullRequestRef, Repo, Sha};
use indexmap::{IndexMap, IndexSet};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Deserializer};

use crate::github::actions::{Annotation, RunStatus};
use crate::github::login::{FirstLine, Login};
use crate::github::pull_request::{
    Activity, Asked, Association, Base, CheckStands, Ci, Head, HeadCheck, Headline, LinkState, Look, MergeMethods,
    MergeState, Merged, Note, Outcome, Settlement, Tips, Title,
};
use crate::github::reader::Reader;
use crate::github::stamp::Stamp;
use crate::github::state::{MergeStatus, ReviewDecision, RollupState};

/// A fragment on `PullRequest`, its text, and how many PRs one query asks it for: GitHub caps a query's cost.
pub(crate) trait Fragment: DeserializeOwned + Send {
    /// The fragment's name in `TEXT`.
    const NAME: &'static str;
    /// The fragment's definition.
    const TEXT: &'static str;
    /// PRs per query.
    const BATCH: usize;
    /// Who may read all of it.
    const READER: Reader = Reader::App;

    /// Whether the App sees here what the login `gh` holds would. GitHub names a member of an organization who shows
    /// the membership to nobody a contributor or a stranger to it, and says nothing of it.
    fn whole(&self) -> bool {
        true
    }
}

/// PRs per query that reads up to 200 comments and reviews each.
const PR_BATCH: usize = 25;
/// PRs per query that has GitHub work out for each whether it merges and rebases, which takes the time: small ones,
/// asked together, answer sooner.
const MERGE_BATCH: usize = 5;
/// PRs per query that reads two fields each.
const STATE_BATCH: usize = 100;

/// A connection's nodes.
#[derive(Debug, Deserialize)]
pub(crate) struct Nodes<T> {
    pub(crate) nodes: Vec<T>,
}

/// A connection's size.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Count {
    pub(crate) total_count: u64,
}

/// What GitHub makes of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum AuthorKind {
    /// `Bot`: an App's account.
    Bot,
    /// Any other, such as `User` or `Organization`.
    #[serde(other)]
    Person,
}

/// An author, a bot or not.
#[derive(Debug, Deserialize)]
#[serde(from = "AuthorRaw")]
pub(crate) struct Author {
    pub(crate) login: Login,
    bot: bool,
    /// GitHub's number of the account, which the REST API gives.
    pub(crate) id: Option<u64>,
}

/// An author with its kind, which GraphQL names `__typename` and the REST API `type`.
#[derive(Debug, Deserialize)]
struct AuthorRaw {
    login: Login,
    #[serde(rename = "__typename", alias = "type")]
    kind: AuthorKind,
    #[serde(default)]
    id: Option<u64>,
}

impl From<AuthorRaw> for Author {
    /// GraphQL names an app without the mark of one, so its type gives it.
    fn from(AuthorRaw { login, kind, id }: AuthorRaw) -> Self {
        let bot = kind == AuthorKind::Bot;
        Self {
            login: if bot { login.of_app() } else { login },
            bot,
            id,
        }
    }
}

impl Author {
    /// The ghost's, for a deleted account.
    fn ghost() -> Self {
        Self {
            login: Login::ghost(),
            bot: false,
            id: None,
        }
    }

    pub(crate) fn bot(&self) -> bool {
        self.bot
    }

    /// Whether the App sees how `author` stands to a repository: a tie it names holds, and no bot has one.
    fn tied(author: Option<&Author>, association: Association) -> bool {
        association.inside() || author.is_none_or(Author::bot)
    }
}

/// An account by login alone: a commit's user, whose login marks an app, or who merged.
#[derive(Debug, Deserialize)]
pub(crate) struct Named {
    login: Login,
}

/// One PR of `activity.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityRaw {
    author: Option<Author>,
    author_association: Association,
    commits: Nodes<CommitNode>,
    comments: Nodes<CommentRaw>,
    reviews: Nodes<ReviewRaw>,
}

#[derive(Debug, Deserialize)]
struct CommitNode {
    commit: CommitRaw,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitRaw {
    committed_date: Stamp,
    url: String,
    message: String,
    author: Option<GitActor>,
    parents: Count,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GitActor {
    user: Option<Named>,
}

impl GitActor {
    /// The account GitHub ties it to.
    pub(crate) fn account(self) -> Option<Login> {
        self.user.map(|user| user.login).filter(|login| !login.is_empty())
    }
}

/// A comment on a PR's conversation.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommentRaw {
    author: Option<Author>,
    author_association: Association,
    created_at: Stamp,
    last_edited_at: Option<Stamp>,
    url: String,
    body: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRaw {
    author: Option<Author>,
    author_association: Association,
    submitted_at: Option<Stamp>,
    last_edited_at: Option<Stamp>,
    url: String,
    body: String,
    comments: Count,
}

impl Fragment for ActivityRaw {
    const NAME: &'static str = "Activity";
    const TEXT: &'static str = include_str!("../../graphql/activity.graphql");
    const BATCH: usize = PR_BATCH;

    fn whole(&self) -> bool {
        let comments = self
            .comments
            .nodes
            .iter()
            .map(|c| (c.author.as_ref(), c.author_association));
        let reviews = self
            .reviews
            .nodes
            .iter()
            .map(|r| (r.author.as_ref(), r.author_association));
        let mut posts = comments
            .chain(reviews)
            .chain([(self.author.as_ref(), self.author_association)]);
        posts.all(|(author, association)| Author::tied(author, association))
    }
}

/// A comment or a review as a note reads it.
pub(crate) struct Post {
    pub(crate) author: Option<Author>,
    pub(crate) association: Association,
    pub(crate) at: Stamp,
    pub(crate) edited: Option<Stamp>,
    pub(crate) url: String,
    pub(crate) says: bool,
    pub(crate) body: String,
}

impl From<Post> for Note {
    /// A post by its author, as one of the repo's people or not.
    fn from(post: Post) -> Self {
        let author = post.author.unwrap_or_else(Author::ghost);
        let agent = author.login.is_owner() && FirstLine::of(&post.body).signed_by_agent();
        Self {
            bot: author.bot(),
            author: author.login,
            at: post.at.0,
            edited: post.edited.map(|stamp| stamp.0),
            url: post.url,
            says: post.says,
            agent,
            member: post.association.inside(),
            commit: false,
            text: post.body,
        }
    }
}

impl From<CommentRaw> for Note {
    /// A comment says something when its text is not blank.
    fn from(comment: CommentRaw) -> Self {
        Note::from(Post {
            says: !comment.body.trim().is_empty(),
            author: comment.author,
            association: comment.author_association,
            at: comment.created_at,
            edited: comment.last_edited_at,
            url: comment.url,
            body: comment.body,
        })
    }
}

impl From<ActivityRaw> for Activity {
    /// A merge of main keeps the PR mergeable and answers nothing: a push is a one-parent commit. Agents commit as the
    /// owner or the App; a commit GitHub ties to another account is that person's note. Only someone with write access
    /// pushes to our branches; the branch of a PR someone else opened is theirs, so its commits are as much one of the
    /// repo's people's as its opener is.
    fn from(raw: ActivityRaw) -> Self {
        let opener = raw.author.map_or_else(Login::ghost, |a| a.login);
        let member = opener.opened_by_us() || raw.author_association.inside();
        let mut own = Vec::new();
        let mut foreign = Vec::new();
        for c in raw.commits.nodes.into_iter().map(|n| n.commit) {
            if c.parents.total_count != 1 {
                continue;
            }
            match c.author.and_then(|a| a.user).map(|u| u.login) {
                Some(login) if !login.is_empty() && !login.is_owner() && !login.is_app() => foreign.push(Note {
                    author: login,
                    at: c.committed_date.0,
                    edited: None,
                    url: c.url,
                    bot: false,
                    says: true,
                    agent: false,
                    member,
                    commit: true,
                    text: c.message,
                }),
                _ => own.push(c.committed_date),
            }
        }
        let mut notes: Vec<Note> = raw.comments.nodes.into_iter().map(Note::from).collect();
        notes.extend(raw.reviews.nodes.into_iter().filter_map(|r| {
            Some(Note::from(Post {
                says: !r.body.trim().is_empty() || r.comments.total_count > 0,
                author: r.author,
                association: r.author_association,
                at: r.submitted_at?,
                edited: r.last_edited_at,
                url: r.url,
                body: r.body,
            }))
        }));
        notes.append(&mut foreign);
        notes.sort_by_key(|n| n.at);
        Self {
            pushed: own.into_iter().max().map(|s| s.0),
            notes,
            opener,
        }
    }
}

/// One PR of `checks.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChecksRaw {
    title: String,
    head_ref_name: String,
    base_ref_name: String,
    #[serde(default)]
    base_ref: Option<RuledRef>,
    is_cross_repository: bool,
    author: Option<Author>,
    is_draft: bool,
    head: Nodes<CheckedNode>,
}

/// A base branch by the rules on it; none on one that was deleted.
#[derive(Debug, Deserialize)]
struct RuledRef {
    rules: Option<Nodes<Rule>>,
}

/// A rule of a branch, by its parameters; none on a rule that has none.
#[derive(Debug, Deserialize)]
struct Rule {
    parameters: Option<RuleParameters>,
}

/// The checks a rule requires; none on a rule of another kind.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleParameters {
    #[serde(default)]
    required_status_checks: Vec<RequiredCheck>,
}

#[derive(Debug, Deserialize)]
struct RequiredCheck {
    context: String,
}

impl RuledRef {
    /// The name of each check its rules require.
    fn required(self) -> Vec<String> {
        let rules = self.rules.map(|rules| rules.nodes).unwrap_or_default();
        let checks = rules.into_iter().filter_map(|rule| rule.parameters);
        let names = checks.flat_map(|asked| asked.required_status_checks);
        first_of_each(names.map(|check| check.context))
    }
}

#[derive(Debug, Deserialize)]
struct CheckedNode {
    commit: CheckedCommit,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckedCommit {
    oid: Sha,
    status_check_rollup: Option<Rollup>,
    check_suites: Option<Nodes<Started>>,
}

/// A suite of the commit, by the workflow that runs it; none for another app's, which may never run a check.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    id: String,
    #[serde(default, deserialize_with = "status")]
    status: Option<RunStatus>,
    created_at: Option<Stamp>,
    workflow_run: Option<StartedRun>,
}

#[derive(Debug, Deserialize)]
struct StartedRun {
    event: String,
    workflow: NamedWorkflow,
}

#[derive(Debug, Deserialize)]
struct NamedWorkflow {
    id: String,
    name: String,
}

impl CheckedCommit {
    /// How long after its last check ended a head without any workflow may still get its first one.
    const SETTLES: Duration = Duration::from_secs(60);

    /// What the head's checks wait for and GitHub's rollup leaves out: each workflow that goes on while none of its
    /// listed jobs does, and before the first workflow, that one, while the head's checks are fresh at `now`.
    fn to_come(&self, now: At) -> Vec<String> {
        let contexts = self
            .status_check_rollup
            .as_ref()
            .map(Rollup::newest)
            .unwrap_or_default();
        let mut newest = IndexMap::new();
        for suite in self.check_suites.iter().flat_map(|suites| &suites.nodes) {
            let Some(run) = &suite.workflow_run else { continue };
            let made = |suite: &Started| suite.created_at.map(|stamp| stamp.0);
            let held = newest.entry((&run.event, &run.workflow.id)).or_insert((suite, run));
            if made(suite) >= made(held.0) {
                *held = (suite, run);
            }
        }
        if newest.is_empty() {
            let last = contexts.iter().filter_map(|context| context.ended()).max();
            let fresh = last.is_some_and(|last| now < last + Self::SETTLES);
            return fresh.then(|| "the first workflow".to_owned()).into_iter().collect();
        }
        let goes_on = |id: &str| {
            let mut own = contexts
                .iter()
                .filter(|context| context.suite().is_some_and(|suite| suite.id == id));
            own.any(|context| !context.failed() && !context.passed())
        };
        newest
            .into_values()
            .filter(|(suite, _)| suite.status != Some(RunStatus::Completed) && !goes_on(&suite.id))
            .map(|(_, run)| format!("workflow {}", run.workflow.name))
            .collect()
    }
}

#[derive(Debug, Deserialize)]
struct Rollup {
    state: Option<RollupState>,
    contexts: Option<Nodes<Context>>,
}

/// A check's conclusion in GraphQL's spelling, uppercase; none for a check that runs.
fn uppercase<'de, D: Deserializer<'de>>(found: D) -> Result<Option<Conclusion>, D::Error> {
    let text = Option::<String>::deserialize(found)?;
    Ok(text.and_then(|text| text.to_lowercase().parse().ok()))
}

/// How far a check run got, in the same spelling.
fn status<'de, D: Deserializer<'de>>(found: D) -> Result<Option<RunStatus>, D::Error> {
    let text = Option::<String>::deserialize(found)?;
    Ok(text.map(|text| RunStatus::from(text.to_lowercase())))
}

impl Rollup {
    /// The newest run of each check, in the checks' first order. A run a later one took over stays in GitHub's list, and
    /// its end says nothing of the head any more. Once a workflow runs anew, each check of its run before is taken over,
    /// also one the new run has not come to: GitHub lists a job that waits for others only when it may start.
    fn newest(&self) -> Vec<&Context> {
        let listed = || self.contexts.iter().flat_map(|contexts| &contexts.nodes);
        let runs = Self::newest_by(listed(), |context| context.suite().map(Suite::source));
        let current = listed().filter(|context| {
            let suite = context.suite();
            suite.is_none_or(|suite| runs.get(&Some(suite.source())).and_then(|run| run.suite()) == Some(suite))
        });
        let checks = Self::newest_by(current, |context| {
            (context.name(), context.suite().map(|suite| &suite.id))
        });
        checks.into_values().collect()
    }

    /// The newest of the `contexts` that share a key.
    fn newest_by<'a, K: Eq + Hash>(
        contexts: impl Iterator<Item = &'a Context>,
        key: impl Fn(&'a Context) -> K,
    ) -> IndexMap<K, &'a Context> {
        let mut newest = IndexMap::new();
        for context in contexts {
            let held = newest.entry(key(context)).or_insert(context);
            if context.age() >= held.age() {
                *held = context;
            }
        }
        newest
    }

    /// How the checks stand together, by the newest run of each. GitHub's own word counts the runs before it, so it
    /// holds only while there are none.
    fn state(&self) -> Option<RollupState> {
        let newest = self.newest();
        let listed = self.contexts.as_ref().map_or(0, |contexts| contexts.nodes.len());
        if newest.len() == listed {
            return self.state;
        }
        Some(if newest.iter().any(|context| context.failed()) {
            RollupState::Failure
        } else if newest.iter().all(|context| context.passed()) {
            RollupState::Success
        } else {
            RollupState::Pending
        })
    }
}

/// The check runs that one event started together.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suite {
    id: String,
    created_at: Option<Stamp>,
    app: Option<SuiteApp>,
    workflow_run: Option<SuiteRun>,
}

impl Suite {
    /// What starts such a suite. Two workflows, or two events, may each run a check of one name, and neither run stands
    /// for the other.
    fn source(&self) -> (Option<&SuiteApp>, Option<&SuiteRun>) {
        (self.app.as_ref(), self.workflow_run.as_ref())
    }
}

/// The app that runs the checks of a suite.
#[derive(Debug, PartialEq, Eq, Hash, Deserialize)]
struct SuiteApp {
    slug: String,
}

/// The workflow a suite runs and the event that started it.
#[derive(Debug, PartialEq, Eq, Hash, Deserialize)]
struct SuiteRun {
    event: String,
    workflow: SuiteWorkflow,
}

#[derive(Debug, PartialEq, Eq, Hash, Deserialize)]
struct SuiteWorkflow {
    id: String,
}

/// One check of a rollup: a check run with its conclusion and its end, or a commit status with its state and when it was
/// set.
#[derive(Debug, Deserialize)]
#[serde(tag = "__typename", rename_all_fields = "camelCase")]
enum Context {
    CheckRun {
        id: String,
        name: String,
        #[serde(default, deserialize_with = "status")]
        status: Option<RunStatus>,
        #[serde(default, deserialize_with = "uppercase")]
        conclusion: Option<Conclusion>,
        started_at: Option<Stamp>,
        completed_at: Option<Stamp>,
        check_suite: Option<Box<Suite>>,
    },
    StatusContext {
        context: String,
        state: RollupState,
        created_at: Option<Stamp>,
    },
}

/// One check run of `annotated.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct Annotated {
    id: String,
    annotations: Option<Nodes<Said>>,
}

impl Annotated {
    /// The fragment's name in `TEXT`.
    pub(crate) const NAME: &'static str = "Annotated";
    /// The fragment's definition.
    pub(crate) const TEXT: &'static str = include_str!("../../graphql/annotated.graphql");
    /// Check runs per query: GitHub looks up at most 100 ids in one.
    pub(crate) const BATCH: usize = 100;

    /// The check run's id where GitHub never started it, for the account's billing.
    pub(crate) fn refused(self) -> Option<String> {
        let said = self.annotations.map(|said| said.nodes).unwrap_or_default();
        said.iter()
            .any(|said| Annotation::billing(&said.message))
            .then_some(self.id)
    }
}

/// An annotation of a check run, by its message.
#[derive(Debug, Deserialize)]
struct Said {
    message: String,
}

impl Context {
    fn name(&self) -> &str {
        match self {
            Self::CheckRun { name, .. } => name,
            Self::StatusContext { context, .. } => context,
        }
    }

    /// The suite of a check run; none of a commit status.
    fn suite(&self) -> Option<&Suite> {
        match self {
            Self::CheckRun { check_suite, .. } => check_suite.as_deref(),
            Self::StatusContext { .. } => None,
        }
    }

    /// Its place among the runs it is told apart from, the newest last: by when its suite was made, since a late job of an
    /// older suite may start after the first ones of a newer. In one suite a run that waits to start is newer than each
    /// that started, and of two from one second the one that has not passed counts.
    fn age(&self) -> (Option<At>, bool, Option<At>, bool) {
        let made = self.suite().and_then(|suite| suite.created_at);
        let began = match self {
            Self::CheckRun {
                started_at,
                completed_at,
                ..
            } => started_at.or(*completed_at),
            Self::StatusContext { created_at, .. } => *created_at,
        };
        let [made, began] = [made, began].map(|stamp| stamp.map(|stamp| stamp.0));
        (made, began.is_none(), began, !self.passed())
    }

    /// When it ended, passed or failed.
    fn ended(&self) -> Option<At> {
        let ended = match self {
            Self::CheckRun { completed_at, .. } => completed_at,
            Self::StatusContext { created_at, .. } => created_at,
        };
        ended.map(|stamp| stamp.0)
    }

    /// How it ended; none where it said nothing of the commit, as a skipped one.
    fn outcome(&self) -> Option<Outcome> {
        match self {
            _ if self.failed() => Some(Outcome::Failed),
            Self::CheckRun { conclusion, .. } => (*conclusion == Some(Conclusion::Success)).then_some(Outcome::Passed),
            Self::StatusContext { .. } => self.passed().then_some(Outcome::Passed),
        }
    }

    /// How it stands, and since when. GitHub sets `startedAt` of a check run that waits to when its wait began.
    fn stands(&self) -> CheckStands {
        let (Self::CheckRun { started_at: set, .. } | Self::StatusContext { created_at: set, .. }) = self;
        let since = set.map(|stamp| stamp.0);
        match self {
            _ if self.passed() || self.failed() => CheckStands::Ended {
                outcome: self.outcome(),
                started: self.run().and(since),
                ended: self.ended(),
            },
            // One that GitHub gave up.
            Self::CheckRun {
                status: Some(RunStatus::Completed),
                ..
            } => CheckStands::Ended {
                outcome: None,
                started: since,
                ended: self.ended(),
            },
            Self::CheckRun {
                status: Some(RunStatus::Waiting | RunStatus::Other(_)),
                ..
            } => CheckStands::Waits(since),
            _ => CheckStands::Runs(since),
        }
    }

    /// Since when it is owed: a check that failed since it ended, one that runs since it started; none for one that
    /// passed.
    fn owed(&self) -> Option<At> {
        match self {
            _ if self.passed() => None,
            Self::CheckRun { started_at, .. } if !self.failed() => started_at.map(|stamp| stamp.0),
            _ => self.ended(),
        }
    }

    fn failed(&self) -> bool {
        match self {
            Self::CheckRun { conclusion, .. } => conclusion.as_ref().is_some_and(Conclusion::failed),
            Self::StatusContext { state, .. } => matches!(state, RollupState::Failure | RollupState::Error),
        }
    }

    /// Whether it is a check run someone, or a later run, cancelled.
    fn cancelled(&self) -> bool {
        matches!(
            self,
            Self::CheckRun {
                conclusion: Some(Conclusion::Cancelled),
                ..
            }
        )
    }

    fn passed(&self) -> bool {
        match self {
            Self::CheckRun { conclusion, .. } => conclusion.as_ref().is_some_and(Conclusion::passed),
            Self::StatusContext { state, .. } => *state == RollupState::Success,
        }
    }

    /// The id of a check run; none of a commit status.
    fn run(&self) -> Option<&str> {
        match self {
            Self::CheckRun { id, .. } => Some(id),
            Self::StatusContext { .. } => None,
        }
    }
}

impl ChecksRaw {
    /// The id of each check run of its head that failed and that no later run took over.
    pub(crate) fn failed_runs(&self) -> impl Iterator<Item = &str> {
        let rollups = self
            .head
            .nodes
            .iter()
            .filter_map(|node| node.commit.status_check_rollup.as_ref());
        let newest = rollups.flat_map(Rollup::newest);
        newest.filter(|c| c.failed()).filter_map(Context::run)
    }
}

impl Fragment for ChecksRaw {
    const NAME: &'static str = "Checks";
    const TEXT: &'static str = include_str!("../../graphql/checks.graphql");
    const BATCH: usize = PR_BATCH;
    // The App's token may not read a commit's statuses, which stand among its checks.
    const READER: Reader = Reader::Holder;
}

/// Names in their first order, each once.
fn first_of_each<N: Eq + Hash + Into<String>>(names: impl Iterator<Item = N>) -> Vec<String> {
    names.collect::<IndexSet<_>>().into_iter().map(Into::into).collect()
}

impl Ci {
    /// From one PR of the Checks fragment and the ids of the check runs GitHub `refused` to start for the account's
    /// billing, as they stand at `now`; None for a PR with no commit.
    pub(crate) fn of(raw: ChecksRaw, refused: &HashSet<String>, now: At) -> Option<Self> {
        let commit = raw.head.nodes.into_iter().next()?.commit;
        let rollup = commit.status_check_rollup.as_ref();
        let to_come = commit.to_come(now);
        let state = match rollup.and_then(Rollup::state) {
            None | Some(RollupState::Success) if !to_come.is_empty() => Some(RollupState::Pending),
            state => state,
        };
        let contexts = rollup.map(Rollup::newest).unwrap_or_default();
        let runs = || contexts.iter().copied();
        let refused = |c: &Context| c.run().is_some_and(|run| refused.contains(run));
        let failed_itself = |name: &str| runs().any(|c| c.name() == name && c.failed() && !c.cancelled());
        let failed = || {
            let ran = runs().filter(|c| c.failed() && !refused(c));
            ran.filter_map(Context::ended)
        };
        Some(Self {
            head: commit.oid,
            draft: raw.is_draft,
            state,
            failing: first_of_each(runs().filter(|c| c.failed()).map(Context::name)),
            refused: first_of_each(runs().filter(|c| refused(c)).map(Context::name)),
            failed: failed().min(),
            last_owed: runs().filter(|c| !refused(c)).filter_map(Context::owed).max(),
            cancelled: first_of_each(
                runs()
                    .filter(|c| c.cancelled())
                    .map(Context::name)
                    .filter(|name| !failed_itself(name)),
            ),
            running: first_of_each(
                runs()
                    .filter(|c| !c.failed() && !c.passed())
                    .map(Context::name)
                    .chain(to_come.iter().map(String::as_str)),
            ),
            required: raw.base_ref.map(RuledRef::required).unwrap_or_default(),
            tests: Vec::new(),
            opener: raw.author.map_or_else(Login::ghost, |a| a.login),
            title: raw.title,
            branch: raw.head_ref_name,
            base: raw.base_ref_name,
            cross: raw.is_cross_repository,
            passed: first_of_each(runs().filter(|c| c.passed()).map(Context::name)),
            checks: runs()
                .map(|c| HeadCheck {
                    name: c.name().to_owned(),
                    stands: c.stands(),
                })
                .collect(),
        })
    }
}

/// One PR of `merge_state.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MergeStateRaw {
    pub(crate) merge_state_status: MergeStatus,
    pub(crate) review_decision: Option<ReviewDecision>,
    pub(crate) can_be_rebased: bool,
    pub(crate) state: PrState,
    pub(crate) base_ref_name: String,
    /// None once the branch is deleted.
    base_ref: Option<Heading>,
    /// None while nobody set it to merge by itself.
    pub(crate) auto_merge_request: Option<IgnoredAny>,
    pub(crate) base_repository: BaseRepository,
}

impl MergeStateRaw {
    /// The open PR this one is stacked on: the one whose head is its base branch, where that is not the repository's
    /// default branch. A fork's branch of that name heads another PR.
    pub(crate) fn stacked_on(&self) -> Option<PullRequestRef> {
        if self.state != PrState::Open || self.based_on_default() {
            return None;
        }
        let headed = &self.base_ref.as_ref()?.prs.nodes;
        headed
            .iter()
            .find(|pr| !pr.is_cross_repository)
            .map(|pr| pr.url.clone())
    }

    /// Whether its base is the repository's default branch.
    pub(crate) fn based_on_default(&self) -> bool {
        self.base_ref_name == self.base_repository.default_branch_ref.name
    }
}

/// A branch, with the open PRs it heads.
#[derive(Debug, Deserialize)]
struct Heading {
    #[serde(rename = "associatedPullRequests")]
    prs: Nodes<Headed>,
}

/// One PR a branch heads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Headed {
    url: PullRequestRef,
    is_cross_repository: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BaseRepository {
    pub(crate) default_branch_ref: BranchRef,
    rebase_merge_allowed: bool,
    merge_commit_allowed: bool,
    squash_merge_allowed: bool,
}

impl From<&BaseRepository> for MergeMethods {
    fn from(repository: &BaseRepository) -> Self {
        Self {
            rebase: repository.rebase_merge_allowed,
            merge: repository.merge_commit_allowed,
            squash: repository.squash_merge_allowed,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct BranchRef {
    pub(crate) name: String,
}

impl From<MergeStateRaw> for MergeState {
    fn from(raw: MergeStateRaw) -> Self {
        Self {
            stacked_on: raw.stacked_on(),
            into_default: raw.based_on_default(),
            methods: MergeMethods::from(&raw.base_repository),
            status: raw.merge_state_status,
            decision: raw.review_decision,
            rebaseable: raw.can_be_rebased,
            state: raw.state,
            by_itself: raw.auto_merge_request.is_some(),
        }
    }
}

impl Fragment for MergeStateRaw {
    const NAME: &'static str = "MergeState";
    const TEXT: &'static str = include_str!("../../graphql/merge_state.graphql");
    const BATCH: usize = MERGE_BATCH;
}

/// One PR of `look.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct LookRaw {
    #[serde(flatten)]
    merge: MergeStateRaw,
    #[serde(flatten)]
    activity: ActivityRaw,
    #[serde(rename = "baseRefOid")]
    base_tip: Sha,
    newest: Nodes<Newest>,
}

#[derive(Debug, Deserialize)]
struct Newest {
    commit: NewestCommit,
}

#[derive(Debug, Deserialize)]
struct NewestCommit {
    oid: Sha,
    parents: Nodes<Parent>,
}

#[derive(Debug, Deserialize)]
struct Parent {
    oid: Sha,
}

impl Fragment for LookRaw {
    const NAME: &'static str = "Look";
    const TEXT: &'static str = concat!(
        include_str!("../../graphql/merge_state.graphql"),
        include_str!("../../graphql/activity.graphql"),
        include_str!("../../graphql/look.graphql")
    );
    const BATCH: usize = 1;

    fn whole(&self) -> bool {
        self.activity.whole()
    }
}

impl Look {
    /// From one PR of the Look fragment; None for a PR with no commit.
    pub(crate) fn of(raw: LookRaw) -> Option<Look> {
        let newest = raw.newest.nodes.into_iter().next()?.commit;
        let base = Base {
            branch: raw.merge.base_ref_name.clone(),
            tip: raw.base_tip,
        };
        Some(Look {
            merge: raw.merge.into(),
            activity: raw.activity.into(),
            tips: Tips {
                base,
                head: newest.oid,
                parents: newest.parents.nodes.into_iter().map(|parent| parent.oid).collect(),
            },
        })
    }
}

/// One PR of `base.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct BaseRaw {
    #[serde(rename = "baseRefName")]
    branch: String,
    #[serde(rename = "baseRefOid")]
    tip: Sha,
}

impl Fragment for BaseRaw {
    const NAME: &'static str = "Base";
    const TEXT: &'static str = include_str!("../../graphql/base.graphql");
    const BATCH: usize = STATE_BATCH;
}

/// The PRs each of a PR's commits belongs to.
#[derive(Debug, Deserialize)]
pub(crate) struct MergedBelowRaw {
    commits: Nodes<HeldCommit>,
}

#[derive(Debug, Deserialize)]
struct HeldCommit {
    commit: Holders,
}

#[derive(Debug, Deserialize)]
struct Holders {
    #[serde(rename = "associatedPullRequests")]
    prs: Nodes<Holder>,
}

/// One PR a commit belongs to.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Holder {
    number: u64,
    head_ref_oid: Sha,
    base_ref_name: String,
    /// None where that repository is gone.
    base_repository: Option<HolderRepo>,
    /// None for a PR not merged.
    merge_commit: Option<Landed>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HolderRepo {
    name_with_owner: String,
}

#[derive(Debug, Deserialize)]
struct Landed {
    oid: Sha,
}

impl Fragment for MergedBelowRaw {
    const NAME: &'static str = "MergedBelow";
    const TEXT: &'static str = include_str!("../../graphql/merged-below.graphql");
    const BATCH: usize = 1;
}

impl MergedBelowRaw {
    /// The merged PRs among them, each once, but for `pr` itself and those of another repository.
    pub(crate) fn others(self, pr: &PullRequestRef) -> Vec<Merged> {
        let holders = self.commits.nodes.into_iter().flat_map(|held| held.commit.prs.nodes);
        let ours = holders.filter(|holder| {
            let of = holder.base_repository.as_ref();
            of.is_some_and(|of| of.name_with_owner.eq_ignore_ascii_case(pr.repo.as_str()))
        });
        let merged = ours.filter(|holder| holder.number != pr.number).filter_map(|holder| {
            let merged = Merged {
                number: holder.number,
                head: holder.head_ref_oid,
                base: holder.base_ref_name,
                landed: holder.merge_commit?.oid,
            };
            Some((merged.number, merged))
        });
        merged.collect::<BTreeMap<_, _>>().into_values().collect()
    }
}

impl From<BaseRaw> for Base {
    fn from(BaseRaw { branch, tip }: BaseRaw) -> Self {
        Self { branch, tip }
    }
}

/// One PR of `head.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HeadRaw {
    head_ref_oid: Sha,
    additions: u64,
    deletions: u64,
    changed_files: u64,
    state: PrState,
    is_draft: bool,
    is_cross_repository: bool,
    author: Option<Author>,
    author_association: Association,
    base_ref_name: String,
    timeline_items: Nodes<BaseMove>,
    review_requests: Nodes<ReviewRequest>,
    requests: Nodes<RequestedAt>,
}

/// GitHub's move of a PR onto its deleted base's own base.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaseMove {
    old_base: String,
}

/// A review asked of a user or a team; none where the reader may not see whom.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRequest {
    requested_reviewer: Option<Reviewer>,
}

impl ReviewRequest {
    /// The user it asks; none for a team.
    fn user(self) -> Option<Login> {
        self.requested_reviewer?.login
    }
}

/// One time a review was asked of a user or a team, answered since or not.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestedAt {
    created_at: Stamp,
    #[serde(flatten)]
    request: ReviewRequest,
}

/// Who is asked: a user by login, a team by nothing the fragment reads.
#[derive(Debug, Deserialize)]
struct Reviewer {
    login: Option<Login>,
}

impl Fragment for HeadRaw {
    const NAME: &'static str = "Head";
    const TEXT: &'static str = include_str!("../../graphql/head.graphql");
    const BATCH: usize = PR_BATCH;

    fn whole(&self) -> bool {
        Author::tied(self.author.as_ref(), self.author_association)
    }
}

impl From<HeadRaw> for Head {
    fn from(raw: HeadRaw) -> Self {
        // GitHub lists them oldest first, so a user's last request is the one kept.
        let requests = raw.requests.nodes.into_iter();
        let last: HashMap<Login, At> = requests
            .filter_map(|event| Some((event.request.user()?, event.created_at.0)))
            .collect();
        Self {
            sha: raw.head_ref_oid,
            additions: raw.additions,
            deletions: raw.deletions,
            files: raw.changed_files,
            state: raw.state,
            draft: raw.is_draft,
            fork: raw.is_cross_repository,
            author: raw.author.map_or_else(Login::ghost, |author| author.login),
            member: raw.author_association.inside(),
            base: raw.base_ref_name,
            deleted_base: raw
                .timeline_items
                .nodes
                .into_iter()
                .next_back()
                .map(|moved| moved.old_base),
            asked: raw
                .review_requests
                .nodes
                .into_iter()
                .filter_map(ReviewRequest::user)
                .map(|of| Asked {
                    at: last.get(&of).copied(),
                    of,
                })
                .collect(),
        }
    }
}

/// One PR of `state.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StateRaw {
    state: PrState,
    is_draft: bool,
    author: Option<Author>,
}

impl Fragment for StateRaw {
    const NAME: &'static str = "State";
    const TEXT: &'static str = include_str!("../../graphql/state.graphql");
    const BATCH: usize = STATE_BATCH;
}

impl From<StateRaw> for LinkState {
    /// A deleted account's PR is the ghost's.
    fn from(raw: StateRaw) -> Self {
        let author = raw.author.unwrap_or_else(Author::ghost);
        Self {
            state: raw.state,
            draft: raw.is_draft,
            bot: author.bot(),
            author: author.login,
        }
    }
}

/// One PR of `settled.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettledRaw {
    state: PrState,
    title: String,
    author: Option<Author>,
    author_association: Association,
    merged_at: Option<Stamp>,
    merged_by: Option<Named>,
    closed_at: Option<Stamp>,
    head_ref_name: Option<String>,
    is_cross_repository: bool,
    head_ref_oid: Sha,
    merge_commit: Option<Oid>,
}

impl Fragment for SettledRaw {
    const NAME: &'static str = "Settled";
    const TEXT: &'static str = include_str!("../../graphql/settled.graphql");
    const BATCH: usize = STATE_BATCH;

    fn whole(&self) -> bool {
        Author::tied(self.author.as_ref(), self.author_association)
    }
}

impl From<SettledRaw> for Settlement {
    fn from(raw: SettledRaw) -> Self {
        let merged = raw.state == PrState::Merged;
        let opener = raw.author.unwrap_or_else(Author::ghost).login;
        Self {
            state: raw.state,
            title: Title {
                text: raw.title,
                outside: !raw.author_association.inside() && !opener.opened_by_us(),
            },
            at: if merged { raw.merged_at } else { raw.closed_at }.map(|s| s.0),
            by: raw
                .merged_by
                .filter(|_| merged)
                .map(|a| a.login.to_string())
                .unwrap_or_default(),
            branch: raw.head_ref_name.unwrap_or_default(),
            fork: raw.is_cross_repository,
            head: raw.head_ref_oid,
            commit: raw.merge_commit.filter(|_| merged).map(|commit| commit.oid),
        }
    }
}

/// An object's id.
#[derive(Debug, Deserialize)]
pub(crate) struct Oid {
    oid: Sha,
}

/// A GraphQL answer's data, null where gh failed whole, and why any part of it is null.
#[derive(Debug, Deserialize)]
pub(crate) struct Answer<T> {
    pub(crate) data: Option<T>,
    #[serde(default = "Vec::new")]
    pub(crate) errors: Vec<Failure>,
}

/// Why a field of a GraphQL answer is null.
#[derive(Debug, Deserialize)]
pub(crate) struct Failure {
    #[serde(default)]
    pub(crate) message: String,
    /// The field, from the query's root down.
    #[serde(default)]
    path: Vec<Step>,
}

/// One step of a field's path: a name, or a place in a list.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Step {
    Field(String),
    Place(IgnoredAny),
}

impl Failure {
    /// Whether it is of a field inside the PR `alias` names, which GitHub did resolve. Whom a review is asked of does
    /// not count: a team the login may not see is no user either way.
    pub(crate) fn refuses_a_part_of(&self, alias: &str) -> bool {
        let named = |name: &str| {
            self.path
                .iter()
                .any(|step| matches!(step, Step::Field(field) if field == name))
        };
        self.path.len() > 2
            && matches!(self.path.first(), Some(Step::Field(first)) if first == alias)
            && !named("requestedReviewer")
    }
}

/// One aliased `repository` of a batch: its PR, null where GitHub cannot resolve it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RepoNode<T> {
    pub(crate) pull_request: Option<T>,
}

/// A batch's answer: each alias's repository, null where GitHub cannot resolve it.
pub(crate) type Batch<T> = BTreeMap<String, Option<RepoNode<T>>>;

/// The newest commits of a branch at one of them.
pub(crate) const MERGED: &str = include_str!("../../graphql/merged.graphql");

/// A commit's history, null for a commit GitHub cannot resolve.
#[derive(Debug, Deserialize)]
pub(crate) struct HistoryAt {
    pub(crate) object: Option<History>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct History {
    pub(crate) history: Nodes<Brought>,
}

/// A commit and the pull request that brought it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Brought {
    pub(crate) oid: Sha,
    pub(crate) associated_pull_requests: Nodes<Numbered>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Numbered {
    pub(crate) number: u64,
}

/// A file at a commit, and the commit.
pub(crate) const FILE: &str = include_str!("../../graphql/file.graphql");
pub(crate) const RELEASE: &str = include_str!("../../graphql/release.graphql");

/// The open and merged pull requests of a repository that changed last.
pub(crate) const NEWEST: &str = include_str!("../../graphql/newest.graphql");

/// What [`NEWEST`] reads of a repository.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewestRaw {
    pull_requests: Nodes<HeadlineRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadlineRaw {
    number: u64,
    title: String,
    state: PrState,
    created_at: Stamp,
    merged_at: Option<Stamp>,
    author_association: Association,
    author: Option<Author>,
}

impl NewestRaw {
    /// The headlines of `repo`'s.
    pub(crate) fn of(self, repo: &Repo) -> Vec<Headline> {
        let headline = |raw: HeadlineRaw| Headline {
            pr: PullRequestRef {
                repo: repo.clone(),
                number: raw.number,
            },
            title: raw.title,
            state: raw.state,
            since: raw.merged_at.unwrap_or(raw.created_at).0,
            author: raw.author.unwrap_or_else(Author::ghost).login,
            association: raw.author_association,
        };
        self.pull_requests.nodes.into_iter().map(headline).collect()
    }
}

/// What a query reads of one repository, null where GitHub cannot resolve that.
#[derive(Debug, Deserialize)]
pub(crate) struct InRepository<T> {
    pub(crate) repository: Option<T>,
}

/// The release of a tag, null where there is none.
#[derive(Debug, Deserialize)]
pub(crate) struct ReleaseAt {
    pub(crate) release: Option<ReleaseRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseRaw {
    pub(crate) is_draft: bool,
}

/// A commit, null for a ref GitHub cannot resolve, and what stands at a path of it, null where nothing does. Its
/// text is null for a folder and for a binary or too large file.
#[derive(Debug, Deserialize)]
pub(crate) struct FileAt {
    pub(crate) commit: Option<Oid>,
    pub(crate) file: Option<BlobText>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BlobText {
    #[serde(default)]
    pub(crate) text: Option<String>,
}
