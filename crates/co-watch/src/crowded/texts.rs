//! What an author reads who gets no place: how many are open, which request takes theirs in and why none does.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_github::OpenPull;

use super::help::Shared;
use crate::together::Misfit;

/// Why a change gets no request of its own.
pub(crate) struct NoPlace {
    /// How many requests are open.
    pub(crate) start: String,
    /// How many changes in line go before it, for one that does not stand there.
    pub(crate) ahead: String,
    /// What its author does instead.
    pub(crate) rest: String,
}

impl fmt::Display for NoPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NoPlace { start, ahead, rest } = self;
        write!(f, "{start}{ahead}{rest}")
    }
}

/// How far a request is that merges within minutes.
pub(crate) struct Through {
    /// How many reviews it has.
    pub(crate) reviews: usize,
    /// Whether these are all that it needs.
    pub(crate) all: bool,
    /// How many tenths of its tests are done.
    pub(crate) tenths: u8,
}

impl fmt::Display for Through {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Through {
            reviews,
            all,
            tenths,
        } = self;
        let of = if *all {
            "all of its reviews"
        } else {
            "its reviews"
        };
        write!(
            f,
            "{of} ({reviews} given) and its tests ({} % done)",
            tenths * 10
        )
    }
}

/// Why no open request takes a change in.
pub(crate) enum NoneTakes {
    /// It goes in by itself.
    OwnWord,
    /// It changes a workflow.
    Workflow,
    /// Each that it goes together with merges within minutes.
    Through,
    /// It goes together with none that takes another in; there is none such where this is empty.
    Misfits(BTreeSet<Misfit>),
}

impl fmt::Display for NoneTakes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoneTakes::OwnWord => {
                f.write_str("Yours goes in by itself, so it goes into none of them")
            }
            NoneTakes::Workflow => f.write_str(
                "Yours changes a workflow, whose files no join pushes, so it goes into none of them",
            ),
            NoneTakes::Through => f.write_str(
                "Each that takes another in merges within minutes, and a join would start its reviews and tests anew: a \
                 place comes free soon",
            ),
            NoneTakes::Misfits(why) if why.is_empty() => {
                f.write_str("None of them takes yours in: each goes in by itself")
            }
            NoneTakes::Misfits(why) => {
                let why: Vec<String> = why.iter().map(Misfit::to_string).collect();
                write!(f, "None of them takes yours in: {}", why.join("; "))
            }
        }
    }
}

/// The request a change is best joined with.
pub(crate) struct Nearest<'l> {
    pub(crate) into: &'l OpenPull,
    /// The files both change.
    pub(crate) shared: Shared<'l>,
    /// Who goes on with it, by name.
    pub(crate) author: Option<&'l str>,
    /// The row it is for, where its author reads a message.
    pub(crate) piece: Option<String>,
}

impl Nearest<'_> {
    /// How the member `asker` puts their change into it: into a draft at once, as nobody reads it yet.
    pub(crate) fn joins(&self, asker: &str) -> String {
        let link = &self.into.pr;
        if self.into.draft {
            return format!(
                "Yours goes into the draft {self}. Do it now: `co pr join {link}`, from the folder of your branch, puts your \
                 commits onto its branch and tells its author. A draft takes in a change of any feature and size, so nobody is \
                 asked first"
            );
        }
        let other = self.author.filter(|author| *author != asker);
        let ask = other.zip(self.piece.as_ref());
        let ask = ask.map_or_else(String::new, |(author, piece)| {
            format!(
                "ask {author} first, by `co msg send {piece} --ask --body-file -`: a yes, or why not, comes within minutes. Then "
            )
        });
        format!(
            "To put yours into one, the nearest is {self}: {ask}`co pr join {link}`, from the folder of your branch, puts your \
             commits onto its branch"
        )
    }
}

impl fmt::Display for Nearest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.into.pr, self.into.title)?;
        if let Some(author) = self.author {
            write!(f, ", {author}'s")?;
        }
        write!(f, ", which {}", self.shared)
    }
}
