//! What a conversation reads of a long output. The settings may show more of one than [`Printed::LEAST`], for the review that
//! `co pr take` prints, the code of `co code` and the owner's words at `co take` and `co pr hand`: of any other output past that, its ends stand there and the path of a file that holds all. A failed
//! command's output Claude Code cuts itself: `hook failed`.

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    mem,
    ops::Range,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    HookRoom,
    ToolUseId,
};
use co_messages::msg::shown::Behind;
use co_review::{
    kept::mark,
    reading::Printed,
};
use co_session::Added;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

use crate::cmd::hook::{
    call::ToolInput,
    post::{
        Event,
        GAP,
        Kept,
    },
    seen::SeenPart,
};

/// The characters that stay at each end of what is cut.
const END: usize = 2_000;
/// What stands in the line before a [`Whole`], around the number of its characters.
const LINE: (&str, &str) = ("co prints the next ", " characters whole");

/// A review as `co pr take` prints it, code as `co code` does, or the owner's words as `co take` does. A line before it tells the hook how long it is, so that it stays whole whatever the same
/// call prints beside it.
pub struct Whole(pub String);

impl fmt::Display for Whole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Claude Code takes the blanks at the end of an output away.
        let long = self.0.trim_end().chars().count();
        write!(f, "{}{long}{}\n{}", LINE.0, LINE.1, self.0)
    }
}

impl Whole {
    /// Where each stands in `output`, with its line. A length above what follows, or above what a session shows at all, is
    /// none.
    fn all(output: &str) -> Vec<Range<usize>> {
        let mut all = Vec::new();
        let mut start = 0;
        while let Some(line) = output[start..].split_inclusive('\n').next() {
            let text = start + line.len();
            match Whole::length(line).and_then(|long| Whole::end(&output[text..], long)) {
                Some(end) => {
                    all.push(start..text + end);
                    start = text + end;
                }
                None => start = text,
            }
        }
        all
    }

    /// The number of characters that `line` tells.
    fn length(line: &str) -> Option<usize> {
        let long = line.trim_end().strip_prefix(LINE.0)?;
        let long = long.strip_suffix(LINE.1)?.parse().ok()?;
        (long <= Printed::MOST).then_some(long)
    }

    /// Where the first `long` characters of `text` end; none where it has fewer.
    fn end(text: &str, long: usize) -> Option<usize> {
        let ends = text.char_indices().map(|(at, _)| at);
        ends.chain([text.len()]).nth(long)
    }
}

/// What a command answered, each field as it came. Whoever replaces it gives each one back, also one that a later Claude Code
/// adds: it takes no answer of another shape.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Answered(BTreeMap<String, Box<RawValue>>);

impl Answered {
    /// The field with what the command printed.
    const PRINTED: &str = "stdout";
    /// The field with what stands behind that in the conversation, such as the folder that the shell went back to.
    const BEHIND: &str = "stderr";
    /// The field that is there where Claude Code wrote the output to a file itself.
    const FILE: &str = "persistedOutputPath";
    /// The field that says whether the output is a picture.
    const PICTURE: &str = "isImage";

    /// Whether what the command printed is the data of a picture, which the conversation shows as one.
    fn is_picture(&self) -> bool {
        let is = self.0.get(Answered::PICTURE);
        is.is_some_and(|is| is.get() == "true")
    }

    /// What the command printed.
    pub(crate) fn printed(&self) -> Option<String> {
        self.text(Answered::PRINTED)
    }

    /// The text in `field`; none where it is not there, or is none that can be given back sign for sign.
    fn text(&self, field: &str) -> Option<String> {
        serde_json::from_str(self.0.get(field)?.get()).ok()
    }

    /// The same answer, with `text` as what the command printed.
    fn with(self, text: &str) -> Option<Answered> {
        self.with_at(&[Answered::PRINTED], text)
    }

    /// The text in the field that the names of `path` lead to, each in the one before.
    fn text_at(&self, path: &[&str]) -> Option<String> {
        match path {
            [] => None,
            [field] => self.text(field),
            [field, rest @ ..] => self.inner(field)?.text_at(rest),
        }
    }

    /// The same answer, with `text` in that field.
    fn with_at(mut self, path: &[&str], text: &str) -> Option<Answered> {
        let (field, rest) = path.split_first()?;
        let value = match rest {
            [] => to_raw_value(text),
            rest => to_raw_value(&self.inner(field)?.with_at(rest, text)?),
        };
        self.0.insert((*field).to_owned(), value.ok()?);
        Some(self)
    }

    /// The fields of `field`.
    fn inner(&self, field: &str) -> Option<Answered> {
        serde_json::from_str(self.0.get(field)?.get()).ok()
    }
}

/// The answer of a tool that has room behind what it showed for what `co` adds. It is all that Claude Code shows of an
/// answer, and of one with more UTF-16 units it keeps the first 2 KB, the tool's own too: so the text ends well before that.
pub(crate) struct Roomy {
    answered: Answered,
    /// Where the answer holds what the tool showed.
    field: &'static [&'static str],
    printed: String,
    /// The room behind a command that printed nothing.
    empty: HookRoom,
    room: HookRoom,
    /// What stands behind the output, each text by itself.
    behind: Vec<String>,
}

impl Roomy {
    /// What Claude Code shows of an answer of the Grep tool: 19,008 stand whole in 2.1.354, of 58,600 its first 2 KB.
    const GREP: usize = 20_000;
    /// The characters that stay free, for what Claude Code itself writes beside an output.
    const RESERVE: usize = 1_000;

    /// That of the hook's input `text`, or `cut`, which the conversation reads in its place, in a session that shows as much of
    /// a command's output as `shown` says; none for a tool that shows no text, a picture, or an output that Claude Code wrote to a file.
    pub(crate) fn of(
        text: &str,
        cut: Option<&Answered>,
        shown: Printed,
    ) -> Option<Roomy> {
        let input: LongInput = serde_json::from_str(text).ok()?;
        if !input.is_replaceable() {
            return None;
        }
        let (field, most): (&[&str], usize) = match &*input.tool_name {
            "Bash" => (&[Answered::PRINTED], shown.shown().min(Printed::MOST)),
            // It shows 154,000 whole, whatever is said of a command's output.
            "Read" => (&["file", "content"], Printed::MOST),
            "Grep" => (&["content"], Roomy::GREP),
            _ => return None,
        };
        let answered = cut.cloned().unwrap_or(input.tool_response);
        let printed = answered.text_at(field)?;
        // One that does not read may have any length, so nothing is put before it.
        let behind = match answered.0.contains_key(Answered::BEHIND) {
            true => answered.text(Answered::BEHIND)?,
            false => String::new(),
        };
        let frame = Added::around("");
        let empty = HookRoom::of(most).less(frame.len() + Roomy::RESERVE);
        let taken = [&printed, &behind].map(|text| text.encode_utf16().count());
        let room = empty.less(taken.iter().sum());
        Some(Roomy {
            answered,
            field,
            printed,
            empty,
            room,
            behind: Vec::new(),
        })
    }

    /// The rooms that a company message too long for a hook has behind it; none behind a tool whose output Claude Code numbers or
    /// cuts itself, where nobody could tell that it arrived.
    pub(crate) fn for_message(&self) -> Option<Behind> {
        (self.field == [Answered::PRINTED]).then(|| Behind {
            left: self.room(),
            most: self.empty.less(GAP.len()),
        })
    }

    /// The room left for another text.
    pub(crate) fn room(&self) -> HookRoom {
        self.room.less(GAP.len())
    }

    /// Whether `text` has no room even behind a command that prints nothing. Behind another tool, which shows less, nobody
    /// can tell.
    pub(crate) fn is_past_all(&self, text: &str) -> bool {
        let mut empty = self.empty;
        self.field == [Answered::PRINTED] && !empty.take(&format!("{text}{GAP}"))
    }

    /// `text` in parts that a command which prints nothing has room for, each with `beside` characters more: cut between two
    /// lines, and within one alone that no part holds.
    pub(crate) fn parts(&self, text: &str, beside: usize) -> Vec<String> {
        let most = self.empty.less(GAP.len() + beside);
        let (mut parts, mut last, mut room) = (Vec::new(), String::new(), most);
        for line in text.split_inclusive('\n') {
            let pieces = match most.clone().take(line) {
                true => vec![line],
                false => line.split_inclusive(|_: char| true).collect(),
            };
            for piece in pieces {
                if !room.take(piece) {
                    parts.push(mem::take(&mut last));
                    room = most;
                    room.take(piece);
                }
                last += piece;
            }
        }
        parts.push(last);
        parts
    }

    /// Puts `text` behind the others, where it has room; whether it had.
    pub(crate) fn take(&mut self, text: String) -> bool {
        let fits = self.room.take(&format!("{text}{GAP}"));
        if fits {
            self.behind.push(text);
        }
        fits
    }

    /// Whether nothing stands behind the output.
    pub(crate) fn is_bare(&self) -> bool {
        self.behind.is_empty()
    }

    /// The answer with the texts behind all that the command printed; none where there is no text.
    pub(crate) fn answer(self) -> Option<Answered> {
        if self.behind.is_empty() {
            return None;
        }
        let text = format!("{}{}", self.printed, Added::around(&self.behind.join(GAP)));
        self.answered.with_at(self.field, &text)
    }
}

/// Claude Code's PostToolUse input, the fields that a long output needs.
#[derive(Deserialize)]
struct LongInput {
    #[serde(default)]
    hook_event_name: Event,
    tool_name: String,
    #[serde(default)]
    tool_input: ToolInput,
    tool_use_id: ToolUseId,
    tool_response: Answered,
    transcript_path: PathBuf,
}

impl LongInput {
    /// Whether the conversation can read another text in place of the answer: one that is no picture, and that Claude Code did
    /// not write to a file.
    fn is_replaceable(&self) -> bool {
        self.hook_event_name == Event::PostToolUse
            && !self.tool_response.0.contains_key(Answered::FILE)
            && !self.tool_response.is_picture()
    }

    /// The file for the whole output, beside those that Claude Code writes itself, which go with the transcript; none for
    /// an id that names no file.
    fn file(&self) -> Option<PathBuf> {
        let ToolUseId(id) = &self.tool_use_id;
        let names = !id.is_empty()
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte));
        let folder = self.transcript_path.with_extension("").join("tool-results");
        names.then(|| folder.join(format!("{id}.txt")))
    }

    /// Whether the command line holds a call of a command that prints a [`Whole`]: `co pr take` or `co pr hand`, by whatever name it calls the
    /// program, `co take` or `co code`.
    fn prints_whole(&self) -> bool {
        let line = self.tool_input.command.as_deref().unwrap_or_default();
        let words = ToolInput::split(line).filter(|word| !word.is_empty());
        let words: Vec<&str> = words.collect();
        let is_co = |word: &str| word.rsplit('/').next() == Some("co") || word == "$CO";
        words.windows(2).any(|two| {
            let of_co = is_co(two[0]) && ["code", "take"].contains(&two[1]);
            of_co || two == ["pr", "take"] || two == ["pr", "hand"]
        })
    }
}

impl SeenPart {
    /// The parts of reviews that stand whole in the answer that the hook's input `text` tells of; none where Claude Code
    /// wrote the output to a file, or where the transcript has no length.
    pub(crate) fn all(text: &str) -> Vec<SeenPart> {
        if !text.contains(LINE.0) {
            return Vec::new();
        }
        let Ok(input) = serde_json::from_str::<LongInput>(text) else {
            return Vec::new();
        };
        if input.tool_name != "Bash"
            || input.hook_event_name != Event::PostToolUse
            || input.tool_response.0.contains_key(Answered::FILE)
            || !input.prints_whole()
        {
            return Vec::new();
        }
        let output = input.tool_response.printed().unwrap_or_default();
        // Without it the next take would have to read a transcript of any length from its start.
        let Ok(length) = fs::metadata(&input.transcript_path).map(|of| of.len()) else {
            return Vec::new();
        };
        let marks = SeenPart::marks(&output).into_iter();
        marks.map(|mark| SeenPart { mark, length }).collect()
    }

    /// The marks of the parts of reviews that stand whole in `output`.
    pub(crate) fn marks(output: &str) -> Vec<String> {
        let parts = Whole::all(output).into_iter().filter_map(|part| {
            let (_, review) = output.get(part)?.split_once('\n')?;
            Some(mark(review))
        });
        parts.collect()
    }
}

/// A long output that was cut.
#[derive(Debug)]
pub(crate) struct Long {
    /// The answer that the conversation reads.
    pub(crate) answered: Answered,
    /// The file that holds the whole output.
    pub(crate) file: PathBuf,
}

impl Long {
    /// The long output of the command that the hook's input `text` tells of, once its file holds it; none for a short one,
    /// for a review alone or a picture, for one that Claude Code wrote to a file, and where nothing is written.
    pub(crate) fn of(text: &str) -> Option<Long> {
        if text.len() <= Printed::LEAST {
            return None;
        }
        let input: LongInput = serde_json::from_str(text).ok()?;
        if input.tool_name != "Bash" || !input.is_replaceable() {
            return None;
        }
        let file = input.file()?;
        let output = input.tool_response.printed()?;
        let whole = match input.prints_whole() {
            true => Whole::all(&output),
            false => Vec::new(),
        };
        let cut = Long::cut(&output, &whole, &file)?;
        let answered = input.tool_response.with(&cut)?;
        let written = Kept(&file).replace(output.as_bytes());
        written
            .inspect_err(|error| {
                tracing::warn!(file = %file.display(), %error, "co hook post: a long output has no file, so it stands whole");
            })
            .ok()?;
        Some(Long { answered, file })
    }

    /// `output` with the parts `whole` as they are, and of a long text before, between or behind them its two ends around the
    /// path of the `file` that holds all; none where all beside them is short.
    fn cut(output: &str, whole: &[Range<usize>], file: &Path) -> Option<String> {
        let mut beside = Vec::new();
        let mut start = 0;
        for part in whole {
            beside.push((&output[start..part.start], &output[part.clone()]));
            start = part.end;
        }
        beside.push((&output[start..], ""));
        let characters = beside.iter().map(|(text, _)| text.chars().count());
        if characters.sum::<usize>() <= Printed::LEAST {
            return None;
        }
        let parts = beside
            .iter()
            .map(|(text, whole)| Long::ends(text, file) + whole);
        Some(parts.collect())
    }

    /// The two ends of `text` around the path of its `file`; all of a text that is no longer than they are.
    fn ends(text: &str, file: &Path) -> String {
        let characters = text.chars().count();
        let left_out = characters.saturating_sub(2 * END);
        let place = |nth| text.char_indices().nth(nth).map(|(at, _)| at);
        match (place(END), place(END + left_out)) {
            (Some(begins), Some(ends)) if left_out > 0 => format!(
                "{}\n[… {left_out} more characters; all of the output: {}]\n{}",
                &text[..begins],
                file.display(),
                &text[ends..]
            ),
            _ => text.to_owned(),
        }
    }
}
