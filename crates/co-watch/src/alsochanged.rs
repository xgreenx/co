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
            let repos = row.repos_in(&task.repos);
            named
                .repos
                .extend(repos.iter().filter_map(|repo| repo.parse().ok()));
            named.files.extend(row.paths());
            taken.insert(row.id());
        }
        // The name of a repository reads as a path too.
        named.files.retain(|path| !task.repos.contains(path));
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
        let unknown = ready.map(|request| request.pr);
        for request in unknown.filter(|request| !self.known.contains(request)) {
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
        self.0.iter().try_for_each(|one| writeln!(f, "- {one}"))
    }
}

impl fmt::Display for Changing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Changing {
            request,
            author,
            functions,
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
