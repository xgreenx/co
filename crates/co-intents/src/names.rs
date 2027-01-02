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
    for (at, letter) in text.char_indices() {
        let arrow = letter == '>' && text[..at].ends_with('-');
        if depth == 0 && !arrow && text[at..].starts_with(by) {
            return Some((&text[..at], &text[at + by.len()..]));
        }
        match letter {
            '<' => depth += 1,
            '>' if !arrow => depth = depth.saturating_sub(1),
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
pub(crate) fn called(path: &str) -> Vec<Vec<&str>> {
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
pub(crate) fn is_outside(path: &str) -> bool {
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

/// The functions of the language that leave in what is lent to them all that it holds. Any other may take something out.
const KEEPING: [&str; 53] = [
    "append",
    "as_deref_mut",
    "as_mut",
    "as_mut_ptr",
    "as_mut_slice",
    "as_mut_str",
    "borrow_mut",
    "by_ref",
    "chunks_mut",
    "deref_mut",
    "entry",
    "extend",
    "extend_from_slice",
    "first_mut",
    "flush",
    "get_mut",
    "index_mut",
    "insert",
    "insert_str",
    "into_iter",
    "iter_mut",
    "last_mut",
    "lock",
    "make_ascii_lowercase",
    "make_ascii_uppercase",
    "new",
    "new_unchecked",
    "next",
    "next_back",
    "peek",
    "pin",
    "poll",
    "push",
    "push_back",
    "push_front",
    "push_str",
    "reserve",
    "reverse",
    "shrink_to_fit",
    "sort",
    "sort_by",
    "sort_by_cached_key",
    "sort_by_key",
    "sort_unstable",
    "sort_unstable_by",
    "sort_unstable_by_key",
    "split_at_mut",
    "split_first_mut",
    "split_last_mut",
    "values_mut",
    "write_all",
    "write_fmt",
    "write_str",
];
/// Those that answer one or another of the things that they are given.
const CHOOSING: [&str; 8] = [
    "and",
    "clamp",
    "max",
    "min",
    "or",
    "or_insert",
    "unwrap_or",
    "xor",
];
/// Those that answer all that lies in each thing that they are given.
const HANDING_ON: [&str; 90] = [
    "as_bytes",
    "as_bytes_mut",
    "as_deref",
    "as_deref_mut",
    "as_mut",
    "as_mut_slice",
    "as_mut_str",
    "as_os_str",
    "as_path",
    "as_ref",
    "as_slice",
    "as_str",
    "borrow",
    "borrow_mut",
    "box_assume_init_into_vec_unsafe",
    "branch",
    "by_ref",
    "chain",
    "clone",
    "cloned",
    "collect",
    "concat",
    "copied",
    "deref",
    "deref_mut",
    "display",
    "expect",
    "extend",
    "filter",
    "flatten",
    "format",
    "from",
    "from_iter",
    "from_output",
    "from_ref",
    "from_residual",
    "from_utf8",
    "from_utf8_lossy",
    "fuse",
    "get_context",
    "insert_str",
    "inspect",
    "into",
    "into_boxed_path",
    "into_boxed_str",
    "into_bytes",
    "into_future",
    "into_inner",
    "into_iter",
    "into_os_string",
    "into_owned",
    "into_path_buf",
    "into_string",
    "into_vec",
    "iter",
    "iter_mut",
    "join",
    "leak",
    "must_use",
    "new",
    "new_debug",
    "new_display",
    "new_unchecked",
    "ok",
    "peekable",
    "pin",
    "poll",
    "push",
    "push_str",
    "rev",
    "to_ascii_lowercase",
    "to_ascii_uppercase",
    "to_lowercase",
    "to_os_string",
    "to_owned",
    "to_path_buf",
    "to_str",
    "to_string",
    "to_string_lossy",
    "to_uppercase",
    "to_vec",
    "transpose",
    "trim",
    "trim_end",
    "trim_start",
    "unwrap",
    "with_extension",
    "write_fmt",
    "write_str",
    "zip",
];
/// Those that answer one piece of what they are given, such as one element of a list, or a part of a text.
const PICKING: [&str; 72] = [
    "back",
    "back_mut",
    "bytes",
    "char_indices",
    "chars",
    "chunks",
    "components",
    "drain",
    "entry",
    "enumerate",
    "extension",
    "file_name",
    "file_stem",
    "find",
    "first",
    "first_key_value",
    "first_mut",
    "front",
    "front_mut",
    "into_keys",
    "into_values",
    "keys",
    "last",
    "last_key_value",
    "last_mut",
    "lines",
    "max",
    "max_by",
    "max_by_key",
    "min",
    "min_by",
    "min_by_key",
    "next",
    "next_back",
    "next_if",
    "next_if_eq",
    "or_insert_with",
    "parent",
    "parse",
    "peek",
    "peek_mut",
    "pop",
    "pop_back",
    "pop_first",
    "pop_front",
    "pop_last",
    "rsplit",
    "rsplit_once",
    "rsplitn",
    "skip",
    "skip_while",
    "split",
    "split_at",
    "split_first",
    "split_last",
    "split_off",
    "split_once",
    "split_whitespace",
    "splitn",
    "step_by",
    "strip_prefix",
    "strip_suffix",
    "take",
    "take_while",
    "trim_end_matches",
    "trim_matches",
    "trim_start_matches",
    "try_from",
    "try_into",
    "values",
    "values_mut",
    "windows",
];
/// Those that are told beside what they read which piece of it is meant.
const POINTING: [&str; 7] = [
    "get",
    "get_mut",
    "index",
    "index_mut",
    "nth",
    "remove",
    "swap_remove",
];
/// Those that make a list, a map or a text in which nothing lies yet.
const BEGINNING: [&str; 3] = ["new", "new_uninit", "with_capacity"];
/// Those that answer what the function which they are handed makes.
const MAKING: [&str; 6] = [
    "and_then",
    "filter_map",
    "flat_map",
    "map",
    "map_while",
    "then",
];
/// Those that ask the function which they are handed about what they are given, and answer that.
const DECIDING: [&str; 17] = [
    "filter",
    "find",
    "inspect",
    "map_err",
    "max_by",
    "max_by_key",
    "min_by",
    "min_by_key",
    "ok_or_else",
    "position",
    "rposition",
    "skip_while",
    "split",
    "take_while",
    "trim_end_matches",
    "trim_matches",
    "trim_start_matches",
];
/// Those that answer what they are given, or else what the function which they are handed makes.
const FALLING_BACK: [&str; 4] = [
    "get_or_insert_with",
    "or_else",
    "or_insert_with",
    "unwrap_or_else",
];
/// Those that answer what the function which they are handed makes, or else something that they are given for that.
const CHOOSING_BY: [&str; 2] = ["map_or", "map_or_else"];
/// Those of `Option` and `Result` that go on with what lies in `Some` or `Ok`.
const LOOKING_IN: [&str; 25] = [
    "and",
    "and_then",
    "branch",
    "cloned",
    "copied",
    "expect",
    "filter",
    "flatten",
    "inspect",
    "into_iter",
    "map",
    "map_err",
    "map_or",
    "map_or_else",
    "ok",
    "ok_or",
    "ok_or_else",
    "or",
    "or_else",
    "unwrap",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
    "xor",
    "zip",
];
/// Those that do so behind a borrow.
const LOOKING_BEHIND: [&str; 9] = [
    "as_deref",
    "as_deref_mut",
    "as_mut",
    "as_ref",
    "clone",
    "get_or_insert_with",
    "iter",
    "iter_mut",
    "take",
];
/// Those among them that answer it as it lies there.
const LEAVING_WHOLE: [&str; 14] = [
    "branch",
    "expect",
    "filter",
    "inspect",
    "map_err",
    "ok",
    "ok_or",
    "ok_or_else",
    "or",
    "or_else",
    "unwrap",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
];
/// Those that answer a future, or what one makes, as the future that they are given.
const PASSING: [&str; 5] = ["from_output", "into_future", "new_unchecked", "pin", "poll"];

fn last(path: &str) -> String {
    let name = short(path);
    name.rsplit("::").next().unwrap_or_default().to_owned()
}

/// What a function of the language answers of what it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answers {
    /// All that lies in each of them.
    All,
    /// One piece of them.
    Piece,
    /// One piece of the first; the others say which.
    PieceOfFirst,
    /// One of them.
    One,
    /// Something in which nothing lies yet.
    Nothing,
    /// The first: what else it is given is for where that fails.
    First,
    /// That is not told here.
    Untold,
}

impl Answers {
    /// What the function with this path answers where it is given so many things.
    pub(crate) fn of(path: &str, given: usize) -> Self {
        let name = last(path);
        let among = |list: &[&str]| list.contains(&name.as_str());
        match given {
            0 if among(&BEGINNING) => Self::Nothing,
            // `max` of one list answers a piece of it, and of two values one of them.
            2.. if among(&CHOOSING) => Self::One,
            _ if looks_in(path).is_some_and(|inside| inside.whole) => Self::First,
            _ if among(&POINTING) => Self::PieceOfFirst,
            _ if among(&HANDING_ON) => Self::All,
            _ if among(&PICKING) => Self::Piece,
            _ => Self::Untold,
        }
    }
}

/// What a function of the language does with a function that it is handed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Runs {
    /// It answers what that one makes.
    Makes,
    /// It asks that one, and answers what it is given beside.
    Decides,
    /// It answers what it is given, or what that one makes.
    FallsBack,
    /// It answers what that one makes, or what it is given for where there is nothing.
    MakesOr,
    /// That is not told here.
    Untold,
}

impl Runs {
    pub(crate) fn of(path: &str) -> Self {
        let name = last(path);
        let among = |list: &[&str]| list.contains(&name.as_str());
        match () {
            () if among(&MAKING) => Self::Makes,
            () if among(&DECIDING) => Self::Decides,
            () if among(&FALLING_BACK) => Self::FallsBack,
            () if among(&CHOOSING_BY) => Self::MakesOr,
            () => Self::Untold,
        }
    }
}

/// Where the thing lies that a function of `Option` or `Result` goes on with.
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
pub(crate) fn looks_in(path: &str) -> Option<Inside> {
    let (variant, field) =
        called(path)
            .iter()
            .find_map(|names| match names.as_slice() {
                [_, _, "Option", _] => Some(("Some", "core::option::Option::Some::0")),
                [_, _, "Result", _] => Some(("Ok", "core::result::Result::Ok::0")),
                _ => None,
            })?;
    let name = last(path);
    let name = name.as_str();
    let behind = LOOKING_BEHIND.contains(&name);
    (behind || LOOKING_IN.contains(&name)).then(|| Inside {
        behind,
        variant,
        field,
        whole: LEAVING_WHOLE.contains(&name),
    })
}

/// Whether this function of the language answers the future that it is given, or what that one makes.
pub(crate) fn passes(path: &str) -> bool {
    PASSING.contains(&last(path).as_str())
}

/// Whether this function of the language leaves in what it changes all that this held.
pub(crate) fn keeps(path: &str) -> bool {
    KEEPING.contains(&last(path).as_str()) && !fits("Option::insert", path)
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
    called(path).iter().any(|have| {
        have.len() >= want.len()
            && have[have.len() - want.len()..]
                .iter()
                .zip(&want)
                .all(|(have, want)| *want == "*" || have == want)
    })
}
