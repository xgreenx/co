//! The weekly budget's duty: tells the manager while the accounts a file lists have used more of their week's budget
//! than of the week has passed, with the tasks that used the most. It stops nothing.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Display,
        Formatter,
    },
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    Home,
    MANAGER,
    Refusal,
};
use co_messages::messages::record::Wake;
use co_store::stamp::UtcDay as _;
use co_usage::Document;
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::duty::{
    Duty,
    STORE_REST,
    Tell,
};

/// The table in the build folder.
const FILE: &str = "budget.toml";
/// The span an account's budget is for, which ends at its reset.
const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);
/// How far before today the day lies from which the tasks' use counts: seven days with today.
const EARLIER: SignedDuration = SignedDuration::from_hours(6 * 24);
/// How long after a message the next one goes out while the use stays ahead.
const AGAIN: Duration = Duration::from_secs(24 * 3600);
/// How many tasks a message names.
const NAMED: usize = 3;

/// Why the duty has no accounts to read.
#[derive(Debug, thiserror::Error)]
pub enum PaceError {
    /// The file did not read.
    #[error("{path}: {source}")]
    Unread {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The file lists no accounts.
    #[error("{path}: {source}")]
    Accounts {
        /// The file.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// The list of the accounts that count names none.
    #[error("{path} names no account that counts")]
    NoneCount {
        /// The file.
        path: PathBuf,
    },
}

impl PaceError {
    /// The text of the file at `path`.
    fn text(path: &Path) -> Result<String, PaceError> {
        fs::read_to_string(path).map_err(|source| PaceError::Unread {
            path: path.to_owned(),
            source,
        })
    }
}

/// `build/budget.toml`: where the accounts' use is read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// The file of the accounts, under the home folder; none for a company without one.
    pub accounts: Option<PathBuf>,
    /// The file that names the accounts that count, under the home folder, with white space between two names; every
    /// account counts without one.
    pub counted: Option<PathBuf>,
}

impl Budget {
    /// The settings in `build`; no accounts where there is no such file.
    pub fn of(build: &Build) -> Result<Budget, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// How far the accounts are ahead of their weeks at `now`, their files below `home`; none where they are not, or where
    /// the company names no accounts.
    pub fn ahead(&self, home: &Home, now: Timestamp) -> Result<Option<Ahead>, PaceError> {
        let Some(file) = &self.accounts else {
            return Ok(None);
        };
        let below = |file: &PathBuf| home.path().join(file);
        let counted = self.counted.as_ref().map(below);
        Ok(Standing::read(&below(file), counted.as_deref(), now)?.ahead())
    }
}

impl Budget {
    /// Whether an account reached its limit after `since`, by its file below `home`; not where the company names no
    /// accounts.
    pub fn limited_since(
        &self,
        home: &Home,
        since: Timestamp,
    ) -> Result<bool, PaceError> {
        let Some(file) = &self.accounts else {
            return Ok(false);
        };
        let Accounts { accounts } = Accounts::read(&home.path().join(file))?;
        Ok(accounts.values().any(|account| {
            account.status == Some(Allowance::Rejected)
                && account.checked.is_some_and(|checked| checked > since)
        }))
    }
}

/// More of the accounts' budget is used than of their weeks has passed: each share is over all of them, 1 for all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ahead {
    used: f64,
    passed: f64,
}

impl Display for Ahead {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let (used, passed) = (self.used * 100.0, self.passed * 100.0);
        write!(
            f,
            "{used:.1}% of it is used, and {passed:.1}% of the week has passed"
        )
    }
}

/// The accounts' file: each account by its name.
#[derive(Deserialize)]
struct Accounts {
    accounts: BTreeMap<String, Account>,
}

/// An account of the file.
#[derive(Deserialize)]
struct Account {
    /// Its week; none, or of another shape, while its use is not known.
    #[serde(rename = "7d")]
    week: Option<Known>,
    /// What its last answer said of its limits.
    #[serde(default)]
    status: Option<Allowance>,
    /// When that was.
    #[serde(default, with = "jiff::fmt::serde::timestamp::second::optional")]
    checked: Option<Timestamp>,
}

/// What an account's limits let through.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Allowance {
    /// No call before the limit's reset.
    Rejected,
    /// Calls.
    #[serde(other)]
    Open,
}

impl Accounts {
    /// Those in `file`.
    fn read(file: &Path) -> Result<Accounts, PaceError> {
        serde_json::from_str(&PaceError::text(file)?).map_err(|source| {
            PaceError::Accounts {
                path: file.to_owned(),
                source,
            }
        })
    }
}

/// An account's week as the file has it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Known {
    Week(Week),
    Other(IgnoredAny),
}

/// What is used of an account's budget for a week, and when that week ends.
#[derive(Deserialize)]
struct Week {
    /// The share of the budget that is used, 1 for all of it.
    utilization: f64,
    /// The end of the week.
    #[serde(with = "jiff::fmt::serde::timestamp::second::required")]
    reset: Timestamp,
}

/// Why an account does not count.
#[derive(Debug, Clone, Copy)]
enum Uncounted {
    /// The file has no week of it.
    NoWeek,
    /// The week the file has is over, so its use says nothing of the one that runs.
    Over,
    /// The file does not hold it.
    Absent,
}

impl Display for Uncounted {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Uncounted::NoWeek => "no week",
            Uncounted::Over => "its week is over",
            Uncounted::Absent => "its use is not known",
        })
    }
}

impl Account {
    /// The share of its budget that is used, and the share of its week that has passed at `now`.
    fn shares(&self, now: Timestamp) -> Result<Shares, Uncounted> {
        let Some(Known::Week(week)) = &self.week else {
            return Err(Uncounted::NoWeek);
        };
        let left = week.reset.duration_since(now);
        if left <= SignedDuration::ZERO {
            return Err(Uncounted::Over);
        }
        if left > WEEK {
            return Err(Uncounted::NoWeek);
        }
        Ok(Shares {
            used: week.utilization,
            passed: 1.0 - left.as_secs_f64() / WEEK.as_secs_f64(),
        })
    }
}

/// How much of a budget is used, and how much of its week has passed, 1 for all.
#[derive(Debug, Clone, Copy, Default)]
struct Shares {
    used: f64,
    passed: f64,
}

/// The accounts at one time: those that count, and those that do not with why.
struct Standing {
    counted: Vec<(String, Shares)>,
    uncounted: Vec<(String, Uncounted)>,
}

impl Standing {
    /// Of the accounts in `file` at `now`: of those that `counted` names alone where there is such a file.
    fn read(
        file: &Path,
        counted: Option<&Path>,
        now: Timestamp,
    ) -> Result<Standing, PaceError> {
        let accounts = Accounts::read(file)?;
        let named = counted.map(|path| {
            let named = PaceError::text(path)?;
            let named: BTreeSet<String> =
                named.split_whitespace().map(str::to_owned).collect();
            match named.is_empty() {
                true => Err(PaceError::NoneCount {
                    path: path.to_owned(),
                }),
                false => Ok(named),
            }
        });
        Ok(Standing::of(accounts, named.transpose()?, now))
    }

    /// How far they are ahead of their weeks; none where they are not.
    fn ahead(&self) -> Option<Ahead> {
        let Shares { used, passed } = self.mean()?;
        (used > passed).then_some(Ahead { used, passed })
    }

    /// Of `accounts` at `now`: of those `named` alone where there is a list.
    fn of(
        Accounts { mut accounts }: Accounts,
        named: Option<BTreeSet<String>>,
        now: Timestamp,
    ) -> Standing {
        let mut standing = Standing {
            counted: Vec::new(),
            uncounted: Vec::new(),
        };
        if let Some(named) = named {
            accounts.retain(|name, _| named.contains(name));
            let absent = named
                .into_iter()
                .filter(|name| !accounts.contains_key(name));
            standing
                .uncounted
                .extend(absent.map(|name| (name, Uncounted::Absent)));
        }
        for (name, account) in accounts {
            match account.shares(now) {
                Ok(shares) => standing.counted.push((name, shares)),
                Err(why) => standing.uncounted.push((name, why)),
            }
        }
        standing
    }

    /// The shares over all that count, each account's budget taken for as large as another's; none where none counts.
    fn mean(&self) -> Option<Shares> {
        let count = self.counted.len() as f64;
        (count > 0.0).then(|| Shares {
            used: self
                .counted
                .iter()
                .map(|(_, shares)| shares.used)
                .sum::<f64>()
                / count,
            passed: self
                .counted
                .iter()
                .map(|(_, shares)| shares.passed)
                .sum::<f64>()
                / count,
        })
    }
}

/// The accounts, a line each.
impl Display for Standing {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        for (name, Shares { used, passed }) in &self.counted {
            let (used, passed) = (used * 100.0, passed * 100.0);
            write!(f, "\n- `{name}`: {used:.0}% used, {passed:.0}% passed")?;
        }
        for (name, why) in &self.uncounted {
            write!(f, "\n- `{name}`: not counted, {why}")?;
        }
        Ok(())
    }
}

/// Where the tasks' use is read.
pub trait Spending: Send + 'static {
    /// What each task used from the UTC day `since` on, read at `now`.
    fn since(&self, since: Date, now: Timestamp) -> Result<Document, Refusal>;
}

/// The weekly budget's duty over the accounts' `file`.
pub struct Pace<S> {
    /// The accounts' file.
    pub file: PathBuf,
    /// The file that names the accounts that count; every one counts without it.
    pub counted: Option<PathBuf>,
    /// The tasks' use.
    pub spending: S,
}

/// What the duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaceTold {
    /// When the last message went out.
    #[serde(default)]
    pub at: Option<Timestamp>,
}

impl<S: Spending> Pace<S> {
    /// The tasks that used the most in the last seven days, a line each, as a paragraph; why there is none where they
    /// do not read.
    fn tasks(&self, now: Timestamp) -> String {
        let since = (now - EARLIER).utc_day();
        let document = match self.spending.since(since, now) {
            Ok(document) => document,
            Err(error) => return format!("What the tasks used does not read: {error}"),
        };
        let mut tasks: Vec<(&String, f64)> = document
            .tasks
            .iter()
            .map(|(task, spend)| (task, spend.total.usd))
            .filter(|(_, usd)| *usd > 0.0)
            .collect();
        tasks.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        tasks.truncate(NAMED);
        if tasks.is_empty() {
            return "No task's use is known.".to_owned();
        }
        let partly = match document.pending {
            0 => String::new(),
            pending => format!(" ({pending} logs are still to be read)"),
        };
        let mut text = format!(
            "The tasks that used the most since {since}, at list prices{partly}:"
        );
        for (task, usd) in tasks {
            text += &format!("\n- {task}: ${usd:.0}");
        }
        text
    }
}

impl<S: Spending> Duty for Pace<S> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "weekly-pace";
    const EVERY: Duration = AGAIN;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    type Told = PaceTold;
    type Error = PaceError;

    fn follows(&self) -> Vec<PathBuf> {
        let files = [Some(&self.file), self.counted.as_ref()];
        files.into_iter().flatten().cloned().collect()
    }

    fn pass(
        &mut self,
        told: &mut PaceTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PaceError> {
        let standing = Standing::read(&self.file, self.counted.as_deref(), now)?;
        let Some(ahead) = standing.ahead() else {
            return Ok(Vec::new());
        };
        // One message a day, so a use that wavers about the pace is not told at each crossing.
        if told.at.is_some_and(|at| now < at + AGAIN) {
            return Ok(Vec::new());
        }
        told.at = Some(now);
        let text = format!(
            "**The week's budget runs out early: {ahead}.** \
             Nothing is stopped. The accounts, each counted alike:\n{standing}\n\n{}",
            self.tasks(now)
        );
        Ok(vec![Tell::notice(MANAGER, text, Wake::Now)])
    }
}
