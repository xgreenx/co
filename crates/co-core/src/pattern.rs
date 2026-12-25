//! Fixed patterns, built at their first use, and one whose searches share their memory.

use std::fmt;
use std::sync::Mutex;

use regex::Error as RegexError;
use regex_automata::Input;
use regex_automata::meta::{BuildError, Cache, Regex};
use regex_automata::util::iter::Searcher;

use crate::Whole as _;

/// A pattern whose searches take turns at one scratch store. A [`regex::Regex`] keeps one for each of eight groups of
/// threads and one more for each search beside another, some MB each where the pattern holds `\w` or `(?i)`: too much
/// for a process that answers every call on a thread of its own.
pub struct Pattern {
    regex: Regex,
    scratch: Mutex<Cache>,
}

impl fmt::Debug for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pattern")
            .field("regex", &self.regex)
            .finish_non_exhaustive()
    }
}

impl Pattern {
    /// `pattern`, as [`regex::Regex::new`] reads it.
    pub fn new(pattern: &str) -> Result<Pattern, RegexError> {
        let regex = Regex::new(pattern).map_err(|error: BuildError| match error.size_limit() {
            Some(limit) => RegexError::CompiledTooBig(limit),
            None => RegexError::Syntax(
                error
                    .syntax_error()
                    .map_or_else(|| error.to_string(), ToString::to_string),
            ),
        })?;
        let scratch = Mutex::new(regex.create_cache());
        Ok(Pattern { regex, scratch })
    }

    /// Whether `text` holds a match.
    pub fn is_match(&self, text: &str) -> bool {
        self.regex
            .is_match_with(&mut self.scratch.lock().whole(), &Input::new(text))
    }

    /// The first match in `text` that `counts` by what its group `group` holds; one without that group counts.
    pub fn first<'t>(&self, text: &'t str, group: &str, counts: impl Fn(&'t str) -> bool) -> Option<&'t str> {
        let mut scratch = self.scratch.lock().whole();
        let mut found = self.regex.create_captures();
        let mut matches = Searcher::new(Input::new(text));
        while let Some(matched) = matches.advance(|input| {
            self.regex.search_captures_with(&mut scratch, input, &mut found);
            Ok(found.get_match())
        }) {
            let held = found.get_group_by_name(group).and_then(|group| text.get(group.range()));
            if held.is_none_or(&counts) {
                return text.get(matched.range());
            }
        }
        None
    }
}

/// A lazily built [`regex::Regex`] of a fixed pattern, for a `static`; `pattern!(bytes …)` builds one over bytes, and
/// `pattern!(shared …)` a [`Pattern`]. Clippy refuses a literal that is no pattern; any other expression that is none
/// panics at its first use.
#[macro_export]
macro_rules! pattern {
    (bytes $pattern:expr) => {
        ::std::sync::LazyLock::new(|| $crate::regex::bytes::Regex::new($pattern).expect("a valid pattern"))
    };
    (shared $pattern:expr) => {
        ::std::sync::LazyLock::new(|| $crate::Pattern::new($pattern).expect("a valid pattern"))
    };
    ($pattern:expr) => {
        ::std::sync::LazyLock::new(|| $crate::regex::Regex::new($pattern).expect("a valid pattern"))
    };
}
