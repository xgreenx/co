//! A visitor's bug report read by a Claude session that has no tool, no folder and no web: it answers in fixed fields,
//! and the program passes on nothing else. In the two free texts it refuses links, addresses, handles, code and long
//! copies.

use std::{
    collections::BTreeMap,
    fmt,
    path::PathBuf,
    sync::{
        Arc,
        LazyLock,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    Live,
    RunError,
    pattern,
};
use co_usage::{
    Headless,
    SignedIn as _,
    prices::{
        Most,
        Prices,
        Unpriced,
    },
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::session::{
    Answered as _,
    Bare as _,
    Bounds,
    cut,
    input,
};

/// The session's whole system prompt.
const PROMPT: &str = include_str!("report.md");
/// How long one reading may take: the daemon's other GitHub news waits for it.
const DEADLINE: Duration = Duration::from_secs(90);
/// The most tokens one reading may use.
const MOST: Most = Most {
    input: 25_000,
    output: 2_500,
};
/// The most characters of a free text.
const TEXT: usize = 200;
/// The longest word of a free text; an address, a key or a hash is longer.
const WORD: usize = 24;
/// The most digits of a number in a free text; a longer one is more often an account or an amount.
const DIGITS: usize = 4;
/// How many words in a row, cut at every mark, a free text may share with the report before it is a copy.
const COPIED: usize = 8;
/// The answer to a field the report does not name.
pub const NOT_SAID: &str = "not said";
/// The fields in the session's own words.
const EXPECTED: &str = "expected";
const HAPPENED: &str = "happened";

/// A field of a report's summary and the values it may have.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldList {
    /// Its name.
    pub name: String,
    /// Its values; "not said" is one more.
    pub values: Vec<String>,
}

/// What a report may name somebody by: a handle after its `@`, a mail address, and the last part of a link.
static NAMES: LazyLock<Regex> =
    pattern!(r"@([\w.-]+)|([\w.+-]+)@|\w\.\w+/(?:[\w.-]+/)*([\w.-]+)");

/// The part of a shortened word that is nobody's name: all of "don't", and the end of "it's" or "we'll".
static SHORTENED: LazyLock<Regex> =
    pattern!(r"(?i)\w+n['\x{2019}]t\b|\b['\x{2019}](?:s|d|m|ll|re|ve)\b");

/// A report as its page holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Told {
    /// The issue's body.
    pub body: String,
    /// Its first comment, the visitor's words; none where the issue has none.
    pub comment: Option<String>,
}

impl Told {
    /// The part the session is given.
    fn given(&self) -> Told {
        Told {
            body: cut(&self.body),
            comment: self.comment.as_deref().map(cut),
        }
    }

    fn texts(&self) -> impl Iterator<Item = &str> {
        [Some(&self.body), self.comment.as_ref()]
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// Whether `text` holds a name of the visitor's words that is no value of `lists`: a link to the site's own page ends
    /// with one that is.
    fn names(&self, text: &str, lists: &[FieldList]) -> bool {
        let full = SHORTENED.replace_all(text, " ");
        let (parts, full) = (parts_of(text), parts_of(&full));
        let listed: Vec<Vec<&str>> = lists
            .iter()
            .flat_map(|list| &list.values)
            .flat_map(|value| value.split(' '))
            .map(parts_of)
            .collect();
        self.comment
            .iter()
            .flat_map(|text| NAMES.captures_iter(text))
            .flat_map(|found| {
                found
                    .iter()
                    .skip(1)
                    .flatten()
                    .map(|name| parts_of(name.as_str()))
                    .collect::<Vec<_>>()
            })
            .filter(|name| !name.is_empty() && !listed.iter().any(|own| same(own, name)))
            .any(|name| {
                let among = if name.len() == 1 { &full } else { &parts };
                among.windows(name.len()).any(|run| same(run, &name))
            })
    }

    /// Whether `text` holds [`COPIED`] parts in a row that stand in the report.
    fn holds(&self, text: &str) -> bool {
        let parts = parts_of(text);
        self.texts().any(|text| {
            let own = parts_of(text);
            parts
                .windows(COPIED)
                .any(|run| own.windows(COPIED).any(|other| same(run, other)))
        })
    }

    /// `text` where it is plain words of the session's own: no link, address, handle, code or long number, and no copy
    /// of the report.
    fn plain(&self, text: &str, lists: &[FieldList]) -> Option<String> {
        let text = text.trim();
        let allowed =
            |c: char| c.is_ascii_alphanumeric() || " .,;'\"()%!?-\u{2019}".contains(c);
        if text.is_empty() || text.chars().count() > TEXT || !text.chars().all(allowed) {
            return None;
        }
        let flag = text
            .split(' ')
            .any(|word| word.len() > 1 && word.starts_with('-'));
        let digit = |c: char| c.is_ascii_digit();
        let plain = |word: &str| {
            let digits = word.matches(digit).count();
            let letters = word.contains(|c: char| c.is_ascii_alphabetic());
            word.len() <= WORD
                && digits <= DIGITS
                && !(digits > 0 && letters)
                && !(letters && word.contains('.'))
                && word.matches('.').count() < 2
        };
        let words: Vec<&str> = text
            .split(' ')
            .map(bare_word)
            .filter(|word| !word.is_empty())
            .collect();
        // A card or a phone number may come in groups.
        let grouped = words
            .windows(2)
            .any(|pair| pair.iter().all(|word| word.contains(digit)));
        (!flag
            && !grouped
            && words.into_iter().all(plain)
            && !self.names(text, lists)
            && !self.holds(text))
        .then(|| text.to_owned())
    }
}

/// A word without the marks around it.
fn bare_word(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// The runs of letters and digits in `text`; every other character ends one.
fn parts_of(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect()
}

/// Whether both are the same words, in capitals or not.
fn same(some: &[&str], others: &[&str]) -> bool {
    some.len() == others.len()
        && some
            .iter()
            .zip(others)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// A report's fields: each listed one with a value of its list, and two short texts in the session's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    listed: Vec<(String, String)>,
    /// What the visitor expected; none where the text was refused.
    expected: Option<String>,
    /// What happened; none where the text was refused.
    happened: Option<String>,
}

impl Summary {
    /// The fields `answer` gives, against `lists`; an answer with another field, or another value, is none.
    fn of(
        mut answer: BTreeMap<String, String>,
        lists: &[FieldList],
        told: &Told,
    ) -> Result<Summary, ReportError> {
        let mut take = |name: &str| {
            answer
                .remove(name)
                .ok_or_else(|| ReportError::Shape(name.to_owned()))
        };
        let listed = lists
            .iter()
            .map(|list| {
                let value = take(&list.name)?;
                match value == NOT_SAID || list.values.contains(&value) {
                    true => Ok((list.name.clone(), value)),
                    false => Err(ReportError::Shape(list.name.clone())),
                }
            })
            .collect::<Result<_, _>>()?;
        let (expected, happened) = (take(EXPECTED)?, take(HAPPENED)?);
        match answer.is_empty() {
            true => Ok(Summary {
                listed,
                expected: told.plain(&expected, lists),
                happened: told.plain(&happened, lists),
            }),
            false => Err(ReportError::Shape("a field nobody asked for".to_owned())),
        }
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, value) in &self.listed {
            writeln!(f, "- {name}: {value}")?;
        }
        let text = |text: &Option<String>| {
            text.clone()
                .unwrap_or_else(|| "left out, it was not plain words".to_owned())
        };
        writeln!(f, "- {EXPECTED}: {}", text(&self.expected))?;
        writeln!(f, "- {HAPPENED}: {}", text(&self.happened))
    }
}

/// Why a report was not read. It quotes nothing of the report or of the session's answer.
#[derive(Debug, Error)]
pub enum ReportError {
    /// The question or the answer's shape did not write.
    #[error("the report's question: {0}")]
    Json(#[from] serde_json::Error),
    /// The model has no price.
    #[error("the report's reader: {0}")]
    Unpriced(#[from] Unpriced),
    /// claude did not run to its end.
    #[error("the report's reader: {0}")]
    Run(#[from] RunError),
    /// claude ended without an answer in the fields.
    #[error("the report's reader gave no fields, exit code {0:?}")]
    Unanswered(Option<i32>),
    /// A field is missing, unknown, or holds a value its list does not.
    #[error("the report's reader answered in another shape: {0}")]
    Shape(String),
}

/// `--json-schema`'s text.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Schema<'l> {
    r#type: &'static str,
    properties: BTreeMap<&'l str, Property<'l>>,
    required: Vec<&'l str>,
    additional_properties: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Property<'l> {
    Listed {
        r#enum: Vec<&'l str>,
    },
    #[serde(rename_all = "camelCase")]
    Text {
        r#type: &'static str,
        max_length: usize,
    },
}

impl<'l> Schema<'l> {
    fn of(lists: &'l [FieldList]) -> Schema<'l> {
        let listed = lists.iter().map(|list| {
            let values = list.values.iter().map(String::as_str).chain([NOT_SAID]);
            (
                list.name.as_str(),
                Property::Listed {
                    r#enum: values.collect(),
                },
            )
        });
        let texts = [EXPECTED, HAPPENED].map(|name| {
            let text = Property::Text {
                r#type: "string",
                max_length: TEXT,
            };
            (name, text)
        });
        let properties: BTreeMap<_, _> = listed.chain(texts).collect();
        Schema {
            r#type: "object",
            required: properties.keys().copied().collect(),
            properties,
            additional_properties: false,
        }
    }
}

/// Reads reports.
pub struct ReportReader {
    /// What runs `claude`.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The program to run, `Home::claude`.
    pub program: PathBuf,
    /// The caller's environment, of which the session keeps its PATH, its home and its user.
    pub env: Env,
    /// The folder it runs in, which it has no tool to read.
    pub folder: PathBuf,
    /// What a model's tokens cost.
    pub prices: Live<Prices>,
}

impl ReportReader {
    /// The fields of `told`, each listed one from `lists`, by `model`, its id in a model call.
    pub fn read(
        &self,
        told: &Told,
        lists: &[FieldList],
        model: &str,
    ) -> Result<Summary, ReportError> {
        let command = Command::new(self.argv(lists, model)?, DEADLINE)
            .env(self.env.bare().signed_in())
            .cwd(&self.folder)
            .input(input(&told.given())?);
        let answer = self.runner.run(&command)?.answer("read a report");
        Summary::of(answer.map_err(ReportError::Unanswered)?, lists, told)
    }

    fn argv(&self, lists: &[FieldList], model: &str) -> Result<Vec<String>, ReportError> {
        let schema = serde_json::to_string(&Schema::of(lists))?;
        let dollars = self
            .prices
            .now()
            .most(model, MOST)?
            .map(|usd| usd.to_string());
        let bounds = Bounds {
            schema: &schema,
            dollars: dollars.as_deref(),
            looks: None,
            blocks: false,
        };
        let session = Headless {
            program: &self.program,
            model,
            prompt: PROMPT.into(),
            tools: "",
        };
        Ok(session.argv(&[&["--effort", "low"], &bounds.flags()[..]].concat()))
    }
}
