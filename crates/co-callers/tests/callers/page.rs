//! The entry points of a page: its buttons, and what else the browser calls.

use crate::{
    Told as _,
    code::{
        Name,
        Post,
    },
};

const CARD: &str = r#"import { byId, button } from './dom.js'
import { wide } from './wide.js'

/** Shows `it's` card. */
export function card(task) {
  const stop = button('Stop it', () => {
    halt(task)
  })
  const again = button(task ? 'Do it (again)' : 'Do it', () => redo(), /[)']/)
  return [stop, again, sorted([2, 1])]
}

function halt(task) {
  return `${task} is ${{ a: '}' }.a} halted`
}

const redo = () => wide(3)

function sorted(all) {
  return all.sort()
}

export function lists() {
  byId('list').addEventListener('scroll', () => sorted([]))
}

byId('all').addEventListener('click', () => {
  wide(1)
})
"#;

const CARD_NAMES: &[Name] = &[
    ("import { byId", "page/`card.js`/", Some("")),
    ("import { byId", "page/`dom.js`/byId().", None),
    ("import { byId", "page/`dom.js`/button().", None),
    ("import { wide", "page/`wide.js`/wide().", None),
    (
        "export function card",
        "page/`card.js`/card().",
        Some("export function card"),
    ),
    ("  const stop", "page/`dom.js`/button().", None),
    ("    halt(task)", "page/`card.js`/halt().", None),
    ("    halt(task)", "page/`card.js`/card().(task)", None),
    ("  const again", "page/`dom.js`/button().", None),
    ("  const again", "page/`card.js`/redo().", None),
    ("  return [stop", "page/`card.js`/sorted().", None),
    (
        "function halt",
        "page/`card.js`/halt().",
        Some("function halt"),
    ),
    ("const redo", "page/`card.js`/redo().", Some("const redo")),
    ("const redo", "page/`wide.js`/wide().", None),
    (
        "function sorted",
        "page/`card.js`/sorted().",
        Some("function sorted"),
    ),
    (
        "export function lists",
        "page/`card.js`/lists().",
        Some("export function lists"),
    ),
    (
        "  byId('list')",
        "typescript lib/`lib.dom.d.ts`/HTMLElement#addEventListener().",
        None,
    ),
    ("  byId('list')", "page/`card.js`/sorted().", None),
    (
        "byId('all')",
        "typescript lib/`lib.dom.d.ts`/HTMLElement#addEventListener().",
        None,
    ),
    ("  wide(1)", "page/`wide.js`/wide().", None),
];

const DOM: &str = r#"export const byId = (id) => document.getElementById(id)

function plain(className, press, ...children) {
  const made = document.createElement('button')
  made.addEventListener('click', press)
  return made
}

export function button(words, press) {
  return plain('button', ({ detail }) => detail < 2 && press(), words)
}
"#;

const DOM_NAMES: &[Name] = &[
    ("export const byId", "page/`dom.js`/", Some("")),
    (
        "export const byId",
        "page/`dom.js`/byId().",
        Some("export const byId"),
    ),
    (
        "function plain",
        "page/`dom.js`/plain().",
        Some("function plain"),
    ),
    (
        "function plain",
        "page/`dom.js`/plain().(press)",
        Some("function plain"),
    ),
    (
        "  made.addEventListener",
        "typescript lib/`lib.dom.d.ts`/HTMLElement#addEventListener().",
        None,
    ),
    (
        "  made.addEventListener",
        "page/`dom.js`/plain().(press)",
        None,
    ),
    (
        "export function button",
        "page/`dom.js`/button().",
        Some("export function button"),
    ),
    (
        "export function button",
        "page/`dom.js`/button().(press)",
        Some("export function button"),
    ),
    ("  return plain", "page/`dom.js`/plain().", None),
    ("  return plain", "page/`dom.js`/button().(press)", None),
];

const WIDE: &str = "export function wide(n) {\n  return n\n}\n";

const WIDE_NAMES: &[Name] = &[
    ("export function wide", "page/`wide.js`/", Some("")),
    (
        "export function wide",
        "page/`wide.js`/wide().",
        Some("export function wide"),
    ),
];

const SPEC: &str = "test('it stops', async ({ page }) => {\n  await page.getByRole('button', { name: 'Stop it' }).click()\n})\n";

/// The page whose first script is `file`.
fn page(file: &str) -> Post {
    let mut scripts = [
        ("page/card.js", CARD, CARD_NAMES),
        ("page/dom.js", DOM, DOM_NAMES),
        ("page/wide.js", WIDE, WIDE_NAMES),
    ];
    let at = scripts
        .iter()
        .position(|(name, ..)| *name == file)
        .expect("a script");
    scripts.swap(0, at);
    Post::page(&scripts, SPEC, &[])
}

/// Each name that the change of `old` to `new` in `file` changes, with the ways up from it.
fn ways(file: &str, old: &str, new: &str) -> Vec<(String, Vec<String>)> {
    ways_with(file, (old, new), &[])
}

/// The same, where `names` stand in the new text beside those whose lines stay.
fn ways_with(
    file: &str,
    change: (&str, &str),
    names: &[Name],
) -> Vec<(String, Vec<String>)> {
    let changed = page(file).changed_with(&[change], names);
    let told = |one: &co_callers::Changed| {
        (
            one.name.clone(),
            one.ways.iter().map(|way| way.told()).collect(),
        )
    };
    changed.iter().map(told).collect()
}

/// Breaks, each in turn: name a button by its function; take the words of the listener for those of the button; close a call
/// at a bracket in a string or a pattern; or count a name that is brought in as one that is used.
#[test]
fn a_button_is_named_by_its_words() {
    let card = "Button Stop it, Do it (again), Do it: ".to_owned();
    assert_eq!(
        ways("page/card.js", "is ${{ a: '}' }.a} halted", "stands"),
        [(
            "page::card.js::halt".to_owned(),
            vec![format!("{card}page::card.js::card")]
        )]
    );
    assert_eq!(
        ways(
            "page/card.js",
            "  return [stop, again,",
            "  return [again, stop,"
        ),
        [("page::card.js::card".to_owned(), vec![card])]
    );
}

/// Breaks: read a template in a template by a call of the same function.
#[test]
fn templates_stand_in_each_other_as_deep_as_they_like() {
    let deep = 100_000;
    let (opens, closes) = ("`${".repeat(deep), "}`".repeat(deep));
    let halted = "is ${{ a: '}' }.a} halted";
    let nested = ways("page/card.js", halted, &format!("is ${{{opens}1{closes}}}"));
    assert!(!nested.is_empty());
    assert_eq!(nested, ways("page/card.js", halted, "stands"));
}

/// Breaks: read a script for its code, however large it is.
#[test]
fn a_script_that_nobody_wrote_shows_no_button() {
    let halted = "is ${{ a: '}' }.a} halted";
    assert_eq!(
        ways("page/card.js", halted, &"=".repeat(4 << 20)),
        [("page::card.js::halt".to_owned(), Vec::new())]
    );
}

/// Breaks: count the lines from the start of the text for each import; or read on to its end for each `export {` that
/// nothing closes. Then this takes hours.
#[test]
fn many_imports_are_read_in_one_pass() {
    let halted = "is ${{ a: '}' }.a} halted";
    let many = "\nexport {\nimport'a'".repeat(200_000);
    let text = format!("stands`\n}}\n{many}\nfunction last() {{\n  return `");
    assert!(!ways("page/card.js", halted, &text).is_empty());
}

/// Breaks, each in turn: leave what stands at the top of a script to nobody; call a scroll a button; or take the end of a
/// signal, which something else began, for an entry point.
#[test]
fn a_listener_without_words_is_named_by_its_event() {
    assert_eq!(
        ways("page/wide.js", "  return n", "  return n + 1"),
        [(
            "page::wide.js::wide".to_owned(),
            vec![
                "Button click in page::card.js, untested: page::card.js".to_owned(),
                "Button Stop it, Do it (again), Do it: page::card.js::redo < page::card.js::card".to_owned(),
            ]
        )]
    );
    let sorted = ways("page/card.js", "all.sort()", "all.toSorted()");
    let by = "Handler scroll in page::card.js::lists, untested: page::card.js::lists";
    assert!(sorted[0].1.contains(&by.to_owned()), "{sorted:?}");
    let ended = ways("page/card.js", "'scroll'", "'abort'");
    assert_eq!(ended, [("page::card.js::lists".to_owned(), Vec::new())]);
}

/// Break: take the function that hands a listener on for the button.
#[test]
fn what_makes_the_buttons_is_none_itself() {
    let made = ways("page/dom.js", "detail < 2", "detail < 3");
    let card = "Button Stop it, Do it (again), Do it: page::card.js::card".to_owned();
    assert_eq!(made, [("page::dom.js::button".to_owned(), vec![card])]);
}

/// Breaks: take a constant that holds a function for a value, and those who call it stand among its readers.
#[test]
fn a_function_in_a_constant_has_callers() {
    let post = page("page/card.js");
    let head = post.change(&[("wide(3)", "wide(4)")]);
    let reaches = post.reaches(&post.base, head);
    let callers = reaches.steps.iter().map(|step| {
        let names = step.callers.iter().map(|caller| caller.step.name.as_str());
        names.collect::<Vec<_>>()
    });
    let callers: Vec<Vec<&str>> = callers.collect();
    assert_eq!(callers.first(), Some(&vec!["page::card.js::card"]));
    assert!(reaches.users.is_empty());
}

/// Breaks: read a script by the rules of Rust, and what stands inside a function is a name of its own; or take a comment or
/// what is brought in for a change.
#[test]
fn a_new_function_is_known_and_a_comment_changes_nothing() {
    let with = "const redo = () => fresh()\n\nfunction fresh() {\n  const made = 1\n  return made\n}";
    let changed = ways_with(
        "page/card.js",
        ("const redo = () => wide(3)", with),
        &[
            ("const redo", "page/`card.js`/redo().", Some("const redo")),
            ("const redo", "page/`card.js`/fresh().", None),
            (
                "function fresh()",
                "page/`card.js`/fresh().",
                Some("function fresh()"),
            ),
        ],
    );
    let names: Vec<&str> = changed.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["page::card.js::redo", "page::card.js::fresh"]);
    let up =
        "Button Stop it, Do it (again), Do it: page::card.js::redo < page::card.js::card";
    assert_eq!(changed[1].1, [up]);

    assert_eq!(
        ways(
            "page/card.js",
            "/** Shows `it's` card. */",
            "/** Shows a card. */"
        ),
        []
    );
    let more = "import { wide } from './wide.js'\nimport { other } from './other.js'";
    assert_eq!(
        ways("page/card.js", "import { wide } from './wide.js'", more),
        []
    );
}

/// Breaks: look for a changed line only in what has a definition, and what stands at the top of a script changes unseen; or
/// name nobody for a call that is new there.
#[test]
fn a_change_at_the_top_of_a_script_is_the_scripts_own() {
    let own = "Button click in page::card.js, untested: page::card.js";
    let script = [(
        "page::card.js".to_owned(),
        vec!["Button click in page::card.js, untested: ".to_owned()],
    )];
    assert_eq!(
        ways("page/card.js", "  wide(1)\n})", "  wide(2)\n})"),
        script
    );

    let with = "  wide(1)\n  fresh()\n})\n\nfunction fresh() {\n  const made = 1\n  return made\n}";
    let changed = ways_with(
        "page/card.js",
        ("  wide(1)\n})", with),
        &[
            ("  fresh()", "page/`card.js`/fresh().", None),
            (
                "function fresh()",
                "page/`card.js`/fresh().",
                Some("function fresh()"),
            ),
        ],
    );
    let fresh = changed
        .iter()
        .find(|(name, _)| name == "page::card.js::fresh");
    assert_eq!(
        fresh.map(|(_, ways)| ways.as_slice()),
        Some(&[own.to_owned()][..]),
        "{changed:?}"
    );
}

/// Breaks: say of scripts that nothing compiled them, though their indexer reads the types; or say nothing of Rust that was
/// read so.
#[test]
fn an_index_of_scripts_says_what_scripts_lack() {
    let gaps = |post: &Post, change: (&str, &str)| {
        post.reaches(&post.base, post.change(&[change])).gaps
    };
    let scripts = "In JavaScript and TypeScript a call is missing where nothing says the type of what is called.";
    assert_eq!(
        gaps(&page("page/dom.js"), ("detail < 2", "detail < 3")),
        [scripts]
    );
    let rust = Post::new();
    let unread = rust.reaches(&rust.base, rust.base.clone()).gaps;
    assert_eq!(
        unread,
        ["Many calls are missing: the code was read, not compiled."]
    );
}
