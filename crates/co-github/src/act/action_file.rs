//! What a workflow or an action of a repository reads of who started its run, and the workflows of others that it calls.

use std::iter;

use yaml_rust2::{
    ScanError,
    Yaml,
    YamlLoader,
};

/// The field of GitHub's context that names who started a run's attempt, which a start again by another login changes.
const STARTER: &str = "triggering_actor";
/// The variable that gives a step's script the same name. It stands here in two pieces, so that this repository's own
/// files name it nowhere and its runs start again.
pub const STARTER_VARIABLE: &str = concat!("GITHUB_TRIGGERING", "_ACTOR");
/// GitHub's context.
const CONTEXT: &str = "github";
/// The keys whose whole value is an expression, with or without its braces.
const CONDITIONS: [&str; 3] = ["if", "pre-if", "post-if"];
/// The keys of a step's script: its own, and the one that `actions/github-script` takes it under.
const SCRIPTS: [&str; 2] = ["run", "script"];
/// What opens and closes an expression in a text.
const OPENS: &str = "${{";
const CLOSES: &str = "}}";

/// Why a text is no workflow or action.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoActionFile {
    /// It is no YAML.
    #[error("it is no YAML: {0}")]
    Yaml(#[from] ScanError),
    /// It is YAML without a field.
    #[error("it has no fields, as a workflow or an action has")]
    NoFields,
}

/// A workflow or an action, read from its YAML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionFile(Vec<Yaml>);

impl ActionFile {
    /// Whether the file at `path` of a repository is a workflow, or an action, which may stand in any folder.
    pub fn stands_at(path: &str) -> bool {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let workflow = folder == ".github/workflows"
            && [".yml", ".yaml"].iter().any(|end| name.ends_with(end));
        workflow || ["action.yml", "action.yaml"].contains(&name)
    }

    /// The one that `text` holds.
    pub fn read(text: &str) -> Result<ActionFile, NoActionFile> {
        let file = YamlLoader::load_from_str(text)?;
        // Such as the path that a link holds in place of a file.
        if file.iter().any(|part| part.as_hash().is_none()) {
            return Err(NoActionFile::NoFields);
        }
        Ok(ActionFile(file))
    }

    /// Whether it reads who started the run: by an expression, one that takes the whole of GitHub's context or a field of
    /// it by a computed name included, or in a step's script.
    pub fn reads_starter(&self) -> bool {
        self.texts().any(|(key, text)| {
            if key.is_some_and(|key| CONDITIONS.contains(&key)) {
                return Expression::whole(text).reads_starter();
            }
            // A script is of any language, so nothing but its words tells what it reads.
            let words = text.to_ascii_lowercase();
            words.contains(&STARTER_VARIABLE.to_ascii_lowercase())
                || key.is_some_and(|key| SCRIPTS.contains(&key))
                    && words.contains(STARTER)
                || Expression::each(text).any(|expression| expression.reads_starter())
        })
    }

    /// The workflows of named repositories that its jobs call, each as `<owner>/<repo>/.github/workflows/<file>@<ref>`.
    pub fn calls(&self) -> impl Iterator<Item = &str> {
        let jobs = self.0.iter().filter_map(|file| file["jobs"].as_hash());
        let called = jobs.flatten().filter_map(|(_, job)| job["uses"].as_str());
        called.filter(|called| !called.starts_with("./"))
    }

    /// Each text in it, with the key that it is the value of; a key is a text of its own.
    fn texts(&self) -> impl Iterator<Item = (Option<&str>, &str)> {
        let mut left: Vec<(Option<&str>, &Yaml)> =
            self.0.iter().map(|file| (None, file)).collect();
        iter::from_fn(move || {
            loop {
                let (key, value) = left.pop()?;
                match value {
                    Yaml::String(text) => return Some((key, text.as_str())),
                    Yaml::Array(items) => {
                        left.extend(items.iter().map(|item| (key, item)));
                    }
                    Yaml::Hash(fields) => {
                        left.extend(fields.keys().map(|name| (None, name)));
                        left.extend(
                            fields.iter().map(|(name, field)| (name.as_str(), field)),
                        );
                    }
                    _ => {}
                }
            }
        })
    }
}

/// One word of an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word<'a> {
    /// A name, a number or a keyword.
    Name(&'a str),
    /// A text in quotes, a quote in it doubled as it stands.
    Text(&'a str),
    /// Any other sign.
    Sign(char),
}

/// An expression of GitHub's, as its words.
struct Expression<'a>(Vec<Word<'a>>);

impl<'a> Expression<'a> {
    /// The one that is all of `text`.
    fn whole(text: &'a str) -> Expression<'a> {
        let mut left = text;
        Expression(iter::from_fn(|| Expression::next(&mut left)).collect())
    }

    /// Each that stands in `text` between its braces.
    fn each(text: &'a str) -> impl Iterator<Item = Expression<'a>> {
        let mut left = text;
        iter::from_fn(move || {
            left = left.split_once(OPENS)?.1;
            let words = iter::from_fn(|| match left.trim_start().strip_prefix(CLOSES) {
                Some(_) => None,
                None => Expression::next(&mut left),
            });
            Some(Expression(words.collect()))
        })
    }

    /// Takes the next word off `left`; none at its end.
    fn next(left: &mut &'a str) -> Option<Word<'a>> {
        let text = left.trim_start();
        let first = text.chars().next()?;
        let (word, rest) = if first == '\'' {
            let inside = &text[1..];
            let end = Expression::quote_ends(inside);
            (Word::Text(&inside[..end]), inside.get(end + 1..))
        } else {
            let named = |sign: char| sign.is_alphanumeric() || "_-".contains(sign);
            let end = text.find(|sign| !named(sign)).unwrap_or(text.len());
            match end {
                0 => (Word::Sign(first), text.get(first.len_utf8()..)),
                end => (Word::Name(&text[..end]), text.get(end..)),
            }
        };
        *left = rest.unwrap_or_default();
        Some(word)
    }

    /// Where the text in quotes that `inside` begins with ends: at the first quote that is not doubled.
    fn quote_ends(inside: &str) -> usize {
        let mut from = 0;
        while let Some(at) = inside[from..].find('\'') {
            let quote = from + at;
            if !inside[quote + 1..].starts_with('\'') {
                return quote;
            }
            from = quote + 2;
        }
        inside.len()
    }

    /// Whether it names the field of who started the run, or takes GitHub's context by anything but the name of a field.
    fn reads_starter(&self) -> bool {
        let words = &self.0;
        let after = |at: usize| words.get(at).copied();
        words.iter().enumerate().any(|(at, word)| match word {
            Word::Name(name) | Word::Text(name) if name.eq_ignore_ascii_case(STARTER) => {
                true
            }
            Word::Name(name) if name.eq_ignore_ascii_case(CONTEXT) => {
                let of_another = at
                    .checked_sub(1)
                    .is_some_and(|before| after(before) == Some(Word::Sign('.')));
                let field = matches!(
                    (after(at + 1), after(at + 2), after(at + 3)),
                    (Some(Word::Sign('.')), Some(Word::Name(_)), _)
                        | (
                            Some(Word::Sign('[')),
                            Some(Word::Text(_)),
                            Some(Word::Sign(']'))
                        )
                );
                !of_another && !field
            }
            _ => false,
        })
    }
}
