//! Text with places for values: `$name` and `${name}` stand for a value and `$$` for a `$`.

use std::convert::Infallible;

use thiserror::Error;

/// Why a template cannot be filled in strictly.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TemplateError {
    /// A name the values do not hold.
    #[error("no value for ${0} in the template")]
    Missing(String),
    /// A `$` that opens no name, at this line and column.
    #[error("invalid placeholder in the template: line {line}, col {col}")]
    Invalid {
        /// The placeholder's line, from 1.
        line: usize,
        /// Its column, from 1.
        col: usize,
    },
}

/// A template's text.
#[derive(Clone, Copy, Debug)]
pub struct Template<'t>(pub &'t str);

impl Template<'_> {
    /// The text with each name `values` holds filled in, and every other placeholder as written.
    pub fn safe_substitute(&self, values: &[(&str, &str)]) -> String {
        let filled =
            self.fill::<Infallible>(|name| Ok(Template::value(values, name)), |_| Ok(()));
        match filled {
            Ok(text) => text,
            Err(never) => match never {},
        }
    }

    /// Whether the text has a place for `name`, as `$name` or `${name}`.
    pub fn holds(&self, name: &str) -> bool {
        let found = self.fill(
            |placed| if placed == name { Err(()) } else { Ok(None) },
            |_| Ok(()),
        );
        found.is_err()
    }

    /// The text with every name filled in: a name `values` lacks, or a `$` opening no name, is an error.
    pub fn substitute(&self, values: &[(&str, &str)]) -> Result<String, TemplateError> {
        self.fill(
            |name| match Template::value(values, name) {
                Some(value) => Ok(Some(value)),
                None => Err(TemplateError::Missing(name.to_owned())),
            },
            |at| Err(self.invalid(at)),
        )
    }

    /// The value `values` holds for `name`.
    fn value<'v>(values: &[(&str, &'v str)], name: &str) -> Option<&'v str> {
        values
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    }

    /// The text with each name `value` answers filled in; a name it answers None for, and a `$` at a byte `bare`
    /// passes, stay as written.
    fn fill<'v, E>(
        &self,
        value: impl Fn(&str) -> Result<Option<&'v str>, E>,
        bare: impl Fn(usize) -> Result<(), E>,
    ) -> Result<String, E> {
        let mut out = String::with_capacity(self.0.len());
        let mut rest = self.0;
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            if let Some(tail) = after.strip_prefix('$') {
                out.push('$');
                rest = tail;
                continue;
            }
            let filled = match Template::name(after) {
                Some((name, tail)) => value(name)?.map(|value| (value, tail)),
                None => {
                    bare(self.0.len() - rest.len() + at)?;
                    None
                }
            };
            match filled {
                Some((value, tail)) => {
                    out.push_str(value);
                    rest = tail;
                }
                None => {
                    out.push('$');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        Ok(out)
    }

    /// The name `after`, the text past a `$`, opens as `name` or `{name}`, and the text past it; None when it opens
    /// none: a name is a letter or `_`, then letters, digits and `_`.
    fn name(after: &str) -> Option<(&str, &str)> {
        let end = |text: &str| {
            text.find(|c: char| c != '_' && !c.is_ascii_alphanumeric())
                .unwrap_or(text.len())
        };
        let (name, tail) = match after.strip_prefix('{') {
            Some(braced) => {
                let (name, tail) = braced.split_at(end(braced));
                (name, tail.strip_prefix('}')?)
            }
            None => after.split_at(end(after)),
        };
        name.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
            .then_some((name, tail))
    }

    /// The error for a `$` at byte `at` that opens no name.
    fn invalid(&self, at: usize) -> TemplateError {
        let before = &self.0[..at];
        TemplateError::Invalid {
            line: before.matches('\n').count() + 1,
            col: before.len() - before.rfind('\n').map_or(0, |n| n + 1) + 1,
        }
    }
}
