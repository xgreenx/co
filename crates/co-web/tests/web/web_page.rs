//! A page laid in a folder: read whole or refused, and served as its list says.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use co_core::Way;
use co_web::{WebPage, WebPageError};
use tempfile::TempDir;

use super::{Company, Page};

/// The list of the small page.
const LIST: &str = r#"{"version": 1, "owner": "start.html", "stranger": "hello.html", "open": ["hello.js"]}"#;
/// Its files, each with its text.
const FILES: [(&str, &str); 7] = [
    ("page.json", LIST),
    ("start.html", "the owner's"),
    ("hello.html", "a stranger's"),
    ("hello.js", "open"),
    ("main.js", "shut"),
    ("deep/er/look.css", "far down"),
    ("answers/page.tasks.json", "{}"),
];

/// A folder that holds the small page.
struct Laid(TempDir);

impl Laid {
    fn small() -> Laid {
        let laid = Laid(tempfile::tempdir().expect("a folder"));
        for (path, text) in FILES {
            laid.put(path, text);
        }
        laid
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(path, text).expect("the file");
    }

    fn read(&self) -> Result<WebPage, WebPageError> {
        WebPage::read(self.0.path())
    }
}

/// Break: serve the page compiled in, whatever was laid.
#[test]
fn a_laid_page_is_served_as_its_list_says() {
    let laid = Laid::small().read().expect("a page");
    let company = Company::default();
    let door = company.door.clone();
    let page = Page::laid(Way::Inside, laid, company);
    let inside = |path: &str| page.get(path).body;
    for (path, text) in [
        ("/", "the owner's"),
        ("/hello.js", "open"),
        ("/main.js", "shut"),
        ("/deep/er/look.css", "far down"),
        ("/door/new", "a stranger's"),
        ("/start.html", ""),
        ("/page.json", ""),
        ("/answers/page.tasks.json", ""),
        ("/look.css", ""),
    ] {
        assert_eq!(inside(path), text, "signed in: {path}");
    }
    door.shut();
    for (path, text) in [
        ("/", "a stranger's"),
        ("/hello.js", "open"),
        ("/main.js", "a stranger's"),
        ("/none", "a stranger's"),
        ("/door/new", "a stranger's"),
    ] {
        assert_eq!(inside(path), text, "a stranger: {path}");
    }
}

/// Break: take a file of the folder for what it isn't, or read past one.
#[test]
fn a_folder_with_anything_wrong_in_it_is_no_page() {
    type Spoils = fn(&Laid);
    let link = |laid: &Laid| symlink("main.js", laid.0.path().join("other.js")).expect("a link");
    let named = |from: &str, to: &str| LIST.replace(from, to);
    let commit = "a".repeat(40);
    let laid = Laid::small();
    laid.put("page.json", &named("1,", &format!(r#"1, "answers": "{commit}","#)));
    let answers = laid.read().expect("a page").answers().map(ToString::to_string);
    assert_eq!(answers, Some(commit));
    let spoilt: [(Spoils, &str); 7] = [
        (|laid| laid.put("notes.txt", ""), "notes.txt: a page holds"),
        (|laid| laid.put("deep/page.json", ""), "deep/page.json: a page holds"),
        (
            |laid| laid.put("press/a.js", ""),
            "press/a.js stands at an address of co",
        ),
        (|laid| laid.put("answers/a.js", ""), "answers/a.js stands at an address"),
        (|laid| laid.put("a b.js", ""), "a b.js: a name holds"),
        (
            |laid| laid.put("big.js", &"x".repeat(16_000_000)),
            "more than 16000000 bytes",
        ),
        (link, "other.js is neither a file nor a folder"),
    ];
    for (spoils, why) in spoilt {
        let laid = Laid::small();
        spoils(&laid);
        let refused = laid.read().expect_err(why).to_string();
        assert!(refused.contains(why), "{refused:?} says {why:?}");
    }
    for (list, why) in [
        (named("1", "2"), "version 2"),
        (named("start.html", "none.html"), "names none.html"),
        (named("hello.html", "main.js"), "main.js to be opened"),
        (named("hello.js", "none.js"), "names none.js"),
        (named("hello.js", "start.html"), "names start.html"),
        (named("hello.js", "../main.js"), "names ../main.js"),
        (named("hello.js", "/hello.js"), "names /hello.js"),
        (named("\"open\"", "\"shut\""), "unknown field"),
        (named("1,", r#"1, "answers": "main","#), "page.json"),
    ] {
        let laid = Laid::small();
        laid.put("page.json", &list);
        let refused = laid.read().expect_err(why).to_string();
        assert!(refused.contains(why), "{refused:?} says {why:?}");
    }
}

/// Break: ask whether what the link leads to is there, and a page that is gone is served as another one.
#[test]
fn a_program_serves_the_page_beside_it_and_the_one_compiled_in_where_none_stands() {
    let folder = tempfile::tempdir().expect("a folder");
    let program = folder.path().join("co-1");
    let served =
        |program: &Path| WebPage::of_program(program).map(|page| Page::laid(Way::Inside, page, Company::default()));
    let built_in = served(&program).expect("the page compiled in");
    assert!(built_in.get("/").body.starts_with("<!doctype html>"));
    let laid = Laid::small();
    let beside: PathBuf = WebPage::beside(&program);
    assert_eq!(beside, folder.path().join("co-1.web"));
    symlink(laid.0.path(), &beside).expect("a link");
    assert_eq!(served(&program).expect("the laid page").get("/").body, "the owner's");
    drop(laid);
    assert!(matches!(
        WebPage::of_program(&program),
        Err(WebPageError::Unread { .. })
    ));
}
