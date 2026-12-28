//! A page laid in a folder: read whole or refused, and served as its list says.

use std::{
    fs,
    io::{
        BufRead as _,
        BufReader,
        Read as _,
        Write as _,
    },
    os::unix::{
        fs::symlink,
        net::UnixListener,
    },
    path::{
        Path,
        PathBuf,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Sha,
    Way,
    daemon::Reply,
};
use co_web::{
    PageSocket,
    Served,
    WebPage,
    WebPageError,
};
use flate2::read::GzDecoder;
use tempfile::TempDir;

use super::{
    Company,
    FollowRoute,
    Followed,
    MergeTitlesRoute,
    OWNER,
    Page,
    SAFARI,
    StartRoute,
    begun,
    cookie,
    marks,
    titled,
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
    ("answers/page.merge_titles.json", "{}"),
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

    /// Moves its files to `folder`, where nothing stands yet.
    pub(crate) fn moves_to(self, folder: &Path) {
        fs::rename(self.0.path(), folder).expect("the folder moves");
    }

    pub(crate) fn read(&self) -> Result<WebPage, WebPageError> {
        WebPage::read(self.0.path())
    }
}

/// Breaks, each in turn: name the commit to the internet; ask for the owner first.
#[test]
fn a_server_tells_its_own_network_which_commit_it_serves() {
    let (one, two) = ("1".repeat(40), "2".repeat(40));
    let bin = tempfile::tempdir().expect("a folder");
    let laid = |commit: &str| {
        let commit = commit.parse().expect("a commit");
        let folder = bin.path().join(WebPage::folder(&commit));
        fs::create_dir(&folder).expect("its folder");
        for (name, text) in FILES.iter().filter(|(name, _)| !name.contains('/')) {
            fs::write(folder.join(name), text).expect("a file");
        }
        let link = bin.path().join(format!("{commit}.web"));
        symlink(&folder, &link).expect("the link");
        (commit, WebPage::read(&link).expect("a page"))
    };
    let ((first, page), (second, _)) = (laid(&one), laid(&two));
    let inside = Page::laid(Way::Inside, Some(page), Company::default());
    let ask = |page: &Page, commit: &Sha| {
        let within = Duration::from_millis(50);
        PageSocket(page.socket.clone())
            .serves(commit, within)
            .expect("an answer")
    };
    assert_eq!(ask(&inside, &first), Served::Commit(first.clone()));
    assert_eq!(ask(&inside, &second), Served::Commit(first.clone()));
    let unnamed = Page::laid(
        Way::Inside,
        Some(Laid::small().read().expect("a page")),
        Company::default(),
    );
    assert_eq!(ask(&unnamed, &first), Served::Unnamed);

    let page = WebPage::read(&bin.path().join(format!("{one}.web"))).expect("a page");
    let internet = Page::laid(Way::Internet, Some(page), Company::default());
    assert!(!internet.get("/commit").body.contains(&one));
    let nobody = PageSocket(bin.path().join("page.sock"))
        .serves(&first, Duration::from_millis(50));
    assert_eq!(nobody.expect("a folder"), Served::Nobody);
}

/// Break: end the wait with the first answer.
#[test]
fn a_question_waits_for_the_server_that_takes_over() {
    let folder = tempfile::tempdir().expect("a folder");
    let socket = folder.path().join("page.sock");
    let [old, new] = ["1", "2"].map(|digit| digit.repeat(40));
    let commit = new.parse().expect("a commit");
    let first = UnixListener::bind(&socket).expect("a socket");
    thread::scope(|scope| {
        scope.spawn(|| {
            first.answer(&old);
            drop(first);
            fs::remove_file(&socket).expect("its socket");
            UnixListener::bind(&socket).expect("a socket").answer(&new);
        });
        let served = PageSocket(socket.clone()).serves(&commit, Duration::from_secs(20));
        assert_eq!(served.expect("an answer"), Served::Commit(commit.clone()));
    });
}

/// A server that took the question has as long to answer as the caller gives it, and no longer. Break: give each answer
/// five seconds.
#[test]
fn a_question_gives_a_slow_server_all_of_its_time_and_no_more() {
    let folder = tempfile::tempdir().expect("a folder");
    let socket = folder.path().join("page.sock");
    let _silent = UnixListener::bind(&socket).expect("a socket");
    let commit = "1".repeat(40).parse().expect("a commit");
    let started = Instant::now();
    let served = PageSocket(socket).serves(&commit, Duration::from_millis(300));
    assert_eq!(served.expect("a folder"), Served::Nobody);
    let took = started.elapsed();
    assert!(
        (Duration::from_millis(300)..Duration::from_secs(4)).contains(&took),
        "{took:?}"
    );
}

/// A server that a test answers for.
trait Answers {
    /// Takes one question and answers it with `body`.
    fn answer(&self, body: &str);
}

impl Answers for UnixListener {
    fn answer(&self, body: &str) {
        let (stream, _) = self.accept().expect("a question");
        let mut lines = BufReader::new(&stream).lines();
        while lines
            .next()
            .is_some_and(|line| !line.expect("a line").is_empty())
        {}
        (&stream)
            .write_all(format!("HTTP/1.1 200 OK\r\n\r\n{body}").as_bytes())
            .expect("an answer");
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
        ("/answers/page.merge_titles.json", ""),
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
        let company = Company::default()
            .replies::<FollowRoute>(&Reply::Answer(Followed::Marks(marks(1))));
        let door = company.door.clone();
        let page = Page::laid(Way::Inside, Some(laid.read().expect("a page")), company);
        let sum = page.get("/answers/page.follow").headers["Page-Sum"].clone();
        door.shut();
        assert!(
            !page
                .get("/answers/page.follow")
                .headers
                .contains_key("Page-Sum")
        );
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
    let link =
        |laid: &Laid| symlink("main.js", laid.0.path().join("other.js")).expect("a link");
    let named = |from: &str, to: &str| LIST.replace(from, to);
    assert!(Laid::small().read().is_ok());
    let spoilt: [(Spoils, &str); 7] = [
        (|laid| laid.put("notes.txt", ""), "notes.txt: a page holds"),
        (
            |laid| laid.put("deep/page.json", ""),
            "deep/page.json: a page holds",
        ),
        (
            |laid| laid.put("press/a.js", ""),
            "press/a.js stands at an address of co",
        ),
        (
            |laid| laid.put("answers/a.js", ""),
            "answers/a.js stands at an address",
        ),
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
    let page = Page::laid(
        Way::Inside,
        Some(laid.read().expect("a page")),
        Company::default(),
    );
    for (path, kind, body) in [
        ("/", "text/html; charset=utf-8", &b"the owner's"[..]),
        ("/deep/er/look.css", "text/css; charset=utf-8", b"far down"),
        ("/main.js", "text/javascript; charset=utf-8", b"shut"),
        ("/sea.webp", "image/webp", picture),
    ] {
        let answer =
            page.bytes(&format!("GET {path} HTTP/1.1\r\n{OWNER}{}\r\n", cookie()));
        let end = answer
            .windows(4)
            .position(|four| four == b"\r\n\r\n")
            .expect("a head")
            + 4;
        let (head, sent) = answer.split_at(end);
        let head = String::from_utf8(head.to_vec()).expect("a head is text");
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{path}: {head}");
        assert!(
            head.contains(&format!("Content-Type: {kind}\r\n")),
            "{path}: {head}"
        );
        assert!(
            head.contains(&format!("Content-Length: {}\r\n", body.len())),
            "{path}: {head}"
        );
        assert_eq!(sent, body, "{path}");
    }
}

/// Breaks, each in turn: keep nothing; answer 304 whatever tag comes; keep a document; look at the tag before the sign-in.
#[test]
fn a_browser_keeps_a_file_and_gets_it_again_only_where_it_changed() {
    let laid = Laid::small();
    let company = Company::default();
    let door = company.door.clone();
    let page = Page::laid(Way::Inside, Some(laid.read().expect("a page")), company);
    let first = page.get("/main.js");
    assert_eq!(first.headers["Cache-Control"], "private, no-cache");
    let holds = |page: &Page, path: &str, tags: &str| {
        page.send(&format!(
            "GET {path} HTTP/1.1\r\n{OWNER}{}If-None-Match: {tags}\r\n\r\n",
            cookie()
        ))
    };
    let tag = &first.headers["ETag"];
    for tags in [tag.clone(), format!("W/\"0\", {tag}")] {
        let same = holds(&page, "/main.js", &tags);
        assert_eq!(same.status, "HTTP/1.1 304 Not Modified", "{tags}");
        assert_eq!(same.body, "");
        assert!(!same.headers.contains_key("Content-Length"));
        for kept in [
            "ETag",
            "Cache-Control",
            "Content-Security-Policy",
            "X-Content-Type-Options",
        ] {
            assert_eq!(same.headers[kept], first.headers[kept], "{kept}");
        }
    }
    assert_eq!(holds(&page, "/deep/er/look.css", tag).body, "far down");
    let whole = page.get("/");
    assert_eq!(whole.headers["Cache-Control"], "no-store");
    assert!(!whole.headers.contains_key("ETag"));

    door.shut();
    let shut = holds(&page, "/main.js", tag);
    assert_eq!(
        (shut.status.as_str(), shut.body.as_str()),
        ("HTTP/1.1 200 OK", "a stranger's")
    );
    assert_eq!(shut.headers["Cache-Control"], "no-store");

    laid.put("main.js", "another");
    let newer = Page::laid(
        Way::Inside,
        Some(laid.read().expect("a page")),
        Company::default(),
    );
    let changed = holds(&newer, "/main.js", tag);
    assert_eq!(
        (changed.status.as_str(), changed.body.as_str()),
        ("HTTP/1.1 200 OK", "another")
    );
}

/// Breaks: pack without asking what the browser takes; or pack a picture.
#[test]
fn a_file_is_packed_for_a_browser_that_takes_it_but_a_picture_never_is() {
    let laid = Laid::small();
    let picture = b"RIFF\x04\0\0\0WEBP\xff\xfe";
    laid.put("sea.webp", picture);
    let page = Page::laid(
        Way::Inside,
        Some(laid.read().expect("a page")),
        Company::default(),
    );
    for (path, encodings, packs, body) in [
        ("/", "gzip, deflate, br, zstd", true, &b"the owner's"[..]),
        ("/deep/er/look.css", "gzip", true, b"far down"),
        ("/main.js", "gzip", true, b"shut"),
        ("/main.js", "br", false, b"shut"),
        ("/sea.webp", "gzip", false, picture),
    ] {
        let answer = page.bytes(&format!(
            "GET {path} HTTP/1.1\r\n{OWNER}{}Accept-Encoding: {encodings}\r\n\r\n",
            cookie()
        ));
        let end = answer
            .windows(4)
            .position(|four| four == b"\r\n\r\n")
            .expect("a head")
            + 4;
        let (head, sent) = answer.split_at(end);
        let head = String::from_utf8(head.to_vec()).expect("a head is text");
        assert_eq!(
            head.contains("Content-Encoding: gzip\r\n"),
            packs,
            "{path}: {head}"
        );
        assert!(
            head.contains(&format!("Content-Length: {}\r\n", sent.len())),
            "{path}: {head}"
        );
        let mut read = Vec::new();
        if packs {
            GzDecoder::new(sent).read_to_end(&mut read).expect("gzip");
        } else {
            read.extend(sent);
        }
        assert_eq!(read, body, "{path}");
    }
}

/// Break: look for the page before the route, and a company without a page gets no answers.
#[test]
fn without_a_page_the_routes_and_the_sign_in_answer_alone() {
    let company = Company::default()
        .replies::<StartRoute>(&Reply::Answer(begun()))
        .replies::<MergeTitlesRoute>(&Reply::Answer(titled()));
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
    assert_eq!(
        page.get("/answers/page.merge_titles").status,
        "HTTP/1.1 200 OK"
    );
    door.shut();
    nothing("a stranger");
    assert_eq!(
        page.get("/answers/page.merge_titles").status,
        "HTTP/1.1 403 Forbidden"
    );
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
