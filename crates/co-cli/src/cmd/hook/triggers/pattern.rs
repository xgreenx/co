//! What a trigger looks for in one text, and how the table writes it.

use std::iter;

use regex::Regex;
use serde::Deserialize;

/// What a trigger looks for in one text: a regular expression, others the text must hold too, and those it must not.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Written")]
pub struct Pattern {
    /// The one found.
    find: Regex,
    /// Those the same text holds too.
    also: Vec<Regex>,
    /// Those the same text holds none of.
    unless: Vec<Regex>,
}

impl Pattern {
    /// The pattern of these regular expressions.
    pub fn new(
        find: &str,
        also: &[String],
        unless: &[String],
    ) -> Result<Pattern, regex::Error> {
        let all = |texts: &[String]| {
            texts
                .iter()
                .map(|text| Regex::new(text))
                .collect::<Result<_, _>>()
        };
        Ok(Pattern {
            find: Regex::new(find)?,
            also: all(also)?,
            unless: all(unless)?,
        })
    }

    /// Whether `text` holds it.
    pub(crate) fn is_in(&self, text: &str) -> bool {
        iter::once(&self.find)
            .chain(&self.also)
            .all(|held| held.is_match(text))
            && !self.unless.iter().any(|barred| barred.is_match(text))
    }
}

/// A pattern as the table writes it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    /// One regular expression.
    Plain(String),
    /// One with what must stand beside it and what must not.
    Narrowed(Narrowed),
}

/// A pattern with what must stand beside it and what must not.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Narrowed {
    /// The regular expression found.
    find: String,
    /// Those the same text holds too.
    #[serde(default)]
    also: Vec<String>,
    /// Those the same text holds none of.
    #[serde(default)]
    unless: Vec<String>,
}

impl TryFrom<Written> for Pattern {
    type Error = regex::Error;

    fn try_from(written: Written) -> Result<Pattern, regex::Error> {
        match written {
            Written::Plain(find) => Pattern::new(&find, &[], &[]),
            Written::Narrowed(Narrowed { find, also, unless }) => {
                Pattern::new(&find, &also, &unless)
            }
        }
    }
}
