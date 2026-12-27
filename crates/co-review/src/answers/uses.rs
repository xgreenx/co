//! The names that a change takes away or alters and that scripts, workflows, settings and texts use, as its author and its
//! reviewers are told them.

use std::fmt;

use co_callers::{
    FileNames,
    Found,
    NameKind,
    Used,
};

/// How many of the lines that use a name are told.
const TOLD: usize = 3;

/// The names of a change that are used outside the code, at most `most` of them told by name.
#[derive(Debug)]
pub(crate) struct ToldUses {
    pub(crate) found: Found,
    pub(crate) most: usize,
}

impl fmt::Display for ToldUses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Found {
            used,
            too_many,
            not_known,
            read,
            unseen,
            unread,
        } = &self.found;
        if let Some(why) = not_known {
            writeln!(
                f,
                "nobody can tell who uses the names of {}: {why}.",
                FileNames(read)
            )?;
        }
        if !unseen.is_empty() {
            writeln!(
                f,
                "nobody can tell who uses the names of {}: no crate that was compiled holds them.",
                FileNames(unseen)
            )?;
        }
        if !unread.is_empty() {
            writeln!(
                f,
                "nobody can tell who uses the names of {}: co reads those of Rust alone.",
                FileNames(unread)
            )?;
        }
        if let Some(names) = too_many {
            writeln!(
                f,
                "nobody looked who uses {names} of the change: they are too many."
            )?;
        }
        if used.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "used outside the code, so look whether each place still holds; `co callers uses` tells them all:"
        )?;
        // One that is gone breaks whoever uses it.
        let (gone, altered): (Vec<_>, Vec<_>) = used.iter().partition(|used| used.gone);
        for used in gone.into_iter().chain(altered).take(self.most) {
            ToldUse(used).fmt(f)?;
        }
        match used.len().saturating_sub(self.most) {
            0 => Ok(()),
            more => writeln!(f, "- names beside these: {more}"),
        }
    }
}

/// A name and the first lines that use it.
struct ToldUse<'u>(&'u Used);

impl fmt::Display for ToldUse<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Used {
            kind,
            name,
            gone,
            at,
            uses,
            ..
        } = self.0;
        let kind = match kind {
            NameKind::Command => "command",
            NameKind::Option => "option",
            NameKind::Field => "field",
            NameKind::Word => "word",
        };
        let is = if *gone { "gone" } else { "altered" };
        write!(f, "- the {kind} `{name}` ({at}) is {is}:")?;
        for (nth, one) in uses.iter().take(TOLD).enumerate() {
            let comma = if nth == 0 { "" } else { "," };
            write!(f, "{comma} {one}")?;
        }
        match uses.len().saturating_sub(TOLD) {
            0 => writeln!(f),
            more => writeln!(f, " and {more} more"),
        }
    }
}
