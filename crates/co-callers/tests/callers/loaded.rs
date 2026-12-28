//! The entry points that no listener shows: what React runs and draws, what a page or `import()` loads, and what
//! Cloudflare starts.

use crate::{
    Told as _,
    code::{
        Name,
        Post,
    },
};
use std::time::{
    Duration,
    Instant,
};

const MAIN: &str = r#"import { createRoot } from 'react-dom/client'
import { Shell } from './shell'

warm()
createRoot(document.body).render(<Shell />)

function warm() {
  return 1
}
"#;

const MAIN_NAMES: &[Name] = &[
    ("import { createRoot", "web src/`main.tsx`/", Some("")),
    ("warm()", "web src/`main.tsx`/warm().", None),
    ("createRoot(", "web src/`shell.tsx`/Shell().", None),
    (
        "function warm",
        "web src/`main.tsx`/warm().",
        Some("function warm"),
    ),
];

const SHELL: &str = r#"import { useEffect, useLayoutEffect } from 'react'

/* import('./worker') and useEffect(() => never()) are words here. */
const pages = { paid: () => import('./paid') }

export function Shell() {
  useLayoutEffect(() => measure())
  return <Panel onDone={() => told()} wide={1 < 2} />
}

function Panel({ onDone }) {
  return (
    <form
      onSubmit={(event) => { sent(`${event} }`) }}
      className="a > b"
    >
      <button type="button" disabled={!onDone} onClick={() => halt()}>
        Stop it
      </button>
      <button aria-label="Close the card" onClick={shut}><i /></button>
      <ul onScrollCapture={() => measure()} />
    </form>
  )
}

const halt = () => 1;

const shut = () => 2;

const sent = (what: Array<string>) => 3;

const told = () => 4;

const measure = () => 5;

export function never() {
  return 6
}
"#;

const SHELL_NAMES: &[Name] = &[
    ("import { useEffect", "web src/`shell.tsx`/", Some("")),
    (
        "const pages",
        "web src/`shell.tsx`/pages.",
        Some("const pages"),
    ),
    (
        "export function Shell",
        "web src/`shell.tsx`/Shell().",
        Some("export function Shell"),
    ),
    ("  useLayoutEffect(", "web src/`shell.tsx`/measure.", None),
    ("  return <Panel", "web src/`shell.tsx`/Panel().", None),
    ("  return <Panel", "web src/`shell.tsx`/told.", None),
    (
        "function Panel",
        "web src/`shell.tsx`/Panel().",
        Some("function Panel"),
    ),
    ("      onSubmit", "web src/`shell.tsx`/sent.", None),
    ("      <button type", "web src/`shell.tsx`/halt.", None),
    ("      <button aria", "web src/`shell.tsx`/shut.", None),
    ("      <ul", "web src/`shell.tsx`/measure.", None),
    (
        "const halt",
        "web src/`shell.tsx`/halt.",
        Some("const halt"),
    ),
    (
        "const shut",
        "web src/`shell.tsx`/shut.",
        Some("const shut"),
    ),
    (
        "const sent",
        "web src/`shell.tsx`/sent.",
        Some("const sent"),
    ),
    (
        "const told",
        "web src/`shell.tsx`/told.",
        Some("const told"),
    ),
    (
        "const measure",
        "web src/`shell.tsx`/measure.",
        Some("const measure"),
    ),
    (
        "export function never",
        "web src/`shell.tsx`/never().",
        Some("export function never"),
    ),
];

const PAID: &str = r#"export const kept = 1

export default function PaidPage() {
  return read()
}

function read() {
  return 1
}
"#;

const PAID_NAMES: &[Name] = &[
    ("export const kept", "web src/`paid.tsx`/", Some("")),
    (
        "export default",
        "web src/`paid.tsx`/PaidPage().",
        Some("export default"),
    ),
    ("  return read", "web src/`paid.tsx`/read().", None),
    (
        "function read",
        "web src/`paid.tsx`/read().",
        Some("function read"),
    ),
];

const WORKER: &str = r#"const routes = { '/api/sent': sent }

export default {
  fetch(request) {
    return routes[request.url](request)
  },
}

function sent() {
  return 1
}

export class Delivery {
  fetch() {
    return this.wait()
  }
  alarm() {
    return this.giveUp()
  }
  wait() {
    return 3
  }
  giveUp() {
    return 4
  }
}

export class Other {
  alarm() {
    return 5
  }
}
"#;

const WORKER_NAMES: &[Name] = &[
    ("const routes", "web src/`worker.ts`/", Some("")),
    ("const routes", "web src/`worker.ts`/sent().", None),
    (
        "function sent",
        "web src/`worker.ts`/sent().",
        Some("function sent"),
    ),
    (
        "export class Delivery",
        "web src/`worker.ts`/Delivery#",
        Some("export class Delivery"),
    ),
    (
        "  fetch() {",
        "web src/`worker.ts`/Delivery#fetch().",
        Some("  fetch() {"),
    ),
    (
        "    return this.wait",
        "web src/`worker.ts`/Delivery#wait().",
        None,
    ),
    (
        "  alarm() {\n    return this",
        "web src/`worker.ts`/Delivery#alarm().",
        Some("  alarm() {\n    return this"),
    ),
    (
        "    return this.giveUp",
        "web src/`worker.ts`/Delivery#giveUp().",
        None,
    ),
    (
        "  wait() {",
        "web src/`worker.ts`/Delivery#wait().",
        Some("  wait() {"),
    ),
    (
        "  giveUp() {",
        "web src/`worker.ts`/Delivery#giveUp().",
        Some("  giveUp() {"),
    ),
    (
        "export class Other",
        "web src/`worker.ts`/Other#",
        Some("export class Other"),
    ),
    (
        "  alarm() {\n    return 5",
        "web src/`worker.ts`/Other#alarm().",
        Some("  alarm() {\n    return 5"),
    ),
];

const TOOL: &str = "export default function tool() {\n  return 1\n}\n";

const TOOL_NAMES: &[Name] = &[
    ("export default", "web src/`tool.ts`/", Some("")),
    (
        "export default",
        "web src/`tool.ts`/tool().",
        Some("export default"),
    ),
];

const HTML: &str = "<!-- a page -->\n<script src=\"https://example.com/other.js\"></script>\n<script type=\"module\" src=\"/src/main.tsx\"></script>\n";

const SPEC: &str = "const tool = await import('../src/tool')\n";

const WRANGLER: &str = r#"{
  // The worker.
  "main": "src/worker.ts",
  "durable_objects": { "bindings": [{ "name": "SENT", "class_name": "Delivery" }] }
}
"#;

/// The ways up from the innermost name that the change of `old` to `new` in `file` changes: a class changes with its
/// functions.
fn ways(file: &str, old: &str, new: &str) -> Vec<String> {
    let mut scripts = [
        ("src/main.tsx", MAIN, MAIN_NAMES),
        ("src/shell.tsx", SHELL, SHELL_NAMES),
        ("src/paid.tsx", PAID, PAID_NAMES),
        ("src/worker.ts", WORKER, WORKER_NAMES),
        ("src/tool.ts", TOOL, TOOL_NAMES),
    ];
    let at = scripts.iter().position(|(name, ..)| *name == file);
    scripts.swap(0, at.expect("a script"));
    let more = [("index.html", HTML), ("wrangler.jsonc", WRANGLER)];
    let changed = Post::page(&scripts, SPEC, &more).changed(&[(old, new)]);
    let innermost = changed.last().expect("a changed name");
    innermost.ways.iter().map(|way| way.told()).collect()
}

const LOAD: &str = "Handler load of src/main.tsx, untested: ";
const PANEL: &str = "Button Stop it, Close the card, untested: src::shell.tsx::Panel";

/// Breaks, each in turn: take a component's own attribute for an event; read a tag to the first `>`; leave out what an
/// element says to a reader of the screen; or take a comparison for a tag.
#[test]
fn what_an_element_hears_is_an_entry_point() {
    let up = "src::shell.tsx::Panel < src::shell.tsx::Shell < src::main.tsx";
    let shell = "Handler effect in src::shell.tsx::Shell, untested: src::shell.tsx::Panel < src::shell.tsx::Shell";
    let all = [PANEL.to_owned(), shell.to_owned(), format!("{LOAD}{up}")];
    for (old, new) in [("=> 1;", "=> 9;"), ("=> 2;", "=> 9;"), ("=> 3;", "=> 9;")] {
        assert_eq!(ways("src/shell.tsx", old, new), all, "{old}");
    }
    let told = ways("src/shell.tsx", "=> 4;", "=> 9;");
    assert!(
        told.iter().all(|way| !way.starts_with("Button")),
        "{told:?}"
    );
}

/// Breaks: follow the braces of each tag to the end of the text anew, which takes minutes here.
#[test]
fn braces_that_nothing_closes_are_followed_once() {
    let open = format!("return 9 + {}", "<a {".repeat(100_000));
    let began = Instant::now();
    assert_eq!(ways("src/shell.tsx", "return 6", &open), [""; 0]);
    let took = began.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
}

/// Breaks: know no effect; or take words in a comment for code.
#[test]
fn an_effect_is_an_entry_point_and_a_comment_is_none() {
    let measured = ways("src/shell.tsx", "=> 5;", "=> 9;");
    let effect =
        "Handler effect in src::shell.tsx::Shell, untested: src::shell.tsx::Shell";
    assert!(measured.contains(&effect.to_owned()), "{measured:?}");
    assert_eq!(ways("src/shell.tsx", "return 6", "return 9"), [""; 0]);
}

/// Breaks, each in turn: read no page of HTML; take a script of another site for one of the page; look for what
/// `import()` loads by its whole name alone; or take what a test loads for an entry point.
#[test]
fn what_is_loaded_begins_at_its_top_and_at_its_default() {
    let warm = ways("src/main.tsx", "  return 1", "  return 9");
    assert_eq!(warm, [format!("{LOAD}src::main.tsx")]);
    let read = ways("src/paid.tsx", "  return 1", "  return 9");
    let load = "Handler load of src/paid.tsx, untested: src::paid.tsx::PaidPage";
    assert_eq!(read, [load]);
    assert_eq!(ways("src/tool.ts", "return 1", "return 9"), [""; 0]);
}

/// Breaks, each in turn: take `import()` in a comment for code; read no settings of the worker; leave the table of its routes to nobody; or take a class that they do
/// not name for a durable object.
#[test]
fn cloudflare_starts_a_worker_and_the_objects_that_its_settings_name() {
    for (old, new, by) in [
        (
            "function sent() {\n  return 1",
            "function sent() {\n  return 9",
            "Route requests to src/worker.ts, untested: src::worker.ts",
        ),
        (
            "    return 3",
            "    return 9",
            "Route fetch of Delivery, untested: src::worker.ts::Delivery::fetch",
        ),
        (
            "    return 4",
            "    return 9",
            "Duty alarm of Delivery, untested: src::worker.ts::Delivery::alarm",
        ),
    ] {
        assert_eq!(ways("src/worker.ts", old, new), [by], "{old}");
    }
    assert_eq!(
        ways("src/worker.ts", "    return 5", "    return 9"),
        [""; 0]
    );
}
