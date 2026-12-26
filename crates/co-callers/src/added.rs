//! What a change adds, read from the text at its head: the index does not know it yet.

use crate::{
    Place,
    contracts,
    script,
    symbol::bare,
};
use co_core::{
    pattern,
    regex::Regex,
};
use std::sync::LazyLock;

static ITEM: LazyLock<Regex> = pattern!(
    r"^\s*(?:pub(?:\([^)]*\))? )?(?:(?:const )?(?:async )?(?:unsafe )?fn|const|static(?: mut)?|(struct|enum|union|trait|type)) (\w+)"
);

/// A function, a constant or a type that a change adds.
#[derive(Debug)]
pub(crate) struct Added {
    /// Its name below its package, as the index will write it.
    pub(crate) name: String,
    /// Where it stands at the head.
    pub(crate) at: Place,
    /// Its first line there, its comment's.
    pub(crate) first: u32,
    /// Its last line there.
    pub(crate) last: u32,
    /// Whether it is a type or a trait.
    pub(crate) is_type: bool,
    /// Whether it is a function that other crates may call.
    pub(crate) is_offered: bool,
    /// The type of the `impl` around it.
    pub(crate) of: Option<String>,
    /// The trait of that `impl`.
    pub(crate) implements: Option<String>,
    /// Whether a trait declares it.
    pub(crate) is_declared: bool,
}

/// The name of the function, the constant or the type that begins on `line` of `file`.
pub(crate) fn defines<'l>(file: &str, line: &'l str) -> Option<&'l str> {
    if script::is_script(file) {
        return script::defines(line).map(|(name, _)| name);
    }
    if contracts::is_contract(file) {
        return contracts::defines(line);
    }
    Some(ITEM.captures(line)?.get(2)?.as_str())
}

impl Added {
    /// What begins on the line `line` of `file`, whose text at the head is `lines`.
    pub(crate) fn read(file: &str, lines: &[&str], line: u32) -> Option<Added> {
        let at = line.checked_sub(1)? as usize;
        let text = lines.get(at)?;
        // Contracts are read by their compiler alone.
        if contracts::is_contract(file) {
            return None;
        }
        if script::is_script(file) {
            return Added::of_script(file, lines, line);
        }
        let own = defines(file, text)?;
        let indent = indent(text);
        let one_line = text.trim_end().ends_with([';', '}']);
        let more = lines.iter().skip(at + 1).position(|line| {
            let closes =
                line.trim_start().starts_with('}') || line.trim_end().ends_with(';');
            closes && self::indent(line) <= indent
        });
        let first = line - u32::try_from(above(file, lines.get(..at)?)).ok()?;
        let last = if one_line { at } else { at + 1 + more? };
        let around = lines
            .iter()
            .take(at)
            .rev()
            .find(|line| !line.trim().is_empty() && self::indent(line) < indent);
        let (of, implements) = around.and_then(|line| header(line)).unzip();
        let is_declared = of.is_some()
            && around.is_some_and(|line| {
                let line = line.trim_start();
                !line.trim_start_matches("unsafe ").starts_with("impl")
            });
        let mut name = module(file);
        name.extend(of.clone());
        name.push(own.to_owned());
        Some(Added {
            name: name.join("::"),
            at: Place {
                file: file.to_owned(),
                line,
            },
            first,
            last: u32::try_from(last + 1).ok()?,
            is_type: ITEM.captures(text)?.get(1).is_some(),
            is_offered: is_public(text) && text.contains("fn "),
            of,
            implements: implements.flatten(),
            is_declared,
        })
    }

    /// Whether it is a trait's function, in the trait or in its `impl`: the one is called by the other.
    pub(crate) fn is_of_trait(&self) -> bool {
        self.is_declared || self.implements.is_some()
    }

    /// The same in a script.
    fn of_script(file: &str, lines: &[&str], line: u32) -> Option<Added> {
        let at = line.checked_sub(1)? as usize;
        let (own, is_type) = script::defines(lines.get(at)?)?;
        let comment = |line: &&&str| line.trim_start().starts_with(['/', '*']);
        let above = lines.iter().take(at).rev().take_while(comment).count();
        Some(Added {
            name: format!("{}::{own}", file.replace('/', "::")),
            at: Place {
                file: file.to_owned(),
                line,
            },
            first: line - u32::try_from(above).ok()?,
            last: u32::try_from(script::last(lines, at) + 1).ok()?,
            is_type,
            // A page is no library.
            is_offered: false,
            of: None,
            implements: None,
            is_declared: false,
        })
    }
}

/// Whether the line that names an item makes it public.
pub(crate) fn is_public(line: &str) -> bool {
    line.trim_start().starts_with("pub ")
}

/// The folder of the crate that `file` belongs to; empty for one at the top of the repository.
pub(crate) fn crate_folder(file: &str) -> &str {
    match file.split_once("src/") {
        Some((folder, _)) if folder.is_empty() || folder.ends_with('/') => folder,
        _ => "",
    }
}

/// How many of the last of `lines` are the documentation and the attributes of the item that follows them, an attribute
/// over several lines whole.
fn above(file: &str, lines: &[&str]) -> usize {
    let mut rest = lines;
    while let Some((last, before)) = rest.split_last() {
        let last = last.trim();
        if last.starts_with("///") || last.starts_with("#[") {
            rest = before;
            continue;
        }
        let inside =
            |line: &&&str| !line.trim().is_empty() && defines(file, line).is_none();
        let opens = before.iter().rev().take_while(inside);
        let opens = opens
            .map(|line| line.trim_start())
            .position(|line| line.starts_with("#["));
        match opens.and_then(|more| before.len().checked_sub(more + 1)) {
            Some(opens) if last.ends_with(']') => {
                rest = before.get(..opens).unwrap_or_default()
            }
            _ => break,
        }
    }
    lines.len() - rest.len()
}

/// How far `line` is set in.
pub(crate) fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The type and the trait of the `impl` that `line` opens, or the trait that it defines.
fn header(line: &str) -> Option<(String, Option<String>)> {
    let line = line.trim().trim_end_matches('{');
    let line = line.strip_prefix("unsafe ").unwrap_or(line);
    if let Some(rest) = line.strip_prefix("impl") {
        let rest = past_generics(rest);
        let rest = rest.split(" where ").next().unwrap_or(rest);
        return Some(match rest.split_once(" for ") {
            Some((implements, of)) => (
                bare(of.trim()).to_owned(),
                Some(bare(implements.trim()).to_owned()),
            ),
            None => (bare(rest.trim()).to_owned(), None),
        });
    }
    let name = line.split_once("trait ")?.1;
    let end = name
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(name.len());
    Some((name.get(..end)?.to_owned(), None))
}

/// `text` without the `<...>` that it begins with.
fn past_generics(text: &str) -> &str {
    let mut open = 0_usize;
    for (at, letter) in text.char_indices() {
        match letter {
            '<' => open += 1,
            '>' if !text.get(..at).is_some_and(|before| before.ends_with('-')) => {
                open = open.saturating_sub(1)
            }
            _ => {}
        }
        if open == 0 {
            return text
                .get(at + usize::from(letter == '>')..)
                .unwrap_or_default();
        }
    }
    text
}

/// The modules of `file` below its package.
fn module(file: &str) -> Vec<String> {
    let path = file.split_once("src/").map_or(file, |(_, path)| path);
    let path = path.trim_end_matches(".rs").trim_end_matches("/mod");
    let parts = path
        .split('/')
        .filter(|part| !matches!(*part, "lib" | "main"));
    parts.map(str::to_owned).collect()
}
