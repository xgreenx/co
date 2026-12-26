//! What a change adds or leaves behind without a caller outside tests.

use super::code::{
    LIB,
    Post,
    TESTS,
};
use co_callers::Uncalled;
use co_core::System;

impl Post {
    /// Each name that a change of `changes` adds or leaves without a caller, a left one behind a `-`.
    fn uncalled(&self, changes: &[(&str, &str)]) -> Vec<String> {
        let head = self.change(changes);
        let asked = self.asked(&self.base, &head);
        let uncalled = self.index.uncalled(&asked, None, &System::default());
        let told = |one: Uncalled| {
            assert_eq!(one.at.file, LIB);
            format!("{}{}", if one.left { "-" } else { "+" }, one.name)
        };
        uncalled
            .expect("git answers")
            .into_iter()
            .map(told)
            .collect()
    }
}

/// Breaks: name each new function; or name the one below it too, which goes with it.
#[test]
fn a_new_function_that_nothing_calls_is_named() {
    let new = "    1;\n}\n\nfn lonely() {\n    below();\n}\n\nfn below() {\n    8;\n}\n";
    assert_eq!(Post::new().uncalled(&[("    1;\n}\n", new)]), ["+lonely"]);
    let called = [
        ("    1;\n}\n", new),
        ("    checked();", "    checked();\n    lonely();"),
    ];
    assert_eq!(Post::new().uncalled(&called), Vec::<String>::new());
}

/// Each of five types has a new `cut`, and a new line calls it. Break: take a name that many share for one that nobody
/// calls.
#[test]
fn a_new_function_whose_name_many_share_is_called_all_the_same() {
    let types: String = ["A", "B", "C", "D", "E"]
        .map(|of| {
            format!(
                "struct {of} {{}}\n\nimpl {of} {{\n    fn cut(&self) {{\n        8;\n    }}\n}}\n\n"
            )
        })
        .concat();
    let more = format!("    1;\n}}\n\n{types}");
    let calls = "    checked();\n    a.cut();";
    let found =
        Post::new().uncalled(&[("    1;\n}\n", &more), ("    checked();", calls)]);
    assert_eq!(found, Vec::<String>::new());
    let alone = Post::new().uncalled(&[("    1;\n}\n", &more)]);
    assert_eq!(
        alone,
        ["+A::cut", "+B::cut", "+C::cut", "+D::cut", "+E::cut"]
    );
}

/// `size` is called by a test too. Breaks: take a test for a caller; or look at the changed names alone.
#[test]
fn a_function_that_loses_its_last_caller_is_named() {
    let post = Post::new();
    assert!(post.has(TESTS));
    assert_eq!(
        post.uncalled(&[("    size();\n}\n\nfn size", "    2;\n}\n\nfn size")]),
        ["-size"]
    );
}

/// Break: name what keeps another caller, or what goes with its caller.
#[test]
fn what_keeps_a_caller_or_goes_too_is_not_named() {
    let moved = [
        ("    size();\n}\n\nfn size", "    2;\n}\n\nfn size"),
        ("    LIMIT;", "    LIMIT;\n    size();"),
    ];
    assert_eq!(Post::new().uncalled(&moved), Vec::<String>::new());
    let gone = [("    size();\n}\n\nfn size() {\n    1;\n}\n", "    2;\n}\n")];
    assert_eq!(Post::new().uncalled(&gone), Vec::<String>::new());
}

/// Breaks: read no attribute; no text; or take the function that a trait asks for, or one for tests, for one without a
/// caller.
#[test]
fn what_a_caller_of_its_own_runs_is_not_named() {
    for new in [
        "#[no_mangle]\nfn lonely() {\n    8;\n}\n",
        "#[cfg(test)]\nfn lonely() {\n    8;\n}\n",
        "#[cfg(feature = \"test-helpers\")]\nfn lonely() {\n    8;\n}\n",
        "fn lonely() {\n    8;\n}\n\n#[serde(default = \"lonely\")]\nstruct Read {}\n",
        "trait Reads {\n    fn lonely();\n}\n",
        "struct Read {}\n\nimpl fmt::Display for Read {\n    fn fmt() {\n        8;\n    }\n}\n",
    ] {
        let more = format!("    1;\n}}\n\n{new}");
        let found = Post::new().uncalled(&[("    1;\n}\n", &more)]);
        assert_eq!(found, Vec::<String>::new(), "{new}");
    }
    let plain = "    1;\n}\n\n#[must_use]\n#[inline]\nfn lonely() {\n    8;\n}\n";
    assert_eq!(Post::new().uncalled(&[("    1;\n}\n", plain)]), ["+lonely"]);
}
