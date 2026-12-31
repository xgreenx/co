//! The text of the page in which the toolchain tells the notices of Rust's library.

use thiserror::Error;

/// A page with something that is not read here.
#[derive(Debug, Error)]
pub enum Unread {
    /// A tag without its end.
    #[error("a tag has no end: <{0}")]
    Open(String),
    /// A tag that the page did not have when this was written.
    #[error("no tag is known by this name: <{0}")]
    Tag(String),
    /// A sign by a name, or by a number that no sign has.
    #[error("no sign is known by this name: &{0}")]
    Sign(String),
}

/// The tags of the page. Each is left out of the text, and what stands in it stays.
const TAGS: [&str; 20] = [
    "!doctype", "a", "b", "body", "code", "details", "div", "h1", "h2", "h3", "head",
    "html", "li", "meta", "p", "pre", "summary", "title", "ul", "br",
];

/// The text of `page` without its tags, scripts and styles, with one empty line at most between two others.
pub(crate) fn text(page: &str) -> Result<String, Unread> {
    let mut text = String::new();
    let mut hidden = false;
    let mut pieces = page.split('<');
    text.push_str(&signs(pieces.next().unwrap_or_default())?);
    for piece in pieces {
        let (tag, after) = piece
            .split_once('>')
            .ok_or_else(|| Unread::Open(start(piece)))?;
        let name = tag.split_whitespace().next().unwrap_or_default();
        match name.to_ascii_lowercase().as_str() {
            "script" | "style" => hidden = true,
            "/script" | "/style" => hidden = false,
            _ if hidden => {}
            name if TAGS.contains(&name.trim_matches('/')) => {}
            name => return Err(Unread::Tag(name.to_owned())),
        }
        if !hidden {
            text.push_str(&signs(after)?);
        }
    }
    Ok(closed_up(&text).trim().to_owned())
}

/// The first letters of `text`, for a line that tells of it.
fn start(text: &str) -> String {
    text.chars().take(20).collect()
}

/// `text` with each sign that it names in place of the name.
fn signs(text: &str) -> Result<String, Unread> {
    let mut pieces = text.split('&');
    let mut whole = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let named = piece
            .split_once(';')
            .and_then(|(name, after)| Some((sign(name)?, after)));
        let (sign, after) = named.ok_or_else(|| Unread::Sign(start(piece)))?;
        whole.push(sign);
        whole.push_str(after);
    }
    Ok(whole)
}

/// The sign that stands as `&<name>;` in a page.
fn sign(name: &str) -> Option<char> {
    match name {
        "amp" => return Some('&'),
        "apos" => return Some('\''),
        "gt" => return Some('>'),
        "lt" => return Some('<'),
        "quot" => return Some('"'),
        _ => {}
    }
    let number = name.strip_prefix('#')?;
    let number = match number.strip_prefix(['x', 'X']) {
        Some(number) => u32::from_str_radix(number, 16),
        None => number.parse(),
    };
    char::from_u32(number.ok()?)
}

/// `text` with one empty line in place of several, those of spaces among them.
fn closed_up(text: &str) -> String {
    let mut whole = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((line, after)) = rest.split_once('\n') {
        whole.push_str(line);
        let blank = after.len() - after.trim_start().len();
        rest = match after[..blank].rfind('\n') {
            Some(last) => {
                whole.push_str("\n\n");
                &after[last + 1..]
            }
            None => {
                whole.push('\n');
                after
            }
        };
    }
    whole + rest
}
