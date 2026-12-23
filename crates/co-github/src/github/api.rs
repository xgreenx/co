//! The calls of `gh`: what a command prints, GitHub's REST answers with all their pages, and GraphQL.

use std::collections::HashSet;

use co_core::{Command, PullRequestRef, Repo};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::de::DeserializeOwned;

use crate::github::error::GitHubError;
use crate::github::graphql::{Annotated, Answer, Batch, Fragment, Nodes};
use crate::github::pause::{Pauses, Quota};
use crate::github::process::{Run, Tool};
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
}

impl Api {
    /// What `gh <args>` prints; an error when it fails.
    pub(crate) fn run(&self, args: &[&str]) -> Result<String> {
        self.pauses
            .ask(Quota::of(args), || self.tool.command(args).answer(&self.tool.process))
    }

    /// What `gh <args>` prints, read as JSON.
    pub(crate) fn json<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T> {
        let out = self.run(args)?;
        Self::read(&args.join(" "), &out)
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

    /// A GraphQL query's data. A field GitHub cannot resolve, such as a PR in a repo the account cannot see, is null
    /// and the rest stands: gh then exits 1 with the answer still on stdout.
    pub(crate) fn graphql<T: DeserializeOwned>(&self, query: &str, texts: &[(&str, &str)]) -> Result<T> {
        // gh keeps the last value of a repeated field, so the query goes last: no variable can stand in for it.
        let fields = texts.iter().copied().chain([("query", query)]);
        let fields: Vec<String> = fields.map(|(name, text)| format!("{name}={text}")).collect();
        let args = ["api", "graphql"].into_iter();
        let args: Vec<&str> = args.chain(fields.iter().flat_map(|field| ["-f", field])).collect();
        self.pauses
            .ask(Quota::GraphQl, || self.answered(&self.tool.command(&args)))
    }

    /// The data of the GraphQL query `command` sends.
    fn answered<T: DeserializeOwned>(&self, command: &Command<'_>) -> Result<T> {
        let done = command.within(&self.tool.process)?;
        let out = if done.stdout.is_empty() { "{}" } else { &done.stdout };
        let answer: Answer<T> = serde_json::from_str(out).map_err(|e| GitHubError::Failed {
            command: "gh api graphql".into(),
            stderr: format!("{e}: {}", head(out)),
        })?;
        answer.data.ok_or_else(|| GitHubError::Failed {
            command: "gh api graphql".into(),
            stderr: done.stderr.trim().to_owned(),
        })
    }

    /// The fragment `F` of each PR, one aliased `repository` per PR and `F::BATCH` PRs per query; none of a PR GitHub
    /// cannot resolve.
    pub(crate) fn pull_requests<F: Fragment>(&self, prs: &[PullRequestRef]) -> Result<ByPr<F>> {
        let mut found = ByPr::new();
        for batch in prs.chunks(F::BATCH) {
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
            let mut answer: Batch<F> = self.graphql(&format!("{}query {{ {} }}", F::TEXT, fields.join(" ")), &[])?;
            for (i, pr) in batch.iter().enumerate() {
                let node = answer.remove(&format!("p{i}")).flatten();
                if let Some(read) = node.and_then(|node| node.pull_request) {
                    found.insert(pr.clone(), read);
                }
            }
        }
        Ok(found)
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

    /// `out`, which `what` printed, read as JSON.
    pub(crate) fn read<T: DeserializeOwned>(what: &str, out: &str) -> Result<T> {
        serde_json::from_str(out).map_err(|_| GitHubError::Shape {
            what: what.to_owned(),
            answer: head(out),
        })
    }
}

/// A GraphQL string literal, which JSON's string syntax is.
fn literal(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The first 200 characters of an answer, for an error.
fn head(text: &str) -> String {
    text.chars().take(200).collect()
}
