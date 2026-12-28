//! A regular expression that is read at once, and built only for a text that can hold it.

use std::sync::OnceLock;

use regex::Regex;
use regex_syntax::hir::{
    Hir,
    HirKind,
};

/// A text that is no regular expression.
pub(crate) type SoughtError = Box<regex_syntax::Error>;

/// A regular expression. To build it takes far longer than to read it, and few texts of a conversation hold its words.
#[derive(Debug)]
pub(crate) struct Sought {
    /// As the table writes it.
    written: String,
    /// The words of which each match holds one; none where a match can do without any.
    words: Option<Vec<String>>,
    /// The built one; none where it is too large to build.
    built: OnceLock<Option<Regex>>,
}

impl Sought {
    /// The expression `written`.
    pub(crate) fn of(written: &str) -> Result<Sought, SoughtError> {
        Ok(Sought {
            written: written.to_owned(),
            words: regex_syntax::parse(written)?.words(),
            built: OnceLock::new(),
        })
    }

    /// Builds it.
    pub(crate) fn builds(&self) -> Result<(), regex::Error> {
        Regex::new(&self.written).map(drop)
    }

    /// Whether `text` holds a match.
    pub(crate) fn is_in(&self, text: &str) -> bool {
        let can = self
            .words
            .as_ref()
            .is_none_or(|words| words.iter().any(|word| text.contains(word)));
        can && self
            .built()
            .is_some_and(|expression| expression.is_match(text))
    }

    fn built(&self) -> Option<&Regex> {
        let build = || {
            Regex::new(&self.written)
                .inspect_err(|error| {
                    tracing::warn!(%error, expression = self.written, "a trigger's expression is not built");
                })
                .ok()
        };
        self.built.get_or_init(build).as_ref()
    }
}

/// What an expression asks of a text.
trait Asks {
    /// Words of which each match holds one; none where a match can do without any.
    fn words(&self) -> Option<Vec<String>>;
}

impl Asks for Hir {
    fn words(&self) -> Option<Vec<String>> {
        match self.kind() {
            HirKind::Literal(literal) => {
                Some(vec![String::from_utf8(literal.0.to_vec()).ok()?])
            }
            HirKind::Capture(capture) => capture.sub.words(),
            HirKind::Repetition(repeated) if repeated.min > 0 => repeated.sub.words(),
            // Each part is in a match: the one whose shortest word is longest tells most texts apart.
            HirKind::Concat(parts) => parts
                .iter()
                .filter_map(Asks::words)
                .max_by_key(|words| words.iter().map(String::len).min()),
            HirKind::Alternation(ways) => {
                let words: Option<Vec<_>> = ways.iter().map(Asks::words).collect();
                words.map(|words| words.concat())
            }
            HirKind::Repetition(_)
            | HirKind::Empty
            | HirKind::Class(_)
            | HirKind::Look(_) => None,
        }
    }
}
