//! The points of a decision: each feature its words ask for, numbered in the order it was first named, with the part of
//! the owner's words that it answers.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    ops::Range,
    str::FromStr,
};

use co_core::{
    PointId,
    Refusal,
};
use co_store::{
    spec::FeatureName,
    task::Tasks,
};
use thiserror::Error;

use crate::decisions::{
    Decision,
    Hold,
    Ledger,
    Moment,
    Wanted,
};

/// A feature a decision asks for, with its number and the part of the owner's words it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point<'d> {
    /// Its id.
    pub id: PointId,
    /// The feature, with its task.
    pub feature: &'d FeatureName,
    /// The part of the owner's words it answers, as he said them; none where whoever named it gave none.
    pub words: Option<&'d str>,
    /// All the owner's words of its decision.
    pub whole: &'d str,
    /// How many features its decision asks for.
    pub among: usize,
}

impl fmt::Display for Point<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.id, self.feature)?;
        match self.words {
            Some(words) => write!(f, ": \"{words}\""),
            None => f.write_str(": no words of the owner named"),
        }
    }
}

/// The part of the owner's words a feature answers, as a command takes it: `<feature>=<words>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The feature, `Talk` of the decision's task or `T-0002/Files`.
    pub feature: FeatureName,
    /// The owner's words, as he said them; blanks between them may differ.
    pub words: String,
}

/// A part that is no feature and words.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "`{0}` is no part: write `<feature>=<the owner's words it answers>`, such as `Talk=say it once`"
)]
pub struct PartError(String);

impl FromStr for Part {
    type Err = PartError;

    fn from_str(text: &str) -> Result<Part, PartError> {
        let wrong = || PartError(text.to_owned());
        let (feature, words) = text.split_once('=').ok_or_else(wrong)?;
        let (feature, words) = (feature.trim(), words.trim());
        if feature.is_empty() || words.is_empty() {
            return Err(wrong());
        }
        Ok(Part {
            feature: FeatureName::from(feature),
            words: words.to_owned(),
        })
    }
}

/// The parts `given` of the owner's words `said`, each under the feature of `wanted` it names and as it stands in `said`.
/// A feature without its task names the one of `wanted` of that name. Refused where a part names a feature `wanted` does
/// not ask for, or words that `said` does not hold.
pub(crate) fn parted(
    said: &str,
    wanted: Option<&Wanted>,
    given: &[Part],
) -> Result<BTreeMap<FeatureName, String>, Refusal> {
    let features = match wanted {
        Some(Wanted::Features(features)) => features.as_slice(),
        Some(Wanted::Nothing | Wanted::Unsaid) | None => &[],
    };
    let mut parts = BTreeMap::new();
    for Part { feature, words } in given {
        let mut named = features.iter().filter(|wanted| match &feature.task {
            Some(_) => *wanted == feature,
            None => wanted.name == feature.name,
        });
        let (Some(named), None) = (named.next(), named.next()) else {
            return Err(Refusal::new(format!(
                "`{feature}` is no one feature that it asks for: name it as its features are named, `T-…/{}`",
                feature.name
            )));
        };
        let Some(at) = found(said, words) else {
            return Err(Refusal::new(format!(
                "\"{words}\" for `{feature}` is not in the owner's words: copy them as he said them"
            )));
        };
        parts.insert(named.clone(), said[at].to_owned());
    }
    Ok(parts)
}

/// Where `part` stands in `words`, where each run of blanks in either matches any run in the other.
pub(crate) fn found(words: &str, part: &str) -> Option<Range<usize>> {
    let wanted: Vec<&str> = part.split_whitespace().collect();
    let first = *wanted.first()?;
    let mut starts = words.match_indices(first).map(|(start, _)| start);
    starts.find_map(|start| {
        let mut end = start;
        for (at, piece) in wanted.iter().enumerate() {
            let rest = &words[end..];
            let trimmed = match at {
                0 => rest,
                _ => rest.trim_start(),
            };
            if at > 0 && trimmed.len() == rest.len() {
                return None;
            }
            end += rest.len() - trimmed.len();
            trimmed.starts_with(piece).then_some(())?;
            end += piece.len();
        }
        Some(start..end)
    })
}

/// How many words a piece of a sentence between two parts holds at least to be told: fewer are what joins them.
const FEW: usize = 4;

/// How many words a piece of a sentence before its first part or after its last holds at least to be told: one is a word
/// such as "please".
const EDGE: usize = 2;

/// Which pieces of a sentence that its parts leave are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Least {
    /// Those of [`EDGE`] words or more, or [`FEW`] between two parts.
    Words,
    /// Each.
    Any,
}

impl Least {
    fn edge(self) -> usize {
        match self {
            Least::Words => EDGE,
            Least::Any => 1,
        }
    }

    fn between(self) -> usize {
        match self {
            Least::Words => FEW,
            Least::Any => 1,
        }
    }
}

/// What of `words` none of `parts` takes up, trimmed: each sentence that no part touches, and of one that a part touches
/// each piece the parts leave of [`EDGE`] words or more, or [`FEW`] between two parts. A sentence ends at `.`, `!` or `?` before a blank, or at a line's
/// end. A piece of no letter or digit is left out.
pub(crate) fn untaken<'w, 'p>(
    words: &'w str,
    parts: impl IntoIterator<Item = &'p str>,
) -> Vec<&'w str> {
    left(words, parts, Least::Words)
}

/// The same, with the pieces of a sentence that `least` tells.
pub(crate) fn left<'w, 'p>(
    words: &'w str,
    parts: impl IntoIterator<Item = &'p str>,
    least: Least,
) -> Vec<&'w str> {
    let mut taken: Vec<Range<usize>> = parts
        .into_iter()
        .filter_map(|part| found(words, part))
        .collect();
    taken.sort_by_key(|part| part.start);
    let mut pieces = Vec::new();
    for sentence in sentences(words) {
        let touching: Vec<&Range<usize>> = taken
            .iter()
            .filter(|part| part.start < sentence.end && sentence.start < part.end)
            .collect();
        // Each piece the parts leave, with how many words it needs to be told.
        let mut from = sentence.start;
        let mut left = Vec::new();
        for (at, part) in touching.iter().enumerate() {
            let few = match at {
                0 => least.edge(),
                _ => least.between(),
            };
            left.push((from..part.start.max(from), few));
            from = from.max(part.end);
        }
        let few = match touching.is_empty() {
            true => 1,
            false => least.edge(),
        };
        left.push((from..sentence.end.max(from), few));
        let told = left.into_iter().filter_map(|(piece, few)| {
            let piece = words[piece].trim_matches(|letter: char| {
                letter.is_whitespace() || ",;:-".contains(letter)
            });
            let told = piece.chars().any(char::is_alphanumeric)
                && piece.split_whitespace().count() >= few;
            // The number of a list says nothing beside the sentence that a part takes.
            let is_number = !touching.is_empty()
                && piece.strip_suffix('.').is_some_and(is_list_number)
                && words[sentence.clone()].trim_start().starts_with(piece);
            (told && !is_number).then_some(piece)
        });
        pieces.extend(told);
    }
    pieces
}

fn is_list_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|letter| letter.is_ascii_digit())
}

/// Where each sentence of `words` stands, the number of a list with the one that it numbers.
pub(crate) fn sentences(words: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = 0;
    let mut ends = words.char_indices().peekable();
    std::iter::from_fn(move || {
        while let Some((at, letter)) = ends.next() {
            let next = ends.peek().map(|(_, next)| *next);
            let closes = letter == '\n'
                || matches!(letter, '.' | '!' | '?')
                    && next.is_none_or(char::is_whitespace)
                    && !(letter == '.' && is_list_number(words[start..at].trim()));
            if closes {
                let sentence = start..at + letter.len_utf8();
                start = sentence.end;
                return Some(sentence);
            }
        }
        (start < words.len()).then(|| {
            let sentence = start..words.len();
            start = words.len();
            sentence
        })
    })
}

impl Ledger {
    /// The points of the decisions that hold at `moment` which ask for one of `features`, each with its task as
    /// [`FeatureName::qualified`] writes it: by the decision's number and then the point's.
    pub fn points_for(
        &self,
        features: &BTreeSet<String>,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Vec<Point<'_>> {
        if features.is_empty() {
            return Vec::new();
        }
        let mut decisions = self.newest();
        decisions
            .retain(|decision| !matches!(self.hold(decision, moment), Hold::Over(_)));
        decisions.sort_by_key(|decision| decision.id);
        decisions
            .into_iter()
            .flat_map(Decision::points)
            .filter(|point| features.contains(&point.feature.to_string()))
            .collect()
    }
}
