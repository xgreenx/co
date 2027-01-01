//! The judge's own sentence on a memory: how it reads that for the worker's step. The judge has read words from outside, so the
//! sentence keeps to bounds before anybody is shown it.

use co_core::{
    DecisionId,
    NoteId,
};

use super::Bears;

/// The most characters of one.
const MOST: usize = 600;
/// The signs of a command that starts more than one program, where no other sign says that it is a command.
const JOINS: [&str; 3] = ["|", "&&", "$("];

/// Words of the judge, held against the stored ones.
trait FromStore {
    fn is_hidden(&self) -> bool;
    fn names(&self) -> impl Iterator<Item = &str>;
    fn points(&self) -> bool;
    fn runs(&self) -> Vec<&str>;
    fn has_command(&self, command: &str) -> bool;
}

impl FromStore for str {
    /// Whether it holds a sign that its reader does not see, or that ends its line.
    fn is_hidden(&self) -> bool {
        self.chars().any(|sign| {
            sign.is_control()
                || matches!(sign, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    }

    /// Its words without the signs around them.
    fn names(&self) -> impl Iterator<Item = &str> {
        self.split(|sign: char| sign.is_whitespace() || "`()<>[]\"'".contains(sign))
            .map(|word| word.trim_matches(['.', ',', ';', ':']))
    }

    /// Whether the word leads its reader to something: a link, a path, a line of a file, an address, a decision or a note.
    fn points(&self) -> bool {
        let is_line = self.rsplit_once(':').is_some_and(|(file, line)| {
            file.contains('.') && line.starts_with(|sign: char| sign.is_ascii_digit())
        });
        is_line
            || self.contains(['/', '\\'])
            || self.starts_with("www.")
            || self.contains("0x")
            || DecisionId::named_in(self).next().is_some()
            || NoteId::named_in(self).next().is_some()
    }

    /// The words of it as a shell reads them, but for a sign that ends a sentence.
    fn runs(&self) -> Vec<&str> {
        let words = self.split(|sign: char| sign.is_whitespace() || sign == '`');
        words
            .map(|word| word.trim_end_matches(['.', ',', ':']))
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// Whether `command` stands in it, letter by letter and whole words of it.
    fn has_command(&self, command: &str) -> bool {
        let command = command.runs();
        command.len() < 2
            || self
                .runs()
                .windows(command.len())
                .any(|window| window == command)
    }
}

impl Bears {
    /// The judge's sentence, where it may stand above the `stored` text; none where the judge gave none. It is one line of at most
    /// [`MOST`] characters. A word that leads somewhere, and a command of several words between backticks, stand in it only as the
    /// stored text has them.
    pub fn says(&self, stored: &str) -> Option<&str> {
        let say = self.say.trim();
        // Two backticks side by side would turn a command into prose below.
        if say.is_empty()
            || say.chars().count() > MOST
            || say.is_hidden()
            || say.contains("``")
        {
            return None;
        }
        // Every second piece stands between two backticks.
        let keeps = say
            .split('`')
            .enumerate()
            .all(|(nth, piece)| match nth % 2 {
                0 => !JOINS.iter().any(|sign| piece.contains(sign)),
                _ => stored.has_command(piece),
            });
        let mut pointing = say.names().filter(|word| word.points());
        let leads = pointing.all(|word| stored.names().any(|held| held == word));
        (keeps && leads).then_some(say)
    }
}
