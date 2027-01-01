//! The judge's own sentence on a memory: how it reads that for the worker's step. The judge has read words from outside, so the
//! sentence keeps to bounds before anybody is shown it.

use std::collections::BTreeSet;

use co_core::AsSeen as _;
use serde::{
    Deserialize,
    Serialize,
};

use super::Bears;

/// The most characters of one.
const MOST: usize = 600;
/// The signs that stand around a word of prose.
const AROUND: &str = "\"'“”‘’«»()[]";
/// The signs that end a clause.
const ENDS: &str = ".,;:!?…";

/// What became of a judge's sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sentence {
    /// It stands above its memory.
    Said,
    /// It has more than 600 characters.
    Long,
    /// It has several lines, two spaces side by side, or a sign that nobody sees.
    Hidden,
    /// A piece of it between backticks is none of the stored text.
    Code,
    /// A word of it that is no plain prose is none of the stored text.
    Word,
    /// What the judge copied as its proof stands nowhere in the words that decide.
    Unproved,
}

/// What a sentence may name: the words and the pieces between backticks of stored texts. Signs alone, such as a full stop behind a
/// piece or the star of a list, are no words.
struct Named<'t> {
    words: BTreeSet<&'t str>,
    codes: BTreeSet<&'t str>,
}

impl<'t> Named<'t> {
    fn of(texts: &[&'t str]) -> Named<'t> {
        let parted = |sign: char| sign.is_whitespace() || sign == '`';
        let words = texts.iter().flat_map(|text| text.split(parted));
        let words = words.filter(|word| word.contains(char::is_alphanumeric));
        let codes = texts
            .iter()
            .flat_map(|text| text.split('`').skip(1).step_by(2));
        Named {
            words: words.flat_map(|word| [word, word.bare()]).collect(),
            codes: codes.map(str::trim).collect(),
        }
    }

    /// Whether `piece`, which stood between backticks, stands there as the same piece. One word may stand in the prose too.
    fn holds_code(&self, piece: &str) -> bool {
        let piece = piece.trim();
        !piece.is_empty() && (self.codes.contains(piece) || self.words.contains(piece))
    }

    /// Whether `word` is plain prose, or stands there letter by letter.
    fn holds_word(&self, word: &str) -> bool {
        word.is_prose() || self.words.contains(word)
    }
}

/// A word of a sentence.
trait Worded {
    fn bare(&self) -> &str;
    fn is_prose(&self) -> bool;
}

impl Worded for str {
    /// It without the signs of prose around it: quotation marks, brackets, the one sign that ends its clause and the `'s` of an
    /// owner. Of several ends in a row none goes, since `..` is a folder. What is nothing but signs stays whole.
    fn bare(&self) -> &str {
        let mut word = self.trim_start_matches(|sign| AROUND.contains(sign));
        loop {
            let owned = ["'s", "’s"].iter().find_map(|end| word.strip_suffix(end));
            let ended = word
                .strip_suffix(|sign| ENDS.contains(sign))
                .filter(|rest| !rest.ends_with(|sign| ENDS.contains(sign)));
            let around = word.strip_suffix(|sign| AROUND.contains(sign));
            match owned.or(ended).or(around) {
                Some("") | None => break,
                Some(rest) => word = rest,
            }
        }
        match word.is_empty() {
            true => self,
            false => word,
        }
    }

    /// Whether it names nothing that a worker could open, run or call: letters alone or digits alone, with an apostrophe or a hyphen
    /// between letters. Letters beside digits make an address, a commit or an id. A dash that stands alone parts two clauses.
    fn is_prose(&self) -> bool {
        let signs: Vec<char> = self.chars().collect();
        let is_letter =
            |at: usize| signs.get(at).copied().is_some_and(char::is_alphabetic);
        let has_letters = signs.iter().any(|sign| sign.is_alphabetic());
        let has_digits = signs.iter().any(|sign| sign.is_numeric());
        let is_plain = signs.iter().enumerate().all(|(at, sign)| match sign {
            '\'' | '’' | '-' => at > 0 && is_letter(at - 1) && is_letter(at + 1),
            sign => sign.is_alphanumeric(),
        });
        matches!(self, "–" | "—") || (is_plain && !(has_letters && has_digits))
    }
}

impl Bears {
    /// What becomes of the judge's sentence beside the `stored` texts, the words that decide; none where the judge gave none. Nothing
    /// in it tells prose from a command or a link: each word with a sign of its own, and each piece between backticks, stands in
    /// those texts.
    pub fn sentence(&self, stored: &[&str]) -> Option<Sentence> {
        let say = self.say.trim();
        if say.is_empty() {
            return None;
        }
        if say.chars().count() > MOST {
            return Some(Sentence::Long);
        }
        if say.plain() != say {
            return Some(Sentence::Hidden);
        }
        let named = Named::of(stored);
        let pieces: Vec<&str> = say.split('`').collect();
        let mut codes = pieces.iter().skip(1).step_by(2);
        // An even count leaves one backtick open.
        if pieces.len() % 2 == 0 || !codes.all(|code| named.holds_code(code)) {
            return Some(Sentence::Code);
        }
        // A letter in the place of each piece, so that what touches it is read with it.
        let prose: Vec<&str> = pieces.iter().step_by(2).copied().collect();
        let prose = prose.join("x");
        let mut words = prose.split_whitespace().map(Worded::bare);
        Some(match words.all(|word| named.holds_word(word)) {
            true => Sentence::Said,
            false => Sentence::Word,
        })
    }
}
