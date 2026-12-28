//! The requests under review that change functions of the files a row names: whoever takes the row is told of them.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::Path,
};

use co_callers::{
    ShelfError,
    TraceShelf,
};
use co_core::{
    AskedMethod,
    MergeTable,
    PullRequestRef,
    Repo,
    daemon::Route,
};
use co_store::{
    Row,
    task::{
        Of,
        Task,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::callersindex::Reviewed;

/// How many functions of a file are named; the rest are counted.
const NAMED: usize = 3;

/// `rows.also-changed`: the requests under review that change functions of the files that rows name.
pub struct AlsoChangedRoute;

impl Route for AlsoChangedRoute {
    const NAME: &'static str = "rows.also-changed";
    type Ask = NamedFiles;
    type Answer = AlsoChanged;
    const WRITES: bool = false;
}

/// The files that a member's rows name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedFiles {
    /// The repositories the rows work in.
    pub repos: BTreeSet<Repo>,
    /// Their paths there. A folder names no file: many rows share one.
    pub files: BTreeSet<String>,
    /// The requests that the member knows: its own of this task, and those of the rows.
    pub known: BTreeSet<PullRequestRef>,
    /// The member's session.
    #[serde(default)]
    pub taker: String,
}

/// The requests that change functions of those files, in the order of their links.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlsoChanged(pub Vec<Changing>);

/// One of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changing {
    /// The request.
    pub request: PullRequestRef,
    /// The name of its author; none where no open task links it.
    pub author: Option<String>,
    /// The functions it changes, by their file.
    pub functions: BTreeMap<String, BTreeSet<String>>,
    /// Its own branch where another may begin on top of it.
    #[serde(default)]
    pub below: Option<String>,
}

impl NamedFiles {
    /// Those that `rows` of `task` name, for the member `taker`.
    pub fn of<'r>(
        task: &Task,
        rows: impl Iterator<Item = &'r Row>,
        taker: &str,
    ) -> NamedFiles {
        let mut named = NamedFiles {
            taker: taker.to_owned(),
            ..NamedFiles::default()
        };
        let mut taken = BTreeSet::new();
        for row in rows {
            named.repos.extend(task.works_in(row));
            named.files.extend(row.paths());
            taken.insert(row.id());
        }
        // The name of a repository reads as a path too.
        named
            .files
            .retain(|path| !path.parse().is_ok_and(|repo| task.repos.contains(&repo)));
        let known = task.unsettled_pr_links().filter(|(request, author)| {
            let mut rows = task.rows_of(*request, Of::Any).iter();
            *author == taker || rows.any(|row| taken.contains(row.as_str()))
        });
        named.known = known.map(|(request, _)| request.clone()).collect();
        named
    }

    /// Those of the requests that `reviewed` tells, each as the index of its last commit that has one tells of it. One
    /// without an index is not among them, for a file alone says little. The indexes are kept below `state`.
    pub fn also_changed(
        &self,
        reviewed: &dyn Reviewed,
        state: &Path,
    ) -> Result<AlsoChanged, ShelfError> {
        let mut found = Vec::new();
        if self.files.is_empty() {
            return Ok(AlsoChanged(found));
        }
        let requests = self
            .repos
            .iter()
            .filter_map(|repo| reviewed.under_review(repo));
        let ready = requests.flatten().filter(|request| !request.draft);
        let named = ready.filter_map(|one| {
            let request = one.name.pull_request()?.clone();
            Some((request, one.below))
        });
        for (request, below) in named.filter(|(one, _)| !self.known.contains(one)) {
            let Some(traces) = TraceShelf::of(state, &request).newest()? else {
                continue;
            };
            let mut functions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for (name, at) in traces.changed() {
                if self.files.contains(&at.file) {
                    functions
                        .entry(at.file.clone())
                        .or_default()
                        .insert(name.to_owned());
                }
            }
            if !functions.is_empty() {
                found.push(Changing {
                    request,
                    author: None,
                    functions,
                    below,
                });
            }
        }
        Ok(AlsoChanged(found))
    }
}

/// Whose a request is.
#[derive(Clone, Copy, Debug)]
pub struct Author<'a> {
    /// The session.
    pub session: &'a str,
    /// The name.
    pub name: &'a str,
}

impl AlsoChanged {
    /// Each with its author, as `whose` tells it, but for those of `taker`: it knows its own, whichever task they are of.
    pub fn by_others<'a>(
        self,
        taker: &str,
        whose: impl Fn(&PullRequestRef) -> Option<Author<'a>>,
    ) -> AlsoChanged {
        let authored = |mut one: Changing| {
            let author = whose(&one.request);
            one.author = author.map(|author| author.name.to_owned());
            author
                .is_none_or(|author| author.session != taker)
                .then_some(one)
        };
        AlsoChanged(self.0.into_iter().filter_map(authored).collect())
    }

    /// The same, where a branch begins on top of none but those whose repository is one of `ahead` and does not merge by
    /// rebase, as `merge` tells: commits that land anew conflict with those that the branch holds.
    pub fn suggested(
        mut self,
        ahead: &BTreeSet<Repo>,
        merge: &MergeTable,
    ) -> AlsoChanged {
        for one in &mut self.0 {
            let repo = &one.request.repo;
            if !ahead.contains(repo) || merge.method_of(repo) == AskedMethod::Rebase {
                one.below = None;
            }
        }
        self
    }

    /// The one to begin on top of, with its branch: which changes the most functions of those files. One that no open task
    /// links has nobody who brings it to its merge.
    fn base(&self) -> Option<(&Changing, &str)> {
        let linked = self.0.iter().filter(|one| one.author.is_some());
        let bases = linked.filter_map(|one| Some((one, one.below.as_deref()?)));
        bases.max_by_key(|(one, _)| {
            one.functions.values().map(BTreeSet::len).sum::<usize>()
        })
    }
}

impl fmt::Display for AlsoChanged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "Under review now, with changes to functions of the files that you begin on. Read them first, so that nothing \
             is built twice: `co pr diff <link>`"
        )?;
        self.0.iter().try_for_each(|one| writeln!(f, "- {one}"))?;
        let Some((base, branch)) = self.base() else {
            return Ok(());
        };
        writeln!(
            f,
            "Do you change the same lines? Then begin your branch on top of {}, which is ready, and you solve them once: `git \
             fetch origin {branch} && git switch -c <your branch> FETCH_HEAD`. Open your request onto it, `gh pr create --base \
             {branch}`: it then shows your own lines alone, and merges after that one.",
            base.request
        )
    }
}

impl fmt::Display for Changing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Changing {
            request,
            author,
            functions,
            below: _,
        } = self;
        write!(f, "{request}")?;
        if let Some(author) = author {
            write!(f, " by {author}")?;
        }
        for (at, (file, names)) in functions.iter().enumerate() {
            let named: Vec<String> = names
                .iter()
                .take(NAMED)
                .map(|name| format!("`{name}`"))
                .collect();
            let before = if at == 0 { ":" } else { ";" };
            write!(f, "{before} {} in {file}", named.join(", "))?;
            if names.len() > NAMED {
                write!(f, " and {} more there", names.len() - NAMED)?;
            }
        }
        Ok(())
    }
}
