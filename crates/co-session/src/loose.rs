//! A transcript line read as JSON, the way Python's `json.loads` reads it.

use serde::de::DeserializeOwned;

/// A transcript line's bytes, one JSON entry.
#[derive(Clone, Copy)]
pub(crate) struct JsonLine<'a>(pub(crate) &'a [u8]);

impl JsonLine<'_> {
    /// The line read as Python's `json.loads` reads it. Python reads a lone surrogate escape, which JavaScript writes
    /// for a text cut inside a pair, and serde refuses it, so a line that does not parse is read once more with each
    /// one replaced.
    pub(crate) fn parse<T: DeserializeOwned>(self) -> serde_json::Result<T> {
        serde_json::from_slice(self.0).or_else(|error| match error.is_syntax().then(|| self.unpaired()).flatten() {
            Some(replaced) => serde_json::from_slice(&replaced),
            None => Err(error),
        })
    }

    /// The line with each lone surrogate escape (`\ud800` without its pair) replaced by `\ufffd`; none when it holds
    /// none.
    fn unpaired(self) -> Option<Vec<u8>> {
        let JsonLine(line) = self;
        let surrogate = |at: usize| {
            let hex = line.get(at..at + 4)?;
            let code = u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
            (0xD800..=0xDFFF).contains(&code).then_some(code)
        };
        let mut replaced = Vec::with_capacity(line.len());
        let mut changed = false;
        let mut at = 0;
        while at < line.len() {
            if line[at] != b'\\' {
                replaced.push(line[at]);
                at += 1;
                continue;
            }
            if line.get(at + 1) != Some(&b'u') {
                replaced.extend_from_slice(&line[at..(at + 2).min(line.len())]);
                at += 2;
                continue;
            }
            match surrogate(at + 2) {
                Some(0xD800..=0xDBFF)
                    if line.get(at + 6..at + 8) == Some(br"\u")
                        && surrogate(at + 8).is_some_and(|low| low >= 0xDC00) =>
                {
                    replaced.extend_from_slice(&line[at..at + 12]);
                    at += 12;
                }
                Some(_) => {
                    replaced.extend_from_slice(br"\ufffd");
                    changed = true;
                    at += 6;
                }
                None => {
                    replaced.extend_from_slice(&line[at..(at + 2).min(line.len())]);
                    at += 2;
                }
            }
        }
        changed.then_some(replaced)
    }
}
