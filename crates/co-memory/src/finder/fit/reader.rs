//! The way by reading: small models read the short form of every text side by side, a part each, and name what changes an act.

use std::{
    thread,
    time::Duration,
};

use co_core::ScopedAnswer as _;
use serde::Deserialize;

use super::{
    Answered,
    End,
    Helpers,
    Look,
    Mind,
    Named,
    Question,
    Readable,
    Unanswered,
    words_of,
};

/// What a model is told before its part.
const PROMPT: &str = include_str!("reader.md");
/// The form of its answer.
const SCHEMA: &str = include_str!("reader.json");
/// How many read at once.
pub(crate) const PARTS: usize = 3;
/// The characters of a part: with the state of the work it stays below 100,000 tokens, where a small model's price rises.
const PART: usize = 225_000;
/// The characters of a short form: as many as [`PARTS`] parts hold, and never fewer than the last.
const SHORT: [usize; 12] = [300, 280, 260, 240, 220, 200, 180, 160, 140, 120, 100, 80];
/// What stands before the line that a decision settles.
const SETTLES: &str = "Settles: ";
/// How many letters of the words that a model repeats have to stand in the line that it names.
const SAME: usize = 12;

#[derive(Deserialize)]
struct Sifted {
    found: Vec<Sift>,
}

#[derive(Deserialize)]
struct Sift {
    /// The number of the line.
    n: usize,
    /// Its first words, which tell a slip in the number.
    words: String,
}

/// The letters of `text`, its words one blank apart.
fn plain(text: &str) -> String {
    let words: Vec<String> = words_of(text).into_iter().map(|(word, ..)| word).collect();
    words.join(" ")
}

impl Readable {
    /// It on one line: its place, for whom it holds, and its short form of at most `most` characters.
    fn line(&self, place: usize, most: usize) -> String {
        let words = &self.text.words;
        let settles = words.lines().find_map(|line| line.strip_prefix(SETTLES));
        let short = settles.unwrap_or(words);
        let short = short.split_whitespace().collect::<Vec<_>>().join(" ");
        let short = match short.char_indices().nth(most) {
            Some((end, _)) => format!("{}…", &short[..end]),
            None => short,
        };
        format!("{place} [{}] {short}\n", self.text.reach)
    }
}

/// The texts in at most [`PARTS`] parts, in their order, so that a new one changes the last part alone; and how long a short form is.
/// What has no room at the shortest is left out, the oldest first.
fn parts(texts: &[Readable]) -> (Vec<String>, usize) {
    let cut = |most: usize| {
        let mut parts = vec![String::new()];
        for (place, text) in texts.iter().enumerate() {
            let line = text.line(place, most);
            match parts.last_mut() {
                Some(last) if last.len() + line.len() <= PART => last.push_str(&line),
                _ => parts.push(line),
            }
        }
        parts
    };
    let fits = SHORT.iter().map(|most| (cut(*most), *most));
    let mut shortest = (Vec::new(), 0);
    for (parts, most) in fits {
        if parts.len() <= PARTS {
            return (parts, most);
        }
        shortest = (parts, most);
    }
    let (mut parts, most) = shortest;
    let without = parts.len() - PARTS;
    tracing::warn!(
        without,
        "co memory: the reader has no room for the oldest texts"
    );
    (parts.split_off(without), most)
}

impl Look {
    /// The texts that the readers name for the state `now`: the first of each, then the second of each.
    pub(crate) fn by_reading(
        &self,
        helpers: &dyn Helpers,
        now: &str,
        within: Duration,
    ) -> Result<Named, Unanswered> {
        let (parts, most) = parts(&self.texts);
        let answers: Vec<Result<Answered, Unanswered>> = thread::scope(|scope| {
            let asked: Vec<_> = parts
                .iter()
                .map(|part| {
                    let question = Question {
                        mind: Mind::Quick,
                        long: format!("{PROMPT}{part}"),
                        asks: now.to_owned(),
                        schema: Some(SCHEMA),
                        within,
                    };
                    scope.spawn(move || helpers.ask(&question))
                })
                .collect();
            asked.into_iter().map(|asked| asked.joined()).collect()
        });
        let mut dollars = 0.0;
        let mut lists: Vec<Vec<usize>> = Vec::new();
        let mut failed = None;
        for answer in answers {
            match answer {
                Ok(answered) => {
                    dollars += answered.dollars;
                    match serde_json::from_str::<Sifted>(&answered.text) {
                        Ok(Sifted { found }) => lists.push(
                            found
                                .iter()
                                .filter(|sift| sift.names(&self.texts, most))
                                .map(|sift| sift.n)
                                .collect(),
                        ),
                        Err(_) => failed = Some(Unanswered::unread(0.0)),
                    }
                }
                Err(error) => {
                    dollars += error.dollars;
                    failed = Some(error);
                }
            }
        }
        // One reader that answers counts, whatever the others do.
        if let (Some(error), true) = (failed, lists.is_empty()) {
            return Err(Unanswered { dollars, ..error });
        }
        Ok(Named {
            places: Look::by_turns(lists.iter().map(Vec::as_slice)),
            dollars,
            end: End::Answered,
        })
    }
}

impl Sift {
    /// Whether the line that it numbers begins as it says.
    fn names(&self, texts: &[Readable], most: usize) -> bool {
        let said: String = plain(&self.words).chars().take(SAME).collect();
        let line = texts.get(self.n).map(|text| text.line(self.n, most));
        !said.is_empty() && line.is_some_and(|line| plain(&line).contains(&said))
    }
}
