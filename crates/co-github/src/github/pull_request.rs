//! A pull request as GitHub gives it: its head, files, reviews, checks, notes and merge state.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::Path,
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    AskedMethod,
    At,
    Beginning as _,
    Changed,
    Command,
    CommandRunner,
    Done,
    EveryLine as _,
    PrState,
    PullRequestRef,
    Sha,
    company,
    one_line,
};
use indexmap::IndexSet;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};

use crate::github::{
    Result,
    company_approval::CompanyApproval,
    copied::{
        AS_GITHUB_DIFFS,
        DIFF,
    },
    error::GitHubError,
    graphql::Author,
    login::{
        BOT_LOGIN,
        FirstLine,
        Login,
        OWNER_LOGIN,
    },
    stamp::Stamp,
    state::{
        MergeStatus,
        ReviewDecision,
        ReviewState,
        RollupState,
    },
};

/// Agents posted under the owner's login until the App took every GitHub write; from then a note from that login
/// is the owner's own, the company's approval apart. None without an App: every unsigned note is the owner's.
#[expect(
    clippy::expect_used,
    reason = "the build refuses settings with a time in another form"
)]
pub static APP_SINCE: LazyLock<Option<At>> = LazyLock::new(|| {
    company::APP_SINCE
        .get()
        .map(|since| since.parse().expect("co's form of a time"))
});
/// An author's tie to the repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Association {
    /// It owns the repository.
    Owner,
    /// It is a member of the organization that owns it.
    Member,
    /// It was invited to it.
    Collaborator,
    /// A commit of its is in the repository. GitHub says the same of a member who shows the membership to nobody,
    /// wherever the reader is not one.
    Contributor,
    /// Any other, such as `NONE`.
    #[default]
    #[serde(other)]
    Outside,
}

impl Association {
    /// Whether it is one of the repository's own people's: a note from anyone else asks the company for nothing.
    pub fn inside(self) -> bool {
        matches!(self, Self::Owner | Self::Member | Self::Collaborator)
    }
}

/// Who wrote a review or a comment, as the REST API and a webhook name them.
#[derive(Debug, Default, Deserialize)]
pub struct WrittenBy {
    /// None for a deleted account.
    pub(crate) user: Option<Author>,
    author_association: Option<Association>,
}

impl WrittenBy {
    /// Its tie to the repository.
    pub(crate) fn association(&self) -> Association {
        self.author_association.unwrap_or_default()
    }

    /// Whether it is one of the repository's own people or our App; not for an author GitHub doesn't name. GitHub calls
    /// our App, through which the members write, no member of the repository.
    pub fn inside(&self) -> bool {
        self.association().inside()
            || self.user.as_ref().is_some_and(|user| user.login.is_app())
    }

    /// Whether GitHub marks it a bot.
    pub fn bot(&self) -> bool {
        self.user.as_ref().is_some_and(Author::bot)
    }

    /// GitHub's number of a contributor's account, who may be a member that shows the membership to nobody.
    pub fn contributor(&self) -> Option<u64> {
        let user = self.user.as_ref()?;
        user.id
            .filter(|_| self.association() == Association::Contributor)
    }
}

/// What an account wrote on a pull request, by GitHub's number for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PostId {
    /// A comment on the conversation.
    Comment(u64),
    /// A comment on a line of the change.
    Inline(u64),
    /// A review.
    Review(u64),
}

impl PostId {
    /// What the page of each kind of post has behind its pull request's link.
    pub(crate) const PAGES: [&str; 3] =
        ["#issuecomment-", "#discussion_r", "#pullrequestreview-"];

    /// The review whose page `url` is, however the link spells its repository.
    pub(crate) fn review(url: &str) -> Option<u64> {
        let (_, id) = url.split_once(Self::PAGES[2])?;
        id.parse().ok()
    }

    /// The number of the comment on the conversation whose page `url` is.
    pub(crate) fn comment(url: &str) -> Option<u64> {
        let (_, id) = url.split_once(Self::PAGES[0])?;
        id.parse().ok()
    }

    /// Its link on `pr`.
    pub fn on(self, pr: &PullRequestRef) -> String {
        match self {
            Self::Comment(id) => format!("{pr}#issuecomment-{id}"),
            Self::Inline(id) => format!("{pr}#discussion_r{id}"),
            Self::Review(id) => format!("{pr}#pullrequestreview-{id}"),
        }
    }

    /// Where the REST API reads it on `pr`.
    pub(crate) fn route(self, pr: &PullRequestRef) -> String {
        let PullRequestRef { repo, number } = pr;
        match self {
            Self::Comment(id) => format!("repos/{repo}/issues/comments/{id}"),
            Self::Inline(id) => format!("repos/{repo}/pulls/comments/{id}"),
            Self::Review(id) => format!("repos/{repo}/pulls/{number}/reviews/{id}"),
        }
    }
}

/// The texts of a PR, by who wrote them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrText {
    /// By the repository's owner, members and collaborators, and by our App.
    pub ours: String,
    /// By anybody else, and by an author GitHub doesn't name.
    pub outside: String,
}

impl PrText {
    /// Adds `text`, on lines of its own.
    pub fn add(&mut self, ours: bool, text: &str) {
        let side = match ours {
            true => &mut self.ours,
            false => &mut self.outside,
        };
        side.push_str(text);
        side.push('\n');
    }
}

/// How many lines a change adds and removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineCounts {
    /// Those it adds.
    pub added: u64,
    /// Those it removes.
    pub removed: u64,
}

impl fmt::Display for LineCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "+{} -{}", self.added, self.removed)
    }
}

/// A pull request as the gate reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    /// The PR's repo and number.
    pub reference: PullRequestRef,
    /// Its head commit.
    pub head_sha: Sha,
    /// Its base branch.
    pub base: String,
    /// Who opened it.
    pub author: Login,
    /// Whether GitHub marks the author a bot: the App in every spelling, github-actions, Dependabot, Copilot.
    pub bot: bool,
    /// How many files GitHub counts in the PR, read in the same answer as `head_sha`.
    pub changed_count: u64,
    /// The lines that GitHub counts in it, by the same answer; none where that one does not tell them.
    #[serde(default)]
    pub lines: Option<LineCounts>,
    /// Open, merged or closed. Once merged, its head and file list are final; a merge commit puts the head on the
    /// base branch, a rebase or squash merge does not.
    pub state: PrState,
    /// Its head branch.
    pub head_branch: String,
    /// The base as [`Base::tip`] tells it; none where it was not read.
    pub base_sha: Option<Sha>,
    /// Whether GitHub marks it a draft, which it still does once a draft closed.
    pub draft: bool,
}

impl PullRequest {
    /// Whether its author has yet to mark it ready.
    pub fn unready(&self) -> bool {
        self.draft && self.state == PrState::Open
    }

    /// Whether someone outside the company opened it: a person other than the owner.
    pub fn outside(&self) -> bool {
        self.author.opened_outside(self.bot)
    }
}

/// Whether a PR's merge button works now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeState {
    /// Whether GitHub merges it.
    pub status: MergeStatus,
    /// What the base branch's review rules say; none where it has none.
    pub decision: Option<ReviewDecision>,
    /// Whether GitHub can rebase the branch onto its base (`canBeRebased`).
    pub rebaseable: bool,
    /// Open, merged or closed.
    pub state: PrState,
    /// Where its base is another open PR's head branch, that PR's link: merged now, it would land there.
    pub stacked_on: Option<PullRequestRef>,
    /// The branch it merges into.
    pub base: String,
    /// The repo's default branch.
    pub default_branch: String,
    /// The merge methods its repo allows.
    pub methods: MergeMethods,
    /// Whether somebody set GitHub to merge it by itself, once nothing its base's rules ask is missing.
    pub by_itself: bool,
    /// Its merge; none while it is not merged.
    #[serde(default)]
    pub landed: Option<MergedAs>,
    /// The repository's people whose last opinion asks for changes ([`GitHubReview::vetoers`]), whether or not its rules
    /// count them.
    #[serde(default)]
    pub vetoers: Vec<String>,
}

impl MergeState {
    /// Whether its base is the repo's default branch.
    pub fn into_default(&self) -> bool {
        self.base == self.default_branch
    }

    /// Whether somebody asks for changes: one of the repository's people, or a reviewer its rules count.
    pub fn asks_changes(&self) -> bool {
        !self.vetoers.is_empty()
            || self.decision == Some(ReviewDecision::ChangesRequested)
    }
}

/// The merge of a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedAs {
    /// When it merged.
    pub at: At,
    /// The commit it made on the base branch.
    pub commit: Sha,
}

/// The merge methods a repo's settings allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeMethods {
    /// `rebaseMergeAllowed`.
    pub rebase: bool,
    /// `mergeCommitAllowed`.
    pub merge: bool,
    /// `squashMergeAllowed`.
    pub squash: bool,
}

impl MergeMethods {
    /// Whether a rebase is the one method the repo allows.
    pub fn rebase_alone(self) -> bool {
        self.rebase && !self.merge && !self.squash
    }

    /// How a PR lands where the company asks for `asked`: a squash or a merge commit only where the repo allows one; a
    /// rebase where it allows one and GitHub can rebase the branch, else a merge commit, else a squash. None where it
    /// allows none.
    pub fn choose(self, asked: AskedMethod, rebaseable: bool) -> Option<MergeMethod> {
        let squash = self.squash.then_some(MergeMethod::Squash);
        let merge = self.merge.then_some(MergeMethod::Merge);
        match asked {
            AskedMethod::Squash => squash,
            AskedMethod::Merge => merge,
            AskedMethod::Rebase => {
                let rebase = (self.rebase && rebaseable).then_some(MergeMethod::Rebase);
                rebase.or(merge).or(squash)
            }
        }
    }
}

/// How a PR's commits land on its base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeMethod {
    /// Each commit replayed on the base.
    Rebase,
    /// A merge commit.
    Merge,
    /// One commit of the whole change.
    Squash,
}

impl fmt::Display for MergeMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MergeMethod::Rebase => "rebase",
            MergeMethod::Merge => "merge commit",
            MergeMethod::Squash => "squash",
        })
    }
}

/// One file a compare or a PR changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    /// Its path.
    pub filename: String,
    /// GitHub's status: added, removed, modified, renamed, changed; from a copy, `added as` its mode for a link or a
    /// program, and `changed to` its new one where the mode or type changes.
    pub status: String,
    /// The old path of a rename.
    pub previous_filename: Option<String>,
    /// The blob the compare's head holds at its path; for a removed file, the one it held. None where GitHub leaves it
    /// empty, as for a file whose mode alone changes: it doesn't say what became of that one.
    #[serde(rename = "sha", default, deserialize_with = "FileDiff::blob_of")]
    pub blob: Option<String>,
    /// Its patch; None where GitHub gives none: binary, too large, a mode change or a rename with no edit.
    pub patch: Option<String>,
    /// How many lines it adds and removes.
    pub changes: u64,
}

impl FileDiff {
    /// The blob that GitHub names; none for an empty text and for null.
    fn blob_of<'de, D: Deserializer<'de>>(sha: D) -> Result<Option<String>, D::Error> {
        Ok(Option::<String>::deserialize(sha)?.filter(|blob| !blob.is_empty()))
    }

    /// The blob of a file renamed with no line changed, for which GitHub gives no patch. A binary file edited as it was
    /// renamed reads the same, so what tells two moves apart is the blob.
    pub fn moved(&self) -> Option<&str> {
        (self.status == "renamed" && self.changes == 0 && self.patch.is_none())
            .then_some(self.blob.as_deref())
            .flatten()
    }

    /// Its path, and its old path where it was renamed.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.filename.as_str()).chain(self.previous_filename.as_deref())
    }

    /// The bytes its strings own: its path, status, old path, blob and patch. The patch, the full diff text, holds
    /// most of them. The fixed fields are left out, since a count of what a daemon keeps resident is about the
    /// buffers.
    pub fn diff_bytes(&self) -> usize {
        self.filename.len()
            + self.status.len()
            + self.previous_filename.as_deref().map_or(0, str::len)
            + self.blob.as_deref().map_or(0, str::len)
            + self.patch.as_deref().map_or(0, str::len)
    }

    /// Every path of `files`, with the old one of each that was renamed.
    pub fn all_paths(files: &[FileDiff]) -> Vec<String> {
        files
            .iter()
            .flat_map(FileDiff::paths)
            .map(str::to_owned)
            .collect()
    }

    /// Each line it adds or removes, without its sign; none where its patch does not hold all it changes.
    pub(crate) fn lines(&self) -> Option<Vec<&str>> {
        let patch = self.patch.as_deref()?;
        let lines: Vec<&str> = patch
            .split('\n')
            .filter_map(|line| line.strip_prefix(['+', '-']))
            .collect();
        (lines.len() as u64 == self.changes).then_some(lines)
    }

    /// The one line it takes out and the one it puts in; none where it changes anything else.
    pub fn swapped(&self) -> Option<[&str; 2]> {
        if self.status != "modified" || self.changes != 2 {
            return None;
        }
        let patch = self.patch.as_deref()?;
        let mut signed = patch
            .split('\n')
            .filter(|line| line.starts_with(['+', '-']));
        let out = signed.next()?.strip_prefix('-')?;
        let put = signed.next()?.strip_prefix('+')?;
        signed.next().is_none().then_some([out, put])
    }
}

impl<'f> From<&'f FileDiff> for Changed<'f> {
    fn from(file: &'f FileDiff) -> Changed<'f> {
        Changed {
            path: &file.filename,
            previous: file.previous_filename.as_deref(),
            lines: file.lines(),
        }
    }
}

/// A compare of `base...head`, as GitHub or a copy of the repository tells it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compare {
    /// The files of `merge-base(base, head)..head`; GitHub tells fewer than 300.
    pub files: Vec<FileDiff>,
    /// The commit both sides share; empty where not read.
    pub merge_base: String,
}

impl Compare {
    /// How long git may take to name the files between two commits.
    const LISTS: Duration = Duration::from_secs(60);

    /// The files that differ between `start` and `head`, two commits of `clone`, without the lines of any.
    pub fn listed(
        clone: &Path,
        (start, head): (&Sha, &Sha),
        runner: &dyn CommandRunner,
    ) -> Result<Compare> {
        let what = format!("git diff-tree {start} {head}");
        let ends = [start.as_str(), head.as_str()];
        let words = [&DIFF[..], &AS_GITHUB_DIFFS, &ends].concat();
        let done = runner
            .run(&Command::git(&words, Compare::LISTS).cwd(clone))
            .and_then(Done::checked);
        let printed = match done {
            Ok(done) => done.stdout,
            Err(source) => {
                return Err(GitHubError::Run {
                    command: what,
                    source,
                });
            }
        };
        Compare::printed(start, &printed, false).ok_or_else(|| GitHubError::Shape {
            what,
            answer: "git's diff does not read".to_owned(),
        })
    }

    /// The same list of files, which holds none of their patches.
    pub(crate) fn without_patches(&self) -> Compare {
        let files = self.files.iter().map(|file| FileDiff {
            filename: file.filename.clone(),
            status: file.status.clone(),
            previous_filename: file.previous_filename.clone(),
            blob: file.blob.clone(),
            patch: None,
            changes: file.changes,
        });
        Compare {
            files: files.collect(),
            merge_base: self.merge_base.clone(),
        }
    }

    /// Each file's path, and its old path where it was renamed.
    pub fn paths(&self) -> BTreeSet<&str> {
        self.files.iter().flat_map(FileDiff::paths).collect()
    }

    /// Each file's path before the change and after it: the same, but for one that was renamed.
    pub fn sides(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files.iter().map(|file| {
            let path = file.filename.as_str();
            (file.previous_filename.as_deref().unwrap_or(path), path)
        })
    }
}

/// Whether a commit is on origin's main.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinState {
    /// On origin's main.
    Merged,
    /// A commit of the clone that origin's main lacks.
    Unmerged,
    /// No commit of the clone.
    Unknown,
}

/// One GitHub review of a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubReview {
    /// The commit it was given at; none once GitHub dropped it after a force-push.
    pub commit: Option<Sha>,
    /// Its text.
    pub body: String,
    /// What it says.
    pub state: ReviewState,
    /// Its author, as the REST API spells it; empty for a deleted account.
    pub author: String,
    /// Its author's tie to the repository.
    pub association: Association,
    /// Whether a bot wrote it.
    pub bot: bool,
    /// GitHub's id, in the order reviews are made.
    pub id: u64,
    /// When it was submitted; none for one still pending.
    pub at: Option<At>,
}

impl GitHubReview {
    /// Whether the owner approved with it: his own word, neither an agent's under his login nor one he dismissed.
    pub fn owner_approves(&self) -> bool {
        self.author == OWNER_LOGIN
            && self.state == ReviewState::Approved
            && !self.from_agent()
    }

    /// Whether it is an approval from the owner's account at `head` that nobody dismissed, whoever gave it there.
    pub fn owners_at(&self, head: &Sha) -> bool {
        self.author == OWNER_LOGIN
            && self.state == ReviewState::Approved
            && self.commit.as_ref() == Some(head)
    }

    /// It as an approval that the company gave from the owner's account, dismissed or not; none for any other review.
    fn company_approval(&self) -> Option<CompanyApproval> {
        CompanyApproval::of(&Login::from(self.author.as_str()), &self.body)
    }

    /// The commit that the company approved with it from the owner's account; none for any other review, and none once
    /// it is dismissed. An approval that the owner pressed has no text.
    pub(crate) fn by_company(&self) -> Option<Sha> {
        let approval = self.company_approval()?;
        (self.state == ReviewState::Approved).then_some(approval.0)
    }

    /// Whether it is an approval of the App's that stands, of whatever commit.
    pub fn approved_by_app(&self) -> bool {
        self.author == BOT_LOGIN && self.state == ReviewState::Approved
    }

    /// Whether the App gave it at `head`.
    pub fn by_app_at(&self, head: &Sha) -> bool {
        self.author == BOT_LOGIN && self.commit.as_ref() == Some(head)
    }

    /// It as a note on `pr`; none while it is pending.
    pub(crate) fn note(self, pr: &PullRequestRef) -> Option<Note> {
        let author = match self.author.is_empty() {
            true => Login::ghost(),
            false => Login::from(self.author.as_str()),
        };
        Some(Note {
            at: self.at?,
            edited: None,
            url: PostId::Review(self.id).on(pr),
            bot: self.bot,
            says: true,
            agent: self.from_agent() || FirstLine::of(&self.body).signs(&author),
            member: self.association.inside(),
            commit: false,
            author,
            text: self.body,
        })
    }

    /// A review the App posted, or an approval that the company gave from the owner's account.
    pub fn from_agent(&self) -> bool {
        self.author == BOT_LOGIN || self.company_approval().is_some()
    }

    /// Whether one of the repo's own people wrote it, and no bot.
    pub fn by_member(&self) -> bool {
        !self.bot && self.association.inside()
    }

    /// GitHub's changes-requested state, or a comment whose first line starts "Changes requested", whoever wrote it.
    pub(crate) fn vetoes(&self) -> bool {
        match self.state {
            ReviewState::ChangesRequested => true,
            ReviewState::Commented => FirstLine::of(&self.body).requests_changes(),
            ReviewState::Approved | ReviewState::Dismissed | ReviewState::Pending => {
                false
            }
        }
    }

    /// Whether it states or withdraws its author's opinion: an approval, a veto or a dismissal. A thread reply is an
    /// empty COMMENTED review and changes nothing.
    pub(crate) fn opinionated(&self) -> bool {
        matches!(self.state, ReviewState::Approved | ReviewState::Dismissed)
            || self.vetoes()
    }

    /// The repo's people whose last opinion among `reviews` asks for changes, by login.
    pub fn vetoers(reviews: &[GitHubReview]) -> Vec<&str> {
        let mut last: BTreeMap<&str, &GitHubReview> = BTreeMap::new();
        let people = reviews.iter().filter(|review| {
            review.by_member() && !review.from_agent() && review.opinionated()
        });
        for review in people {
            let newest = last.entry(&review.author).or_insert(review);
            if review.id > newest.id {
                *newest = review;
            }
        }
        let vetoes = last.into_values().filter(|review| review.vetoes());
        vetoes.map(|review| review.author.as_str()).collect()
    }
}

/// A comment, review or a person's commit on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Who wrote it.
    pub author: Login,
    /// When.
    pub at: At,
    /// When its text was last edited, where GitHub tells an edit.
    pub edited: Option<At>,
    /// Its page.
    pub url: String,
    /// Whether a bot wrote it.
    pub bot: bool,
    /// Whether it says anything: an approval with no text and no inline comment does not.
    pub says: bool,
    /// Whether an agent signed it under the owner's login.
    pub agent: bool,
    /// Whether its author is one of the repo's own people.
    pub member: bool,
    /// Whether it is a commit its author made, not words.
    pub commit: bool,
    /// Its text.
    pub text: String,
}

impl Note {
    /// Since when it says what it says: its last edit, or when it was written.
    pub fn since(&self) -> At {
        self.edited.map_or(self.at, |edited| edited.max(self.at))
    }

    /// The App's, an agent's signed under the owner's login, or the owner's from before the App, when agents posted
    /// under it.
    pub fn ours(&self) -> bool {
        self.author.is_app()
            || self.agent
            || (self.author.is_owner() && APP_SINCE.is_some_and(|since| self.at < since))
    }

    /// A person of the repo, the owner included, said something the company is to answer.
    pub fn asks(&self) -> bool {
        self.says && self.member && !self.bot && !self.ours()
    }

    /// The same without its words where `is_secret` finds a credential in them: a log and a conversation outlast its page.
    #[must_use]
    pub fn cleaned(self, is_secret: impl Fn(&str) -> bool) -> Note {
        let text = match is_secret(&self.text) {
            true => {
                "The words hold a credential, so they are left out: its page has them."
                    .to_owned()
            }
            false => self.text,
        };
        Note { text, ..self }
    }

    /// The line that names it: who, when, its last edit and its page. One edited since has another.
    pub fn heading(&self) -> String {
        let edited = self.edited.map(|at| format!(", edited {at}"));
        format!(
            "- {} at {}{}, {}",
            self.author,
            self.at,
            edited.unwrap_or_default(),
            self.url
        )
    }

    /// Each line of `text` that reads as the heading of what was written on a pull request. The words below one are quoted, so
    /// none of theirs does.
    pub fn headings(text: &str) -> impl Iterator<Item = &str> {
        text.lines().filter(|line| {
            line.starts_with("- ") && PostId::PAGES.iter().any(|page| line.contains(page))
        })
    }
}

/// A note with its words under its heading, each line of them quoted: they are what somebody wrote, and no line of theirs
/// reads as another's.
#[derive(Clone, Copy, Debug)]
pub struct Words<'n>(pub &'n Note);

impl Words<'_> {
    /// The most characters of one note; its page has the rest.
    const MOST: usize = 4000;
}

impl fmt::Display for Words<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Words(note) = self;
        writeln!(f, "{}", note.heading())?;
        let text = note.text.trim().beginning(Words::MOST);
        text.every_line().into_iter().try_for_each(|line| {
            let shown: String = line
                .chars()
                .filter(|sign| *sign == '\t' || !sign.is_control())
                .collect();
            writeln!(f, "{}", format!("  > {shown}").trim_end())
        })
    }
}

/// Where a comment on a line of a change stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtLine {
    /// The file.
    pub path: String,
    /// GitHub's number of the comment that began the thread there: its own, or the one it answers.
    pub thread: u64,
}

/// What a person of the repository wrote on a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spoken {
    /// The review that it is of, by GitHub's id; none for a comment on the conversation.
    pub review: Option<u64>,
    /// Where in the change it stands; none for a comment on the conversation and for a review's own words.
    #[serde(default)]
    pub at_line: Option<AtLine>,
    /// Their words.
    pub note: Note,
}

/// When we last pushed a commit of our own to a PR, merges of main aside, its notes oldest first, and who opened it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    /// Our last push; None where the newest commits hold none.
    pub pushed: Option<At>,
    /// Its comments, reviews and people's commits, oldest first.
    pub notes: Vec<Note>,
    /// Who opened it.
    pub opener: Login,
}

impl Activity {
    /// Whether the company opened it.
    pub fn ours(&self) -> bool {
        self.opener.looked_after()
    }

    /// When we last pushed or replied; none where we did neither.
    pub fn answered(&self) -> Option<At> {
        let replies = self.notes.iter().filter(|n| n.ours()).map(|n| Some(n.at));
        replies.chain([self.pushed]).max().flatten()
    }

    /// Itself with `conversation` for its notes, each review with the edit that is named here: GitHub's list of reviews names
    /// none, and its list of comments names theirs.
    #[must_use]
    pub fn in_conversation(self, conversation: Vec<Note>) -> Activity {
        let edits: BTreeMap<u64, At> = self
            .notes
            .iter()
            .filter_map(|note| Some((PostId::review(&note.url)?, note.edited?)))
            .collect();
        let edited = |note: Note| {
            let edit = PostId::review(&note.url).and_then(|id| edits.get(&id));
            Note {
                edited: note.edited.max(edit.copied()),
                ..note
            }
        };
        Activity {
            notes: conversation.into_iter().map(edited).collect(),
            ..self
        }
    }

    /// Each note that asks something and says it since our last push or reply, oldest first.
    pub fn waiting(&self) -> Vec<&Note> {
        let last = self.answered();
        self.notes
            .iter()
            .filter(|n| last.is_none_or(|last| n.since() > last) && n.asks())
            .collect()
    }

    /// The newest commit a person of the repo made on a PR the company opened. A commit's date is when it was made, not
    /// pushed, so one older than our last push counts too.
    pub fn newest_commit(&self) -> Option<&Note> {
        self.notes
            .iter()
            .rfind(|n| self.ours() && n.commit && n.asks())
    }

    /// The oldest note waiting on us; None when nothing does.
    pub fn unanswered(&self) -> Option<&Note> {
        self.waiting().into_iter().next()
    }
}

/// How CI ended on a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// Every check passed or was skipped.
    Passed,
    /// One failed.
    Failed,
}

/// How the checks of a branch last ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchChecks {
    /// Each that says something of one of its last commits.
    pub last: Vec<LastCheck>,
    /// Where the read ended before the branch did, if there: nothing older tells of any.
    pub cut: Option<Cut>,
}

/// Why the checks of a branch were not all read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cut {
    /// This commit has more checks than are read, and none of them is told.
    Checks(Sha),
    /// This is the last commit of the branch that was read: those of merged requests took the place of the ones before.
    Commits(Sha),
}

/// How a check of a branch last ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastCheck {
    /// Its name.
    pub name: String,
    /// How.
    pub outcome: Outcome,
    /// The commit, the newest one that it says something of.
    pub commit: Sha,
}

/// A PR's head commit, how much it changes, whether it is a draft, and how the head's checks stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ci {
    /// The head commit.
    pub head: Sha,
    /// How much the PR changes at that head; none where a daemon of an older version told it.
    #[serde(default)]
    pub size: Option<Size>,
    /// Whether the PR is a draft.
    pub draft: bool,
    /// How they stand together; None when the head runs no checks.
    pub state: Option<RollupState>,
    /// The name of each check that failed.
    pub failing: Vec<String>,
    /// The name of each failed check that is a job GitHub never started for the account's billing: some of `failing`. None that
    /// another check of the same name failed otherwise.
    pub refused: Vec<String>,
    /// The name of each failed check that is a job GitHub never started for anything else, such as a deployment that a person
    /// refused: some of `failing`. None that another check of the same name ran and failed.
    #[serde(default)]
    pub unstarted: Vec<String>,
    /// When the first of the failing checks, the `refused` ones aside, ended: later once a rerun of them fails, the same while more fail
    /// beside it. None when none failed or GitHub gives no time.
    pub failed: Option<At>,
    /// When the newest of the checks that failed, the `refused` ones aside, or still run came to be so: a failed one ended, one that runs
    /// started. None when there is none or GitHub gives no time.
    pub last_owed: Option<At>,
    /// The name of each check that was cancelled and never failed otherwise: some of `failing`.
    pub cancelled: Vec<String>,
    /// The name of each check that has not ended, and what is still to list its own: a workflow, as `workflow CI`, or the
    /// head's first one.
    pub running: Vec<String>,
    /// Whether the head has no workflow yet and waits for its first one, which `running` names beside the checks.
    pub awaits_first: bool,
    /// The name of each check that the company's settings require for the base branch, or where they name none, its rules at
    /// GitHub, whether the head runs it or not.
    pub required: Vec<String>,
    /// The name of each check that tests what goes into the base branch, by the company's settings, whether the head
    /// runs it or not.
    pub tests: Vec<String>,
    /// Who opened the PR.
    pub opener: Login,
    /// Its title, its opener's words.
    pub title: String,
    /// Its head branch.
    pub branch: String,
    /// Its base branch.
    pub base: String,
    /// Whether that is the default branch of its repository.
    #[serde(default)]
    pub into_default: bool,
    /// Whether the head branch lives in another repository than the base, as a fork's does.
    pub cross: bool,
    /// The name of each check that passed: a run that succeeded, was skipped or was neutral, a status that
    /// succeeded.
    pub passed: Vec<String>,
    /// How each check stands, two of one name included.
    pub checks: Vec<HeadCheck>,
}

/// How a head's checks stand together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checks {
    /// Every check passed.
    Passing,
    /// One failed.
    Failing,
    /// None failed and one has not ended.
    Pending,
    /// No check ran.
    #[default]
    None,
}

impl From<&Ci> for Checks {
    fn from(ci: &Ci) -> Checks {
        match ci.outcome() {
            Some(Outcome::Passed) => Checks::Passing,
            Some(Outcome::Failed) => Checks::Failing,
            None if ci.state.is_some() => Checks::Pending,
            None => Checks::None,
        }
    }
}

/// A check of a head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadCheck {
    /// Its name.
    pub name: String,
    /// How its newest run stands.
    pub stands: CheckStands,
}

/// How a check stands, with each time that GitHub gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckStands {
    /// It waits to start, such as for a machine, since then.
    Waits(Option<At>),
    /// It runs since then; a commit status that is not settled was set then.
    Runs(Option<At>),
    /// It ended.
    Ended {
        /// How; none where it said nothing of the commit: it was skipped, or GitHub gave it up.
        outcome: Option<Outcome>,
        /// When it started; none for a commit status.
        started: Option<At>,
        /// When it ended.
        ended: Option<At>,
    },
}

/// How the checks a head must pass to merge stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequiredChecks {
    /// Each passed.
    Passed,
    /// These failed.
    Failed(Vec<String>),
    /// None failed, and these, which test the change, have not started at this head.
    Untested(Vec<String>),
    /// None failed; these run or have yet to start.
    Running(Vec<String>),
    /// The head runs no check at all, and the base branch's rules require these.
    Absent(Vec<String>),
}

impl fmt::Display for RequiredChecks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Passed => f.write_str("passed"),
            Self::Failed(names) => write!(f, "FAILED: {}", names.join(", ")),
            Self::Untested(names) => write!(f, "not tested yet: {}", names.join(", ")),
            Self::Running(names) => write!(f, "still running: {}", names.join(", ")),
            Self::Absent(_) => f.write_str("none at this head"),
        }
    }
}

impl Ci {
    /// How people read what a head without any workflow waits for while its checks are fresh.
    pub const FIRST_WORKFLOW: &'static str = "the first workflow";
    /// How long after its last check ended such a head may still get one.
    const FRESH: Duration = Duration::from_secs(60);
    /// The most characters of a check's name that a line quotes.
    const NAME: usize = 60;

    /// The `name` of a check in backticks, cut at [`Self::NAME`]. Whoever wrote the workflow chose it, somebody outside too: none
    /// of its characters ends the quote or the line.
    pub fn quoted(name: &str) -> String {
        let name = one_line(&name.replace('`', ""));
        format!("`{}`", name.beginning(Self::NAME))
    }

    /// When a head without any workflow, whose last check ended at `last`, waits for none any more.
    pub(crate) fn settled(last: At) -> At {
        last + Self::FRESH
    }

    /// Whether no check at the head goes on or is waited for.
    pub fn ended(&self) -> bool {
        self.running.is_empty()
            && !matches!(
                self.state,
                Some(RollupState::Pending | RollupState::Expected)
            )
    }

    /// Whether the check `name` ran at the head and passed, in the newest run of each workflow that has it. GitHub counts a
    /// skipped one as passed; here it is not.
    pub fn has_passed(&self, name: &str) -> bool {
        let mut named = self.checks.iter().filter(|check| check.name == name);
        let passed = |check: &HeadCheck| {
            let outcome = Some(Outcome::Passed);
            matches!(check.stands, CheckStands::Ended { outcome: told, .. } if told == outcome)
        };
        named
            .next()
            .is_some_and(|first| passed(first) && named.all(passed))
    }

    /// Whether a commit status that is settled is among its checks: no event tells when it changes.
    pub fn has_status(&self) -> bool {
        let settled = |check: &HeadCheck| {
            matches!(check.stands, CheckStands::Ended { started: None, .. })
        };
        self.checks.iter().any(settled)
    }

    /// When this answer changes with no event at GitHub: the head's wait for its first workflow ends.
    pub fn settles(&self) -> Option<At> {
        if !self.awaits_first {
            return None;
        }
        let ended = self.checks.iter().filter_map(|check| match check.stands {
            CheckStands::Ended { ended, .. } => ended,
            CheckStands::Waits(_) | CheckStands::Runs(_) => None,
        });
        ended.max().map(Self::settled)
    }

    /// When the first of the checks that ran at the head, or still run, started.
    pub fn began(&self) -> Option<At> {
        let started = self.checks.iter().filter_map(|check| match check.stands {
            CheckStands::Runs(since) => since,
            CheckStands::Ended {
                outcome: Some(_),
                started,
                ..
            } => started,
            CheckStands::Waits(_) | CheckStands::Ended { outcome: None, .. } => None,
        });
        started.min()
    }

    /// How long the checks of a head that passed took, from the start of the first to the end of the last.
    pub fn took(&self) -> Option<SignedDuration> {
        if self.outcome() != Some(Outcome::Passed) {
            return None;
        }
        let ended = self.checks.iter().filter_map(|check| match check.stands {
            CheckStands::Ended {
                outcome: Some(_),
                ended,
                ..
            } => ended,
            _ => None,
        });
        let (began, ended) = (self.began()?, ended.max()?);
        Some(Timestamp::from(ended).duration_since(began.into()))
    }

    /// The name of each check that has started, or waits to, at the head.
    fn run(&self) -> IndexSet<&String> {
        [&self.failing, &self.running, &self.passed]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The name of each check that tests the change and has not started at the head.
    pub fn untested(&self) -> Vec<String> {
        let run = self.run();
        let missing = self.tests.iter().filter(|name| !run.contains(name));
        missing.cloned().collect()
    }

    /// How the checks the head must pass stand: those that are required for the base branch, or where none is, each
    /// that ran; and beside them those that test the change.
    pub fn required_checks(&self) -> RequiredChecks {
        let untested = self.untested();
        if self.state.is_none() && untested.is_empty() {
            return RequiredChecks::Absent(self.required.clone());
        }
        let mut must: IndexSet<&String> = match self.required.is_empty() {
            true => self.run(),
            false => self.required.iter().collect(),
        };
        must.extend(&self.tests);
        let failed = |name: &String| self.failing.contains(name);
        let open =
            |name: &String| self.running.contains(name) || !self.passed.contains(name);
        let named = |stands: &dyn Fn(&String) -> bool| -> Vec<String> {
            must.iter()
                .filter(|name| stands(name))
                .map(ToString::to_string)
                .collect()
        };
        match (named(&failed), named(&open)) {
            (failed, _) if !failed.is_empty() => RequiredChecks::Failed(failed),
            _ if !untested.is_empty() => RequiredChecks::Untested(untested),
            (_, open) if !open.is_empty() => RequiredChecks::Running(open),
            _ => RequiredChecks::Passed,
        }
    }

    /// Whether each check that is required for the base branch passed, however the others stand; no where
    /// none is.
    pub fn passes_the_rules(&self) -> bool {
        !self.required.is_empty() && self.required_checks() == RequiredChecks::Passed
    }

    /// Whether the company opened the PR.
    pub fn ours(&self) -> bool {
        self.opener.looked_after()
    }

    /// Passed or failed; None while checks run, when there are none, or before one that tests the change has started.
    pub fn outcome(&self) -> Option<Outcome> {
        match self.state? {
            RollupState::Success => self.untested().is_empty().then_some(Outcome::Passed),
            RollupState::Failure | RollupState::Error => Some(Outcome::Failed),
            RollupState::Pending | RollupState::Expected => None,
        }
    }

    /// Whether a check failed: red, unless every failing check is a job GitHub never started for the account's billing.
    pub fn red(&self) -> bool {
        let refused = !self.failing.is_empty()
            && self.failing.iter().all(|name| self.refused.contains(name));
        self.outcome() == Some(Outcome::Failed) && !refused
    }
}

/// How much a PR changes against its base, by GitHub's own count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    /// Files changed.
    pub files: u64,
    /// Lines added.
    pub added: u64,
    /// Lines removed.
    pub removed: u64,
}

/// A PR's head commit and its size against the base, and whether its opener is one of the repo's own people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// The head commit.
    pub sha: Sha,
    /// Its title, in its author's words.
    pub title: String,
    /// When it was opened, or marked ready last where it was a draft.
    pub ready_since: At,
    /// Lines added.
    pub additions: u64,
    /// Lines deleted.
    pub deletions: u64,
    /// Files changed.
    pub files: u64,
    /// Open, merged or closed.
    pub state: PrState,
    /// Whether GitHub marks it a draft.
    pub draft: bool,
    /// Whether its branch is of another repository, whose people push to it.
    pub fork: bool,
    /// Who opened it.
    pub author: Login,
    /// Whether the opener is one of the repo's own people.
    pub member: bool,
    /// The branch it merges into.
    pub base: String,
    /// Its own branch.
    pub branch: String,
    /// The base GitHub last moved it off, as that branch was deleted.
    pub deleted_base: Option<String>,
    /// The users asked to review it who have not answered yet.
    pub asked: Vec<Asked>,
}

/// A review asked of a user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The user.
    pub of: Login,
    /// When it was last asked; none when a hundred later requests on the PR hide it.
    pub at: Option<At>,
}

impl Head {
    /// Whether one of the repo's own people or the App opened it.
    pub fn opened_inside(&self) -> bool {
        self.member || self.author.is_app()
    }

    /// Whether a person outside the company opened it, who merges it.
    pub fn outside(&self) -> bool {
        self.author.opened_outside(self.author.is_bot())
    }

    /// Whether it waits for a review as the work of a team member: open and no draft, opened by one of the repo's own people or the
    /// owner, by no bot and none of the accounts that the company looks after.
    pub fn is_team_members(&self) -> bool {
        let by = &self.author;
        let is_theirs = by.is_owner() || (self.member && !by.looked_after());
        self.state == PrState::Open && !self.draft && is_theirs && !by.is_bot()
    }

    /// The request of the owner's review a colleague's PR waits on: one on a PR that is open and no draft, opened by
    /// one of the repo's own people, neither the App nor the owner.
    pub fn asks_owner(&self) -> Option<&Asked> {
        let waits = self.state == PrState::Open
            && !self.draft
            && self.member
            && !self.author.looked_after();
        self.asked.iter().find(|asked| waits && asked.of.is_owner())
    }

    /// Whether it is stacked on the PR whose head is its repo's `branch`: open onto that branch, or onto it until
    /// GitHub deleted it at that PR's merge.
    pub fn stacked_on(&self, branch: &str) -> bool {
        self.state == PrState::Open
            && (self.base == branch || self.deleted_base.as_deref() == Some(branch))
    }
}

/// The branch a PR merges into, and the commit GitHub compares the PR with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    /// The branch.
    pub branch: String,
    /// The commit of that branch GitHub last compared the PR with; it can lag behind the branch's tip, and moves with
    /// an event of the PR alone.
    pub tip: Sha,
}

/// Where a PR's two ends stood in one answer of GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tips {
    /// The branch it merges into, with the commit GitHub compares the PR with.
    pub base: Base,
    /// Its head commit.
    pub head: Sha,
    /// All parents of that commit, in their order.
    pub parents: Vec<Sha>,
}

/// A PR as one answer of GitHub shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// Whether it merges now.
    pub merge: MergeState,
    /// Its newest commits, comments and reviews.
    pub activity: Activity,
    /// Its description; none where the daemon that answers is of a version that leaves it out.
    #[serde(default)]
    pub text: Option<String>,
    /// Its head and base.
    pub tips: Tips,
}

/// A PR that was merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merged {
    /// Its number.
    pub number: u64,
    /// The head it was merged at.
    pub head: Sha,
    /// The branch it was merged into.
    pub base: String,
    /// The commit it was merged as.
    pub landed: Sha,
}

/// A PR's title, its opener's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Title {
    /// The words.
    pub text: String,
    /// Whether a stranger wrote them: none of the repo's own people, nor the App or the owner.
    pub outside: bool,
}

/// A PR that a commit belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carrier {
    /// The PR.
    pub pr: PullRequestRef,
    /// Whether it is no stranger's: its branch is of the repository, or it was opened by us.
    pub ours: bool,
}

/// How a PR settled on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settlement {
    /// Merged or closed.
    pub state: PrState,
    /// Its title.
    pub title: Title,
    /// When; None where GitHub gives no time.
    pub at: Option<At>,
    /// The login that merged it; empty for a close.
    pub by: String,
    /// The branch it merges into.
    pub base: String,
    /// Its head branch.
    pub branch: String,
    /// Whether that branch is a fork's, not the PR's own repo's.
    pub fork: bool,
    /// Its head commit when GitHub read it: for a merged PR, the head it merged.
    pub head: Sha,
    /// How much it changes at that head; none where a daemon of an older version told it.
    #[serde(default)]
    pub size: Option<Size>,
    /// The commit a merge made on its base; None for a PR not merged.
    pub commit: Option<Sha>,
}

/// An open PR or issue as `gh search` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    /// Its page.
    pub url: String,
    /// Its title.
    pub title: String,
    /// Who opened it.
    pub author: Account,
    /// The opener's tie to the repository.
    pub author_association: Association,
    /// When it was opened.
    #[serde(deserialize_with = "Stamp::at")]
    pub created_at: At,
    /// When it last changed.
    #[serde(deserialize_with = "Stamp::at")]
    pub updated_at: At,
    /// Its labels.
    pub labels: Vec<Label>,
    /// Whom it is assigned to.
    #[serde(default)]
    pub assignees: Vec<Account>,
    /// Whether a PR is a draft; false for an issue.
    #[serde(default)]
    pub is_draft: bool,
}

impl SearchHit {
    /// Whether one of the repository's own people or the company opened it.
    pub fn opened_inside(&self) -> bool {
        self.author_association.inside() || self.author.login.looked_after()
    }
}

/// A pull request of one account, as gh's JSON lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    /// The pull request.
    #[serde(rename = "url")]
    pub pr: PullRequestRef,
    /// Its head commit.
    #[serde(rename = "headRefOid")]
    pub head: Sha,
    /// Its state.
    pub state: PrState,
    /// When it was opened.
    #[serde(rename = "createdAt")]
    pub opened: Timestamp,
    /// When it merged.
    #[serde(rename = "mergedAt")]
    pub merged: Option<Timestamp>,
    /// The paths it changes, up to a hundred.
    #[serde(rename = "files", deserialize_with = "Opened::paths")]
    pub paths: Vec<String>,
}

impl Opened {
    /// How many one read lists.
    pub const MOST: usize = 20;
    /// The fields that gh is asked for.
    pub(crate) const FIELDS: &str = "url,headRefOid,state,createdAt,mergedAt,files";

    /// The path of each of gh's `files`.
    fn paths<'de, D: Deserializer<'de>>(files: D) -> Result<Vec<String>, D::Error> {
        #[derive(Deserialize)]
        struct File {
            path: String,
        }
        let files = Vec::<File>::deserialize(files)?;
        Ok(files.into_iter().map(|file| file.path).collect())
    }
}

/// An open pull request beside the others of its repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenPull {
    /// The pull request.
    pub pr: PullRequestRef,
    /// Its title.
    pub title: String,
    /// Its text.
    pub body: String,
    /// Whether it is a draft.
    pub draft: bool,
    /// When it was opened.
    pub opened: At,
    /// Its head branch.
    pub branch: String,
    /// Its base branch.
    pub base: String,
    /// Whether its head branch is a fork's.
    pub fork: bool,
    /// Whether the App or the owner opened it.
    #[serde(default)]
    pub ours: bool,
    /// How many lines it adds and removes.
    pub lines: u64,
    /// The paths it changes, the first hundred.
    pub files: Vec<String>,
    /// Its commits, the last hundred.
    pub commits: Vec<Sha>,
}

/// The head of an open pull request, as the list of its repository tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenHead {
    /// The pull request.
    pub pr: PullRequestRef,
    /// Its head commit.
    pub head: Sha,
    /// Its base branch.
    pub base: String,
    /// Whether it is a draft.
    pub draft: bool,
}

/// An open or merged pull request in one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headline {
    /// The pull request.
    pub pr: PullRequestRef,
    /// Its title.
    pub title: String,
    /// Its state.
    pub state: PrState,
    /// Since when it is in that state.
    pub since: At,
    /// Who opened it.
    pub author: Login,
    /// The opener's tie to the repository.
    pub association: Association,
}

impl Headline {
    /// Whether one of the repository's own people or the company opened it.
    pub fn opened_inside(&self) -> bool {
        self.association.inside() || self.author.looked_after()
    }
}

/// An account as gh's JSON names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Account {
    /// Its login.
    pub login: Login,
}

/// A label as gh's JSON names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Label {
    /// Its name.
    pub name: String,
}

/// What `gh search` lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SearchKind {
    /// Pull requests.
    Prs,
    /// Issues.
    Issues,
}

impl fmt::Display for SearchKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Prs => "prs",
            Self::Issues => "issues",
        })
    }
}
