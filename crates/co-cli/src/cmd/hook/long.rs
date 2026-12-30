//! What a conversation reads of a long output. The settings may show more of one than [`Printed::LEAST`], for the texts that
//! `co` prints whole: of any other output past that, its beginning stands there and the path of a file that holds all.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    fmt,
    ops::Range,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::ToolUseId;
use co_review::reading::Printed;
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
        Kept,
    },
};

/// The characters that stay of a part that is cut, as many as Claude Code leaves of an output that it writes to a file.
const BEGINNING: usize = 2_000;
/// What stands in the line before a [`Whole`] text, around the number of its characters.
const LINE: (&str, &str) = ("co prints the next ", " characters whole");

/// A text of `co` that a conversation reads whole however long it is: a line before a long one tells the hook where it ends.
pub struct Whole(pub String);

impl fmt::Display for Whole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let long = self.0.chars().count();
        if long > Printed::LEAST {
            writeln!(f, "{}{long}{}", LINE.0, LINE.1)?;
        }
        f.write_str(&self.0)
    }
}

impl Whole {
    /// Where the first of them stands in `output`, with its line.
    fn first(output: &str) -> Option<Range<usize>> {
        let mut start = 0;
        for line in output.split_inclusive('\n') {
            let text = start + line.len();
            let long = line.trim_end().strip_prefix(LINE.0);
            let long = long.and_then(|line| line.strip_suffix(LINE.1)?.parse().ok());
            if let Some(long) = long {
                let mut rest = output[text..].char_indices();
                let end = rest.nth(long).map_or(output.len(), |(end, _)| text + end);
                return Some(start..end);
            }
            start = text;
        }
        None
    }
}

/// The field of an answer that holds what the command printed.
const PRINTED: &str = "stdout";
/// The field that names the file where Claude Code wrote the output itself.
const WRITTEN: &str = "persistedOutputPath";

/// What a command answered, each field as it came. Whoever replaces it gives all of them back, also one that a later Claude
/// Code adds: it takes no answer of another shape.
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Answered(BTreeMap<String, Box<RawValue>>);

impl Answered {
    /// What the command printed.
    fn printed(&self) -> Option<String> {
        serde_json::from_str(self.0.get(PRINTED)?.get()).ok()
    }

    /// The same answer of a command that printed `text`.
    fn printing(mut self, text: &str) -> Option<Answered> {
        self.0.insert(PRINTED.to_owned(), to_raw_value(text).ok()?);
        Some(self)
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

    /// Whether the command line starts `co`.
    fn starts_co(&self) -> bool {
        let mut words = self.tool_input.typed();
        words.any(|word| word.rsplit('/').next() == Some("co"))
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
    /// for one that Claude Code wrote to a file, and where nothing is written.
    pub(crate) fn of(text: &str) -> Option<Long> {
        if text.len() <= Printed::LEAST {
            return None;
        }
        let input: LongInput = serde_json::from_str(text).ok()?;
        let is_told = input.tool_response.0.contains_key(WRITTEN);
        if input.tool_name != "Bash"
            || input.hook_event_name != Event::PostToolUse
            || is_told
        {
            return None;
        }
        let file = input.file()?;
        let output = input.tool_response.printed()?;
        let whole = input.starts_co().then(|| Whole::first(&output)).flatten();
        let cut = Long::cut(&output, whole, &file)?;
        let written = Kept(&file).replace(output.as_bytes());
        written
            .inspect_err(|error| {
                tracing::warn!(file = %file.display(), %error, "co hook post: a long output has no file, so it stands whole");
            })
            .ok()?;
        Some(Long {
            answered: input.tool_response.printing(&cut)?,
            file,
        })
    }

    /// `output` as the conversation reads it, `whole` as it is and the beginning alone of a long part around it; none where
    /// all around it is short.
    fn cut(output: &str, whole: Option<Range<usize>>, file: &Path) -> Option<String> {
        let whole = whole.unwrap_or(output.len()..output.len());
        let (before, behind) = (&output[..whole.start], &output[whole.end..]);
        let around = before.chars().count() + behind.chars().count();
        if around <= Printed::LEAST {
            return None;
        }
        let beginning = |part: &str| -> String {
            let cut = part.char_indices().nth(BEGINNING);
            let (stays, more) = match cut {
                Some((at, _)) => (
                    &part[..at],
                    Cow::Owned(format!(
                        "\n[… {} more characters]\n",
                        part[at..].chars().count()
                    )),
                ),
                None => (part, Cow::Borrowed("")),
            };
            format!("{stays}{more}")
        };
        Some(format!(
            "{}{}{}\nThis output is too long to stand here. All of it: {}",
            beginning(before),
            &output[whole],
            beginning(behind),
            file.display()
        ))
    }
}
