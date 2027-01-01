//! The entry points of a page: what a press, a choice or another event of the browser starts.
//!
//! A listener often goes through functions of the page's own, such as one that makes a button: what such a function hands
//! on to `addEventListener` is a parameter of it, so each call of it gives a listener as well.
//!
//! In JSX an element names its listeners as attributes, and React runs the effects of what it draws.

use crate::{
    Kind,
    arguments::Arguments,
    build::Items,
    doors::{
        Door,
        Words,
    },
    scip::{
        Document,
        Occurrence,
    },
    script::{
        self,
        Aside,
        Asides,
        Element,
    },
};
use co_core::{
    pattern,
    regex::Regex,
};
use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    ops::Range,
    sync::LazyLock,
};

/// What the browser calls to have a listener called.
const LISTENS: &str = "addEventListener";
/// The event of a signal that ends work: something else began that.
const ENDS: &str = "abort";
/// What React runs once it has drawn, and what has it draw a page.
static RUNS: LazyLock<Regex> = pattern!(
    r"\b(?:use(?:Layout|Insertion)?(Effect)|(?:create|hydrate)(Root))\s*(?:<[^()]*>)?\("
);
/// A script that uses it.
static REACT: LazyLock<Regex> = pattern!(r#"["'](?:p?react)(?:-dom)?(?:/[\w/-]+)?["']"#);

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
    asides: Asides,
    imports: BTreeSet<u32>,
    /// Its names by where each begins, the first one first.
    names: Vec<(usize, &'d Occurrence<'s>)>,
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
    events: BTreeSet<Cow<'s, str>>,
}

/// Where something is heard, the event, and the words on what a person presses for it.
type Start<'s> = (usize, Cow<'s, str>, Option<String>);

/// Whether a person's press, writing or choice is the event `event`.
fn by_hand(event: &str) -> bool {
    matches!(event, "click" | "submit" | "change" | "input")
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
                for (at, name) in script.calls(takes, self.items) {
                    let Some(given) = script.given(at) else {
                        continue;
                    };
                    let Some(listener) = given.get(takes.argument) else {
                        continue;
                    };
                    let event = takes.event.or_else(|| script.string(given.first()?));
                    let Some(event) = event.filter(|event| *event != ENDS) else {
                        continue;
                    };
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
                        heard.events.insert(event.into());
                        heard.words.extend(words);
                    }
                    open.extend(handed.into_iter().filter(|takes| known.insert(*takes)));
                }
            }
        }
        for script in &scripts {
            for (at, event, words) in script.runs().chain(script.presses()) {
                let line = script.arguments.line(at);
                if let Some(item) = self.items.innermost(script.document.file, line) {
                    let heard = heard.entry(item).or_default();
                    heard.events.insert(event);
                    heard.words.extend(words);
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

impl<'s> Document<'s> {
    /// Its names by where each begins in its `text`. An index counts a column in units of UTF-16. Each line is
    /// read once: that of a packed script is the whole of it.
    fn placed(
        &self,
        text: &str,
        arguments: &Arguments<'_>,
    ) -> Vec<(usize, &Occurrence<'s>)> {
        let mut names: Vec<&Occurrence<'s>> = self.names.iter().collect();
        names.sort_by_key(|name| (name.line, name.column));
        let mut placed = Vec::with_capacity(names.len());
        for names in names.chunk_by(|one, next| one.line == next.line) {
            let line = names.first().and_then(|name| arguments.begin(name.line));
            let Some(mut at) = line else { continue };
            let mut letters = text.get(at..).unwrap_or_default().chars();
            let mut units = 0;
            for name in names {
                while units < name.column as usize
                    && let Some(letter) = letters.next()
                {
                    units += letter.len_utf16();
                    at += letter.len_utf8();
                }
                placed.push((at, *name));
            }
        }
        placed
    }
}

impl<'d, 's> Script<'d, 's> {
    fn of(document: &'d Document<'s>, items: &Items<'_, 's>) -> Option<Script<'d, 's>> {
        let text = script::is_script(document.file)
            .then(|| items.code.texts.get(document.file))??;
        let asides = script::Bytes(text.as_bytes()).asides();
        let arguments = Arguments::beside(text, asides.iter().map(|(at, _)| at.clone()));
        let mut script = Script {
            names: document.placed(text, &arguments),
            document,
            text,
            arguments,
            asides,
            imports: script::imports(text),
            begins: HashMap::new(),
            ends: HashMap::new(),
        };
        // A module is defined where its text begins, which holds no name.
        let defined =
            |name: &Occurrence<'_>| name.defines.is_some() && !name.symbol.ends_with('/');
        for (at, name) in script.names.iter().filter(|(_, name)| defined(name)) {
            script.begins.entry(name.symbol).or_insert(*at);
            script.ends.insert(script.end(*at), name.symbol);
        }
        Some(script)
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
    ) -> impl Iterator<Item = (usize, &'d Occurrence<'s>)> {
        self.names.iter().copied().filter(move |(_, name)| {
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

    /// The arguments of the call whose name begins at `at`.
    fn given(&self, at: usize) -> Option<Vec<Range<usize>>> {
        let given = self.arguments.after(self.end(at))?;
        Some(self.arguments.each(&given))
    }

    fn is_code(&self, at: usize) -> bool {
        self.asides.at(at).is_none()
    }

    /// What React runs in it by itself: where, and what it is.
    fn runs(&self) -> impl Iterator<Item = Start<'s>> {
        let text = Some(self.text).filter(|text| REACT.is_match(text));
        let found = text.into_iter().flat_map(|text| RUNS.captures_iter(text));
        found.filter_map(|found| {
            let at = found.get(0)?.start();
            let what = if found.get(1).is_some() {
                "effect"
            } else {
                "drawing"
            };
            self.is_code(at).then_some((at, what.into(), None))
        })
    }

    /// The listeners that the elements of its JSX name: where, for which event, and what stands on the element where a
    /// person presses it.
    fn presses(&self) -> impl Iterator<Item = Start<'s>> {
        let is_jsx = self.document.file.ends_with('x');
        let bytes = script::Bytes(self.text.as_bytes());
        let mut braces = HashMap::new();
        let opened = self.text.match_indices('<').filter(move |_| is_jsx);
        opened
            .filter(|(at, _)| self.is_code(*at))
            .filter_map(move |(at, _)| bytes.element(at, &mut braces))
            .flat_map(|element| {
                let words = self.on(&element);
                let named = element.attributes.into_iter().filter_map(|(name, value)| {
                    let event = self.text.get(name.clone())?.strip_prefix("on")?;
                    let is_event = event.starts_with(|c: char| c.is_ascii_uppercase());
                    (is_event && self.text.get(value?)?.starts_with('{')).then_some(())?;
                    let event = event.strip_suffix("Capture").unwrap_or(event);
                    Some((name.start, event.to_ascii_lowercase()))
                });
                let named: Vec<_> = named.collect();
                named.into_iter().map(move |(at, event)| {
                    let words = words.clone().filter(|_| by_hand(&event));
                    (at, event.into(), words)
                })
            })
    }

    /// What stands on `element`: the text it begins with, or what it says of itself to a reader of the screen.
    fn on(&self, element: &Element) -> Option<String> {
        let own = self.text.get(element.ends..)?;
        let own = own.get(..own.find(['<', '{'])?)?;
        let says = element.attributes.iter().filter_map(|(name, value)| {
            let is_said = ["aria-label", "title"].contains(&self.text.get(name.clone())?);
            let value = value.as_ref().filter(|_| is_said)?;
            self.text.get(value.start + 1..value.end - 1)
        });
        let mut words = [own].into_iter().chain(says);
        words.find_map(|words| {
            let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
            // A single letter is a sign, such as that of a logo.
            let says =
                words.starts_with(char::is_uppercase) && words.chars().nth(1).is_some();
            says.then_some(words)
        })
    }

    /// The text of the string that `at` holds alone.
    fn string(&self, at: &Range<usize>) -> Option<&'s str> {
        let within = self.asides.within(at);
        let (whole, _) = within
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
        let within = others.flat_map(|one| self.asides.within(one));
        within
            .filter(|(_, kind)| *kind == Aside::Words)
            .filter_map(|(at, _)| self.text.get(at.start + 1..at.end.checked_sub(1)?))
            .filter(|text| text.starts_with(char::is_uppercase))
            .map(|text| text.split("${").next().unwrap_or(text).trim().to_owned())
            .collect()
    }

    /// The names that the argument `listener` is, or that it calls.
    fn handed_on(&self, listener: &Range<usize>) -> BTreeSet<&'s str> {
        let from = self.names.partition_point(|(at, _)| *at < listener.start);
        let within = self.names.iter().skip(from);
        let within = within.take_while(|(at, _)| *at < listener.end);
        let handed = within.filter(|(at, name)| {
            let end = self.end(*at);
            let rest = self.text.get(end..).unwrap_or_default();
            let is_called = rest.strip_prefix("?.").unwrap_or(rest).starts_with('(');
            name.defines.is_none() && ((*at..end) == *listener || is_called)
        });
        handed.map(|(_, name)| name.symbol).collect()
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
        match self.events.iter().any(|event| by_hand(event)) {
            true => Kind::Button,
            false => Kind::Handler,
        }
    }

    /// The words on its buttons; without any the events, and the name `own` of what hears them.
    fn name(&self, own: &str) -> String {
        let words = Words::of(self.words.iter().map(String::as_str));
        match words.is_empty() {
            true => {
                let events: Vec<&str> = self.events.iter().map(Cow::as_ref).collect();
                format!("{} in {own}", events.join(", "))
            }
            false => words.to_string(),
        }
    }
}
