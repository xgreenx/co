//! What the kept checks of its repository say of a pull request, what its author answers, and what came of it. Its lines
//! stand in files of their own.

use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    fmt,
};

use co_core::{
    At,
    PullRequestRef,
    Sha,
    attached::Sum,
};
use co_ledger::LogError;
use co_lints::{
    Kept,
    KeptAnswer,
    KeptName,
    KeptPlace,
    KeptRules,
    KeptSaid,
    KeptStands,
    PlaceIn,
};
use co_store::{
    log::TaskRow,
    store::{
        ReadStore,
        Write,
    },
    task::{
        TaskFile,
        Tasks,
    },
};
use indexmap::IndexSet;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    answers::{
        Judgement,
        LintCount,
        LintCounts,
        OfRequest as _,
    },
    company::CompanyError,
};

/// The folder of the files, a file for each pull request, in its task's folder.
pub(crate) const KEPT_FILES: &str = "kept-answers/";

/// A line of a file.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct KeptRow {
    /// When it was written.
    pub(crate) at: At,
    /// Who wrote it.
    pub(crate) session: String,
    /// The pull request.
    pub(crate) url: PullRequestRef,
    /// Its head then.
    pub(crate) sha: Sha,
    /// What it records.
    #[serde(flatten)]
    pub(crate) body: KeptBody,
}

/// What a line records.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum KeptBody {
    /// What each check says at the head; the last one of a head holds.
    Asked { checks: Vec<KeptAnswer> },
    /// Why the code stays as it is, by its author.
    Answered { answers: Vec<KeptReason> },
    /// The reviewer's judgements of these reasons.
    Judged { judgements: Vec<KeptJudged> },
    /// A kind of a later version.
    #[serde(other)]
    Unknown,
}

/// A place that a check asks about. Another text is another check: what it asked before has no answer by this one.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct KeptFind {
    pub(crate) check: KeptName,
    pub(crate) sum: Sum,
    #[serde(flatten)]
    pub(crate) at: PlaceIn,
}

/// Why a place stays as it is.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct KeptReason {
    #[serde(flatten)]
    pub(crate) to: KeptFind,
    pub(crate) why: String,
    /// The commit that it led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mended: Option<Sha>,
}

/// How the reviewer judged a reason.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct KeptJudged {
    #[serde(flatten)]
    pub(crate) of: KeptFind,
    pub(crate) judgement: Judgement,
}

impl KeptRow {
    /// Who wrote it.
    pub(crate) fn session(&self) -> &str {
        &self.session
    }

    /// Whether this version writes its kind.
    pub(crate) fn is_known(&self) -> bool {
        self.body != KeptBody::Unknown
    }
}

impl TaskRow for KeptRow {
    const FILE: TaskFile = TaskFile::Answers;

    fn file(&self) -> String {
        self.url.file_in(KEPT_FILES)
    }
}

/// Writes lines of these files.
pub(crate) trait AddKept {
    /// Appends `rows` to their pull requests' files; `kind` names the part in the commit.
    fn add_kept(
        &mut self,
        task_id: &str,
        rows: &[KeptRow],
        kind: &str,
    ) -> Result<(), CompanyError>;
}

impl AddKept for Write<'_> {
    fn add_kept(
        &mut self,
        task_id: &str,
        rows: &[KeptRow],
        kind: &str,
    ) -> Result<(), CompanyError> {
        Ok(self.add_task_rows(task_id, rows, &format!("kept checks, {kind}"))?)
    }
}

/// The places that a check says something of.
trait Places {
    /// Those that it says no to or can't tell of.
    fn wrong(&self) -> impl Iterator<Item = &KeptPlace>;
}

impl Places for [KeptPlace] {
    fn wrong(&self) -> impl Iterator<Item = &KeptPlace> {
        self.iter().filter(|place| place.stands != KeptStands::Fine)
    }
}

/// The lines of one pull request, in the order in which they were written.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptLog(pub(crate) Vec<KeptRow>);

impl KeptLog {
    /// The lines on `pr` in the folder of `task_id`, without a last one cut short.
    pub(crate) fn of(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
        pr: &PullRequestRef,
    ) -> Result<KeptLog, LogError> {
        let logs = KeptLog::all(tasks, task_id, [pr])?;
        Ok(logs.into_iter().next().unwrap_or_default())
    }

    /// The same for each of `prs` that has such lines.
    fn all<'p>(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
        prs: impl IntoIterator<Item = &'p PullRequestRef>,
    ) -> Result<Vec<KeptLog>, LogError> {
        let prs: IndexSet<&PullRequestRef> = prs.into_iter().collect();
        let paths = prs
            .iter()
            .map(|pr| format!("{task_id}/{}", pr.file_in(KEPT_FILES)));
        let files = tasks.read_many(&paths.collect::<Vec<_>>())?;
        let mut logs = Vec::new();
        for (pr, file) in prs.into_iter().zip(files) {
            let Some(file) = file else { continue };
            let text = String::from_utf8_lossy(&file);
            let whole = text.rfind('\n').map_or("", |end| &text[..end]);
            let mut rows = Vec::new();
            for (line, text) in (1..).zip(whole.lines()) {
                let row: KeptRow =
                    serde_json::from_str(text).map_err(|source| LogError::Unread {
                        folder: KEPT_FILES,
                        line,
                        source,
                    })?;
                // Two repositories may share a file's name.
                if row.url == *pr {
                    rows.push(row);
                }
            }
            logs.push(KeptLog(rows));
        }
        Ok(logs)
    }

    /// What was asked, each time.
    fn asked(&self) -> impl DoubleEndedIterator<Item = (&KeptRow, &[KeptAnswer])> {
        self.0.iter().filter_map(|row| match &row.body {
            KeptBody::Asked { checks } => Some((row, checks.as_slice())),
            _ => None,
        })
    }

    /// What each check says at `sha`; none where nobody asked there yet.
    pub(crate) fn here(&self, sha: &Sha) -> Option<&[KeptAnswer]> {
        let mut asked = self.asked().rev();
        asked
            .find(|(row, _)| row.sha == *sha)
            .map(|(_, checks)| checks)
    }

    /// What the log holds of `sha` once `kept` is known: a check that looked there before and can't now has looked, and a
    /// place asked about at an earlier head is asked about as long as it is not fine. None where nothing is new.
    pub(crate) fn with(&self, sha: &Sha, kept: &Kept) -> Option<Vec<KeptAnswer>> {
        let here = self.here(sha);
        let before = |one: &KeptAnswer| {
            let mut here = here.unwrap_or_default().iter();
            here.find(|other| {
                (&other.name, &other.sum) == (&one.name, &one.sum)
                    && matches!(other.said, KeptSaid::Looked(_))
            })
        };
        let asked: HashSet<(&KeptName, &Sum, &PlaceIn)> = self
            .asked()
            .flat_map(|(_, checks)| checks)
            .filter_map(|check| match &check.said {
                KeptSaid::Looked(places) => Some((check, places)),
                KeptSaid::Not(_) => None,
            })
            .flat_map(|(check, places)| {
                let asked = places.iter().filter(|place| place.asked);
                asked.map(move |place| (&check.name, &check.sum, &place.at))
            })
            .collect();
        let now = kept.checks.iter().map(|one| {
            let mut one = match (&one.said, before(one)) {
                (KeptSaid::Not(_), Some(before)) => before.clone(),
                _ => one.clone(),
            };
            if let KeptSaid::Looked(places) = &mut one.said {
                for place in places.iter_mut() {
                    place.asked = place.stands != KeptStands::Fine
                        && (place.asked
                            || asked.contains(&(&one.name, &one.sum, &place.at)));
                }
            }
            one
        });
        let mut now: Vec<KeptAnswer> = now.collect();
        // They come in the order in which they ran, which changes from one time to the next.
        now.sort_by(|one, other| one.name.cmp(&other.name));
        (now != here.unwrap_or_default()).then_some(now)
    }

    /// The places that its author is asked about at `sha`, each with the time since when, in the order in which they were
    /// asked there.
    pub(crate) fn finds(&self, sha: &Sha) -> Vec<(At, KeptFind, &KeptPlace)> {
        let mut since: HashMap<KeptFind, At> = HashMap::new();
        for (row, checks) in self.asked().filter(|(row, _)| row.sha == *sha) {
            for (find, _) in checks.iter().flat_map(KeptFind::of) {
                since.entry(find).or_insert(row.at);
            }
        }
        let now = self.here(sha).unwrap_or_default();
        let now = now.iter().flat_map(KeptFind::of);
        let mut finds: Vec<_> = now
            .filter_map(|(find, place)| Some((*since.get(&find)?, find, place)))
            .collect();
        finds.sort_by_key(|(at, ..)| *at);
        finds
    }

    /// The reason for each place that has one, and whether it is judged at `sha`. A new reason ends the judgement of the one
    /// before; a finding speaks of its own head alone.
    pub(crate) fn reasons(&self, sha: &Sha) -> HashMap<&KeptFind, (&str, bool)> {
        let mut reasons = HashMap::new();
        for row in &self.0 {
            match &row.body {
                KeptBody::Answered { answers } => reasons.extend(
                    answers
                        .iter()
                        .map(|one| (&one.to, (one.why.as_str(), false))),
                ),
                KeptBody::Judged { judgements } => {
                    for judged in judgements {
                        judged.settles(&mut reasons, row.sha == *sha);
                    }
                }
                KeptBody::Asked { .. } | KeptBody::Unknown => {}
            }
        }
        reasons
    }
}

impl KeptJudged {
    /// Notes among `reasons` whether the one that it judges is settled, where it was judged at the head `here` or at another.
    fn settles(&self, reasons: &mut HashMap<&KeptFind, (&str, bool)>, here: bool) {
        if let Some((_, settled)) = reasons.get_mut(&self.of) {
            *settled = self.judgement == Judgement::Held || here;
        }
    }
}

impl KeptFind {
    /// What `check` asks the author of the change about.
    fn of(check: &KeptAnswer) -> impl Iterator<Item = (KeptFind, &KeptPlace)> {
        let places = match &check.said {
            KeptSaid::Looked(places) => places.as_slice(),
            KeptSaid::Not(_) => &[],
        };
        places.wrong().filter(|place| place.asked).map(|place| {
            let find = KeptFind {
                check: check.name.clone(),
                sum: check.sum.clone(),
                at: place.at.clone(),
            };
            (find, place)
        })
    }
}

/// What came of each kept check's finds, by `<owner>/<repository>/<check>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptCounts(pub BTreeMap<String, LintCount>);

impl fmt::Display for KeptCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        LintCounts::table(f, "kept check", &self.0)
    }
}

/// Counts what came of the kept checks' finds.
pub trait CountsKept {
    /// The counts at `now` of the checks in `rules`, each by the text that it has there, over the pull requests of every task
    /// that somebody asked or answered about lately.
    fn kept_counts(
        &self,
        now: Timestamp,
        rules: &KeptRules,
    ) -> Result<KeptCounts, CompanyError>;
}

impl CountsKept for ReadStore {
    fn kept_counts(
        &self,
        now: Timestamp,
        rules: &KeptRules,
    ) -> Result<KeptCounts, CompanyError> {
        let since: At = (now - LintCounts::COUNTED).into();
        let mut counts = KeptCounts::default();
        for task in &self.tasks()?.tasks {
            let kept = |pr: &&PullRequestRef| rules.of_repo(&pr.repo).is_some();
            let prs: Vec<&PullRequestRef> = task.linked_prs().filter(kept).collect();
            if prs.is_empty() {
                continue;
            }
            for log in KeptLog::all(self, &task.id, prs)? {
                if log.0.iter().any(|row| row.at >= since) {
                    counts.add(&log, rules);
                }
            }
        }
        Ok(counts)
    }
}

/// How a place that was asked about ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// It stands.
    Open,
    /// It is fine, or gone with nothing wrong in its place.
    Mended,
    /// Another wrong one came where it was: its line has other words, and nothing more.
    Replaced,
}

impl KeptCounts {
    /// Adds what came of the finds in one pull request.
    fn add(&mut self, log: &KeptLog, rules: &KeptRules) {
        let Some(row) = log.0.first() else { return };
        let Some(of) = rules.of_repo(&row.url.repo) else {
            return;
        };
        for check in &of.checks {
            let sum = check.sum();
            let is_it = |name: &KeptName, text: &Sum| *name == check.name && *text == sum;
            let mut ends: HashMap<&PlaceIn, End> = HashMap::new();
            let mut before: HashSet<&PlaceIn> = HashSet::new();
            let asked = log.asked().flat_map(|(_, checks)| checks);
            for places in asked.filter_map(|one| match &one.said {
                KeptSaid::Looked(places) if is_it(&one.name, &one.sum) => Some(places),
                _ => None,
            }) {
                let wrong: HashSet<&PlaceIn> =
                    places.wrong().map(|place| &place.at).collect();
                let fine = |at: &PlaceIn| {
                    let mut fine = places.iter();
                    fine.any(|place| place.stands == KeptStands::Fine && place.at == *at)
                };
                let replaced = |at: &PlaceIn| {
                    let mut new = wrong.iter().filter(|one| !before.contains(**one));
                    new.any(|one| (&one.file, &one.function) == (&at.file, &at.function))
                };
                for (at, end) in &mut ends {
                    *end = match *end {
                        _ if wrong.contains(at) => End::Open,
                        End::Open if !fine(at) && replaced(at) => End::Replaced,
                        End::Open => End::Mended,
                        ended => ended,
                    };
                }
                let new = places.wrong().filter(|place| place.asked);
                ends.extend(new.map(|place| (&place.at, End::Open)));
                before = wrong;
            }
            if ends.is_empty() {
                continue;
            }
            let reasons: HashSet<&PlaceIn> = log
                .0
                .iter()
                .filter_map(|row| match &row.body {
                    KeptBody::Answered { answers } => Some(answers),
                    _ => None,
                })
                .flatten()
                .filter(|one| is_it(&one.to.check, &one.to.sum))
                .map(|one| &one.to.at)
                .collect();
            let name = format!("{}/{}", row.url.repo, check.name);
            let count = self.0.entry(name).or_default();
            for (at, end) in ends {
                match end {
                    _ if reasons.contains(at) => count.why_not += 1,
                    End::Open => count.open += 1,
                    End::Mended => count.mended += 1,
                    End::Replaced => {}
                }
            }
        }
    }
}
