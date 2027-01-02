//! What a path of the compiler is called in a check.

use crate::facts::Call;

/// The crates of the language.
const LANGUAGE: [&str; 3] = ["alloc", "core", "std"];
/// The modules of `std` whose functions answer what lies outside of the program.
const OUTSIDE: [&str; 5] = ["env", "fs", "io", "net", "process"];
/// The functions of `Path` that do.
const OF_PATHS: [&str; 9] = [
    "canonicalize",
    "exists",
    "is_dir",
    "is_file",
    "metadata",
    "read_dir",
    "read_link",
    "symlink_metadata",
    "try_exists",
];

/// The text cut at the first `by` that stands in no `<…>`.
fn cut<'t>(text: &'t str, by: &str) -> Option<(&'t str, &'t str)> {
    let mut depth = 0_usize;
    let letters = text.as_bytes();
    let first = by.as_bytes().first();
    for (at, letter) in letters.iter().enumerate() {
        let arrow = *letter == b'>' && letters[..at].ends_with(b"-");
        if depth == 0
            && first == Some(letter)
            && !arrow
            && letters[at..].starts_with(by.as_bytes())
        {
            return Some((&text[..at], &text[at + by.len()..]));
        }
        match letter {
            b'<' => depth += 1,
            b'>' if !arrow => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// The names in a path, without what stands in `<…>`.
fn names(path: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = Some(path);
    while let Some(text) = rest {
        let (name, more) = match cut(text, "::") {
            Some((name, more)) => (name, Some(more)),
            None => (text, None),
        };
        let bare = name.split('<').next().unwrap_or(name);
        let bare = label(bare)
            .trim_start_matches('&')
            .trim_start_matches("mut ")
            .trim();
        if !bare.is_empty() {
            names.push(bare);
        }
        rest = more;
    }
    names
}

/// The ways to call one path: `<T as Tr>::m` and `a::<impl Tr for T>::m` are both `T::m` and `Tr::m`.
fn called(path: &str) -> Vec<Vec<&str>> {
    let (front, by) = match path.strip_prefix('<') {
        Some(inner) => (inner, " as "),
        None => match path.split_once("<impl ") {
            Some((_, inner)) => (inner, " for "),
            None => return vec![names(path)],
        },
    };
    let Some((inner, rest)) = cut(front, ">") else {
        return vec![names(path)];
    };
    let of = match cut(inner, by) {
        Some((one, two)) => vec![one, two],
        None => vec![inner],
    };
    of.into_iter()
        .map(|of| [names(of), names(rest)].concat())
        .collect()
}

/// The last name of a path, without what its crate is.
pub(crate) fn last(path: &str) -> &str {
    label(path.rsplit("::").next().unwrap_or(path))
}

/// A name without what its crate is.
fn label(name: &str) -> &str {
    name.split('@').next().unwrap_or(name)
}

/// A path without what its crates are, as a person reads it.
pub(crate) fn unmarked(path: &str) -> String {
    let mut parts = path.split('@');
    let mut all = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(|letter| ":<>, ".contains(letter));
        all.push_str(end.map_or("", |end| &part[end..]));
    }
    all
}

/// Whether a path is of what the language reads from outside of the program.
fn is_outside(path: &str) -> bool {
    called(path).iter().any(|names| match names.as_slice() {
        ["std", "path", "Path", name] => OF_PATHS.contains(name),
        ["std", part, ..] => OUTSIDE.contains(part),
        _ => false,
    })
}

/// The last two names of a path, as a person says it.
pub(crate) fn short(path: &str) -> String {
    let ways = called(path);
    let names = ways.first().map_or(&[][..], Vec::as_slice);
    names[names.len().saturating_sub(2)..].join("::")
}

/// A function by the type or the trait that has it, or by its module, and its name. What one does that stands in no list is
/// not told. Each in the lists before `RUNNING`, which say what lies in a value, has a case of its own in
/// `tests/intents/library.rs`.
type Named = (&'static str, &'static str);

/// The functions that leave in what is lent to them all that it holds.
const KEEPING: [Named; 2] = [("String", "push_str"), ("Vec", "push")];
/// Those that take one piece out of what is lent to them, into which nothing can be put any more.
const TAKING: [Named; 1] = [("Iterator", "next")];
/// Those that answer all that lies in each thing that they are given.
const HANDING_ON: [Named; 16] = [
    ("Argument", "new_display"),
    ("Arguments", "new"),
    ("AsRef", "as_ref"),
    ("Clone", "clone"),
    ("Deref", "deref"),
    ("IntoIterator", "into_iter"),
    ("String", "as_str"),
    ("String", "from"),
    ("String", "leak"),
    ("ToOwned", "to_owned"),
    ("ToString", "to_string"),
    ("[T]", "iter"),
    ("[T]", "join"),
    ("boxed", "box_assume_init_into_vec_unsafe"),
    ("fmt", "format"),
    ("hint", "must_use"),
];
/// Those that answer one piece of the first thing that they are given.
const PICKING: [Named; 6] = [
    ("Index", "index"),
    ("Into", "into"),
    ("Iterator", "collect"),
    ("Iterator", "next"),
    ("[T]", "first"),
    ("str", "trim"),
];
/// Those that answer what the function which they are handed makes.
const MAKING: [Named; 4] = [
    ("Iterator", "map"),
    ("Option", "and_then"),
    ("Option", "map"),
    ("Result", "map"),
];
/// Those that answer one piece of what they are given, or nothing, as the function which they are handed says.
const DECIDING: [Named; 2] = [("Iterator", "filter"), ("Option", "filter")];
/// Those of `Option` and `Result` that go on with what lies in `Some` or `Ok`.
const LOOKING_IN: [Named; 18] = [
    ("Option", "and_then"),
    ("Option", "branch"),
    ("Option", "expect"),
    ("Option", "filter"),
    ("Option", "map"),
    ("Option", "ok_or"),
    ("Option", "ok_or_else"),
    ("Option", "unwrap"),
    ("Option", "unwrap_or"),
    ("Option", "unwrap_or_else"),
    ("Result", "branch"),
    ("Result", "expect"),
    ("Result", "map"),
    ("Result", "map_err"),
    ("Result", "ok"),
    ("Result", "unwrap"),
    ("Result", "unwrap_or"),
    ("Result", "unwrap_or_else"),
];
/// Those that do so behind a borrow.
const LOOKING_BEHIND: [Named; 2] = [("Option", "as_deref"), ("Option", "as_ref")];
/// Those among them that answer it as it lies there.
const LEAVING_WHOLE: [Named; 10] = [
    ("Option", "branch"),
    ("Option", "expect"),
    ("Option", "ok_or"),
    ("Option", "ok_or_else"),
    ("Option", "unwrap"),
    ("Result", "branch"),
    ("Result", "expect"),
    ("Result", "map_err"),
    ("Result", "ok"),
    ("Result", "unwrap"),
];
/// Those whose answer may hold something else where it fails.
const FAILING: [Named; 6] = [
    ("Option", "branch"),
    ("Option", "ok_or"),
    ("Option", "ok_or_else"),
    ("Result", "branch"),
    ("Result", "map"),
    ("Result", "map_err"),
];
/// Those that answer what they are given, or else what the function which they are handed makes.
const FALLING_BACK: [Named; 2] =
    [("Option", "unwrap_or_else"), ("Result", "unwrap_or_else")];
/// Those that answer one or another of the things that they are given.
const CHOOSING: [Named; 2] = [("Option", "unwrap_or"), ("Result", "unwrap_or")];
/// Those that answer a future, or what one makes, as the future that they are given.
const PASSING: [Named; 3] = [
    ("Future", "poll"),
    ("IntoFuture", "into_future"),
    ("Pin", "new_unchecked"),
];
/// Those that make a list or a text in which nothing lies yet.
const BEGINNING: [Named; 3] = [("Box", "new_uninit"), ("String", "new"), ("Vec", "new")];

/// Whether a path is of one of these.
fn among(path: &str, list: &[Named]) -> bool {
    called(path).iter().any(|names| match names.as_slice() {
        [.., of, name] => list.contains(&(*of, *name)),
        _ => false,
    })
}

/// What a function of the language answers of what it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answers {
    /// All that lies in each of them.
    All,
    /// One piece of the first; the others say which.
    Piece,
    /// One of them.
    One,
    /// Something in which nothing lies yet.
    Nothing,
    /// The first as it lies there: what else it is given is for where that fails.
    First,
    /// That is not told here.
    Untold,
}

impl Answers {
    fn of(path: &str) -> Self {
        let rules = [
            (&BEGINNING[..], Self::Nothing),
            (&CHOOSING, Self::One),
            (&LEAVING_WHOLE, Self::First),
            (&LOOKING_BEHIND, Self::All),
            (&HANDING_ON, Self::All),
            (&PICKING, Self::Piece),
            (&DECIDING, Self::Piece),
        ];
        let found = rules.into_iter().find(|(list, _)| among(path, list));
        found.map_or(Self::Untold, |(_, answers)| answers)
    }
}

/// What a function of the language does with a function that it is handed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Runs {
    /// It answers what that one makes of what it is given.
    Makes,
    /// It answers what it is given, whatever that one says: a piece of it, or it as it lies there.
    Asks,
    /// It answers what it is given, or where that fails what that one makes.
    FallsBack,
    /// That is not told here.
    Untold,
}

impl Runs {
    fn of(path: &str) -> Self {
        let rules = [
            (&MAKING[..], Self::Makes),
            (&FALLING_BACK, Self::FallsBack),
            (&LEAVING_WHOLE, Self::Asks),
            (&DECIDING, Self::Asks),
        ];
        let found = rules.into_iter().find(|(list, _)| among(path, list));
        found.map_or(Self::Untold, |(_, runs)| runs)
    }
}

/// Where the thing lies that a function of `Option` or `Result` goes on with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inside {
    /// Whether it is given a borrow.
    pub(crate) behind: bool,
    /// The variant.
    pub(crate) variant: &'static str,
    /// Its field.
    pub(crate) field: &'static str,
    /// Whether the function answers the thing as it lies there.
    pub(crate) whole: bool,
}

/// What this function of the language goes on with, where it is one of `Option` or `Result` and that succeeds.
fn looks_in(path: &str) -> Option<Inside> {
    let behind = among(path, &LOOKING_BEHIND);
    if !behind && !among(path, &LOOKING_IN) {
        return None;
    }
    let of_result = called(path).iter().any(|names| names.contains(&"Result"));
    let (variant, field) = match of_result {
        true => ("Ok", "core::result::Result::Ok::0"),
        false => ("Some", "core::option::Option::Some::0"),
    };
    Some(Inside {
        behind,
        variant,
        field,
        whole: !behind && !among(path, &MAKING) && !among(path, &DECIDING),
    })
}

/// Whether what this function of the language answers may hold something else where it fails.
fn may_fail(path: &str) -> bool {
    among(path, &FAILING)
}

/// Whether this function of the language answers the future that it is given, or what that one makes.
fn passes(path: &str) -> bool {
    among(path, &PASSING)
}

/// What a function leaves in what is lent to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leaves {
    /// All that it held.
    All,
    /// All but one piece.
    Rest,
    /// That is not told here.
    Untold,
}

impl Leaves {
    fn of(path: &str) -> Self {
        match () {
            () if !is_language(path) => Self::Untold,
            () if among(path, &KEEPING) => Self::All,
            () if among(path, &TAKING) => Self::Rest,
            () => Self::Untold,
        }
    }
}

/// Those that run a closure which they are handed before they answer. An iterator runs it for the next thing that it has.
const RUNNING: [Named; 7] = [
    ("DoubleEndedIterator", "next_back"),
    ("Fn", "call"),
    ("FnMut", "call_mut"),
    ("FnOnce", "call_once"),
    ("Iterator", "next"),
    ("scoped", "scope"),
    ("thread", "scope"),
];
/// Those that do so once or not at all.
const MAY_RUN: [Named; 31] = [
    ("Entry", "or_insert_with"),
    ("OnceCell", "get_or_init"),
    ("OnceLock", "get_or_init"),
    ("Option", "and_then"),
    ("Option", "filter"),
    ("Option", "get_or_insert_with"),
    ("Option", "inspect"),
    ("Option", "is_none_or"),
    ("Option", "is_some_and"),
    ("Option", "map"),
    ("Option", "map_or"),
    ("Option", "map_or_else"),
    ("Option", "ok_or_else"),
    ("Option", "or_else"),
    ("Option", "take_if"),
    ("Option", "unwrap_or_else"),
    ("Ordering", "then_with"),
    ("Peekable", "next_if"),
    ("Peekable", "peek"),
    ("Result", "and_then"),
    ("Result", "inspect"),
    ("Result", "inspect_err"),
    ("Result", "is_err_and"),
    ("Result", "is_ok_and"),
    ("Result", "map"),
    ("Result", "map_err"),
    ("Result", "map_or"),
    ("Result", "map_or_else"),
    ("Result", "or_else"),
    ("Result", "unwrap_or_else"),
    ("bool", "then"),
];
/// Those that run it for each thing in a list or a text.
const RUNNING_EACH: [Named; 57] = [
    ("BTreeMap", "retain"),
    ("DoubleEndedIterator", "rfind"),
    ("Extend", "extend"),
    ("FromIterator", "from_iter"),
    ("HashMap", "retain"),
    ("HashSet", "retain"),
    ("BTreeSet", "retain"),
    ("VecDeque", "retain"),
    ("Iterator", "all"),
    ("Iterator", "any"),
    ("Iterator", "collect"),
    ("Iterator", "count"),
    ("Iterator", "eq"),
    ("Iterator", "find"),
    ("Iterator", "find_map"),
    ("Iterator", "fold"),
    ("Iterator", "for_each"),
    ("Iterator", "last"),
    ("Iterator", "max"),
    ("Iterator", "max_by"),
    ("Iterator", "max_by_key"),
    ("Iterator", "min"),
    ("Iterator", "min_by"),
    ("Iterator", "min_by_key"),
    ("Iterator", "nth"),
    ("Iterator", "partition"),
    ("Iterator", "position"),
    ("Iterator", "product"),
    ("Iterator", "reduce"),
    ("Iterator", "rposition"),
    ("Iterator", "sum"),
    ("Iterator", "try_fold"),
    ("Iterator", "try_for_each"),
    ("Iterator", "unzip"),
    ("Vec", "retain"),
    ("Vec", "retain_mut"),
    ("[T; N]", "map"),
    ("[T]", "binary_search_by"),
    ("[T]", "binary_search_by_key"),
    ("[T]", "partition_point"),
    ("[T]", "sort_by"),
    ("[T]", "sort_by_cached_key"),
    ("[T]", "sort_by_key"),
    ("[T]", "sort_unstable_by"),
    ("[T]", "sort_unstable_by_key"),
    ("str", "contains"),
    ("str", "ends_with"),
    ("str", "find"),
    ("str", "rfind"),
    ("str", "starts_with"),
    ("str", "trim_end_matches"),
    ("str", "trim_matches"),
    ("str", "trim_start_matches"),
    ("Vec", "dedup_by_key"),
    ("Vec", "dedup_by"),
    ("Iterator", "is_sorted_by_key"),
    ("[T]", "is_sorted_by_key"),
];
/// Those that keep it in the iterator with which they answer.
const KEEPING_LAZY: [Named; 26] = [
    ("IntoIterator", "into_iter"),
    ("Iterator", "by_ref"),
    ("Iterator", "chain"),
    ("Iterator", "cloned"),
    ("Iterator", "copied"),
    ("Iterator", "enumerate"),
    ("Iterator", "filter"),
    ("Iterator", "filter_map"),
    ("Iterator", "flat_map"),
    ("Iterator", "flatten"),
    ("Iterator", "fuse"),
    ("Iterator", "inspect"),
    ("Iterator", "map"),
    ("Iterator", "map_while"),
    ("Iterator", "peekable"),
    ("Iterator", "rev"),
    ("Iterator", "scan"),
    ("Iterator", "skip"),
    ("Iterator", "skip_while"),
    ("Iterator", "step_by"),
    ("Iterator", "take"),
    ("Iterator", "take_while"),
    ("Iterator", "zip"),
    ("[T]", "chunk_by"),
    ("str", "split"),
    ("str", "split_inclusive"),
];

/// What a function of the language does with a closure, or with an iterator that holds one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hands {
    /// It runs it before it answers.
    Runs,
    /// It does so, or does not run it at all.
    MayRun,
    /// It runs it for each of several things.
    RunsEach,
    /// It keeps it in the iterator that it answers.
    Keeps,
    /// That is not told here.
    Untold,
}

impl Hands {
    pub(crate) fn of(call: &Call<&str>) -> Self {
        // A type of ours may have its own.
        if !is_language(call.to) || !is_language(call.real) {
            return Self::Untold;
        }
        let rules = [
            (&RUNNING[..], Self::Runs),
            (&MAY_RUN, Self::MayRun),
            (&RUNNING_EACH, Self::RunsEach),
            (&KEEPING_LAZY, Self::Keeps),
        ];
        let found = rules.into_iter().find(|(list, _)| among(call.to, list));
        found.map_or(Self::Untold, |(_, hands)| hands)
    }
}

/// Those that answer with the same case as what they are given, and with what lies in it.
const PASSING_WHOLE: [Named; 16] = [
    ("IntoFuture", "into_future"),
    ("Option", "as_deref"),
    ("Option", "as_mut"),
    ("Option", "as_ref"),
    ("Option", "cloned"),
    ("Option", "copied"),
    ("Option", "inspect"),
    ("Result", "as_mut"),
    ("Result", "as_ref"),
    ("Result", "cloned"),
    ("Result", "copied"),
    ("Result", "inspect"),
    ("Result", "inspect_err"),
    ("Result", "as_deref"),
    ("Result", "ok"),
    ("Try", "branch"),
];
/// Those that answer with the same case, in which something else may lie.
const PASSING_CASE: [Named; 5] = [
    ("Option", "map"),
    ("Option", "ok_or"),
    ("Option", "ok_or_else"),
    ("Result", "map"),
    ("Result", "map_err"),
];

/// The two cases that the `bool` of a function of the language tells apart, by `false` and by `true`.
pub(crate) fn tells(path: &str) -> Option<[&'static str; 2]> {
    let all = [
        (("Option", "is_none"), ["Some", "None"]),
        (("Option", "is_some"), ["None", "Some"]),
        (("Result", "is_err"), ["Ok", "Err"]),
        (("Result", "is_ok"), ["Err", "Ok"]),
    ];
    let found = all.iter().find(|(name, _)| among(path, &[*name]));
    found.filter(|_| is_language(path)).map(|(_, cases)| *cases)
}

/// The case that a function of the language was given wherever it comes back.
pub(crate) fn proves(path: &str) -> Option<&'static str> {
    let all = [
        (("Option", "expect"), "Some"),
        (("Option", "unwrap"), "Some"),
        (("Result", "expect"), "Ok"),
        (("Result", "expect_err"), "Err"),
        (("Result", "unwrap"), "Ok"),
        (("Result", "unwrap_err"), "Err"),
    ];
    let found = all.iter().find(|(name, _)| among(path, &[*name]));
    found.filter(|_| is_language(path)).map(|(_, case)| *case)
}

/// The good and the bad case of what a `?` is given.
pub(crate) fn asks(path: &str) -> Option<[&'static str; 2]> {
    match () {
        () if !is_language(path) => None,
        () if among(path, &[("Option", "branch")]) => Some(["Some", "None"]),
        () if among(path, &[("Result", "branch")]) => Some(["Ok", "Err"]),
        () => None,
    }
}

/// Whether a function of the language makes an `Option` of a `Result`, or the other way round.
pub(crate) fn swaps(path: &str) -> bool {
    let all = [
        ("Option", "ok_or"),
        ("Option", "ok_or_else"),
        ("Result", "ok"),
    ];
    is_language(path) && among(path, &all)
}

/// What of a case goes through a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Passes {
    /// The case and what lies in it.
    Whole,
    /// The case alone.
    Case,
    Not,
}

impl Passes {
    pub(crate) fn of(path: &str) -> Self {
        match () {
            () if !is_language(path) => Self::Not,
            () if among(path, &PASSING_WHOLE) => Self::Whole,
            () if among(path, &PASSING_CASE) => Self::Case,
            () => Self::Not,
        }
    }
}

/// Those that say something of a failure, such as whether it is one: it is gone where nobody looks at that.
const SAYING: [Named; 16] = [
    ("Option", "is_none"),
    ("Option", "is_none_or"),
    ("Option", "is_some"),
    ("Option", "is_some_and"),
    ("Ord", "cmp"),
    ("PartialEq", "eq"),
    ("PartialEq", "ne"),
    ("PartialOrd", "ge"),
    ("PartialOrd", "gt"),
    ("PartialOrd", "le"),
    ("PartialOrd", "lt"),
    ("PartialOrd", "partial_cmp"),
    ("Result", "is_err"),
    ("Result", "is_err_and"),
    ("Result", "is_ok"),
    ("Result", "is_ok_and"),
];
/// Those that end something without a look at it.
const ENDING: [Named; 2] = [("mem", "drop"), ("mem", "forget")];
/// Those that drop a failure or put something else in its place.
const LOSING: [Named; 15] = [
    ("Option", "map_or"),
    ("Option", "map_or_else"),
    ("Option", "or"),
    ("Option", "unwrap_or"),
    ("Option", "unwrap_or_default"),
    ("Option", "unwrap_or_else"),
    ("Result", "into_iter"),
    ("Result", "iter"),
    ("Result", "map_or"),
    ("Result", "map_or_else"),
    ("Result", "ok"),
    ("Result", "or"),
    ("Result", "unwrap_or"),
    ("Result", "unwrap_or_default"),
    ("Result", "unwrap_or_else"),
];
/// Those that run a closure on the failure, which may drop it or give it back.
const DECIDED: [Named; 2] = [("Option", "or_else"), ("Result", "or_else")];
/// Those whose answer still holds the failure of the first that they are given.
const KEEPING_FAILURE: [Named; 17] = [
    ("Clone", "clone"),
    ("Future", "poll"),
    ("Option", "and"),
    ("Option", "and_then"),
    ("Option", "as_deref_mut"),
    ("Option", "filter"),
    ("Option", "flatten"),
    ("Option", "transpose"),
    ("Option", "zip"),
    ("Pin", "new"),
    ("Pin", "new_unchecked"),
    ("Result", "and"),
    ("Result", "and_then"),
    ("Result", "as_deref_mut"),
    ("Result", "err"),
    ("Result", "flatten"),
    ("Result", "transpose"),
];
/// Those that look at the failure of the first that they are given, or end the program by it.
const LOOKING: [Named; 14] = [
    ("Argument", "new_debug"),
    ("Argument", "new_display"),
    ("Debug", "fmt"),
    ("Display", "fmt"),
    ("Hash", "hash"),
    ("Option", "expect"),
    ("Option", "unwrap"),
    ("Result", "expect"),
    ("Result", "expect_err"),
    ("Result", "unwrap"),
    ("Result", "unwrap_err"),
    ("ToString", "to_string"),
    ("bool", "then"),
    ("bool", "then_some"),
];
/// Those that put it into the first that they are given.
const PUTTING: [Named; 18] = [
    ("AtomicBool", "store"),
    ("AtomicBool", "swap"),
    ("BTreeMap", "insert"),
    ("BTreeSet", "insert"),
    ("Cell", "replace"),
    ("Cell", "set"),
    ("HashMap", "insert"),
    ("HashSet", "insert"),
    ("OnceCell", "set"),
    ("OnceLock", "set"),
    ("Option", "insert"),
    ("Option", "replace"),
    ("RefCell", "replace"),
    ("Sender", "send"),
    ("SyncSender", "send"),
    ("Vec", "push"),
    ("VecDeque", "push_back"),
    ("VecDeque", "push_front"),
];

/// What a function of the language does with a failure that it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keeps {
    /// The answer still holds that of the first that it is given.
    All,
    /// It is a `?`, by which the caller has it.
    Handed,
    /// It is gone.
    Lost,
    /// It is gone, and so is all that lies in it.
    Ended,
    /// The answer says something of it.
    Said,
    /// A closure makes something of it.
    Decided,
    /// It is looked at.
    Looked,
    /// It is put into the first that it is given.
    Put,
    Untold,
}

impl Keeps {
    /// What a trait's function does with one type is told by that type's own, and where that is ours by its code alone; the
    /// code of a future is its steps, and whoever asks for them gets what they make.
    pub(crate) fn of(call: &Call<&str>) -> Self {
        match Self::of_path(call.real) {
            Self::Untold if is_language(call.real) || among(call.to, &PASSING) => {
                Self::of_path(call.to)
            }
            keeps => keeps,
        }
    }

    fn of_path(path: &str) -> Self {
        match () {
            () if !is_language(path) => Self::Untold,
            () if among(path, &[("Try", "branch")]) => Self::Handed,
            () if among(path, &ENDING) => Self::Ended,
            () if among(path, &LOSING) => Self::Lost,
            () if among(path, &SAYING) => Self::Said,
            () if among(path, &DECIDED) => Self::Decided,
            () if among(path, &KEEPING_FAILURE) => Self::All,
            () if among(path, &LOOKING) => Self::Looked,
            () if among(path, &PUTTING) => Self::Put,
            () if Passes::of(path) != Passes::Not => Self::All,
            () => Self::Untold,
        }
    }
}

/// Where the language keeps what changes behind a shared borrow.
const CELLS: [[&str; 2]; 4] = [
    ["core", "cell"],
    ["core", "sync"],
    ["std", "sync"],
    ["std", "thread"],
];

fn is_cell(path: &str) -> bool {
    let ways = called(path);
    ways.iter()
        .any(|names| CELLS.iter().any(|cells| names.starts_with(cells)))
}

/// What the rules of the language say of a function, by its path alone.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rules {
    /// Whether it is of the language.
    pub(crate) language: bool,
    /// Whether it reads from outside of the program.
    pub(crate) outside: bool,
    /// Whether it is of a cell or a lock.
    pub(crate) cell: bool,
    pub(crate) answers: Answers,
    pub(crate) runs: Runs,
    pub(crate) leaves: Leaves,
    pub(crate) inside: Option<Inside>,
    pub(crate) may_fail: bool,
    pub(crate) passes: bool,
}

impl Rules {
    pub(crate) fn of(path: &str) -> Self {
        Self {
            language: is_language(path),
            outside: is_outside(path),
            cell: is_cell(path),
            answers: Answers::of(path),
            runs: Runs::of(path),
            leaves: Leaves::of(path),
            inside: looks_in(path),
            may_fail: may_fail(path),
            passes: passes(path),
        }
    }
}

/// Whether a path is of the language itself, whose functions work with what they are given alone.
pub(crate) fn is_language(path: &str) -> bool {
    let first = |path: &str| {
        let path = path.trim_start_matches('&').trim_start_matches("mut ");
        let rest = LANGUAGE.iter().find_map(|name| path.strip_prefix(name));
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    };
    if !path.starts_with('<') {
        return first(path);
    }
    let Some((inner, _)) = path.strip_prefix('<').and_then(|front| cut(front, ">"))
    else {
        return first(path);
    };
    // A type without a path is the language's own, such as `[T]`, or stands for any.
    let bare = |of: &str| cut(of, "::").is_none();
    match cut(inner, " as ") {
        Some((of, by)) => (bare(of) || first(of)) && first(by),
        None => bare(inner) || first(inner),
    }
}

/// Whether `pattern` names `path`: by its last names, `*` for any one.
pub(crate) fn fits(pattern: &str, path: &str) -> bool {
    let want: Vec<_> = pattern.split("::").collect();
    // Most paths do not hold the last name at all, and taking one apart costs far more than to look for it.
    if want
        .last()
        .is_some_and(|last| *last != "*" && !path.contains(last))
    {
        return false;
    }
    called(path).iter().any(|have| {
        have.len() >= want.len()
            && have[have.len() - want.len()..]
                .iter()
                .zip(&want)
                .all(|(have, want)| *want == "*" || have == want)
    })
}

/// The names among `of` that are nearest to `said` by their letters, at most three.
pub(crate) fn near<'t>(
    said: &str,
    of: impl IntoIterator<Item = &'t str>,
) -> Vec<&'t str> {
    let asked = last(said);
    let mut all: Vec<(usize, &str)> = of
        .into_iter()
        .map(|name| (strsim::damerau_levenshtein(asked, last(name)), name))
        .filter(|(far, name)| *far * 3 <= asked.len().max(last(name).len()))
        .collect();
    all.sort_unstable();
    all.dedup();
    all.into_iter().take(3).map(|(_, name)| name).collect()
}
