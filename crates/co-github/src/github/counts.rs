//! The calls that went to GitHub, counted by payer and route, and what GitHub says is left of each limit.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    fmt,
    mem,
    sync::{
        Arc,
        Mutex,
    },
    thread,
};

use co_core::Whole as _;
use serde::{
    Deserialize,
    Serialize,
};

use crate::github::{
    Result,
    api::Api,
    asks::Asks,
    error::{
        GitHubError,
        RATE_LIMIT,
    },
    gh::Gh,
    pause::Quota,
    process::Run as _,
    rate::{
        Rate,
        Rates,
    },
    work::Working,
};

/// The calls since they were last taken, and what the heads of their answers said of the limits. Its clones share both.
/// A list that `gh` reads through all its pages is one call.
#[derive(Clone, Debug, Default)]
pub struct Counts {
    calls: Arc<Mutex<BTreeMap<Counted, Times>>>,
    rates: Arc<Rates>,
}

impl Counts {
    /// Counts `gh <args>`, asked for `payer`, which ended as `answer`.
    pub(crate) fn note<T>(&self, payer: Payer, args: &[&str], answer: &Result<T>) {
        self.adds(
            payer,
            Part::here(),
            CountedCall::by(args),
            answer.as_ref().is_err_and(GitHubError::limited),
        );
    }

    /// Counts `gh <args>` on the login `gh` holds, which a program of its own ran and `printed` on standard error.
    pub fn ran(&self, args: &[&str], printed: &str) {
        self.adds(
            Payer::Holder,
            Part::here(),
            CountedCall::by(args),
            RATE_LIMIT.is_in(&printed.to_lowercase()),
        );
    }

    /// Counts `asked`, which `part` is about to ask with the App's token on `account`. How it ends is not heard.
    pub fn begins(&self, account: &str, part: Part, asked: CountedCall) {
        self.adds(Payer::of(Some(account)), part, asked, false);
    }

    fn adds(&self, payer: Payer, part: Part, asked: CountedCall, refused: bool) {
        let CountedCall { quota, route } = asked;
        let asked = Counted {
            payer,
            quota,
            part,
            why: Reason::here(),
            route,
        };
        let mut counts = self.calls.lock().whole();
        let times = counts.entry(asked).or_default();
        times.calls += 1;
        times.refused += u64::from(refused);
    }

    /// The calls so far; the count begins again.
    pub fn take(&self) -> BTreeMap<Counted, Times> {
        mem::take(&mut *self.calls.lock().whole())
    }

    /// Counts one more page of the list `gh <args>`, asked for `payer`, whose first [`Counts::note`] counts.
    pub(crate) fn turns(&self, payer: Payer, args: &[&str]) {
        self.adds(payer, Part::here(), CountedCall::by(args), false);
    }

    /// Notes what the head of an answer to the App on `account`, or to the login `gh` holds, said.
    pub(crate) fn hears(&self, account: Option<&str>, rate: Rate) {
        self.rates.note(account, rate);
    }

    /// What the answers to `payer` said of its limits since this was last asked, each counter by itself.
    pub fn told(&self, payer: &Payer) -> BTreeMap<Quota, Vec<Limit>> {
        self.rates.take(payer)
    }
}

/// What one call asks of GitHub, and which limit it takes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountedCall {
    /// The limit.
    pub quota: Quota,
    /// What it asks, without its values.
    pub route: Route,
}

impl CountedCall {
    /// That of `gh <args>`: `api <route>`, `api -X <method> <route>`, `api graphql query=<text>` or `<command> <verb>`.
    pub fn by(args: &[&str]) -> CountedCall {
        CountedCall {
            quota: Quota::of(args),
            route: Route::of(args),
        }
    }
}

/// What a part of the program asked GitHub.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Counted {
    /// Whose limit it took from.
    pub payer: Payer,
    /// Which of its limits.
    pub quota: Quota,
    /// The part that asked.
    pub part: Part,
    /// Why it asked, where it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Reason>,
    /// What it asked.
    pub route: Route,
}

thread_local! {
    /// The part that this thread works for, where its name does not say it.
    static PART: RefCell<Option<Part>> = const { RefCell::new(None) };
    /// Why that part asks what it asks now, where it says so.
    static WHY: RefCell<Option<Reason>> = const { RefCell::new(None) };
}

/// A part of the program: `duty calls`, `route next`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Part(String);

/// Does the work it is given, on another thread than the one that made it, and counts it for that one's part.
type Counting = Box<dyn FnOnce(&mut dyn FnMut()) + Send>;

impl Part {
    /// What the part of a member begins with.
    const MEMBER: &str = "member ";

    /// The part that answers the daemon's route `name`.
    pub fn route(name: &str) -> Part {
        Part(format!("route {name}"))
    }

    /// What the member `name` reads.
    pub fn member(name: &str) -> Part {
        Part(format!("{}{name}", Part::MEMBER))
    }

    /// The member whose reads these are; none for a part of the daemon.
    pub fn of_member(&self) -> Option<&str> {
        self.0.strip_prefix(Part::MEMBER)
    }

    /// The part that runs here: the one the thread works for, else by the thread's name.
    pub fn here() -> Part {
        PART.with_borrow(Option::clone)
            .unwrap_or_else(Part::of_thread)
    }

    /// The part that this thread's name says.
    pub(crate) fn of_thread() -> Part {
        let thread = thread::current();
        let name = thread.name().unwrap_or("unnamed");
        Part(name.strip_prefix("co ").unwrap_or(name).to_owned())
    }

    /// What `work` answers, its calls on this thread counted for this part.
    pub fn does<T>(self, work: impl FnOnce() -> T) -> T {
        self.works(1, work)
    }

    /// What counts, for the part that runs here, the work of a thread beside this one.
    pub fn counts_beside() -> Counting {
        let asker = Asker::here();
        Box::new(move |work| asker.goes_on(work))
    }

    /// The part that the rest of this thread's time counts for: the one that its name says, else the one it works for.
    pub(crate) fn of_rest() -> Part {
        match thread::current().name() {
            Some(_) => Part::of_thread(),
            None => Part::here(),
        }
    }

    /// [`Part::does`] for what belongs to a turn that is counted already: on a thread beside it, or once it answered.
    pub fn goes_on<T>(self, work: impl FnOnce() -> T) -> T {
        self.works(0, work)
    }

    fn works<T>(self, turns: u64, work: impl FnOnce() -> T) -> T {
        let before = PART.replace(Some(self.clone()));
        let why = WHY.take();
        // A part inside another is on the outer one's time.
        let working = before.is_none().then(|| Working::begins(self, turns));
        let answer = work();
        drop(working);
        WHY.set(why);
        PART.set(before);
        answer
    }
}

/// Why a part of the program asks GitHub: `a check`, `a push to its base`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Reason(String);

impl Reason {
    /// The reason that reads as `why`.
    pub fn of(why: impl fmt::Display) -> Reason {
        Reason(why.to_string())
    }

    /// The reason of what this thread asks now, where its part says one.
    pub fn here() -> Option<Reason> {
        WHY.with_borrow(Option::clone)
    }

    /// What `work` answers, the calls of this thread's part in it counted as made for this reason.
    pub fn does<T>(self, work: impl FnOnce() -> T) -> T {
        let before = WHY.replace(Some(self));
        let answer = work();
        WHY.set(before);
        answer
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Who asks on a thread, and why, for the threads beside it.
pub(crate) struct Asker {
    part: Part,
    why: Option<Reason>,
}

impl Asker {
    /// Who asks on this thread.
    pub(crate) fn here() -> Asker {
        Asker {
            part: Part::here(),
            why: Reason::here(),
        }
    }

    /// [`Part::goes_on`] for its part, with its reason.
    pub(crate) fn goes_on<T>(self, work: impl FnOnce() -> T) -> T {
        let Asker { part, why } = self;
        part.goes_on(|| match why {
            Some(why) => why.does(work),
            None => work(),
        })
    }
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How often a route was asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Times {
    /// Every call.
    pub calls: u64,
    /// Those that GitHub refused for a rate limit.
    pub refused: u64,
}

/// Whose limit a call takes from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Payer {
    /// The App's, on this account.
    App(String),
    /// That of the login `gh` holds.
    Holder,
}

impl Payer {
    /// The App on `account`, whose name GitHub reads in any case; none for the login `gh` holds.
    pub(crate) fn of(account: Option<&str>) -> Payer {
        account.map_or(Payer::Holder, |account| Payer::App(account.to_lowercase()))
    }
}

impl fmt::Display for Payer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Payer::App(account) => write!(f, "the App on {account}"),
            Payer::Holder => f.write_str("the login gh holds"),
        }
    }
}

/// What a call asks, without what differs from one item to the next: `pulls/N/files`, `graphql Head`, `search prs`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Route(String);

impl Route {
    /// The route of `gh <args>`.
    fn of(args: &[&str]) -> Route {
        Route(match args {
            ["api", "graphql", .., query] => format!("graphql {}", Route::query(query)),
            ["api", "-X", method, path, ..] => format!("{method} {}", Route::path(path)),
            ["api", "--paginate" | "-H", rest @ ..] => rest
                .last()
                .map(|path| Route::path(path))
                .unwrap_or_default(),
            ["api", path, ..] => Route::path(path),
            [command, what, ..] => format!("{command} {what}"),
            args => args.join(" "),
        })
    }

    /// The name of the first fragment, query or mutation in `query=<text>`.
    fn query(field: &str) -> &str {
        let text = field.strip_prefix("query=").unwrap_or(field);
        let named = text.lines().find_map(|line| {
            let kinds = ["fragment ", "query ", "mutation "];
            kinds.iter().find_map(|kind| line.strip_prefix(kind))
        });
        let name = named
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_alphanumeric()).next());
        name.filter(|name| !name.is_empty()).unwrap_or("unnamed")
    }

    /// The path below the repository, a number as `N` and a commit as `SHA`, without the names of branches, tags and
    /// compared commits.
    fn path(path: &str) -> String {
        let path = path.split('?').next().unwrap_or_default();
        let path = match path.strip_prefix("repos/") {
            Some(repo) => repo.splitn(3, '/').nth(2).unwrap_or("repository"),
            None => path,
        };
        let mut kept: Vec<&str> = Vec::new();
        for part in path.split('/') {
            if let ["compare"] | ["commits", "heads" | "tags"] | ["rules", "branches"] =
                kept.as_slice()
            {
                break;
            }
            kept.push(match part {
                number
                    if !number.is_empty()
                        && number.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    "N"
                }
                sha if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    "SHA"
                }
                word => word,
            });
        }
        kept.join("/")
    }
}

impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What GitHub says of one limit.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Limit {
    /// How many calls, or points of GraphQL, it allows in its time.
    pub limit: u64,
    /// How many of them are used.
    pub used: u64,
    /// When all are there again, in seconds since 1970.
    pub reset: i64,
}

impl Limit {
    /// GitHub names the end of one count a second or two apart.
    const APART: u64 = 60;

    /// Whether both are of one count.
    pub fn counts_with(&self, other: &Limit) -> bool {
        self.reset.abs_diff(other.reset) <= Limit::APART
    }

    /// Puts it in the place of what `counters` hold of its count, or beside them. Answers overtake each other, so the
    /// higher number stands.
    pub fn heard_among(self, counters: &mut Vec<Limit>) {
        match counters.iter_mut().find(|held| held.counts_with(&self)) {
            Some(held) if held.used < self.used => *held = self,
            Some(_) => {}
            None => counters.push(self),
        }
    }
}

/// What GitHub says of a login's limits.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Limits {
    /// The REST API's, by the hour.
    #[serde(rename = "core")]
    pub rest: Limit,
    /// GraphQL's, by the hour.
    pub graphql: Limit,
}

impl Limits {
    /// That of `quota`; none for the search's, which is counted by the minute.
    pub fn of(&self, quota: Quota) -> Option<Limit> {
        match quota {
            Quota::GraphQl => Some(self.graphql),
            Quota::Rest => Some(self.rest),
            Quota::Search => None,
        }
    }
}

/// GitHub's answer at `rate_limit`.
#[derive(Deserialize)]
struct RateLimit {
    resources: Limits,
}

impl Gh {
    /// What GitHub says of the limits of `payer`; none where the App gives no token for it. The question takes from no
    /// limit, so it is neither counted nor held by a pause.
    pub fn limits(&self, payer: &Payer) -> Result<Option<Limits>> {
        if let (Payer::App(account), Some(connections)) = (payer, &self.api.connections) {
            let Some(app) = self.api.app(account) else {
                return Ok(None);
            };
            let reply =
                connections.read(&Asks::Route("rate_limit"), &app.token, |_| ())?;
            let answer: RateLimit = Api::read("rate_limit", &reply.body)?;
            return Ok(Some(answer.resources));
        }
        let env = match payer {
            Payer::Holder => self.api.tool.env.clone(),
            Payer::App(account) => match self.api.app(account) {
                Some(app) => self.api.tool.env.clone().with_token(&app.token),
                None => return Ok(None),
            },
        };
        let command = self.api.tool.command(&["api", "rate_limit"]).env(env);
        let answer: RateLimit =
            Api::read("rate_limit", &command.answer(&self.api.tool.process)?)?;
        Ok(Some(answer.resources))
    }
}
