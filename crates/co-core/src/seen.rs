//! A text as a reader sees it, without the characters that show nothing themselves.

use std::{
    borrow::Cow,
    fmt::{
        self,
        Write as _,
    },
    sync::LazyLock,
};

use regex::Regex;

use crate::pattern;

/// A text that may hold characters a reader does not see.
pub trait AsSeen {
    /// The text on one line, with one space for each run of white space and nothing a reader does not see.
    fn plain(&self) -> String;

    /// The text with its line breaks and tabs, without every other character a reader does not see.
    fn shown(&self) -> String;

    /// The text without the commands of a terminal in it, such as its colours, and with all else as it stands.
    fn uncoloured(&self) -> Cow<'_, str>;

    /// The ways a judge reads the text: without what a reader does not see, and with a space where that stood, since a
    /// mark may split a name as well as stand against it.
    fn readings(&self) -> impl Iterator<Item = String>;
}

impl AsSeen for str {
    fn plain(&self) -> String {
        Unseen::Dropped.read(self)
    }

    fn shown(&self) -> String {
        self.uncoloured()
            .chars()
            .filter(|c| matches!(c, '\n' | '\t') || !unseen(*c))
            .collect()
    }

    fn uncoloured(&self) -> Cow<'_, str> {
        COMMAND.replace_all(self, "")
    }

    fn readings(&self) -> impl Iterator<Item = String> {
        [Unseen::Dropped, Unseen::Space]
            .into_iter()
            .map(move |unseen| unseen.read(self))
    }
}

/// A text with each character a reader does not see written out by its number, `⟨U+202E⟩`: a line break and a tab stay.
#[derive(Clone, Copy, Debug)]
pub struct WrittenOut<'a>(pub &'a str);

impl WrittenOut<'_> {
    /// The same on one line: a line break is written out too.
    pub fn in_line(&self) -> String {
        self.to_string().replace('\n', "⟨U+000A⟩")
    }
}

impl fmt::Display for WrittenOut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .chars()
            .try_for_each(|c| match unseen(c) && !matches!(c, '\n' | '\t') {
                true => write!(f, "⟨U+{:04X}⟩", u32::from(c)),
                false => f.write_char(c),
            })
    }
}

/// A terminal's command, whole: a colour, a move of the cursor, a window's title.
static COMMAND: LazyLock<Regex> =
    pattern!(r"(?:\x1b\[|\x{9b})[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)");

/// What becomes of the characters a reader does not see.
#[derive(Clone, Copy)]
enum Unseen {
    /// They go, and their neighbours join.
    Dropped,
    /// They part their neighbours.
    Space,
}

impl Unseen {
    /// `text` on one line, with one space for each run of white space.
    fn read(self, text: &str) -> String {
        let text = COMMAND.replace_all(text, "\0");
        let mut line = String::with_capacity(text.len());
        let mut gap = false;
        for c in text.chars() {
            if c.is_whitespace() || (unseen(c) && matches!(self, Unseen::Space)) {
                gap = !line.is_empty();
            } else if !unseen(c) {
                if gap {
                    line.push(' ');
                    gap = false;
                }
                line.push(c);
            }
        }
        line
    }
}

/// A character that shows nothing itself: a control, a joiner, a filler, or a mark that turns the text around it.
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}
