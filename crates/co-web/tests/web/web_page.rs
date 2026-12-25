//! A page laid in a folder: read whole or refused, and served as its list says.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use co_core::Way;
use co_core::daemon::Reply;
use co_web::{WebPage, WebPageError};
use tempfile::TempDir;

use super::{
    Company, FollowRoute, Followed, OWNER, Page, SAFARI, Standing, StartRoute, TasksRoute, begun, cookie, marks,
};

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
pub(crate) struct Laid(TempDir);

impl Laid {
    pub(crate) fn small() -> Laid {
        let laid = Laid(tempfile::tempdir().expect("a folder"));
        for (path, text) in FILES {
            laid.put(path, text);
        }
        laid
    }

    fn put(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(path, bytes).expect("the file");
    }

    pub(crate) fn read(&self) -> Result<WebPage, WebPageError> {
        WebPage::read(self.0.path())
    }
}

/// Break: name the documents and the open files in the program, whatever the list says.
#[test]
fn a_laid_page_is_served_as_its_list_says() {
    let laid = Laid::small().read().expect("a page");
    let company = Company::default();
    let door = company.door.clone();
    let page = Page::laid(Way::Inside, Some(laid), company);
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

/// Breaks: leave the paths, or what stands in the files, out of the sum; give it to a stranger.
#[test]
fn an_answer_names_the_sum_of_the_pages_files() {
    let sum = |laid: &Laid| {
        let company = Company::default().replies::<FollowRoute>(&Reply::Answer(Followed::Marks(marks(1))));
        let door = company.door.clone();
        let page = Page::laid(Way::Inside, Some(laid.read().expect("a page")), company);
        let sum = page.get("/answers/page.follow").headers["Page-Sum"].clone();
        door.shut();
        assert!(!page.get("/answers/page.follow").headers.contains_key("Page-Sum"));
        sum
    };
    let laid = Laid::small();
    let first = sum(&laid);
    assert_eq!(sum(&laid), first, "a server that starts again");
    laid.put("deep/er/look.css", "farther down");
    let changed = sum(&laid);
    assert_ne!(changed, first, "a file with another text");
    laid.put("deep/look.css", "farther down");
    fs::remove_file(laid.0.path().join("deep/er/look.css")).expect("the file goes");
    assert_ne!(sum(&laid), changed, "a file at another path");
}

/// Break: take a file of the folder for what it isn't, or read past one.
#[test]
fn a_folder_with_anything_wrong_in_it_is_no_page() {
    type Spoils = fn(&Laid);
    let link = |laid: &Laid| symlink("main.js", laid.0.path().join("other.js")).expect("a link");
    let named = |from: &str, to: &str| LIST.replace(from, to);
    assert!(Laid::small().read().is_ok());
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
            |laid| laid.put("big.js", "x".repeat(16_000_000)),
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
    ] {
        let laid = Laid::small();
        laid.put("page.json", &list);
        let refused = laid.read().expect_err(why).to_string();
        assert!(refused.contains(why), "{refused:?} says {why:?}");
    }
}

/// Break: hand a picture out as text, and no browser draws it.
#[test]
fn each_file_is_served_whole_and_as_what_it_is() {
    let laid = Laid::small();
    let picture = b"RIFF\x04\0\0\0WEBP\xff\xfe";
    laid.put("sea.webp", picture);
    let page = Page::laid(Way::Inside, Some(laid.read().expect("a page")), Company::default());
    for (path, kind, body) in [
        ("/", "text/html; charset=utf-8", &b"the owner's"[..]),
        ("/deep/er/look.css", "text/css; charset=utf-8", b"far down"),
        ("/main.js", "text/javascript; charset=utf-8", b"shut"),
        ("/sea.webp", "image/webp", picture),
    ] {
        let answer = page.bytes(&format!("GET {path} HTTP/1.1\r\n{OWNER}{}\r\n", cookie()));
        let end = answer.windows(4).position(|four| four == b"\r\n\r\n").expect("a head") + 4;
        let (head, sent) = answer.split_at(end);
        let head = String::from_utf8(head.to_vec()).expect("a head is text");
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{path}: {head}");
        assert!(head.contains(&format!("Content-Type: {kind}\r\n")), "{path}: {head}");
        assert!(
            head.contains(&format!("Content-Length: {}\r\n", body.len())),
            "{path}: {head}"
        );
        assert_eq!(sent, body, "{path}");
    }
}

/// Break: look for the page before the route, and a company without a page gets no answers.
#[test]
fn without_a_page_the_routes_and_the_sign_in_answer_alone() {
    let standing = Standing {
        tasks: Vec::new(),
        unread: 0,
    };
    let company = Company::default()
        .replies::<StartRoute>(&Reply::Answer(begun()))
        .replies::<TasksRoute>(&Reply::Answer(standing));
    let door = company.door.clone();
    let page = Page::laid(Way::Inside, None, company);
    let nothing = |state: &str| {
        for path in ["/", "/hello.js", "/start.html", "/none", "/door/new"] {
            let answer = page.get(path);
            let got = (answer.status.as_str(), answer.body.as_str());
            assert_eq!(got, ("HTTP/1.1 404 Not Found", ""), "{state}: {path}");
        }
    };
    nothing("signed in");
    assert_eq!(page.get("/answers/page.tasks").status, "HTTP/1.1 200 OK");
    door.shut();
    nothing("a stranger");
    assert_eq!(page.get("/answers/page.tasks").status, "HTTP/1.1 403 Forbidden");
    assert_eq!(
        page.post("/door/start", SAFARI, r#""sign_in""#).status,
        "HTTP/1.1 200 OK"
    );
}

/// Break: ask whether what the link leads to is there, and a page that is gone counts as none.
#[test]
fn a_program_serves_the_page_beside_it_and_none_where_nothing_stands() {
    let folder = tempfile::tempdir().expect("a folder");
    let program = folder.path().join("co-1");
    assert!(WebPage::of_program(&program).expect("no page").is_none());
    let laid = Laid::small();
    let beside: PathBuf = WebPage::beside(&program);
    assert_eq!(beside, folder.path().join("co-1.web"));
    symlink(laid.0.path(), &beside).expect("a link");
    let read = WebPage::of_program(&program).expect("the laid page");
    let page = Page::laid(Way::Inside, read, Company::default());
    assert_eq!(page.get("/").body, "the owner's");
    drop(laid);
    assert!(matches!(
        WebPage::of_program(&program),
        Err(WebPageError::Unread { .. })
    ));
}
