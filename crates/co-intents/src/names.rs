//! What a path of the compiler is called in a check.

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
    for (at, letter) in letters.iter().enumerate() {
        let arrow = *letter == b'>' && letters[..at].ends_with(b"-");
        if depth == 0 && !arrow && letters[at..].starts_with(by.as_bytes()) {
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

/// A function by the type or the trait that has it, or by its module, and its name. Each that stands in a list below has a
/// case of its own in `tests/intents/library.rs`; what any other one does is not told.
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

/// Whether this function of the language answers a failure only where what it is given first is one.
pub(crate) fn fails_alike(path: &str) -> bool {
    may_fail(path) || passes(path)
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
