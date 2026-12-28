//! What was said in the company in a day, read once by a Claude session without a tool, which lists what a program
//! could do by itself. A turn that the settings leave out never reaches it, nor does one beside a word for a secret; a
//! key's shape in the text stops the day before any session starts.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::PathBuf,
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
};
use co_store::settings::Settings;
use co_usage::{
    Headless,
    HeadlessEnd,
    SignedIn as _,
    prices::{
        Most,
        Prices,
        Unpriced,
    },
};
use jiff::Timestamp;
use regex::Regex;
use serde::de::IgnoredAny;

use crate::{
    keys::Key,
    session::Bare as _,
};

/// What the session is asked, after the day's text.
const TASK: &str = include_str!("day.md");
/// The session's whole system prompt.
const PROMPT: &str =
    "You read the text you are given and answer the task that stands after it.";
/// How long the session may take.
const DEADLINE: Duration = Duration::from_secs(30 * 60);
/// How many characters are counted for the tokens of [`TOKENS`].
const CHARACTERS: f64 = 1_000_000.0;
/// The tokens of so much text, and of the answer to it.
const TOKENS: Most = Most {
    input: 300_000,
    output: 100_000,
};
/// How much more than the text's price a session may cost.
const ABOVE: f64 = 1.5;
/// How a text begins that the app writes for itself.
const APP: [&str; 5] = [
    "<side-sessions-event>",
    "<command-name>",
    "<local-command",
    "<ci-monitor-event>",
    "<task-notification>",
];

/// Who said something, and to whom.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Voice {
    /// The owner, in the chat with the manager.
    Owner,
    /// The manager, in that chat.
    Manager,
    /// The owner, from the page.
    Page,
    /// One member to others, in a message.
    Member {
        /// Its sender.
        from: String,
        /// Those it reached.
        to: Vec<String>,
    },
}

impl fmt::Display for Voice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Voice::Owner => f.write_str("owner"),
            Voice::Manager => f.write_str("manager"),
            Voice::Page => f.write_str("owner on the page"),
            Voice::Member { from, to } => write!(f, "{from} to {}", to.join(", ")),
        }
    }
}

/// Those who talk with each other: a text stands beside the one before it in its own talk too.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Talk<'v> {
    Chat,
    Page,
    Members(BTreeSet<&'v str>),
}

impl Voice {
    fn talk(&self) -> Talk<'_> {
        match self {
            Voice::Owner | Voice::Manager => Talk::Chat,
            Voice::Page => Talk::Page,
            Voice::Member { from, to } => {
                Talk::Members(to.iter().chain([from]).map(String::as_str).collect())
            }
        }
    }
}

/// Something said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// When.
    pub at: Timestamp,
    /// By whom.
    pub by: Voice,
    /// Its words.
    pub text: String,
}

/// A row of the day. One the settings leave out has no text left, but keeps what stands beside its secret out.
struct Kept {
    row: Row,
    left_out: bool,
    announces: bool,
}

/// A day's rows, those left out that the settings name.
pub struct Day(Vec<Kept>);

/// The text of a day as the session gets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayText {
    /// The rows, the oldest first.
    pub text: String,
    /// How many rows the day has, those included that are left out beside a word for a secret.
    pub rows: usize,
    /// How many of them are.
    pub beside_secrets: usize,
    /// From when on it goes, where older rows were left out for their price.
    pub since: Option<Timestamp>,
}

impl Day {
    /// The day of `rows`, without each that a pattern of `left_out` finds.
    pub fn of(rows: impl IntoIterator<Item = Row>, left_out: &[Regex]) -> Day {
        let mut kept: Vec<Kept> = rows
            .into_iter()
            .filter_map(|row| {
                let text = row.text.trim();
                if text.is_empty() || APP.iter().any(|own| text.starts_with(own)) {
                    return None;
                }
                let announces = Key::announced(text);
                let left_out = left_out.iter().any(|pattern| pattern.is_match(text));
                let text = if left_out {
                    String::new()
                } else {
                    text.to_owned()
                };
                (announces || !left_out).then_some(Kept {
                    row: Row { text, ..row },
                    left_out,
                    announces,
                })
            })
            .collect();
        kept.sort_by_key(|kept| kept.row.at);
        Day(kept)
    }

    /// Whether nothing was said.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The rows that announce a secret, and those right beside each, in the day and in its own talk.
    fn beside_secrets(&self) -> BTreeSet<usize> {
        let mut talks: BTreeMap<Talk<'_>, Vec<usize>> = BTreeMap::new();
        for (at, kept) in self.0.iter().enumerate() {
            talks.entry(kept.row.by.talk()).or_default().push(at);
        }
        let day = (0..self.0.len()).collect();
        let mut beside = BTreeSet::new();
        for order in talks.into_values().chain([day]) {
            for (place, _) in order
                .iter()
                .enumerate()
                .filter(|(_, at)| self.0[**at].announces)
            {
                let near = place.saturating_sub(1)..(place + 2).min(order.len());
                beside.extend(&order[near]);
            }
        }
        beside
    }

    /// Its text within `dollars` at `price`: the oldest rows go where all of it would cost more.
    pub fn text(&self, price: CharacterPrice, dollars: f64) -> DayText {
        let beside = self.beside_secrets();
        let told: Vec<&Row> = self
            .0
            .iter()
            .enumerate()
            .filter(|(at, kept)| !kept.left_out && !beside.contains(at))
            .map(|(_, kept)| &kept.row)
            .collect();
        let blocks: Vec<String> = told
            .iter()
            .map(|row| format!("[{:.0}] {}:\n{}\n\n", row.at, row.by, row.text))
            .collect();
        let mut costs: f64 = blocks.iter().map(|block| price.of(block)).sum();
        let mut first = 0;
        while costs > dollars && first < blocks.len() {
            costs -= price.of(&blocks[first]);
            first += 1;
        }
        DayText {
            text: blocks[first..].concat(),
            rows: self.0.len(),
            beside_secrets: beside.iter().filter(|at| !self.0[**at].left_out).count(),
            since: (first > 0)
                .then(|| told.get(first).map(|row| row.at))
                .flatten(),
        }
    }
}

/// What a character of a day's text costs with the answer to it, in dollars at list price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterPrice(f64);

impl CharacterPrice {
    /// That of a character that `model` reads.
    pub fn by(prices: &Prices, model: &str) -> Result<CharacterPrice, Unpriced> {
        let dollars = prices.most(model, TOKENS)?;
        Ok(CharacterPrice(dollars.unwrap_or_default() / CHARACTERS))
    }

    /// Whole characters, as a price for each is a guess anyway.
    fn of(self, text: &str) -> f64 {
        f64::from(u32::try_from(text.chars().count()).unwrap_or(u32::MAX)) * self.0
    }
}

/// Reads days.
pub struct DayReader {
    /// What runs `claude`.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The program to run, `Home::claude`.
    pub program: PathBuf,
    /// The caller's environment, of which the session keeps its PATH, its home and its user.
    pub env: Env,
    /// The folder it runs in, which it has no tool to read.
    pub folder: PathBuf,
    /// The shapes of the keys that stop a day.
    pub settings: Settings,
}

/// What came of a day.
#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    /// The session's answer.
    Listed {
        /// Its words.
        ideas: String,
        /// What it cost, in dollars at list price.
        dollars: f64,
        /// How long it took.
        took: Duration,
    },
    /// The text holds a key, so no session started.
    Key(Key),
    /// The session gave no answer: its exit code, where it had one.
    Unanswered(Option<i32>),
}

impl DayReader {
    /// What `model` says of `day`, for `dollars` at the most and half as much again for its answer.
    pub fn read(
        &self,
        day: &DayText,
        model: &str,
        dollars: f64,
    ) -> Result<Read, RunError> {
        if let Some(key) = Key::find(&day.text, &self.settings.now().config.approvals) {
            return Ok(Read::Key(key));
        }
        let session = Headless {
            program: &self.program,
            model,
            prompt: PROMPT,
            tools: "",
        };
        let most = (dollars * ABOVE).to_string();
        let argv = session.argv(&[
            "--effort",
            "high",
            "--max-budget-usd",
            &most,
            "--output-format",
            "json",
        ]);
        let command = Command::new(argv, DEADLINE)
            .env(self.env.bare().signed_in())
            .cwd(&self.folder)
            .input(format!("{}\n---\n\n{TASK}", day.text));
        let began = Instant::now();
        let done = self.runner.run(&command)?;
        let took = began.elapsed();
        let ending: Option<HeadlessEnd<IgnoredAny>> =
            serde_json::from_slice(&done.stdout).ok();
        Ok(match ending.filter(|ending| !ending.is_error) {
            Some(ending) => Read::Listed {
                dollars: ending.spent().usd,
                ideas: ending.result.unwrap_or_default().trim().to_owned(),
                took,
            },
            None => Read::Unanswered(done.code),
        })
    }
}
