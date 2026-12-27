//! A prompt cut at its headings, as the page shows it.

use co_core::{
    Headed as _,
    Repo,
};
use co_shown::{
    Line,
    PageScreen,
    Passage,
};
use serde::{
    Deserialize,
    Serialize,
};

/// One heading of a prompt with the text below it, up to the next heading of any level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptPart {
    /// The heading's depth, 1 to 6; 0 for what stands before the first one.
    pub depth: usize,
    /// The heading; none for what stands before the first one, and for a part that is held back.
    pub title: Option<Line>,
    /// The text as the file has it, less the heading; none where the part is held back.
    pub text: Option<Passage>,
}

/// A part as the file has it.
struct Written<'p> {
    depth: usize,
    title: &'p str,
    text: Vec<&'p str>,
}

impl<'p> Written<'p> {
    /// The parts of `prompt`. A `#` inside a block of code starts none.
    fn all(prompt: &'p str) -> Vec<Written<'p>> {
        let mut parts = vec![Written {
            depth: 0,
            title: "",
            text: Vec::new(),
        }];
        let mut code: Option<&str> = None;
        for line in prompt.lines() {
            let fence = fence(line);
            match (code, heading(line)) {
                (None, Some((depth, title))) => parts.push(Written {
                    depth,
                    title,
                    text: Vec::new(),
                }),
                _ => {
                    if let Some(part) = parts.last_mut() {
                        part.text.push(line);
                    }
                }
            }
            code = match (code, fence) {
                (None, fence) => fence,
                (Some(open), Some(shut))
                    if shut.starts_with(open) && line.trim() == shut =>
                {
                    None
                }
                (open, _) => open,
            };
        }
        parts.retain(|part| {
            part.depth > 0 || part.text.iter().any(|line| !line.trim().is_empty())
        });
        parts
    }
}

/// The depth and the words of `line`, a heading.
fn heading(line: &str) -> Option<(usize, &str)> {
    let words = line.trim_start_matches('#');
    let depth = line.len() - words.len();
    let starts = words.is_empty() || words.starts_with([' ', '\t']);
    ((1..=6).contains(&depth) && starts).then(|| (depth, words.trim()))
}

/// The marks by which `line` opens or shuts a block of code.
fn fence(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let mark = line
        .chars()
        .next()
        .filter(|mark| matches!(mark, '`' | '~'))?;
    let end = line.find(|c| c != mark).unwrap_or(line.len());
    (end >= 3).then(|| &line[..end])
}

impl PromptPart {
    /// The parts of `prompt` past its file's head, each judged whole with its heading and those above it. One that names
    /// what the page never shows, or holds a credential, keeps its place alone.
    pub(crate) fn all(
        prompt: &str,
        screen: &PageScreen,
        repos: &[Repo],
    ) -> Vec<PromptPart> {
        let mut above: Vec<(usize, &str)> = Vec::new();
        let part = |Written { depth, title, text }| {
            above.retain(|(upper, _)| *upper < depth);
            above.push((depth, title));
            let titles: Vec<&str> = above.iter().map(|(_, title)| *title).collect();
            let text =
                Passage::of(text.join("\n").trim_matches('\n'), &titles, screen, repos)
                    .ok();
            // A heading that holds a credential takes its text with it.
            let shown = title.is_empty() || Line::of(title, screen, repos).is_ok();
            let text = text.filter(|_| shown);
            PromptPart {
                depth,
                title: text
                    .as_ref()
                    .and_then(|_| Line::of(title, screen, repos).ok()),
                text,
            }
        };
        Written::all(prompt.past_head())
            .into_iter()
            .map(part)
            .collect()
    }

    /// This part, held back.
    pub(crate) fn held(self) -> PromptPart {
        PromptPart {
            title: None,
            text: None,
            ..self
        }
    }

    /// What a reader sees of it.
    pub(crate) fn texts(&self) -> impl Iterator<Item = &str> {
        let title = self.title.as_ref().map(Line::as_str);
        title
            .into_iter()
            .chain(self.text.as_ref().map(Passage::as_str))
    }
}
