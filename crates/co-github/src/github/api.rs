//! The calls of `gh`, and the App's reads over connections: what a command prints, GitHub's REST answers with all their pages, and GraphQL.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    mem,
    sync::Arc,
    thread,
};

use co_core::{
    PullRequestRef,
    Repo,
    ScopedAnswer,
    Sha,
};
use serde::de::DeserializeOwned;

use crate::github::{
    ByPr,
    MOST_KNOWN,
    Result,
    answers::{
        Answers,
        Unread,
    },
    asks::Asks,
    beside::Beside as _,
    connection::{
        Connections,
        Reply,
    },
    counts::{
        Counts,
        Payer,
    },
    error::GitHubError,
    graphql::{
        Answer,
        Batch,
        CarriersRaw,
        Failure,
        Fragment,
        InRepository,
        NeverStarted,
        Nodes,
        Oid,
        OpenHeadsRaw,
        Unstarted,
    },
    pause::{
        Pauses,
        Quota,
    },
    process::{
        Done,
        Run,
        Tool,
    },
    pull_request::{
        Carrier,
        OpenHead,
    },
    rate::Rate,
    reader::{
        AppLogin,
        Calls,
        ReadTokens,
        Reader,
    },
    rest::{
        Jobs,
        RunJob,
    },
};

/// How many queries go out together: GitHub refuses a login that has too many open at once.
pub(crate) const AT_ONCE: usize = 8;

/// `gh`, asked for text, JSON, REST routes and GraphQL.
pub(crate) struct Api {
    pub(crate) tool: Tool,
    pub(crate) pauses: Pauses,
    /// The calls it asked.
    pub(crate) counts: Counts,
    /// The App's reading tokens; none in a company without an App.
    pub(crate) tokens: Option<Box<dyn ReadTokens>>,
    /// Whether the login `gh` holds reads once the App's limit is used up.
    pub(crate) reserve: bool,
    /// Whether the App reads alone: nothing is asked on the login `gh` holds.
    pub(crate) app_alone: bool,
    /// What carries the App's reads; without it `gh` does.
    pub(crate) connections: Option<Connections>,
    /// Whether `gh` is asked for the head of each answer that it carries.
    pub(crate) heads: bool,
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
        answer.repository.ok_or_else(|| GitHubError::Unreadable {
            repo: repo.to_owned(),
        })
    }

    /// The App on `account`; none where it reads nothing there.
    pub(crate) fn app(&self, account: &str) -> Option<AppLogin> {
        Some(AppLogin {
            account: account.to_owned(),
            token: self.tokens.as_ref()?.token(account)?,
        })
    }

    /// How `gh <args>` ended, run as `app` or on the login `gh` holds; `read` takes what it is asked for from it.
    fn asked<T>(
        &self,
        args: &[&str],
        app: Option<&AppLogin>,
        read: impl FnOnce(Done) -> Result<T>,
    ) -> Result<T> {
        // A list of pages has a head for each, in the middle of its answer.
        let head =
            self.heads && matches!(args, ["api", first, ..] if *first != "--paginate");
        let include: &[&str] = if head { &["--include"] } else { &[] };
        let mut command = self.tool.command(&[args, include].concat());
        if let Some(app) = app {
            command = command.env(self.tool.env.clone().with_token(&app.token));
        }
        let account = app.map(|app| app.account.as_str());
        self.unpaused(account, args, || {
            let mut done = command.within(&self.tool.process)?;
            if head {
                self.counts.hears(account, Rate::cut(&mut done.stdout));
            }
            read(done)
        })
    }

    /// What GitHub answers `asks`, which `gh <args>` would ask, asked as `app` over `connections`. Each page after the
    /// first counts here.
    fn reply(
        &self,
        connections: &Connections,
        app: &AppLogin,
        (asks, args): (&Asks<'_>, &[&str]),
    ) -> Result<Reply> {
        let account = Some(app.account.as_str());
        let mut first = true;
        connections.read(asks, &app.token, |rate| {
            self.counts.hears(account, rate);
            if !mem::take(&mut first) {
                self.counts.turns(Payer::of(account), args);
            }
        })
    }

    /// The text that GitHub answers `asks`, asked as `app` or on the login `gh` holds.
    fn text(&self, asks: &Asks<'_>, app: Option<&AppLogin>) -> Result<String> {
        let args = asks.args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        if let (Some(app), Some(connections)) = (app, &self.connections) {
            return self.unpaused(Some(&app.account), &args, || {
                Ok(self.reply(connections, app, (asks, &args))?.body)
            });
        }
        self.printed(&args, app)
    }

    /// What `gh <args>` prints; an error when it fails.
    fn printed(&self, args: &[&str], app: Option<&AppLogin>) -> Result<String> {
        self.asked(args, app, |done| match done.ok() {
            true => Ok(done.stdout),
            false => Err(done.failed(self.tool.command(args).line())),
        })
    }

    /// What `ask` answers, which runs `gh <args>` as the App on `account` or on the login `gh` holds: counted, and not
    /// asked while a pause holds it.
    pub(crate) fn unpaused<T>(
        &self,
        account: Option<&str>,
        args: &[&str],
        ask: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if self.app_alone && account.is_none() {
            return Err(GitHubError::OwnersLogin);
        }
        self.pauses.ask(account, Quota::of(args), || {
            let answer = ask();
            self.counts.note(Payer::of(account), args, &answer);
            answer
        })
    }

    /// A GraphQL query's answer, asked as `app` or on the login `gh` holds. A field GitHub cannot resolve, such as a PR
    /// in a repo the login cannot see, is null and the rest stands: gh then exits 1 with the answer still on stdout.
    fn answer<T: DeserializeOwned>(
        &self,
        query: &str,
        texts: &[(&str, &str)],
        app: Option<&AppLogin>,
    ) -> Result<Told<T>> {
        let asks = Asks::Query { query, texts };
        let args = asks.args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let failed = |stderr: String| GitHubError::Failed {
            command: "gh api graphql".into(),
            stderr,
        };
        let read = |out: &str| -> Result<Answer<T>> {
            serde_json::from_str(out).map_err(|e| failed(format!("{e}: {}", head(out))))
        };
        if let (Some(app), Some(connections)) = (app, &self.connections) {
            return self.unpaused(Some(&app.account), &args, || {
                let reply = self.reply(connections, app, (&asks, &args))?;
                let answer = read(&reply.body)?;
                let Some(data) = answer.data else {
                    let said: Vec<&str> = answer
                        .errors
                        .iter()
                        .map(|error| error.message.as_str())
                        .collect();
                    let said = said.join("\n");
                    return Err(match answer.errors.iter().any(Failure::limited) {
                        true => reply.rate.limits(asks.to_string(), 200, said),
                        false => failed(said),
                    });
                };
                Ok(Told {
                    data,
                    errors: answer.errors,
                })
            });
        }
        self.asked(&args, app, |done| {
            let answer = read(if done.stdout.is_empty() {
                "{}"
            } else {
                &done.stdout
            })?;
            Ok(Told {
                data: answer
                    .data
                    .ok_or_else(|| failed(done.stderr.trim().to_owned()))?,
                errors: answer.errors,
            })
        })
    }

    /// The fragment `F` of each PR; none of a PR GitHub cannot resolve or refuses a part of. The App is asked first,
    /// each account in queries of its own, and the login `gh` holds for the rest: what [`Fragment::READER`] keeps from
    /// the App, the accounts it is not on, and each PR of which it does not see all.
    pub(crate) fn pull_requests<F: Fragment>(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<F>> {
        let mut failed: Vec<(&[PullRequestRef], GitHubError)> = Vec::new();
        let mut left = Vec::new();
        let mut accounts: BTreeMap<&str, Vec<PullRequestRef>> = BTreeMap::new();
        for pr in prs {
            match F::READER {
                Reader::App => accounts
                    .entry(pr.repo.owner())
                    .or_default()
                    .push(pr.clone()),
                Reader::Holder => left.push(pr.clone()),
            }
        }
        let mut installed = Vec::new();
        for (account, prs) in accounts {
            match self.app(account) {
                Some(app) => installed.push((app, prs)),
                None => left.extend(prs),
            }
        }
        let batches = installed.iter().flat_map(|(app, prs)| {
            prs.chunks(F::BATCH).map(move |batch| (batch, Some(app)))
        });
        let batches: Vec<_> = batches.collect();
        let mut found = ByPr::new();
        for ((batch, _), read) in batches.iter().zip(self.batches::<F>(&batches)) {
            let read = match read {
                Ok(read) => read,
                Err(error) if error.hidden() || (self.reserve && error.limited()) => {
                    ByPr::new()
                }
                Err(error) => {
                    failed.push((*batch, error));
                    continue;
                }
            };
            let (whole, part): (Vec<_>, Vec<_>) = batch.iter().partition(|pr| {
                read.get(*pr)
                    .is_some_and(|read| read.as_ref().is_none_or(F::whole))
            });
            left.extend(part.into_iter().cloned());
            found.extend(read.into_iter().filter(|(pr, _)| whole.contains(&pr)));
        }
        let batches: Vec<_> = left.chunks(F::BATCH).map(|batch| (batch, None)).collect();
        for ((batch, _), read) in batches.iter().zip(self.batches(&batches)) {
            match read {
                Ok(read) => found.extend(read),
                Err(error) => failed.push((*batch, error)),
            }
        }
        // None was read: the first error says why, as it came.
        if failed.iter().map(|(batch, _)| batch.len()).sum::<usize>() == prs.len()
            && let Some((_, error)) = failed.drain(..).next()
        {
            return Err(error);
        }
        let mut unread = Unread::default();
        for (batch, error) in failed {
            unread.extend(Unread::all(batch, error));
        }
        let told = found.into_iter().filter_map(|(pr, read)| Some((pr, read?)));
        Ok(Answers::new(told.collect(), unread))
    }

    /// The answer of [`Api::batch`] to each of `batches`, in their order, [`AT_ONCE`] of them asked together.
    fn batches<F: Fragment>(
        &self,
        batches: &[(&[PullRequestRef], Option<&AppLogin>)],
    ) -> Vec<Result<ByPr<Option<F>>>> {
        let mut answers = Vec::new();
        for together in batches.chunks(AT_ONCE) {
            thread::scope(|scope| {
                let asked = together
                    .iter()
                    .map(|&(batch, app)| scope.beside(move || self.batch(batch, app)));
                let asked: Vec<_> = asked.collect();
                answers.extend(asked.into_iter().map(ScopedAnswer::joined));
            });
        }
        answers
    }

    /// Each PR of `prs` as the `T` its fragment `F` reads as; none of a PR [`Api::pull_requests`] leaves out.
    pub(crate) fn each<F: Fragment + Into<T>, T>(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<T>> {
        Ok(self.pull_requests::<F>(prs)?.map(|_, raw| Some(raw.into())))
    }

    /// The fragment `F` of each PR of `batch` in one query, one aliased `repository` per PR, asked as `app` or on the
    /// login `gh` holds. A PR it does not show is left out; one it refuses a part of stands with none, since the part
    /// would read as empty.
    fn batch<F: Fragment>(
        &self,
        batch: &[PullRequestRef],
        app: Option<&AppLogin>,
    ) -> Result<ByPr<Option<F>>> {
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
            let refused = told
                .errors
                .iter()
                .find(|error| error.refuses_a_part_of(&alias));
            if let Some(refused) = refused {
                tracing::warn!(url = %pr, query = F::NAME, error = %refused.message, "GitHub refused a part of a PR");
            }
            found.insert(pr.clone(), refused.is_none().then_some(read));
        }
        Ok(found)
    }

    /// The heads of the open pull requests of each of `repos`, or why they are not told. Who is asked goes as in
    /// [`Api::pull_requests`].
    pub(crate) fn open_heads(
        &self,
        repos: &[Repo],
    ) -> BTreeMap<Repo, Result<Vec<OpenHead>>> {
        let mut told = BTreeMap::new();
        let mut left = Vec::new();
        let mut accounts: BTreeMap<&str, Vec<&Repo>> = BTreeMap::new();
        for repo in repos {
            accounts.entry(repo.owner()).or_default().push(repo);
        }
        let failed = |batch: &[&Repo], error: GitHubError| {
            let error = Arc::new(error);
            let kept = |repo: &&Repo| {
                let error = GitHubError::Kept(Arc::clone(&error));
                (Repo::clone(repo), Err(error))
            };
            batch.iter().map(kept).collect::<Vec<_>>()
        };
        for (account, repos) in accounts {
            let Some(app) = self.app(account) else {
                left.extend(repos);
                continue;
            };
            for batch in repos.chunks(OpenHeadsRaw::BATCH) {
                match self.open_heads_of(batch, Some(&app)) {
                    Ok(mut read) => {
                        for &repo in batch {
                            match read.remove(repo) {
                                Some(open) => {
                                    told.insert(repo.clone(), Ok(open));
                                }
                                None => left.push(repo),
                            }
                        }
                    }
                    Err(error) if error.hidden() || (self.reserve && error.limited()) => {
                        left.extend(batch);
                    }
                    Err(error) => told.extend(failed(batch, error)),
                }
            }
        }
        for batch in left.chunks(OpenHeadsRaw::BATCH) {
            match self.open_heads_of(batch, None) {
                Ok(mut read) => told.extend(batch.iter().map(|&repo| {
                    let open = read.remove(repo);
                    let open = open
                        .ok_or_else(|| GitHubError::Unreadable { repo: repo.clone() });
                    (repo.clone(), open)
                })),
                Err(error) => told.extend(failed(batch, error)),
            }
        }
        told
    }

    /// The same of `batch` by one query, one aliased `repository` each, asked as `app` or on the login `gh` holds. One that it
    /// does not show, or refuses a part of, is left out.
    fn open_heads_of(
        &self,
        batch: &[&Repo],
        app: Option<&AppLogin>,
    ) -> Result<BTreeMap<Repo, Vec<OpenHead>>> {
        let alias = |at: usize| format!("r{at}");
        let fields = batch.iter().enumerate().map(|(at, repo)| {
            format!(
                "{}: repository(owner: {}, name: {}) {{ ...{} }}",
                alias(at),
                literal(repo.owner()),
                literal(repo.name()),
                OpenHeadsRaw::NAME
            )
        });
        let fields: Vec<String> = fields.collect();
        let query = format!("{}query {{ {} }}", OpenHeadsRaw::TEXT, fields.join(" "));
        let mut told: Told<BTreeMap<String, Option<OpenHeadsRaw>>> =
            self.answer(&query, &[], app)?;
        let mut open = BTreeMap::new();
        for (at, &repo) in batch.iter().enumerate() {
            let alias = alias(at);
            let refused = told
                .errors
                .iter()
                .find(|error| error.refuses_a_part_of(&alias));
            if let Some(refused) = refused {
                tracing::warn!(%repo, error = %refused.message, "GitHub refused a part of the list of open requests");
                continue;
            }
            if let Some(raw) = told.data.remove(&alias).flatten() {
                open.insert(repo.clone(), raw.of(repo));
            }
        }
        Ok(open)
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
        self.ask(|app| self.api.printed(args, app))
    }

    /// What `gh <args>` prints, read as JSON.
    pub(crate) fn json<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T> {
        let out = self.run(args)?;
        Api::read(&args.join(" "), &out)
    }

    /// GitHub's REST answer at `route`.
    pub(crate) fn rest<T: DeserializeOwned>(&self, route: &str) -> Result<T> {
        let out = self.ask(|app| self.api.text(&Asks::Route(route), app))?;
        Api::read(route, &out)
    }

    /// Every page of GitHub's REST answer at `route`: `gh` prints them one after the other, or a list's as one list.
    pub(crate) fn pages<T: DeserializeOwned>(&self, route: &str) -> Result<Vec<T>> {
        let out = self.ask(|app| self.api.text(&Asks::Pages(route), app))?;
        let pages: serde_json::Result<Vec<T>> = serde_json::Deserializer::from_str(&out)
            .into_iter()
            .collect();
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

    /// A GraphQL query's data, null where GitHub resolves nothing.
    pub(crate) fn graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        texts: &[(&str, &str)],
    ) -> Result<T> {
        self.ask(|app| Ok(self.api.answer(query, texts, app)?.data))
    }

    /// What [`GitHub::known`](crate::GitHub::known) tells.
    pub(crate) fn known(
        &self,
        repo: &Repo,
        commits: &BTreeSet<Sha>,
    ) -> Result<BTreeSet<Sha>> {
        let known: BTreeMap<Sha, Oid> = self.objects(repo, commits, ("oid", ""))?;
        Ok(known.into_keys().collect())
    }

    /// What [`GitHub::carriers`](crate::GitHub::carriers) tells.
    pub(crate) fn carriers(
        &self,
        repo: &Repo,
        commits: &BTreeSet<Sha>,
    ) -> Result<BTreeMap<Sha, Vec<Carrier>>> {
        let asked = (CarriersRaw::FIELDS, CarriersRaw::TEXT);
        let told: BTreeMap<Sha, CarriersRaw> = self.objects(repo, commits, asked)?;
        let told = told.into_iter();
        Ok(told.map(|(commit, raw)| (commit, raw.of(repo))).collect())
    }

    /// The `fields` of each of `commits` that the repository knows, [`MOST_KNOWN`] of them per query, and no query for none.
    /// `fragments` is the text of those that the fields name.
    fn objects<T: DeserializeOwned>(
        &self,
        repo: &Repo,
        commits: &BTreeSet<Sha>,
        (fields, fragments): (&str, &str),
    ) -> Result<BTreeMap<Sha, T>> {
        let commits: Vec<&Sha> = commits.iter().collect();
        let mut objects = BTreeMap::new();
        for batch in commits.chunks(MOST_KNOWN) {
            objects.extend(self.objects_of(repo, batch, (fields, fragments))?);
        }
        Ok(objects)
    }

    /// The same of `batch`, by one query. One that GitHub refuses a part of is an error, and so
    /// is a commit that the answer does not name: it would read as one that is not there.
    fn objects_of<T: DeserializeOwned>(
        &self,
        repo: &Repo,
        batch: &[&Sha],
        (fields, fragments): (&str, &str),
    ) -> Result<BTreeMap<Sha, T>> {
        let name = |commit: &Sha| format!("c{commit}");
        let objects: String = batch
            .iter()
            .map(|commit| {
                let oid = literal(commit.as_str());
                format!(" {}: object(oid: {oid}) {{ {fields} }}", name(commit))
            })
            .collect();
        let query = format!(
            "{fragments}query Known($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{{objects} }} }}"
        );
        let texts = [("owner", repo.owner()), ("name", repo.name())];
        let failed = |stderr: String| GitHubError::Failed {
            command: "gh api graphql".into(),
            stderr,
        };
        let mut told = self.ask(|app| {
            let told: Told<InRepository<BTreeMap<String, Option<T>>>> =
                self.api.answer(&query, &texts, app)?;
            if let Some(refused) = told.errors.into_iter().next() {
                return Err(failed(refused.message));
            }
            told.data
                .repository
                .ok_or_else(|| GitHubError::Unreadable { repo: repo.clone() })
        })?;
        let mut objects = BTreeMap::new();
        for &commit in batch {
            let held = told
                .remove(&name(commit))
                .ok_or_else(|| failed(format!("the answer does not tell of {commit}")))?;
            objects.extend(held.map(|held| (commit.clone(), held)));
        }
        Ok(objects)
    }

    /// Which of `runs`, check runs by id, are jobs that GitHub never started, each with why: `Unstarted::BATCH` of them per
    /// query, and no query for none.
    pub(crate) fn unstarted(
        &self,
        runs: &[&str],
    ) -> Result<HashMap<String, NeverStarted>> {
        let mut unstarted = HashMap::new();
        for batch in runs.chunks(Unstarted::BATCH) {
            let ids: Vec<String> = batch.iter().map(|id| literal(id)).collect();
            let (text, name) = (Unstarted::TEXT, Unstarted::NAME);
            let query = format!(
                "{text}query {{ nodes(ids: [{}]) {{ ...{name} }} }}",
                ids.join(", ")
            );
            let answer: Nodes<Option<Unstarted>> = self.graphql(&query, &[])?;
            unstarted.extend(
                answer
                    .nodes
                    .into_iter()
                    .flatten()
                    .filter_map(Unstarted::why),
            );
        }
        Ok(unstarted)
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
