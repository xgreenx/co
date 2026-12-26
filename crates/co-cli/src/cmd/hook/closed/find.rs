//! What the tests of a `find` show and what they pass by, worked out as `find` works them out for one path.

use co_core::Globs;

use super::ACROSS;

/// The tests that a name passes, and those that a whole path does.
pub(crate) const NAMES: [&str; 2] = ["-iname", "-name"];
pub(crate) const PATHS: [&str; 3] = ["-ipath", "-path", "-wholename"];
/// What runs a program on what is found.
pub(crate) const RUNNERS: [&str; 4] = ["-exec", "-execdir", "-ok", "-okdir"];
/// What else is done with it; a line with none of these and no runner prints what its tests hold for.
const SHOWS: [&str; 8] = [
    "-fls", "-fprint", "-fprint0", "-fprintf", "-ls", "-print", "-print0", "-printf",
];
/// What makes a folder come after what is in it, so that a `-prune` stops nothing.
const DEPTH: [&str; 3] = ["-d", "-delete", "-depth"];
/// The options that stand before the folders.
const BEFORE: &str = "HLPEXdfsx";
/// The most tests of a name, and the most brackets in brackets, that are worked out: a line with more passes nothing by.
const MOST: usize = 100;

/// The tests of one `find`.
pub(crate) struct Find<'w, 'a> {
    tests: &'w [&'a str],
    /// The folders it goes through.
    pub(crate) folders: &'w [&'a str],
    /// The tests of a name or a path, each with its pattern; none where it has more than is worked out.
    pub(crate) patterns: Vec<Pattern<'a>>,
    /// How many folders deep it deletes, where it says so and removes no folder with all in it.
    pub(crate) deletes_to: Option<usize>,
    /// Whether it does something with what it finds, and so prints nothing by itself.
    acts: bool,
    /// Whether its `-prune` stops it.
    stops: bool,
    /// Whether it has more than is worked out.
    many: bool,
}

/// A test of a name or a path.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pattern<'a> {
    pub(crate) test: &'a str,
    pub(crate) pattern: &'a str,
}

impl Pattern<'_> {
    /// Whether no name passes both: each stands for one name, and they are two.
    fn excludes(self, other: Pattern<'_>) -> bool {
        let one = |of: Pattern<'_>| {
            of.test == "-name" && !of.pattern.contains(['*', '?', '[', '\\'])
        };
        one(self) && one(other) && self.pattern != other.pattern
    }
}

impl Pattern<'_> {
    /// Whether `path` passes it; none where it does not read.
    fn passed(self, path: &str) -> Option<bool> {
        let (path, pattern) = match self.test.starts_with("-i") {
            true => (path.to_lowercase(), self.pattern.to_lowercase()),
            false => (path.to_owned(), self.pattern.to_owned()),
        };
        if NAMES.contains(&self.test) {
            let name = path.rsplit('/').next().unwrap_or_default();
            return Some(Globs::try_from(vec![pattern]).ok()?.holds(name));
        }
        // A `*` of a path goes across a `/`.
        let across = |text: String| text.replace('/', ACROSS);
        Some(
            Globs::try_from(vec![across(pattern)])
                .ok()?
                .holds(&across(path)),
        )
    }
}

/// The path that the tests are worked out for.
#[derive(Clone, Copy)]
struct Item<'a> {
    folder: bool,
    name: Name<'a>,
}

#[derive(Clone, Copy)]
enum Name<'a> {
    /// It passes this test, and any other of a name or a path may hold too.
    Passes(Pattern<'a>),
    /// It passes none of these, and any other may hold.
    Without(&'a [Pattern<'a>]),
    /// This path itself, which is not empty.
    Is(&'a str),
    /// Each test may hold.
    Any,
}

/// The ways a path can have come to a test: neither pruned nor shown, one of the two, or both.
#[derive(Clone, Copy, Default)]
struct Ways {
    plain: bool,
    pruned: bool,
    shown: bool,
    both: bool,
}

impl Ways {
    fn or(self, other: Ways) -> Ways {
        Ways {
            plain: self.plain || other.plain,
            pruned: self.pruned || other.pruned,
            shown: self.shown || other.shown,
            both: self.both || other.both,
        }
    }

    fn prune(self) -> Ways {
        Ways {
            pruned: self.plain || self.pruned,
            both: self.shown || self.both,
            ..Ways::default()
        }
    }

    fn show(self) -> Ways {
        Ways {
            shown: self.plain || self.shown,
            both: self.pruned || self.both,
            ..Ways::default()
        }
    }
}

/// The ways in which a test held, and those in which it did not.
#[derive(Clone, Copy, Default)]
struct Ends {
    held: Ways,
    failed: Ways,
}

impl Ends {
    fn held(held: Ways) -> Ends {
        Ends {
            held,
            failed: Ways::default(),
        }
    }

    fn either(ways: Ways) -> Ends {
        Ends {
            held: ways,
            failed: ways,
        }
    }

    fn turned(self) -> Ends {
        Ends {
            held: self.failed,
            failed: self.held,
        }
    }
}

impl<'w, 'a> Find<'w, 'a> {
    /// The `find` with these arguments.
    pub(crate) fn of(args: &'w [&'a str]) -> Find<'w, 'a> {
        let option = |arg: &&str| {
            let letters = arg.strip_prefix('-').filter(|letters| !letters.is_empty());
            letters.is_some_and(|letters| letters.chars().all(|c| BEFORE.contains(c)))
        };
        let options = args.iter().take_while(|arg| option(arg)).count();
        let (options, rest) = args.split_at(options);
        let rest = rest.strip_prefix(&["--"]).unwrap_or(rest);
        let first = rest
            .iter()
            .position(|arg| arg.starts_with('-') || matches!(*arg, "(" | "!"));
        let (folders, tests) = rest.split_at(first.unwrap_or(rest.len()));
        let mut find = Find {
            tests,
            folders,
            patterns: Vec::new(),
            deletes_to: Find::deletes_to(tests),
            acts: false,
            stops: true,
            many: false,
        };
        let any = Item {
            folder: true,
            name: Name::Any,
        };
        let mut walk = Walk::over(tests, any);
        walk.list(Ways::default());
        find.acts = walk.acts;
        find.stops = !walk.deep && !options.iter().any(|letters| letters.contains('d'));
        find.many = walk.many || walk.patterns.len() > MOST;
        if !find.many {
            find.patterns = walk.patterns;
        }
        find
    }

    /// Whether it may show a file.
    pub(crate) fn shows_files(&self) -> bool {
        let any = Item {
            folder: false,
            name: Name::Any,
        };
        self.many || self.shows(any)
    }

    /// Whether all that it shows passes one of its tests of a name.
    pub(crate) fn keeps_to_names(&self) -> bool {
        let of_names = self.patterns.iter().copied();
        let of_names = of_names.filter(|pattern| NAMES.contains(&pattern.test));
        !self.many && !self.shows_named(Name::Without(&of_names.collect::<Vec<_>>()))
    }

    /// Those tests, among the ones `usable` holds for, of which all that it shows passes one; none where it shows more.
    pub(crate) fn keeps_to(
        &self,
        usable: impl Fn(&Pattern<'_>) -> bool,
    ) -> Vec<Pattern<'a>> {
        let patterns = self.patterns.iter().copied();
        let (mut shown, mut passed) = patterns
            .partition::<Vec<_>, _>(|pattern| self.shows_named(Name::Passes(*pattern)));
        shown.retain(usable);
        // What passes one of the others is never shown.
        passed.extend(&shown);
        if self.many || self.shows_named(Name::Without(&passed)) {
            return Vec::new();
        }
        shown
    }

    /// Whether it may show a file or a folder of this name.
    fn shows_named(&self, name: Name<'_>) -> bool {
        [false, true].iter().any(|folder| {
            self.shows(Item {
                folder: *folder,
                name,
            })
        })
    }

    /// Whether it may show a folder.
    pub(crate) fn shows_folders(&self) -> bool {
        let name = Name::Any;
        self.many || self.shows(Item { folder: true, name })
    }

    fn deletes_to(tests: &[&str]) -> Option<usize> {
        let itself = tests.contains(&"-delete")
            && !RUNNERS.iter().any(|runner| tests.contains(runner));
        let mut depths = tests
            .windows(2)
            .filter(|pair| pair[0] == "-maxdepth")
            .map(|pair| pair[1].parse());
        // Of two the last counts, and one of them may be the value of a test.
        let depth = depths.next().filter(|_| itself)?.ok();
        depth.filter(|_| depths.next().is_none())
    }

    /// Whether it may show the folder `path`.
    pub(crate) fn shows_folder(&self, path: &str) -> bool {
        let name = Name::Is(path);
        self.many || self.shows(Item { folder: true, name })
    }

    /// Whether it may go into the folder `path`.
    pub(crate) fn enters_folder(&self, path: &str) -> bool {
        let name = Name::Is(path);
        self.many || !self.stops || self.enters(Item { folder: true, name })
    }

    /// Whether it never shows a file that passes `pattern`.
    pub(crate) fn passes_files(&self, pattern: Pattern<'a>) -> bool {
        let name = Name::Passes(pattern);
        !self.shows(Item {
            folder: false,
            name,
        })
    }

    /// Whether it never shows a folder that passes `pattern`, nor goes into it.
    pub(crate) fn passes_folders(&self, pattern: Pattern<'a>) -> bool {
        let name = Name::Passes(pattern);
        let item = Item { folder: true, name };
        self.stops && !self.shows(item) && !self.enters(item)
    }

    fn shows(&self, item: Item<'_>) -> bool {
        let Ways { shown, both, .. } = self.ends(item);
        shown || both
    }

    fn enters(&self, item: Item<'_>) -> bool {
        let Ways { plain, shown, .. } = self.ends(item);
        plain || shown
    }

    /// The ways `item` can have gone when all tests are done.
    fn ends(&self, item: Item<'_>) -> Ways {
        let start = Ways {
            plain: true,
            ..Ways::default()
        };
        let Ends { held, failed } = Walk::over(self.tests, item).list(start);
        if self.acts { held } else { held.show() }.or(failed)
    }
}

/// The tests as they are worked out for one path.
struct Walk<'w, 'a> {
    rest: &'w [&'a str],
    item: Item<'w>,
    /// How many brackets and turns stand around the next test.
    inside: usize,
    /// Whether more than [`MOST`] did.
    many: bool,
    patterns: Vec<Pattern<'a>>,
    acts: bool,
    deep: bool,
}

impl<'w, 'a> Walk<'w, 'a> {
    fn over(rest: &'w [&'a str], item: Item<'w>) -> Walk<'w, 'a> {
        Walk {
            rest,
            item,
            inside: 0,
            many: false,
            patterns: Vec::new(),
            acts: false,
            deep: false,
        }
    }

    /// Whether one of `words` stands next; it is taken then.
    fn takes(&mut self, words: &[&str]) -> bool {
        match self.rest {
            [word, after @ ..] if words.contains(word) => {
                self.rest = after;
                true
            }
            _ => false,
        }
    }

    /// Tests with a `,` between them: each is done whatever became of those before it.
    fn list(&mut self, from: Ways) -> Ends {
        let mut ends = self.any(from);
        while self.takes(&[","]) {
            ends = self.any(ends.held.or(ends.failed));
        }
        ends
    }

    /// Tests with an `-o` between them: one is done only where those before it failed.
    fn any(&mut self, from: Ways) -> Ends {
        let mut ends = self.each(from);
        while self.takes(&["-o", "-or"]) {
            let held = ends.held;
            ends = self.each(ends.failed);
            ends.held = ends.held.or(held);
        }
        ends
    }

    /// Tests that all must hold: one is done only where those before it did.
    fn each(&mut self, from: Ways) -> Ends {
        let mut ends = Ends::held(from);
        while !matches!(self.rest, [] | [")" | "," | "-o" | "-or", ..]) {
            let failed = ends.failed;
            ends = self.one(ends.held);
            ends.failed = ends.failed.or(failed);
        }
        ends
    }

    fn one(&mut self, from: Ways) -> Ends {
        if self.inside > MOST {
            self.many = true;
            self.rest = &[];
            return Ends::default();
        }
        let Some((test, after)) = self.rest.split_first() else {
            return Ends::held(from);
        };
        self.rest = after;
        let folder = self.item.folder;
        match *test {
            "-a" | "-and" | "-true" => Ends::held(from),
            "-false" => Ends::held(from).turned(),
            "!" | "-not" => {
                self.inside += 1;
                let ends = self.one(from).turned();
                self.inside -= 1;
                ends
            }
            "(" => {
                self.inside += 1;
                let ends = self.list(from);
                self.inside -= 1;
                self.takes(&[")"]);
                ends
            }
            "-prune" => Ends::held(from.prune()),
            test if RUNNERS.contains(&test) => {
                self.acts = true;
                let end = self.rest.iter().position(|word| matches!(*word, ";" | "+"));
                self.rest = &self.rest[end.map_or(self.rest.len(), |end| end + 1)..];
                Ends::either(from.show())
            }
            test if SHOWS.contains(&test) => {
                self.acts = true;
                if test.starts_with("-f") || test == "-printf" {
                    self.value();
                }
                Ends::held(from.show())
            }
            test if DEPTH.contains(&test) => {
                self.deep = true;
                let deletes = test == "-delete";
                self.acts |= deletes;
                // What it deletes it has found, though it prints nothing.
                Ends::held(if deletes { from.show() } else { from })
            }
            "-mindepth" => {
                // No test is asked above that depth, a `-prune` neither; at 1 that is the searched folder alone.
                self.deep |= !matches!(self.value(), Some("0" | "1"));
                Ends::held(from)
            }
            "-maxdepth" => {
                self.value();
                Ends::held(from)
            }
            "-daystart" | "-follow" | "-mount" | "-noleaf" | "-xdev" => Ends::held(from),
            "-empty" if matches!(self.item.name, Name::Is(_)) => {
                Ends::held(from).turned()
            }
            "-type" => match self.value() {
                Some(kinds) if folder && kinds.contains('d') => Ends::held(from),
                // A file may be a link, and a link may lead to a file.
                Some(kinds) if !folder && kinds.contains(['f', 'l']) => {
                    Ends::either(from)
                }
                _ => Ends::held(from).turned(),
            },
            test if NAMES.contains(&test) || PATHS.contains(&test) => {
                let Some(pattern) = self.value() else {
                    return Ends::either(from);
                };
                let own = Pattern { test, pattern };
                self.patterns.push(own);
                match self.item.name {
                    Name::Passes(passed) if own == passed => Ends::held(from),
                    Name::Passes(passed) if own.excludes(passed) => {
                        Ends::held(from).turned()
                    }
                    Name::Is(path) => match own.passed(path) {
                        Some(true) => Ends::held(from),
                        Some(false) => Ends::held(from).turned(),
                        None => Ends::either(from),
                    },
                    Name::Without(patterns) if patterns.contains(&own) => {
                        Ends::held(from).turned()
                    }
                    _ => Ends::either(from),
                }
            }
            _ => {
                // The word behind it is its value where that is no test and no bracket.
                let is_test = |word: &str| {
                    let letters = word.strip_prefix('-').unwrap_or_default();
                    letters.starts_with(|c: char| c.is_ascii_alphabetic())
                        || matches!(word, "(" | ")" | "!" | ",")
                };
                if self.rest.first().is_some_and(|word| !is_test(word)) {
                    self.value();
                }
                Ends::either(from)
            }
        }
    }

    /// The word behind a test, taken as its value.
    fn value(&mut self) -> Option<&'a str> {
        let (value, after) = self.rest.split_first()?;
        self.rest = after;
        Some(value)
    }
}
