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

/// The functions of the language that change a list, a map or a text and leave in it all that it holds.
const KEEPING: [&str; 20] = [
    "append",
    "entry",
    "extend",
    "extend_from_slice",
    "get_mut",
    "insert",
    "insert_str",
    "push",
    "push_back",
    "push_front",
    "push_str",
    "reserve",
    "sort_by",
    "sort_by_cached_key",
    "sort_by_key",
    "sort_unstable_by",
    "sort_unstable_by_key",
    "write_all",
    "write_fmt",
    "write_str",
];

/// The functions of the language that answer one or another of the things that they are given.
const CHOOSING: [&str; 9] = [
    "and",
    "clamp",
    "map_or",
    "max",
    "min",
    "or",
    "or_insert",
    "unwrap_or",
    "xor",
];
/// Those that answer all that lies in each thing that they are given. Of any other it is not told whether it answers one piece
/// alone, such as one element of a list.
const HANDING_ON: [&str; 81] = [
    "as_bytes",
    "as_deref",
    "as_mut",
    "as_mut_slice",
    "as_os_str",
    "as_path",
    "as_ref",
    "as_slice",
    "as_str",
    "borrow",
    "borrow_mut",
    "box_assume_init_into_vec_unsafe",
    "branch",
    "chain",
    "clone",
    "cloned",
    "collect",
    "concat",
    "copied",
    "deref",
    "deref_mut",
    "display",
    "err",
    "expect",
    "extend",
    "filter",
    "flatten",
    "format",
    "from",
    "from_iter",
    "from_output",
    "from_residual",
    "insert_str",
    "into",
    "into_boxed_path",
    "into_boxed_str",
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
    "map",
    "map_err",
    "must_use",
    "new",
    "new_debug",
    "new_display",
    "ok",
    "ok_or",
    "ok_or_else",
    "or_else",
    "push",
    "push_str",
    "rev",
    "to_ascii_lowercase",
    "to_lowercase",
    "to_os_string",
    "to_owned",
    "to_path_buf",
    "to_str",
    "to_string",
    "to_string_lossy",
    "to_uppercase",
    "to_vec",
    "trim",
    "trim_end",
    "trim_start",
    "unwrap",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
    "with_extension",
    "write_fmt",
    "write_str",
    "zip",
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
/// Those that are given nothing beside what they change, and take something out of it or all.
const TAKING: [&str; 7] = [
    "clear",
    "pop",
    "pop_back",
    "pop_first",
    "pop_front",
    "pop_last",
    "take",
];

fn last(path: &str) -> String {
    let name = short(path);
    name.rsplit("::").next().unwrap_or_default().to_owned()
}

/// Whether this function of the language answers all that lies in each thing that it is given.
pub(crate) fn hands_on(path: &str) -> bool {
    HANDING_ON.contains(&last(path).as_str())
}

/// Whether this function of the language reads the first thing that it is given, and the others say where.
pub(crate) fn points(path: &str) -> bool {
    POINTING.contains(&last(path).as_str())
}

/// Whether this function of the language makes something in which nothing lies yet.
pub(crate) fn begins(path: &str) -> bool {
    BEGINNING.contains(&last(path).as_str())
}

/// Whether what this function of the language answers is one of the things that it is given, and not made of all.
pub(crate) fn chooses(path: &str) -> bool {
    CHOOSING.contains(&last(path).as_str())
}

/// Whether this function of the language, which is given nothing beside what it changes, takes something out of that.
pub(crate) fn takes_out(path: &str) -> bool {
    TAKING.contains(&last(path).as_str())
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
