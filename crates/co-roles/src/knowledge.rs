//! Layered knowledge: cited decision records per project and repository, and one playbook per repository.
//!
//! `co knowledge check` verifies every record (schema, immutability, citations, duplicates, contradictions,
//! placement) and every playbook (shape, quotes, cited ids); `pairs` ranks similar records for the knowledge reviewer,
//! and `load` prints one repository's playbook, its quotes checked again in that repository's clone. Spec:
//! `build/knowledge.md`.

mod checkout;
mod citation;
mod finding;
mod playbook;
mod record;
mod scope;
mod sentence;
mod words;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Approvals,
    Refuses,
    RoleSettings,
};
use indexmap::IndexMap;
use serde::Deserialize;
use thiserror::Error;

pub use checkout::{
    Checkout,
    CheckoutError,
    FileText,
    Named,
    NamedError,
    Verdict,
};
pub use citation::{
    Citation,
    Quote,
};
pub use finding::{
    Check,
    Finding,
    Level,
};
pub use playbook::{
    Item,
    PLAYBOOK,
    Playbook,
    PlaybookError,
    Playbooks,
    Problem,
};
pub use record::Record;
pub use scope::{
    ProjectRepos,
    Scope,
};
pub use sentence::{
    Outside,
    OutsideError,
    Sentence,
};
pub use words::Words;

use playbook::{
    RECORD_ID,
    RULE_ID,
};

/// The checkouts a check verifies citations against, by repository.
pub type Checkouts = IndexMap<String, Checkout>;

/// The most nearest neighbours `pairs` lists for a record: real duplicates between parallel writers scored 0.07 to
/// 0.35, so the reviewer sees them whatever their score.
const NEAREST: usize = 5;
/// How much of an outside sentence a finding quotes, in characters.
const QUOTED_CHARS: usize = 120;
/// The file that groups a project's repositories.
const PROJECT: &str = "project.json";

/// Why the knowledge root, a playbook's printout or the text outside the records cannot be read.
#[derive(Debug, Error)]
pub enum KnowledgeError {
    /// The knowledge root or its history.
    #[error(transparent)]
    Checkout(#[from] CheckoutError),
    /// A playbook's printout.
    #[error(transparent)]
    Playbook(#[from] PlaybookError),
    /// The text outside the records.
    #[error(transparent)]
    Outside(#[from] OutsideError),
}

impl Refuses for KnowledgeError {}

/// What GitHub answered for the cited pull requests: each one's verdict by its link, lowercased. Merged holds, any
/// other state is stale, and a link it did not answer for is unverified.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrVerdicts(BTreeMap<String, Verdict>);

impl PrVerdicts {
    /// The verdicts given, each by its link.
    pub fn new(verdicts: impl IntoIterator<Item = (String, Verdict)>) -> PrVerdicts {
        PrVerdicts(
            verdicts
                .into_iter()
                .map(|(link, v)| (link.to_lowercase(), v))
                .collect(),
        )
    }

    /// The verdict on the pull request at `link`.
    pub fn of(&self, link: &str) -> Verdict {
        self.0
            .get(&link.to_lowercase())
            .cloned()
            .unwrap_or_else(|| Verdict::Unverified(format!("{link} cannot be read")))
    }
}

/// A record's computed status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Every citation holds and nothing supersedes it.
    Live,
    /// A newer record replaces it.
    Superseded,
    /// A citation no longer holds.
    Stale,
}

/// A record's status, with what each of its citations showed, in its citations' order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The status.
    pub state: State,
    /// Each citation's verdict.
    pub verdicts: Vec<Verdict>,
}

/// How strict a check is, and what it compares with.
pub struct Gate<'a> {
    /// The checkouts citations and quotes are verified against, by repository.
    pub checkouts: &'a Checkouts,
    /// The sentences outside the records: product docs, the owner's rules and the company's text.
    pub outside: &'a [Sentence],
    /// The credentials a playbook may not hold.
    pub approvals: &'a Approvals,
    /// Where cited pull requests are read; offline without.
    pub online: Option<&'a PrVerdicts>,
    /// Whether a file or commit citation with no checkout to verify it against fails.
    pub require_checkouts: bool,
    /// The ids of the owner's rules and of the decisions a playbook may cite.
    pub ids: BTreeSet<String>,
    /// The repositories the check cannot clone: their unverified citations warn.
    pub private: BTreeSet<String>,
}

/// Two records the knowledge reviewer compares: how alike they are and why they are paired.
#[derive(Clone, Debug)]
pub struct Pair<'a> {
    /// The share of content words they have in common.
    pub score: f64,
    /// The record the pair was found from.
    pub first: &'a Record,
    /// Its neighbour.
    pub second: &'a Record,
    /// `nearest`, or `same citation` when both cite one line.
    pub why: &'static str,
}

/// A project's file.
#[derive(Deserialize)]
struct Project {
    repos: Vec<String>,
}

/// Every record and playbook under one knowledge root, with the projects that group repositories.
#[derive(Clone, Debug)]
pub struct Knowledge {
    root: PathBuf,
    records: IndexMap<String, Record>,
    playbooks: IndexMap<String, Playbook>,
    projects: ProjectRepos,
    findings: Vec<Finding>,
}

impl Knowledge {
    /// The records and playbooks under `root`, each file that is none a finding. `roles` say who may write a record.
    pub fn load(
        root: &Path,
        roles: &BTreeMap<String, RoleSettings>,
    ) -> Result<Knowledge, KnowledgeError> {
        let source = Checkout::on_disk(root);
        let Playbooks {
            books,
            mut findings,
        } = Playbooks::read(&source)?;
        // A link's text can change in a commit that touches no file here.
        findings.extend(source.entries()?.into_iter().filter(|e| e.link).map(|e| {
            let rel = e
                .path
                .strip_prefix(root)
                .unwrap_or(&e.path)
                .to_string_lossy()
                .into_owned();
            Finding::error(Check::Link, &rel, "a link, not a file")
        }));
        let mut records = IndexMap::new();
        let mut projects = ProjectRepos::new();
        for (rel, text) in source.files(".json")? {
            let (folder, name) = rel.rsplit_once('/').unwrap_or(("", &rel));
            if name == PROJECT {
                match serde_json::from_str::<Project>(&text) {
                    Ok(project) => {
                        let project_name =
                            folder.rsplit('/').next().unwrap_or(folder).to_owned();
                        projects.insert(
                            project_name,
                            project.repos.iter().map(|r| r.to_lowercase()).collect(),
                        );
                    }
                    Err(e) => {
                        findings.push(Finding::error(Check::Schema, &rel, e.to_string()))
                    }
                }
                continue;
            }
            let file = FileText {
                path: &rel,
                text: &text,
            };
            match Record::of(file, roles) {
                Ok(record) => {
                    records.insert(record.id.clone(), record);
                }
                Err(why) => {
                    findings.push(Finding::error(Check::Schema, &rel, why.to_string()))
                }
            }
        }
        Ok(Knowledge {
            root: root.to_path_buf(),
            records,
            playbooks: books,
            projects,
            findings,
        })
    }

    /// The records, by id, in path order.
    pub fn records(&self) -> &IndexMap<String, Record> {
        &self.records
    }

    /// The playbooks, by repository.
    pub fn playbooks(&self) -> &IndexMap<String, Playbook> {
        &self.playbooks
    }

    /// Each superseded record's id, with the id of the record that supersedes it.
    pub fn superseded(&self) -> IndexMap<&str, &str> {
        let mut found = IndexMap::new();
        for record in self.records.values() {
            for old in &record.supersedes {
                found.insert(old.as_str(), record.id.as_str());
            }
        }
        found
    }

    /// The pull requests its records cite, each link once.
    pub fn cited_prs(&self) -> BTreeSet<&str> {
        let citations = self.records.values().flat_map(|record| &record.citations);
        citations
            .filter_map(|citation| match citation {
                Citation::Pr(link) => Some(link.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Each record's status by id, from re-reading every citation.
    pub fn statuses(
        &self,
        checkouts: &Checkouts,
        online: Option<&PrVerdicts>,
    ) -> IndexMap<&str, Status> {
        let superseded = self.superseded();
        self.records
            .values()
            .map(|record| {
                let verdicts: Vec<Verdict> = record
                    .citations
                    .iter()
                    .map(|c| c.verdict(checkouts, online))
                    .collect();
                let state = if superseded.contains_key(record.id.as_str()) {
                    State::Superseded
                } else if verdicts.iter().any(|v| matches!(v, Verdict::Stale(_))) {
                    State::Stale
                } else {
                    State::Live
                };
                (record.id.as_str(), Status { state, verdicts })
            })
            .collect()
    }

    /// Every finding: the files that are no record or playbook, supersession, each live record's citations, each
    /// playbook, then the pairs of live records and the records restating an outside sentence.
    pub fn check(&self, gate: &Gate<'_>) -> Vec<Finding> {
        let mut findings = self.findings.clone();
        findings.extend(self.supersession());
        let statuses = self.statuses(gate.checkouts, gate.online);
        for (id, status) in &statuses {
            let record = &self.records[*id];
            if status.state == State::Superseded {
                // History: a replaced decision's code is expected to be gone.
                continue;
            }
            for (citation, verdict) in record.citations.iter().zip(&status.verdicts) {
                match verdict {
                    Verdict::Stale(why) => findings.push(Finding::error(
                        Check::Citations,
                        id,
                        format!("stale: {why}"),
                    )),
                    Verdict::Unverified(why) => {
                        // A gate that cannot verify a citation refuses it: a PR it could not read when online, any
                        // other kind when every checkout is required, but for the private repositories the gate's
                        // token cannot clone.
                        let strict = match citation {
                            Citation::Pr(_) if gate.online.is_none() => continue,
                            Citation::Pr(_) => true,
                            Citation::Commit { repo, .. }
                            | Citation::File(Quote { repo, .. }) => {
                                gate.require_checkouts && !gate.private.contains(repo)
                            }
                            Citation::Other(_) => gate.require_checkouts,
                        };
                        let level = if strict { Level::Error } else { Level::Warning };
                        findings.push(Finding::at(
                            level,
                            Check::Citations,
                            id,
                            why.clone(),
                        ));
                    }
                    Verdict::Ok | Verdict::Moved { .. } => {}
                }
            }
            if !record
                .citations
                .iter()
                .any(|c| matches!(c, Citation::File(_)))
            {
                findings.push(Finding::warning(Check::Caps, id, "no file:line citation"));
            }
        }
        let live: Vec<&Record> = self
            .records
            .values()
            .filter(|r| {
                statuses
                    .get(r.id.as_str())
                    .is_some_and(|s| s.state == State::Live)
            })
            .collect();
        for book in self.playbooks.values() {
            findings.extend(self.playbook(book, &live, gate));
        }
        findings.extend(self.pairs(&live));
        findings.extend(self.outside(&live, gate.outside));
        findings
    }

    fn supersession(&self) -> Vec<Finding> {
        let mut findings = Vec::new();
        for record in self.records.values() {
            for old in record
                .supersedes
                .iter()
                .filter(|old| !self.records.contains_key(*old))
            {
                findings.push(Finding::error(
                    Check::Supersedes,
                    &record.id,
                    format!("supersedes unknown {old}"),
                ));
            }
        }
        let superseded = self.superseded();
        for start in superseded.keys() {
            let (mut seen, mut current) = (BTreeSet::new(), *start);
            while let Some(next) =
                superseded.get(current).filter(|_| !seen.contains(current))
            {
                seen.insert(current);
                current = next;
            }
            if seen.contains(current) && current == *start {
                findings.push(Finding::error(
                    Check::Supersedes,
                    start,
                    "supersession cycle",
                ));
            }
        }
        findings
    }

    fn pairs(&self, live: &[&Record]) -> Vec<Finding> {
        let mut findings = Vec::new();
        for (i, a) in live.iter().enumerate() {
            for b in &live[i + 1..] {
                let siblings = matches!((&a.scope, &b.scope), (Scope::Repo(x), Scope::Repo(y)) if x != y);
                if !a.scope.overlaps(&b.scope, &self.projects) && !siblings {
                    continue;
                }
                let pair = format!("{} and {}", a.id, b.id);
                let same = a.words().same(b.words());
                let negation_differs = a.words().negated() != b.words().negated();
                if siblings {
                    if same && !negation_differs {
                        findings.push(Finding::error(
                            Check::Promotion,
                            &pair,
                            "one fact in two repos: promote it to their project",
                        ));
                    }
                    continue;
                }
                if a.key == b.key {
                    let kind = if same && !negation_differs {
                        "duplicate"
                    } else {
                        "contradiction"
                    };
                    findings.push(Finding::error(
                        Check::KeyClash,
                        &pair,
                        format!("{kind} on key {}: supersede one with the other", a.key),
                    ));
                } else if same && !negation_differs {
                    let (lower, higher) = if b.scope.rank() < a.scope.rank() {
                        (b, a)
                    } else {
                        (a, b)
                    };
                    let advice = if lower.scope != higher.scope {
                        format!("supersede {} from {}", lower.id, higher.id)
                    } else {
                        "keep one, supersede the other".to_owned()
                    };
                    findings.push(Finding::error(Check::Duplicate, &pair, advice));
                } else if a.words().related(b.words()) {
                    let (check, what) = if negation_differs {
                        (Check::Polarity, "same subject, opposite negation")
                    } else {
                        (Check::Overlap, "most words shared")
                    };
                    findings.push(Finding::warning(
                        check,
                        &pair,
                        format!("{what}: possible contradiction or duplicate"),
                    ));
                }
            }
        }
        findings
    }

    fn outside(&self, live: &[&Record], outside: &[Sentence]) -> Vec<Finding> {
        live.iter()
            .filter_map(|record| {
                let told = outside.iter().find(|s| {
                    s.scope.overlaps(&record.scope, &self.projects)
                        && record.words().restates(&s.words)
                })?;
                Some(Finding::error(
                    Check::Duplicate,
                    &record.id,
                    format!("restates {}: {}", told.source, quoted(&told.text)),
                ))
            })
            .collect()
    }

    /// A playbook's findings: its page's, then each item's against the live records and the gate's ids and text.
    fn playbook(
        &self,
        book: &Playbook,
        live: &[&Record],
        gate: &Gate<'_>,
    ) -> Vec<Finding> {
        let page = book.page();
        let mut findings = book.page_findings(gate);
        let clone = gate.checkouts.get(book.repo());
        let here = Scope::Repo(book.repo().to_owned());
        let near: Vec<&&Record> = live
            .iter()
            .filter(|r| r.scope.overlaps(&here, &self.projects))
            .collect();
        for item in book.items() {
            let at = format!("{page}:{}", item.line);
            for verdict in item.quotes.iter().filter_map(|q| clone.map(|c| c.find(q))) {
                if let Verdict::Stale(why) = verdict {
                    findings.push(Finding::error(
                        Check::Playbook,
                        &at,
                        format!("stale: {why}"),
                    ));
                }
            }
            for cited in &item.ids {
                if RECORD_ID.is_match(cited) && !live.iter().any(|r| r.id == *cited) {
                    findings.push(Finding::error(
                        Check::Playbook,
                        &at,
                        format!("{cited} is no live record"),
                    ));
                } else if RULE_ID.is_match(cited) && !gate.ids.contains(cited) {
                    // Unread files name no id: only a source that was read can refuse one.
                    let read = gate
                        .ids
                        .iter()
                        .any(|i| i.starts_with("D-") == cited.starts_with("D-"));
                    let level = if read { Level::Error } else { Level::Warning };
                    findings.push(Finding::at(
                        level,
                        Check::Playbook,
                        &at,
                        format!("{cited} is no rule or decision this check read"),
                    ));
                }
            }
            let words = item.words();
            if let Some(same) = near.iter().find(|r| words.same(r.words())) {
                findings.push(Finding::error(
                    Check::Playbook,
                    &at,
                    format!("says what {} says: cite it", same.id),
                ));
            }
            if let Some(told) = gate
                .outside
                .iter()
                .find(|s| s.scope == Scope::Company && words.restates(&s.words))
            {
                findings.push(Finding::error(
                    Check::Playbook,
                    &at,
                    format!("restates {}: {}", told.source, quoted(&told.text)),
                ));
            }
        }
        findings
    }

    /// Pairs for the knowledge reviewer, most alike first: each new record's nearest live neighbours and every record
    /// citing one of its lines. Without `new`, every live record's.
    pub fn candidates(&self, new: Option<&BTreeSet<String>>) -> Vec<Pair<'_>> {
        let superseded = self.superseded();
        let live: Vec<&Record> = self
            .records
            .values()
            .filter(|r| !superseded.contains_key(r.id.as_str()))
            .collect();
        let mut found: IndexMap<(&str, &str), Pair<'_>> = IndexMap::new();
        for a in live
            .iter()
            .filter(|a| new.is_none_or(|new| new.contains(&a.id)))
        {
            let mut others: Vec<(f64, &Record)> = live
                .iter()
                .filter(|b| b.id != a.id && a.scope.overlaps(&b.scope, &self.projects))
                .map(|b| (a.words().content().jaccard(&b.words().content()), *b))
                .collect();
            others.sort_by(|x, y| y.0.total_cmp(&x.0));
            let mut picks: IndexMap<&str, (f64, &Record, &'static str)> = others
                .iter()
                .take(NEAREST)
                .map(|(s, b)| (b.id.as_str(), (*s, *b, "nearest")))
                .collect();
            let anchors = a.file_anchors();
            for (score, b) in &others {
                if !anchors.is_disjoint(&b.file_anchors()) {
                    picks.insert(b.id.as_str(), (*score, *b, "same citation"));
                }
            }
            for (score, b, why) in picks.into_values() {
                let key = if a.id <= b.id {
                    (a.id.as_str(), b.id.as_str())
                } else {
                    (b.id.as_str(), a.id.as_str())
                };
                if !found.contains_key(&key) || why == "same citation" {
                    found.insert(
                        key,
                        Pair {
                            score,
                            first: a,
                            second: b,
                            why,
                        },
                    );
                }
            }
        }
        let mut pairs: Vec<Pair<'_>> = found.into_values().collect();
        pairs.sort_by(|x, y| y.score.total_cmp(&x.score));
        pairs
    }

    /// The ids of the records added since `base`, committed or not.
    pub fn added(&self, base: &str) -> Result<BTreeSet<String>, KnowledgeError> {
        let repo = Checkout::on_disk(&self.root);
        let since = repo.merge_base(base)?;
        let listed = repo.answer(&[
            "diff",
            "-z",
            "--name-only",
            "--diff-filter=A",
            "--relative",
            &since,
            "--",
            ".",
        ])?;
        let untracked =
            repo.answer(&["ls-files", "-z", "--others", "--exclude-standard"])?;
        Ok(listed
            .split('\0')
            .chain(untracked.split('\0'))
            .filter_map(|path| path.strip_suffix(".json"))
            .map(str::to_owned)
            .collect())
    }

    /// The records that existed at `base` and were edited, deleted or moved since. Ids are paths that immutable
    /// records point at, so a move is a deletion too.
    pub fn edits(&self, base: &str) -> Result<Vec<Finding>, KnowledgeError> {
        let repo = Checkout::on_disk(&self.root);
        let since = repo.merge_base(base)?;
        let changed = repo.answer(&[
            "diff",
            "-z",
            "--name-status",
            "--no-renames",
            &since,
            "--",
            ".",
        ])?;
        let fields: Vec<&str> = changed.split('\0').collect();
        Ok(fields
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|[status, path]| {
                *status != "A" && path.ends_with(".json") && !path.ends_with(PROJECT)
            })
            .map(|[status, path]| {
                let verb = if *status == "D" {
                    "deleted or moved"
                } else {
                    "edited"
                };
                Finding::error(
                    Check::Immutable,
                    path,
                    format!("merged record {verb}: write a superseding record instead"),
                )
            })
            .collect())
    }
}

/// The start of an outside sentence, quoted.
fn quoted(text: &str) -> String {
    let head: String = text.chars().take(QUOTED_CHARS).collect();
    format!("{head:?}")
}
