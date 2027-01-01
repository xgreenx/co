//! The judge's own sentence on a memory: how it reads that for the worker's step. The judge has read words from outside, so the
//! sentence keeps to bounds before anybody is shown it.

use super::Bears;

/// The most characters of one.
const MOST: usize = 600;
/// The signs of a command that starts more than one program.
const JOINS: [&str; 4] = ["|", ";", "&", "$("];
/// The same where no sign says that it is a command: a sentence may hold the others.
const IN_PROSE: [&str; 3] = ["|", "&&", "$("];

/// Words from outside, held against those of the store.
trait FromStore {
    fn squashed(&self) -> String;
    fn stands_in(&self, stored: &str) -> bool;
    fn is_hidden(&self) -> bool;
}

impl FromStore for str {
    /// It in small letters, its words parted by one space each.
    fn squashed(&self) -> String {
        let plain = self.replace('`', "").to_lowercase();
        plain.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn stands_in(&self, stored: &str) -> bool {
        stored.squashed().contains(&self.squashed())
    }

    /// Whether it holds a sign that its reader does not see, or that ends its line.
    fn is_hidden(&self) -> bool {
        self.chars().any(|sign| {
            sign.is_control()
                || matches!(sign, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    }
}

impl Bears {
    /// The judge's sentence, where it may stand above the `stored` text; none where the judge gave none. It is one line of at most
    /// [`MOST`] characters, and a link or a command that joins several stands in it only as the stored text has it.
    pub fn says(&self, stored: &str) -> Option<&str> {
        let say = self.say.trim();
        if say.is_empty() || say.chars().count() > MOST || say.is_hidden() {
            return None;
        }
        let parted = |sign: char| sign.is_whitespace() || "`()<>[]\"'".contains(sign);
        let mut links = say
            .split(parted)
            .filter(|word| word.contains("://") || word.starts_with("www."))
            .map(|link| link.trim_end_matches(['.', ',', ';', ':']));
        // Every second piece stands between two of these signs.
        let mut pieces = say.split('`').enumerate();
        let keeps = pieces.all(|(nth, piece)| match nth % 2 {
            0 => !IN_PROSE.iter().any(|sign| piece.contains(sign)),
            _ => {
                let joins = JOINS.iter().any(|sign| piece.contains(sign));
                !joins || piece.stands_in(stored)
            }
        });
        (keeps && links.all(|link| link.stands_in(stored))).then_some(say)
    }
}
