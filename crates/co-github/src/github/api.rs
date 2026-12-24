//! The calls of `gh`: what a command prints, GitHub's REST answers with all their pages, and GraphQL.

use std::collections::{BTreeMap, HashSet};

use co_core::{PullRequestRef, Repo};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::de::DeserializeOwned;

use crate::github::error::GitHubError;
use crate::github::graphql::{Annotated, Answer, Batch, Failure, Fragment, InRepository, Nodes};
use crate::github::pause::{Pauses, Quota};
use crate::github::process::{Done, Run, Tool};
use crate::github::reader::{AppLogin, Calls, ReadTokens, Reader};
use crate::github::rest::{Jobs, RunJob};
use crate::github::{ByPr, Result};

/// Every ASCII character but letters, digits and `-._~`.
const ANY: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
/// `ANY` without `/`.
const PATH: &AsciiSet = &ANY.remove(b'/');

/// `text` percent-encoded whole.
pub(crate) fn quoted(text: &str) -> String {
    utf8_percent_encode(text, ANY).to_string()
}

/// A branch, a tag or a path percent-encoded, its `/` as they are.
pub(crate) fn quoted_path(text: &str) -> String {
    utf8_percent_encode(text, PATH).to_string()
}

/// `gh`, asked for text, JSON, REST routes and GraphQL.
pub(crate) struct Api {
    pub(crate) tool: Tool,
    pub(crate) pauses: Pauses,
    /// The App's reading tokens; none in a company without an App.
    pub(crate) tokens: Option<Box<dyn ReadTokens>>,
    /// Whether the login `gh` holds reads once the App's limit is used up.
    pub(crate) reserve: bool,
}

impl Api {
    /// The calls of a read of `repo`, one the App may read whole.
    pub(crate) fn of<'a>(&'a self, repo: &'a Repo) -> Calls<'a> {
        Calls {
            api: self,
            account: Some(repo.owner()),
        }
    }

    /// The calls of a read on the login `gh` holds.
    pub(crate) fn holder(&self) -> Calls<'_> {
        Calls {
            api: self,
            account: None,
        }
    }

    /// What `query` reads of `repo`, with the repository's owner and name beside `texts`. The App resolves no repository
    /// it is not installed on, so the login `gh` holds is asked for one it doesn't find.
    pub(crate) fn repository<T: DeserializeOwned>(
        &self,
        repo: &Repo,
        query: &str,
        texts: &[(&str, &str)],
    ) -> Result<T> {
        let texts = [&[("owner", repo.owner()), ("name", repo.name())], texts].concat();
        let mut answer: InRepository<T> = self.of(repo).graphql(query, &texts)?;
        if answer.repository.is_none() && self.app(repo.owner()).is_some() {
            answer = self.holder().graphql(query, &texts)?;
        }
        answer
            .repository
            .ok_or_else(|| GitHubError::Unreadable { repo: repo.to_owned() })
    }

    /// The App on `account`; none where it reads nothing there.
    pub(crate) fn app(&self, account: &str) -> Option<AppLogin> {
        Some(AppLogin {
            account: account.to_owned(),
            token: self.tokens.as_ref()?.token(account)?,
        })
    }

    /// How `gh <args>` ended, run as `app` or on the login `gh` holds; `read` takes what it is asked for from it.
    fn asked<T>(&self, args: &[&str], app: Option<&AppLogin>, read: impl FnOnce(Done) -> Result<T>) -> Result<T> {
        let mut command = self.tool.command(args);
        if let Some(app) = app {
            command = command.env(self.tool.env.clone().with_token(&app.token));
        }
        let account = app.map(|app| app.account.as_str());
        self.pauses
            .ask(account, Quota::of(args), || read(command.within(&self.tool.process)?))
    }

    /// A GraphQL query's answer, asked as `app` or on the login `gh` holds. A field GitHub cannot resolve, such as a PR
    /// in a repo the login cannot see, is null and the rest stands: gh then exits 1 with the answer still on stdout.
    fn answer<T: DeserializeOwned>(
        &self,
        query: &str,
        texts: &[(&str, &str)],
        app: Option<&AppLogin>,
    ) -> Result<Told<T>> {
        // gh keeps the last value of a repeated field, so the query goes last: no variable can stand in for it.
        let fields = texts.iter().copied().chain([("query", query)]);
        let fields: Vec<String> = fields.map(|(name, text)| format!("{name}={text}")).collect();
        let args = ["api", "graphql"].into_iter();
        let args: Vec<&str> = args.chain(fields.iter().flat_map(|field| ["-f", field])).collect();
        self.asked(&args, app, |done| {
            let failed = |stderr: String| GitHubError::Failed {
                command: "gh api graphql".into(),
                stderr,
            };
            let out = if done.stdout.is_empty() { "{}" } else { &done.stdout };
            let answer: Answer<T> = serde_json::from_str(out).map_err(|e| failed(format!("{e}: {}", head(out))))?;
            Ok(Told {
                data: answer.data.ok_or_else(|| failed(done.stderr.trim().to_owned()))?,
                errors: answer.errors,
            })
        })
    }

    /// The fragment `F` of each PR; none of a PR GitHub cannot resolve or refuses a part of. The App is asked first,
    /// one account at a time, and the login `gh` holds for the rest: what [`Fragment::READER`] keeps from the App, the
    /// accounts it is not on, and each PR of which it does not see all.
    pub(crate) fn pull_requests<F: Fragment>(&self, prs: &[PullRequestRef]) -> Result<ByPr<F>> {
        let mut found = ByPr::new();
        let mut left = Vec::new();
        let mut accounts: BTreeMap<&str, Vec<PullRequestRef>> = BTreeMap::new();
        for pr in prs {
            match F::READER {
                Reader::App => accounts.entry(pr.repo.owner()).or_default().push(pr.clone()),
                Reader::Holder => left.push(pr.clone()),
            }
        }
        for (account, prs) in accounts {
            let Some(app) = self.app(account) else {
                left.extend(prs);
                continue;
            };
            for batch in prs.chunks(F::BATCH) {
                let read = match self.batch::<F>(batch, Some(&app)) {
                    Err(error) if error.hidden() || (self.reserve && error.limited()) => ByPr::new(),
                    read => read?,
                };
                let (whole, part): (Vec<_>, Vec<_>) = batch
                    .iter()
                    .partition(|pr| read.get(*pr).is_some_and(|read| read.as_ref().is_none_or(F::whole)));
                left.extend(part.into_iter().cloned());
                found.extend(read.into_iter().filter(|(pr, _)| whole.contains(&pr)));
            }
        }
        for batch in left.chunks(F::BATCH) {
            found.extend(self.batch(batch, None)?);
        }
        Ok(found.into_iter().filter_map(|(pr, read)| Some((pr, read?))).collect())
    }

    /// The fragment `F` of each PR of `batch` in one query, one aliased `repository` per PR, asked as `app` or on the
    /// login `gh` holds. A PR it does not show is left out; one it refuses a part of stands with none, since the part
    /// would read as empty.
    fn batch<F: Fragment>(&self, batch: &[PullRequestRef], app: Option<&AppLogin>) -> Result<ByPr<Option<F>>> {
        let fields: Vec<String> = batch
            .iter()
            .enumerate()
            .map(|(i, pr)| {
                format!(
                    "p{i}: repository(owner: {}, name: {}) {{ pullRequest(number: {}) {{ ...{} }} }}",
                    literal(pr.repo.owner()),
                    literal(pr.repo.name()),
                    pr.number,
                    F::NAME
                )
            })
            .collect();
        let query = format!("{}query {{ {} }}", F::TEXT, fields.join(" "));
        let mut told: Told<Batch<F>> = self.answer(&query, &[], app)?;
        let mut found = ByPr::new();
        for (i, pr) in batch.iter().enumerate() {
            let alias = format!("p{i}");
            let node = told.data.remove(&alias).flatten();
            let Some(read) = node.and_then(|node| node.pull_request) else {
                continue;
            };
            let refused = told.errors.iter().find(|error| error.refuses_a_part_of(&alias));
            if let Some(refused) = refused {
                tracing::warn!(url = %pr, query = F::NAME, error = %refused.message, "GitHub refused a part of a PR");
            }
            found.insert(pr.clone(), refused.is_none().then_some(read));
        }
        Ok(found)
    }

    /// `out`, which `what` printed, read as JSON.
    pub(crate) fn read<T: DeserializeOwned>(what: &str, out: &str) -> Result<T> {
        serde_json::from_str(out).map_err(|_| GitHubError::Shape {
            what: what.to_owned(),
            answer: head(out),
        })
    }
}

/// A GraphQL answer that came: its data, and what GitHub could not resolve or refused of it.
struct Told<T> {
    data: T,
    errors: Vec<Failure>,
}

impl Calls<'_> {
    /// What `gh <args>` prints; an error when it fails.
    pub(crate) fn run(&self, args: &[&str]) -> Result<String> {
        self.ask(|app| {
            self.api.asked(args, app, |done| match done.ok() {
                true => Ok(done.stdout),
                false => Err(GitHubError::Failed {
                    command: self.api.tool.command(args).line(),
                    stderr: done.stderr.trim().to_owned(),
                }),
            })
        })
    }

    /// What `gh <args>` prints, read as JSON.
    pub(crate) fn json<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T> {
        let out = self.run(args)?;
        Api::read(&args.join(" "), &out)
    }

    /// GitHub's REST answer at `route`.
    pub(crate) fn rest<T: DeserializeOwned>(&self, route: &str) -> Result<T> {
        self.json(&["api", route])
    }

    /// Every page of GitHub's REST answer at `route`: `gh` prints them one after the other, or a list's as one list.
    pub(crate) fn pages<T: DeserializeOwned>(&self, route: &str) -> Result<Vec<T>> {
        let out = self.run(&["api", "--paginate", route])?;
        let pages: serde_json::Result<Vec<T>> = serde_json::Deserializer::from_str(&out).into_iter().collect();
        pages
            .ok()
            .filter(|pages| !pages.is_empty())
            .ok_or_else(|| GitHubError::Shape {
                what: route.to_owned(),
                answer: head(&out),
            })
    }

    /// Every item of the list at `route`, through all its pages.
    pub(crate) fn list<T: DeserializeOwned>(&self, route: &str) -> Result<Vec<T>> {
        Ok(self.pages::<Vec<T>>(route)?.into_iter().flatten().collect())
    }

    /// Every job at `route`, a run's list of them, through all its pages.
    pub(crate) fn jobs(&self, route: &str) -> Result<Vec<RunJob>> {
        Ok(self
            .pages::<Jobs>(route)?
            .into_iter()
            .flat_map(|page| page.jobs)
            .collect())
    }

    /// GitHub's compare of `base...head`, read as a `T`.
    pub(crate) fn compared<T: DeserializeOwned>(&self, repo: &Repo, base: &str, head: &str) -> Result<T> {
        let (base, head) = (quoted_path(base), quoted_path(head));
        self.rest(&format!("repos/{repo}/compare/{base}...{head}"))
    }

    /// A GraphQL query's data, null where GitHub resolves nothing.
    pub(crate) fn graphql<T: DeserializeOwned>(&self, query: &str, texts: &[(&str, &str)]) -> Result<T> {
        self.ask(|app| Ok(self.api.answer(query, texts, app)?.data))
    }

    /// Which of `runs`, check runs by id, GitHub never started for the account's billing: `Annotated::BATCH` of them per
    /// query, and no query for none.
    pub(crate) fn refused_runs(&self, runs: &[&str]) -> Result<HashSet<String>> {
        let mut refused = HashSet::new();
        for batch in runs.chunks(Annotated::BATCH) {
            let ids: Vec<String> = batch.iter().map(|id| literal(id)).collect();
            let (text, name) = (Annotated::TEXT, Annotated::NAME);
            let query = format!("{text}query {{ nodes(ids: [{}]) {{ ...{name} }} }}", ids.join(", "));
            let answer: Nodes<Option<Annotated>> = self.graphql(&query, &[])?;
            refused.extend(answer.nodes.into_iter().flatten().filter_map(Annotated::refused));
        }
        Ok(refused)
    }
}

/// A GraphQL string literal, which JSON's string syntax is.
#[expect(clippy::expect_used, reason = "a text always serializes")]
fn literal(text: &str) -> String {
    serde_json::to_string(text).expect("a text serializes")
}

/// The first 200 characters of an answer, for an error.
fn head(text: &str) -> String {
    text.chars().take(200).collect()
}
