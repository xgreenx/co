//! The entry points of a page: what a press, a choice or another event of the browser starts.
//!
//! A listener often goes through functions of the page's own, such as one that makes a button: what such a function hands
//! on to `addEventListener` is a parameter of it, so each call of it gives a listener as well.

use crate::{
    Kind,
    arguments::Arguments,
    build::Items,
    doors::Door,
    scip::{
        Document,
        Occurrence,
    },
    script::{
        self,
        Aside,
    },
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    ops::Range,
};

/// What the browser calls to have a listener called.
const LISTENS: &str = "addEventListener";
/// How many buttons the name of one entry point tells.
const NAMED: usize = 3;

/// A function that hands one of its arguments on as a listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Takes<'s> {
    /// A function of the page; none for the browser's own.
    of: Option<Function<'s>>,
    /// Which argument, from 0.
    argument: usize,
    /// The event it listens for; none for the browser's own, whose first argument tells it.
    event: Option<&'s str>,
}

/// A function by its symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Function<'s> {
    symbol: &'s str,
    /// The file that alone knows it, where it stands inside another function.
    within: Option<&'s str>,
}

/// A script with the places of its names.
struct Script<'d, 's> {
    document: &'d Document<'s>,
    text: &'s str,
    arguments: Arguments<'s>,
    asides: Vec<(Range<usize>, Aside)>,
    imports: BTreeSet<u32>,
    /// Where each name begins that it defines.
    begins: HashMap<&'s str, usize>,
    /// The names that it defines, by where each ends.
    ends: HashMap<usize, &'s str>,
}

/// What one item listens for.
#[derive(Default)]
struct Heard<'s> {
    /// The words on its buttons.
    words: Vec<String>,
    events: BTreeSet<&'s str>,
}

/// The scripts of a page.
pub(crate) struct Page<'p, 'c, 's> {
    /// The items, with who names each.
    pub(crate) items: &'p Items<'c, 's>,
    /// The text of the tests, without its blanks.
    pub(crate) spoken: &'p str,
}

impl Page<'_, '_, '_> {
    /// The entry points that they show.
    pub(crate) fn doors(&self) -> Vec<Door> {
        let code = self.items.code;
        let scripts: Vec<Script<'_, '_>> = code
            .documents
            .iter()
            .filter_map(|one| Script::of(one, self.items))
            .collect();
        let mut open = vec![Takes {
            of: None,
            argument: 1,
            event: None,
        }];
        let mut known: BTreeSet<Takes<'_>> = open.iter().copied().collect();
        let mut heard: BTreeMap<u32, Heard<'_>> = BTreeMap::new();
        while let Some(takes) = open.pop() {
            for script in &scripts {
                for name in script.calls(takes, self.items) {
                    let Some(given) = script.given(name) else {
                        continue;
                    };
                    let Some(listener) = given.get(takes.argument) else {
                        continue;
                    };
                    let event = takes.event.or_else(|| script.string(given.first()?));
                    let Some(event) = event else { continue };
                    let words = script.words(&given, takes.argument);
                    let handed: Vec<Takes<'_>> = script
                        .handed_on(listener)
                        .into_iter()
                        .filter_map(|parameter| script.takes(parameter, event))
                        .collect();
                    if (handed.is_empty() || !words.is_empty())
                        && let Some(item) =
                            self.items.innermost(script.document.file, name.line)
                    {
                        let heard = heard.entry(item).or_default();
                        heard.events.insert(event);
                        heard.words.extend(words);
                    }
                    open.extend(handed.into_iter().filter(|takes| known.insert(*takes)));
                }
            }
        }
        let doors = heard.into_iter().filter_map(|(number, heard)| {
            let item = self.items.items.get(number as usize)?;
            let says = |words: &String| {
                self.spoken
                    .contains(&words.split_whitespace().collect::<String>())
            };
            (!item.test).then(|| Door {
                item: number,
                kind: heard.kind(),
                name: heard.name(&item.name),
                tested: heard.words.iter().any(says) || self.items.is_tested(number),
            })
        });
        doors.collect()
    }
}

impl<'d, 's> Script<'d, 's> {
    fn of(document: &'d Document<'s>, items: &Items<'_, 's>) -> Option<Script<'d, 's>> {
        let text = script::is_script(document.file)
            .then(|| items.code.texts.get(document.file))??;
        let asides = script::Bytes(text.as_bytes()).asides();
        let mut script = Script {
            document,
            text,
            arguments: Arguments::beside(text, asides.iter().map(|(at, _)| at.clone())),
            asides,
            imports: script::imports(text),
            begins: HashMap::new(),
            ends: HashMap::new(),
        };
        for name in document.names.iter().filter(|name| name.defines.is_some()) {
            // A module is defined where its text begins, which holds no name.
            if let Some(at) = script.at(name).filter(|_| !name.symbol.ends_with('/')) {
                script.begins.entry(name.symbol).or_insert(at);
                script.ends.insert(script.end(at), name.symbol);
            }
        }
        Some(script)
    }

    /// Where the name `name` begins. A script's index counts a column in units of UTF-16.
    fn at(&self, name: &Occurrence<'_>) -> Option<usize> {
        let line = self.arguments.begin(name.line)?;
        let mut units = 0;
        let before = self.text.get(line..)?.chars().take_while(|letter| {
            let is_before = units < name.column as usize;
            units += letter.len_utf16();
            is_before
        });
        Some(line + before.map(char::len_utf8).sum::<usize>())
    }

    /// Where the name ends that begins at `at`.
    fn end(&self, at: usize) -> usize {
        let rest = self.text.get(at..).unwrap_or_default();
        let letter = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        at + rest.find(|c| !letter(c)).unwrap_or(rest.len())
    }

    /// Where it calls the function of `takes`.
    fn calls(
        &self,
        takes: Takes<'s>,
        items: &Items<'_, 's>,
    ) -> impl Iterator<Item = &'d Occurrence<'s>> {
        self.document.names.iter().filter(move |name| {
            let is_meant = match takes.of {
                Some(own) => {
                    name.symbol == own.symbol
                        && own.within.is_none_or(|file| file == self.document.file)
                }
                None => items
                    .code
                    .symbols
                    .get(name.symbol)
                    .is_some_and(|symbol| symbol.name() == LISTENS),
            };
            is_meant && name.defines.is_none() && !self.imports.contains(&name.line)
        })
    }

    /// The arguments of the call at `name`.
    fn given(&self, name: &Occurrence<'s>) -> Option<Vec<Range<usize>>> {
        let given = self.arguments.after(self.end(self.at(name)?))?;
        Some(self.arguments.each(&given))
    }

    /// The text of the string that `at` holds alone.
    fn string(&self, at: &Range<usize>) -> Option<&'s str> {
        let (whole, _) = self
            .asides
            .iter()
            .find(|(aside, kind)| aside == at && *kind == Aside::Words)?;
        self.text.get(whole.start + 1..whole.end - 1)
    }

    /// What the other arguments of `given` say on a button: a text that begins as a sentence does. A class, an id or a
    /// key begins with a small letter.
    fn words(&self, given: &[Range<usize>], listener: usize) -> Vec<String> {
        let others = given
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != listener)
            .map(|(_, one)| one);
        let within = others.flat_map(|one| {
            let holds = move |aside: &Range<usize>| {
                one.start <= aside.start && aside.end <= one.end
            };
            self.asides
                .iter()
                .filter(move |(aside, kind)| *kind == Aside::Words && holds(aside))
        });
        within
            .filter_map(|(at, _)| self.text.get(at.start + 1..at.end.checked_sub(1)?))
            .filter(|text| text.starts_with(char::is_uppercase))
            .map(|text| text.split("${").next().unwrap_or(text).trim().to_owned())
            .collect()
    }

    /// The names that the argument `listener` is, or that it calls.
    fn handed_on(&self, listener: &Range<usize>) -> BTreeSet<&'s str> {
        let named = self
            .document
            .names
            .iter()
            .filter(|name| name.defines.is_none());
        let handed = named.filter(|name| {
            self.at(name)
                .filter(|at| listener.contains(at))
                .is_some_and(|at| {
                    let end = self.end(at);
                    let rest = self.text.get(end..).unwrap_or_default();
                    (at..end) == *listener
                        || rest.strip_prefix("?.").unwrap_or(rest).starts_with('(')
                })
        });
        handed.map(|name| name.symbol).collect()
    }

    /// What the function takes that `name` is a parameter of, which it hands on to listen for `event`; none where it is no
    /// parameter, or that of a function without a name.
    fn takes(&self, name: &'s str, event: &'s str) -> Option<Takes<'s>> {
        let at = *self.begins.get(name)?;
        let given = self.arguments.around(at)?;
        let after = self.text.get(given.end + 1..)?.trim_start();
        if !["{", "=>", ":"]
            .iter()
            .any(|begin| after.starts_with(begin))
        {
            return None;
        }
        // `function made(` or `const made = async (`.
        let before = self.text.get(..given.start - 1)?.trim_end();
        let before = before.strip_suffix("async").unwrap_or(before).trim_end();
        let before = before.strip_suffix('=').unwrap_or(before).trim_end();
        let symbol = *self.ends.get(&before.len())?;
        Some(Takes {
            of: Some(Function {
                symbol,
                within: symbol.starts_with("local ").then_some(self.document.file),
            }),
            argument: self
                .arguments
                .each(&given)
                .iter()
                .position(|one| one.contains(&at))?,
            event: Some(event),
        })
    }
}

impl Heard<'_> {
    /// A button for what a person presses, writes or chooses.
    fn kind(&self) -> Kind {
        let by_hand =
            |event: &&str| matches!(*event, "click" | "submit" | "change" | "input");
        match self.events.iter().any(by_hand) {
            true => Kind::Button,
            false => Kind::Handler,
        }
    }

    /// The words on its buttons; without any the events, and the name `own` of what hears them.
    fn name(&self, own: &str) -> String {
        let mut words: Vec<&str> = Vec::new();
        for one in &self.words {
            if !words.contains(&one.as_str()) {
                words.push(one);
            }
        }
        let more = words.len().saturating_sub(NAMED);
        words.truncate(NAMED);
        match (words.is_empty(), more) {
            (true, _) => {
                let events: Vec<&str> = self.events.iter().copied().collect();
                format!("{} in {own}", events.join(", "))
            }
            (false, 0) => words.join(", "),
            (false, more) => format!("{} and {more} more", words.join(", ")),
        }
    }
}
