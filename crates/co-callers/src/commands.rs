//! The commands of a program that clap reads, by the types that hold their arguments.

use crate::{
    build::Code,
    names::Reads as _,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};

/// The words of each command, by the symbol of the type whose methods run it.
pub(crate) struct Commands<'c, 's> {
    code: &'c Code<'s>,
    words: BTreeMap<&'s str, String>,
    seen: BTreeSet<&'s str>,
}

impl<'c, 's> Commands<'c, 's> {
    /// The commands in `code`, from the types down that clap's `Parser` reads.
    pub(crate) fn of(code: &'c Code<'s>) -> BTreeMap<&'s str, String> {
        let mut commands = Commands {
            code,
            words: BTreeMap::new(),
            seen: BTreeSet::new(),
        };
        // One that a test defines may read a part of the commands as if it were all.
        let parsers = || {
            code.derives("Parser")
                .filter(|parser| !code.is_test(parser))
        };
        // One that another type holds is reached through that one, which knows its word.
        let held: BTreeSet<&str> = parsers()
            .chain(code.derives("Subcommand"))
            .flat_map(|holds| code.types_in(holds).filter(move |held| *held != holds))
            .collect();
        let (inner, outer): (Vec<_>, Vec<_>) =
            parsers().partition(|parser| held.contains(parser));
        for parser in outer.into_iter().chain(inner) {
            commands.follow(parser, "");
        }
        commands.words
    }

    /// Whether the type `symbol` is a list of commands: each of its variants is one.
    fn lists(&self, symbol: &str) -> bool {
        let is = |wanted: &str| self.code.derives(wanted).any(|known| known == symbol);
        is("Subcommand") || is("Parser") && self.is_enum(symbol)
    }

    fn is_enum(&self, symbol: &str) -> bool {
        match self.code.known {
            Some(known) => known.shape(symbol).is_some_and(|shape| shape.is_enum),
            None => {
                let head = self.code.head(symbol);
                head.lines()
                    .last()
                    .is_some_and(|line| line.contains("enum "))
            }
        }
    }

    /// The command `variant`, whose name in the code is `name`, of those that the type `symbol` lists.
    fn command(&self, symbol: &str, variant: &str, name: &str) -> Command {
        if let Some(known) = self.code.known {
            let shape = known.shape(symbol);
            let variant = shape
                .and_then(|shape| shape.variants.iter().find(|one| one.name == name));
            return Command {
                word: match (shape, variant) {
                    (Some(shape), Some(variant)) => shape.command_word(variant),
                    _ => Some(kebab(name)),
                },
                holds_one: variant.is_some_and(|variant| {
                    variant.fields.iter().any(|field| field.name.is_none())
                }),
            };
        }
        let text = self.code.text(variant);
        let given = text
            .lines()
            .filter(|line| line.trim_start().starts_with("#[command("))
            .find_map(|line| line.split_once("name = \"")?.1.split('"').next());
        let word = || given.map_or_else(|| kebab(name), str::to_owned);
        Command {
            word: (!text.contains("command(flatten")).then(word),
            holds_one: text
                .lines()
                .any(|line| line.trim_start().starts_with(&format!("{name}("))),
        }
    }

    /// Takes in the commands below `words`, whose arguments the type `symbol` holds.
    fn follow(&mut self, symbol: &'s str, words: &str) {
        if !self.seen.insert(symbol) {
            return;
        }
        let code = self.code;
        if !self.lists(symbol) {
            self.words.insert(symbol, words.to_owned());
            let inner: Vec<_> = code
                .types_in(symbol)
                .filter(|inner| self.lists(inner))
                .collect();
            for inner in inner {
                self.follow(inner, words);
            }
            return;
        }
        for (variant, name) in code.variants(symbol) {
            let Command { word, holds_one } = self.command(symbol, variant, name);
            let own = match word {
                Some(word) => format!("{words} {word}"),
                None => words.to_owned(),
            };
            let own = own.trim_start();
            for inner in code.types_in(variant) {
                if holds_one || self.lists(inner) {
                    self.follow(inner, own);
                }
            }
            if !holds_one {
                self.words.entry(symbol).or_insert_with(|| words.to_owned());
            }
        }
    }
}

/// A command of a type that lists several.
struct Command {
    /// Its word; none where its own commands stand in its place.
    word: Option<String>,
    /// Whether another type holds its arguments.
    holds_one: bool,
}

/// The word that clap makes of a variant's name: `DryRun` is `dry-run`.
fn kebab(name: &str) -> String {
    let mut word = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !word.is_empty() {
            word.push('-');
        }
        word.extend(letter.to_lowercase());
    }
    word
}
