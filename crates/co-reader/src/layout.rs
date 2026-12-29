//! A text as its reader sees it: its Markdown read into paragraphs and lists, without the marks.

use std::fmt;

use co_core::AsSeen as _;
use pulldown_cmark::{
    Event,
    Parser,
    Tag,
    TagEnd,
};

/// How a stretch of text looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// In bold.
    pub bold: bool,
    /// As code.
    pub code: bool,
}

/// A stretch of text in one look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// Its words.
    pub text: String,
    /// How they look.
    pub look: Look,
}

/// One paragraph, or the points of one list that stand together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A paragraph, with a heading as one in bold.
    Paragraph(Vec<Run>),
    /// Points of a list.
    List {
        /// The number of the first point; none where they have no numbers.
        first: Option<u64>,
        /// How many lists it stands in.
        depth: usize,
        /// The points.
        points: Vec<Vec<Run>>,
    },
}

/// A text, laid out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pieces: Vec<Piece>,
}

impl Layout {
    /// Whether `text` holds a link or a picture of Markdown's, whose words may name another place than it leads to, or a line
    /// that Markdown takes for the address of one, and shows nowhere.
    pub fn holds_a_link(text: &str) -> bool {
        let mut parser = Parser::new(text);
        parser.reference_definitions().iter().next().is_some()
            || parser.any(|event| {
                matches!(event, Event::Start(Tag::Link { .. } | Tag::Image { .. }))
            })
    }

    /// Its pieces, in their order.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Adds the plain `words` as a paragraph below.
    pub(crate) fn push(&mut self, words: String) {
        let look = Look::default();
        self.pieces
            .push(Piece::Paragraph(vec![Run { text: words, look }]));
    }

    /// Writes `line` as a point below its number, into the list that stands last where it goes on with that.
    fn point(&mut self, line: Vec<Run>, number: Option<u64>, at: usize) {
        if let Some(Piece::List {
            first,
            depth,
            points,
        }) = self.pieces.last_mut()
        {
            let next = first.zip(u64::try_from(points.len()).ok());
            let next = next.map(|(first, count)| first.saturating_add(count));
            if *depth == at && next == number {
                points.push(line);
                return;
            }
        }
        self.pieces.push(Piece::List {
            first: number,
            depth: at,
            points: vec![line],
        });
    }

    /// Adds `line` to the point that stands last, or as a paragraph where that is a point of a deeper list.
    fn go_on(&mut self, line: Vec<Run>, at: usize) {
        let point = match self.pieces.last_mut() {
            Some(Piece::List { depth, points, .. }) if *depth == at => points.last_mut(),
            _ => None,
        };
        let Some(point) = point else {
            return self.pieces.push(Piece::Paragraph(line));
        };
        point.push(Run {
            text: "\n".to_owned(),
            look: Look::default(),
        });
        point.extend(line);
    }
}

impl From<&str> for Layout {
    fn from(text: &str) -> Layout {
        let mut reading = Reading::default();
        for (event, place) in Parser::new(text).into_offset_iter() {
            reading.read(event, text.get(place).unwrap_or_default());
        }
        reading.end_line();
        reading.layout
    }
}

impl fmt::Display for Layout {
    /// Its words, each point of a list on a line of its own.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, piece) in self.pieces.iter().enumerate() {
            f.write_str(match piece {
                _ if at == 0 => "",
                Piece::Paragraph(_) => "\n\n",
                Piece::List { .. } => "\n",
            })?;
            write!(f, "{piece}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Run {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Display for Piece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (first, depth, points) = match self {
            Piece::Paragraph(runs) => {
                return runs.iter().try_for_each(|run| write!(f, "{run}"));
            }
            Piece::List {
                first,
                depth,
                points,
            } => (first, depth, points),
        };
        let mut number = *first;
        for (at, point) in points.iter().enumerate() {
            let line = if at == 0 { "" } else { "\n" };
            write!(f, "{line}{}", "  ".repeat(*depth))?;
            match number {
                Some(count) => write!(f, "{count}. ")?,
                None => f.write_str("- ")?,
            }
            number = number.map(|count| count.saturating_add(1));
            point.iter().try_for_each(|run| write!(f, "{run}"))?;
        }
        Ok(())
    }
}

/// A list that is being read.
struct Level {
    /// The number of the point that is read; none where the list has none.
    number: Option<u64>,
    /// Whether a line of that point is written.
    begun: bool,
}

/// Markdown on its way into a [`Layout`].
#[derive(Default)]
struct Reading {
    layout: Layout,
    lists: Vec<Level>,
    line: Vec<Run>,
    bold: usize,
    code: bool,
}

impl Reading {
    /// Reads `event`, which is `written` so.
    fn read(&mut self, event: Event<'_>, written: &str) {
        match event {
            // `__init__` is a name: only stars are bold.
            Event::Start(Tag::Strong) | Event::End(TagEnd::Strong)
                if written.starts_with('_') =>
            {
                self.say("__", self.code);
            }
            Event::Start(Tag::Strong) => self.bold += 1,
            Event::End(TagEnd::Strong) => self.bold = self.bold.saturating_sub(1),
            // The stars of `2*3*4` and the sign of `> 5` mean something: they stay.
            Event::Start(Tag::Emphasis) | Event::End(TagEnd::Emphasis) => {
                let mark = written.get(..1).unwrap_or_default();
                self.say(mark, self.code);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                self.end_line();
                self.say("> ", self.code);
            }
            Event::Start(Tag::Heading { .. }) => {
                self.end_line();
                self.bold += 1;
            }
            Event::End(TagEnd::Heading(_)) => {
                self.end_line();
                self.bold = self.bold.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(_)) => {
                self.end_line();
                self.code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                self.end_line();
                self.code = false;
            }
            Event::Start(Tag::List(number)) => {
                self.end_line();
                self.lists.push(Level {
                    // Slack's own lists begin at 1.
                    number: number.map(|number| number.max(1)),
                    begun: false,
                });
            }
            Event::End(TagEnd::List(_)) => {
                self.lists.pop();
            }
            Event::End(TagEnd::Item) => {
                self.end_line();
                if let Some(level) = self.lists.last_mut() {
                    level.number = level.number.map(|number| number.saturating_add(1));
                    level.begun = false;
                }
            }
            Event::End(TagEnd::Paragraph | TagEnd::HtmlBlock) | Event::Rule => {
                self.end_line();
            }
            Event::Code(text) => self.say(&text, true),
            // A tag is no mark of ours: its reader sees it as it was written.
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.say(&text, self.code);
            }
            Event::SoftBreak | Event::HardBreak => self.say("\n", self.code),
            _ => {}
        }
    }

    /// Adds `text` to the line, without what a reader does not see: Markdown writes such a character as `&#8203;` too.
    fn say(&mut self, text: &str, code: bool) {
        let text = text.shown();
        let look = Look {
            bold: self.bold > 0,
            code,
        };
        match self.line.last_mut() {
            Some(run) if run.look == look => run.text.push_str(&text),
            _ => self.line.push(Run { text, look }),
        }
    }

    /// Writes the line that was read, as a paragraph or in its point.
    fn end_line(&mut self) {
        let mut line = std::mem::take(&mut self.line);
        if let Some(run) = line.last_mut() {
            run.text.truncate(run.text.trim_end().len());
        }
        line.retain(|run| !run.text.is_empty());
        if line.is_empty() {
            return;
        }
        let depth = self.lists.len().saturating_sub(1);
        match self.lists.last_mut() {
            None => self.layout.pieces.push(Piece::Paragraph(line)),
            Some(level) if level.begun => self.layout.go_on(line, depth),
            Some(level) => {
                level.begun = true;
                self.layout.point(line, level.number, depth);
            }
        }
    }
}
