//! `co recall`: the record a bare id names, whole, then the records that answer a re-ask best: the owner's own words
//! first, and one record without them. Then where the company's own texts come nearest.

use co_core::{
    DecisionId,
    OneLine as _,
    Refusal,
    company::OWNER,
    pattern,
};
use co_store::task::Tasks;
use regex::Regex;
use std::{
    cmp::Ordering,
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt,
    str::FromStr,
    sync::LazyLock,
};
use thiserror::Error;

use super::{
    Decision,
    Ledger,
    WORDS_DECIDE,
    asker::{
        Asker,
        Nearness,
        Standing,
        State,
    },
};

mod unit;
mod weigh;

pub use unit::{
    Numbered,
    Relay,
    Tier,
    Unit,
};
use weigh::{
    Answer,
    Asked,
    Looked,
    Matched,
    Shelf,
};

/// Of every five records this many carry the owner's words; the fifth is the best of the others.
const SAID: usize = 4;

/// How many characters of a found record print. Fifteen answers of a trial stood whole within 700 of their record.
const TEXT: usize = 750;

/// How many places in the company's own texts print.
const GUIDES: usize = 3;

/// How many characters of each of those print: a rule there runs long, and its exception stands at its end.
const GUIDE: usize = 900;

/// How many characters a printed line holds.
const WIDTH: usize = 400;

/// The day of words of the owner's: their name, and the date within a few words of it.
static OWNER_DATE: LazyLock<Regex> = pattern!(&format!(
    r#"{}\b[^"\n]{{0,80}}?\b(20\d\d-\d\d-\d\d)"#,
    regex::escape(&OWNER)
));

/// What stands before each further line of a record.
const INDENT: &str = "    ";

/// A record as `co recall` prints it.
#[derive(Clone, Debug, PartialEq)]
struct Hit {
    head: String,
    /// How the decision stands, which ends its head however much of that is cut.
    stands: String,
    held: Matched,
    lines: Vec<String>,
    /// How many characters of it print; all of a record a bare id names.
    room: usize,
    /// Whether it is a decision that holds.
    holds: bool,
}

/// The records of one search as they print, and how much a record could hold: every term and every word.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hits {
    hits: Vec<Hit>,
    /// The decisions that are over and left out, though they answer the search as well as the last that prints.
    over: Vec<DecisionId>,
    /// The places in the company's own texts that come nearest.
    guides: Vec<Hit>,
    of: Matched,
    /// Whether one that prints answers with the owner's words: it holds a term as a phrase, or half of the words.
    answered: bool,
}

/// How much of the search a printed record holds, which ends its head line: `[exact phrase]` for a one-term search,
/// `[2 of 5 words]` when it holds only words, `[1 of 2 terms, 3 of 6 words]` for several terms. A record holding
/// only some words is weak evidence that the owner ruled on the question. A record a bare id names holds no score and
/// gets none: it is the id's own.
struct Strength {
    held: Matched,
    of: Matched,
}

/// A re-ask's terms, each matched as a phrase and by its words, in any case; and the records its bare ids name.
#[derive(Clone, Debug)]
pub struct Recall {
    asked: Asked,
    /// The records the terms that are bare ids name, in the terms' order.
    named: Vec<Named>,
}

/// A term that is a bare id: a ledger decision's, `P-0001`, or a `docs/decisions.md` entry's, `D-001`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Named {
    /// A ledger decision.
    Decision(DecisionId),
    /// A `docs/decisions.md` entry, by the id its heading starts with.
    Entry(String),
}

/// A term that is no decision's id nor an entry's.
#[derive(Debug, Error)]
#[error("{0:?} is no P-… or D-… id")]
struct NotNamed(String);

/// A record a search found, and its place among the others.
struct Found<'r> {
    record: Record<'r>,
    answer: Answer,
    /// Whether it is a decision that is over.
    over: bool,
    near: Nearness,
}

/// What a search finds.
enum Record<'r> {
    /// A current decision, and how it stands to the asker.
    Decision(&'r Decision, Standing),
    /// Any other record, and the owner's quotes in it, folded.
    Unit(&'r Unit, Vec<String>),
}

impl Hits {
    /// Whether no record matched.
    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }

    /// Whether neither a record nor a place in the company's own texts matched.
    pub fn found_nothing(&self) -> bool {
        self.hits.is_empty() && self.guides.is_empty()
    }

    /// Whether it asks in words and no record of the owner's answers it: each holds less than half of them.
    pub fn unanswered(&self) -> bool {
        self.asks() && !self.answered
    }

    /// Whether the search asks in words, and not for the records of ids alone.
    pub fn asks(&self) -> bool {
        self.of.words > 0
    }
}

impl fmt::Display for Hits {
    /// Each record's head line, ending in its strength, and its text, or that none matches; above them, once, that the
    /// owner's words decide, when one is a decision that holds. Then the ids of the decisions that are over and left
    /// out, the nearest places in the company's own texts, and how to read what was cut.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.hits.is_empty() {
            writeln!(f, "none: no record of {OWNER}'s words matches")?;
        }
        if self.hits.iter().any(|hit| hit.holds) {
            writeln!(f, "{}", *WORDS_DECIDE)?;
        }
        let mut cut = false;
        for hit in &self.hits {
            cut |= hit.print(self.of, f)?;
        }
        if !self.over.is_empty() {
            let over: Vec<String> = self.over.iter().map(DecisionId::to_string).collect();
            writeln!(f, "over, and matching as well: {}", over.join(", "))?;
        }
        if !self.guides.is_empty() {
            writeln!(f, "nearest in the company's own texts:")?;
        }
        for guide in &self.guides {
            cut |= guide.print(self.of, f)?;
        }
        if cut {
            writeln!(
                f,
                "…: cut there; the whole is `co recall <id>` for a decision, the file from that line on for any other"
            )?;
        }
        Ok(())
    }
}

impl Hit {
    /// Writes as much of the record as it has room for, in lines of [`WIDTH`], and says whether it cut some.
    fn print(&self, of: Matched, f: &mut fmt::Formatter<'_>) -> Result<bool, fmt::Error> {
        let mut left = self.room;
        let strength = Strength {
            held: self.held,
            of,
        };
        let (head, mut mark) = begun(&self.head, &mut left);
        wrapped(&format!("{head}{mark}{}{strength}", self.stands), "", f)?;
        for line in &self.lines {
            if !mark.is_empty() {
                break;
            }
            let shown;
            (shown, mark) = begun(line, &mut left);
            wrapped(&format!("{shown}{mark}"), INDENT, f)?;
        }
        Ok(!mark.is_empty())
    }
}

/// The first `left` characters of `text`, and when it has more the mark of a cut, with the dates of the owner's words
/// behind it, which may change what stands before it; `left` is then what is left of them.
fn begun<'t>(text: &'t str, left: &mut usize) -> (&'t str, String) {
    let Some((end, _)) = text.char_indices().nth(*left) else {
        *left -= text.chars().count();
        return (text, String::new());
    };
    *left = 0;
    let dates = OWNER_DATE
        .captures_iter(text)
        .filter_map(|dated| dated.get(1));
    let behind: BTreeSet<&str> = dates
        .filter(|date| date.end() > end)
        .map(|date| date.as_str())
        .collect();
    let mark = match behind.is_empty() {
        true => "…".to_owned(),
        false => format!("…, then {OWNER} {}", Vec::from_iter(behind).join(", ")),
    };
    (&text[..end], mark)
}

/// Writes `text` after `indent` in lines of up to [`WIDTH`] characters, broken between words, each further one after
/// [`INDENT`]: a reader who cuts long lines loses nothing.
fn wrapped(text: &str, indent: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut line = indent.to_owned();
    let mut length = line.chars().count();
    for word in text.split_inclusive(' ') {
        let more = word.chars().count();
        if length + more > WIDTH && line.trim() != "" {
            writeln!(f, "{}", line.trim_end())?;
            line = INDENT.to_owned();
            length = INDENT.len();
        }
        line.push_str(word);
        length += more;
    }
    writeln!(f, "{}", line.trim_end())
}

impl fmt::Display for Strength {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Strength { held, of } = self;
        match (of.phrases, held.phrases) {
            _ if *held == Matched::default() => Ok(()),
            (1, 1) => write!(f, " [exact phrase]"),
            (1, _) => write!(f, " [{} of {} words]", held.words, of.words),
            _ if of.words == 0 => {
                write!(f, " [{} of {} terms]", held.phrases, of.phrases)
            }
            _ => write!(
                f,
                " [{} of {} terms, {} of {} words]",
                held.phrases, of.phrases, held.words, of.words
            ),
        }
    }
}

impl FromStr for Named {
    type Err = NotNamed;

    fn from_str(term: &str) -> Result<Named, NotNamed> {
        if let Ok(id) = term.parse() {
            return Ok(Named::Decision(id));
        }
        let digits = term.strip_prefix("D-").unwrap_or_default();
        match !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            true => Ok(Named::Entry(term.to_owned())),
            false => Err(NotNamed(term.to_owned())),
        }
    }
}

impl Named {
    /// The record this id names, whole, for `asker`; none when no record has the id.
    fn hit(
        &self,
        ledger: &Ledger,
        units: &[Unit],
        asker: &Asker<'_, impl Tasks + ?Sized>,
    ) -> Option<Hit> {
        match self {
            Named::Decision(id) => ledger.whole(*id, asker),
            Named::Entry(id) => units
                .iter()
                .find(|unit| unit.entry() == Some(id.as_str()))
                .map(|entry| entry.whole(id, units)),
        }
    }

    /// Whether `record` is the one this id names, or the current decision that replaced it, which prints with it.
    fn names(&self, record: &Record<'_>, ledger: &Ledger) -> bool {
        match (self, record) {
            (Named::Decision(id), Record::Decision(decision, _)) => {
                decision.id == *id
                    || ledger
                        .replacing(*id)
                        .iter()
                        .any(|newer| newer.id == decision.id)
            }
            (Named::Entry(id), Record::Unit(unit, _)) => {
                unit.entry() == Some(id.as_str())
            }
            _ => false,
        }
    }
}

impl Ledger {
    /// A line for each decision that `id` replaced.
    fn superseded(&self, id: DecisionId) -> impl Iterator<Item = String> {
        let older = self.replaced(id).iter();
        older.map(|older| format!("supersedes {}", older.line()))
    }

    /// Decision `id` as its bare id prints it for `asker`: its line and how it stands; all of the owner's words when they
    /// run past their first line; the decisions it superseded; then those that superseded it, nearest first, down to the
    /// current one. None when the ledger records no decision `id`.
    fn whole(
        &self,
        id: DecisionId,
        asker: &Asker<'_, impl Tasks + ?Sized>,
    ) -> Option<Hit> {
        let decision = self.recorded(id)?;
        let standing = asker.standing(self, decision);
        let mut lines = Vec::new();
        let said = decision
            .words
            .lines()
            .filter(|line| !line.trim().is_empty());
        if said.count() > 1 {
            lines.push(format!("words: \"{}\"", decision.words.one_line()));
        }
        lines.extend(self.superseded(id));
        lines.extend(
            self.replacing(id)
                .iter()
                .map(|newer| format!("superseded by {}", newer.line())),
        );
        Some(Hit {
            head: standing.line(decision),
            stands: String::new(),
            held: Matched::default(),
            lines,
            room: usize::MAX,
            holds: standing.state == State::Holds,
        })
    }
}

impl Unit {
    /// This `docs/decisions.md` entry as its bare id `id` prints it: every line, then the head of each other entry
    /// that names `id`, as one that amends or supersedes it does.
    fn whole(&self, id: &str, units: &[Unit]) -> Hit {
        #[expect(clippy::expect_used, reason = "an escaped id always makes a pattern")]
        let named = Regex::new(&format!(r"\b{}\b", regex::escape(id)))
            .expect("an escaped id is a valid regex");
        let citing = units
            .iter()
            .filter(|unit| {
                unit.entry().is_some_and(|other| other != id)
                    && named.is_match(&unit.text())
            })
            .map(|unit| format!("named by {}", unit.head()));
        Hit {
            head: self.head(),
            stands: String::new(),
            held: Matched::default(),
            lines: self
                .lines
                .iter()
                .map(|(n, line)| format!(":{n} {}", line.trim()))
                .chain(citing)
                .collect(),
            room: usize::MAX,
            holds: false,
        }
    }
}

impl<'r> Found<'r> {
    /// `unit`, which holds `quotes`.
    fn of(unit: &'r Unit, quotes: Vec<String>, answer: Answer) -> Found<'r> {
        Found {
            record: Record::Unit(unit, quotes),
            answer,
            over: false,
            near: Nearness::Elsewhere,
        }
    }

    /// Better first: what is not over, then what answers the search better, then the more local decision.
    fn better(&self, other: &Found<'_>) -> Ordering {
        self.over
            .cmp(&other.over)
            .then_with(|| other.answer.total_cmp(&self.answer))
            .then_with(|| self.near.cmp(&other.near))
    }

    /// `room` characters of the record as it prints: a decision with those it superseded under it, any other with its
    /// lines.
    fn hit(&self, ledger: &Ledger, room: usize) -> Hit {
        let (head, stands, lines, holds) = match &self.record {
            Record::Decision(decision, standing) => (
                decision.line(),
                standing.told(),
                ledger.superseded(decision.id).collect(),
                standing.state == State::Holds,
            ),
            Record::Unit(unit, quotes) => {
                let above = unit.dated_above().filter(|_| !quotes.is_empty());
                let dated = above.map(|day| format!(", {OWNER} {day}"));
                (
                    unit.head(),
                    dated.unwrap_or_default(),
                    vec![unit.numbered()],
                    false,
                )
            }
        };
        Hit {
            head,
            stands,
            held: self.answer.matched,
            lines,
            room,
            holds,
        }
    }
}

impl Decision {
    /// What a search reads of it: what it and those it superseded in `ledger` settle, were asked and say.
    fn sought(&self, ledger: &Ledger) -> String {
        let chain = [self].into_iter().chain(ledger.replaced(self.id));
        let said = chain.map(|one| {
            let asked = one.asked.as_deref().unwrap_or_default();
            format!("{}\n{asked}\n{}", one.settles, one.words)
        });
        said.collect::<Vec<_>>().join("\n")
    }
}

impl Recall {
    /// The search for `terms`, in any case: each as a phrase, and each word of every term, less its ending and the stop
    /// words; a term that is a bare P-… or D-… id names its record, and matches as a phrase alone. Blank terms count
    /// for nothing; a search with no term is refused.
    pub fn new<'t>(terms: impl IntoIterator<Item = &'t str>) -> Result<Recall, Refusal> {
        let terms: Vec<&str> = terms
            .into_iter()
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .collect();
        if terms.is_empty() {
            return Err(Refusal::new("recall needs a term"));
        }
        let named: Vec<Named> =
            terms.iter().filter_map(|term| term.parse().ok()).collect();
        Ok(Recall {
            asked: Asked::of(&terms, |term| term.parse::<Named>().is_err()),
            named,
        })
    }

    /// How well each of `texts` answers the search, weighed among themselves.
    fn answers(&self, texts: impl Iterator<Item = String>) -> Vec<Answer> {
        let looked: Vec<Looked> = texts.map(|text| self.asked.look(&text)).collect();
        let shelf = Shelf::of(&self.asked, &looked);
        looked.iter().map(|looked| shelf.answer(looked)).collect()
    }

    /// Those of `units`, each with the quotes it holds, that answer the search, weighed among themselves, best first.
    fn best<'r>(
        &self,
        units: Vec<(&'r Unit, Vec<String>)>,
    ) -> impl Iterator<Item = Found<'r>> {
        let answers = self.answers(units.iter().map(|(unit, _)| unit.text()));
        let mut found: Vec<Found<'r>> = units
            .into_iter()
            .zip(answers)
            .filter(|(_, answer)| answer.matches())
            .map(|((unit, quotes), answer)| Found::of(unit, quotes, answer))
            .collect();
        found.sort_by(Found::better);
        found.into_iter()
    }

    /// The best `limit` records: those the bare ids name, each whole, then of every five the best four that carry the
    /// owner's words and the best one without them. Each kind is weighed for itself, by its terms as phrases and then by
    /// its words; what is over comes last. `units` come in the order ties keep. A record of a task whose quotes the
    /// ledger all records prints as their current decisions, each at the best place of a record that holds its words;
    /// any other quote prints once, and a message or thread only for the owner's words in it. The company's own texts are
    /// a kind apart, of which the best [`GUIDES`] print after these.
    pub fn search(
        &self,
        ledger: &Ledger,
        units: &[Unit],
        asker: &Asker<'_, impl Tasks + ?Sized>,
        limit: usize,
    ) -> Hits {
        let mut hits: Vec<Hit> = Vec::new();
        for hit in self
            .named
            .iter()
            .filter_map(|named| named.hit(ledger, units, asker))
        {
            if !hits.contains(&hit) {
                hits.push(hit);
            }
        }
        hits.truncate(limit);
        let named = |record: &Record<'_>| {
            self.named.iter().any(|named| named.names(record, ledger))
        };

        let decisions: Vec<&Decision> = ledger.current().collect();
        let quoted = units.iter().map(|unit| (unit, unit.quotes()));
        let (guides, quoted): (Vec<_>, Vec<_>) =
            quoted.partition(|(unit, _)| unit.tier == Tier::Guides);
        let (said, rest): (Vec<_>, Vec<_>) = quoted
            .into_iter()
            .partition(|(unit, quotes)| unit.tier == Tier::Ledger || !quotes.is_empty());
        let rest = rest
            .into_iter()
            .filter(|(unit, _)| unit.tier != Tier::Relays)
            .collect();
        let texts = decisions.iter().map(|decision| decision.sought(ledger));
        let mut own = self.answers(texts.chain(said.iter().map(|(unit, _)| unit.text())));
        let of_said = own.split_off(decisions.len());

        let recorded = ledger.quotes();
        let mut copies: HashMap<DecisionId, Answer> = HashMap::new();
        let mut found: Vec<Found<'_>> = Vec::new();
        for ((unit, quotes), answer) in said
            .into_iter()
            .zip(of_said)
            .filter(|(_, answer)| answer.matches())
        {
            let ids: Vec<Option<DecisionId>> = quotes
                .iter()
                .map(|quote| recorded.get(quote).copied())
                .collect();
            if unit.tier == Tier::Ledger || ids.contains(&None) {
                found.push(Found::of(unit, quotes, answer));
                continue;
            }
            for id in ids.into_iter().flatten() {
                let best = copies.entry(id).or_insert(answer);
                if answer.total_cmp(best).is_gt() {
                    *best = answer;
                }
            }
        }
        let decided = decisions
            .into_iter()
            .zip(own)
            .filter_map(|(decision, own)| {
                let copy = copies
                    .get(&decision.id)
                    .filter(|copy| copy.total_cmp(&own).is_gt());
                let answer = *copy.unwrap_or(&own);
                answer.matches().then(|| {
                    let standing = asker.standing(ledger, decision);
                    Found {
                        answer,
                        over: standing.state.over().is_some(),
                        near: standing.near,
                        record: Record::Decision(decision, standing),
                    }
                })
            });
        found.splice(0..0, decided.collect::<Vec<_>>());
        found.sort_by(Found::better);

        let mut printed: BTreeSet<String> = BTreeSet::new();
        let mut found = found
            .into_iter()
            .filter(|found| !named(&found.record))
            .filter(move |found| {
                let Record::Unit(unit, quotes) = &found.record else {
                    return true;
                };
                let new = quotes
                    .iter()
                    .filter(|quote| printed.insert((*quote).clone()))
                    .count();
                unit.tier == Tier::Ledger || new > 0
            });
        let mut others = self.best(rest);
        let mut last = None;
        let of = self.asked.whole();
        let mut answered = false;
        for place in 0..limit - hits.len() {
            let next = match place % (SAID + 1) < SAID {
                true => found
                    .next()
                    .map(|said| (said, true))
                    .or_else(|| Some((others.next()?, false))),
                false => others
                    .next()
                    .map(|other| (other, false))
                    .or_else(|| Some((found.next()?, true))),
            };
            let Some((one, said)) = next else { break };
            hits.push(one.hit(ledger, TEXT));
            if said {
                let held = one.answer.matched;
                answered |= held.phrases > 0 || held.words * 2 >= of.words;
                last = Some(one.answer);
            }
        }
        let over = found
            .filter(|found| last.is_none_or(|last| found.answer.total_cmp(&last).is_ge()))
            .filter_map(|found| match found.record {
                Record::Decision(decision, _) if found.over => Some(decision.id),
                _ => None,
            });
        Hits {
            over: over.take(limit).collect(),
            guides: self
                .best(guides)
                .take(GUIDES)
                .map(|one| one.hit(ledger, GUIDE))
                .collect(),
            hits,
            of,
            answered,
        }
    }
}
