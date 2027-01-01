//! The judge's own sentence on a memory: how it reads that for the worker's step. The judge has read words from outside, so the
//! sentence keeps to bounds before anybody is shown it.

use std::collections::BTreeSet;

use co_core::{
    AsSeen as _,
    DecisionId,
    NoteId,
};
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

/// What a sentence may name: the words and the pieces between backticks of stored texts.
struct Named<'t> {
    words: BTreeSet<&'t str>,
    codes: BTreeSet<&'t str>,
}

impl<'t> Named<'t> {
    fn of(texts: &[&'t str]) -> Named<'t> {
        let parted = |sign: char| sign.is_whitespace() || sign == '`';
        let words = texts.iter().flat_map(|text| text.split(parted));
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

/// One text of the call that the sentence is about, by its words.
struct OwnCall<'t>(Vec<&'t str>);

impl OwnCall<'_> {
    /// Whether `words` stand in it whole and one after the other, and none of them is one that the stored text alone may bring.
    fn holds(&self, words: &[&str]) -> bool {
        !words.is_empty()
            && !words.iter().any(|word| word.leads_out())
            && self.0.windows(words.len()).any(|window| {
                let mut pairs = window.iter().zip(words);
                pairs.all(|(own, word)| own == word || own.bare() == *word)
            })
    }
}

/// A word of a sentence.
trait Worded {
    fn bare(&self) -> &str;
    fn is_prose(&self) -> bool;
    fn is_entry(&self) -> bool;
    fn leads_out(&self) -> bool;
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

    /// Whether it names a decision or a note.
    fn is_entry(&self) -> bool {
        DecisionId::named_in(self).next().is_some()
            || NoteId::named_in(self).next().is_some()
    }

    /// Whether it may be a link, an address or an id. A name with a dot may be a host as well as a file, so of the files only those
    /// with a folder before them are none.
    fn leads_out(&self) -> bool {
        let first = self.split('/').next().unwrap_or_default();
        let is_host = first.trim_start_matches('.').contains('.');
        let has_letters = self.chars().any(char::is_alphabetic);
        let has_digits = self.chars().any(char::is_numeric);
        let is_id = !self.contains('/') && has_letters && has_digits;
        is_host
            || is_id
            || self.contains([':', '@'])
            || self.to_lowercase().contains("0x")
            || self.is_entry()
    }
}

impl Bears {
    /// What becomes of the judge's sentence beside the `stored` texts, the words that decide, and the `own` texts of the call that it is
    /// about, as [`About::own_texts`] gives them; none where the judge gave none. Nothing in it tells prose from a command or a link:
    /// each word with a sign of its own, and each piece between backticks, stands in those texts. A piece comes out of one text, and
    /// so do all words outside of the pieces, but for the ids of decisions and notes, which the stored texts alone bring.
    ///
    /// [`About::own_texts`]: crate::finder::About::own_texts
    pub fn sentence(&self, stored: &[&str], own: &[String]) -> Option<Sentence> {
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
        let own = own.iter().map(|text| text.split_whitespace().collect());
        let own: Vec<OwnCall<'_>> = own.map(OwnCall).collect();
        let holds_code = |code: &str| {
            let words: Vec<&str> = code.split_whitespace().collect();
            named.holds_code(code) || own.iter().any(|text| text.holds(&words))
        };
        let pieces: Vec<&str> = say.split('`').collect();
        let mut codes = pieces.iter().skip(1).step_by(2);
        // An even count leaves one backtick open.
        if pieces.len() % 2 == 0 || !codes.all(|code| holds_code(code)) {
            return Some(Sentence::Code);
        }
        // A letter in the place of each piece, so that what touches it is read with it.
        let prose: Vec<&str> = pieces.iter().step_by(2).copied().collect();
        let prose = prose.join("x");
        let words: Vec<&str> = prose.split_whitespace().map(Worded::bare).collect();
        let is_own = |text: &OwnCall<'_>| {
            let mut entries = words.iter().filter(|word| word.is_entry());
            let mut runs = words
                .split(|word| word.is_prose() || word.is_entry())
                .filter(|run| !run.is_empty());
            entries.all(|word| named.holds_word(word)) && runs.all(|run| text.holds(run))
        };
        let is_held =
            words.iter().all(|word| named.holds_word(word)) || own.iter().any(is_own);
        Some(match is_held {
            true => Sentence::Said,
            false => Sentence::Word,
        })
    }
}
