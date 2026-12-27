//! What a page tells of its own faults: taken in the page's own names, or refused whole.

use std::{
    env,
    num::NonZeroU32,
    process::Command,
};

use co_core::{
    Way,
    daemon::Reply,
};
use co_fixtures::logs::Warnings;
use co_page::{
    follow::{
        FollowRoute,
        Followed,
    },
    stumble::{
        Engine,
        ErrorName,
        Pressed,
        Says,
        Spot,
        Stumble,
        StumbleRoute,
        Stumbled,
        Why,
    },
};
use co_web::WebPage;
use tempfile::TempDir;

use super::{
    Company,
    OWNER,
    Page,
    SAFARI,
    cookie,
    marks,
    web_page::Laid,
};

/// Set in the child that reads its own log.
const CHILD: &str = "CO_TEST_STUMBLE_CHILD";
const LOGGED: &str =
    "stumble::each_fault_is_a_line_of_the_log_without_a_word_of_the_browser_s";
const JSON: &str = "Content-Type: application/json\r\n";
const PICTURE: &str = r#"{"stumbles":[{"kind":"picture","times":1}]}"#;

/// The small page as an installed program has it, of the commit that ones fill.
struct Installed(TempDir);

impl Installed {
    fn open() -> Installed {
        let bin = tempfile::tempdir().expect("a folder");
        let commit = "1".repeat(40).parse().expect("a commit");
        Laid::small().moves_to(&bin.path().join(WebPage::folder(&commit)));
        Installed(bin)
    }

    fn page(&self, company: Company) -> Page {
        let commit = "1".repeat(40).parse().expect("a commit");
        let page =
            WebPage::read(&self.0.path().join(WebPage::folder(&commit))).expect("a page");
        Page::laid(Way::Inside, Some(page), company)
    }
}

fn company() -> Company {
    Company::default()
        .replies::<StumbleRoute>(&Reply::Answer(()))
        .replies::<FollowRoute>(&Reply::Answer(Followed::Marks(marks(1))))
}

fn headers() -> String {
    format!("{}{JSON}{SAFARI}", cookie())
}

/// Breaks: leave out a kind, the browser or the commit; or take what was counted for another page's files.
#[test]
fn a_fault_reaches_the_daemon_with_the_commit_and_the_engine() {
    let company = company();
    let installed = Installed::open();
    let page = installed.page(company.clone());
    let sum = page.get("/answers/page.follow").headers["Page-Sum"].clone();
    company.asked::<FollowRoute>();
    let named = |sum: &str, file: &str| {
        format!(
            r#"{{"page":"{sum}","stumbles":[
            {{"kind":"error","name":"TypeError","at":{{"file":"{file}","line":210,"column":7}},"times":3}},
            {{"kind":"promise","times":1}},
            {{"kind":"picture","times":2}},
            {{"kind":"slow","press":"take_back","ms":2400,"times":2}},
            {{"kind":"unanswered","press":"ask","says":"assign","why":"unfit","times":1}}]}}"#
        )
    };
    let answer = page.post("/stumble", &headers(), &named(&sum, "main.js"));
    assert_eq!(answer.status, "HTTP/1.1 204 No Content");
    let times = |n: u32| NonZeroU32::new(n).expect("a count");
    let at = Spot {
        file: "main.js".to_owned(),
        line: 210,
        column: 7,
    };
    let stumbled = Stumbled {
        commit: "1".repeat(40).parse().expect("a commit"),
        engine: Some(Engine::WebKit),
        stumbles: vec![
            Stumble::Error {
                name: Some(ErrorName::TypeError),
                at: Some(at),
                times: times(3),
            },
            Stumble::Promise {
                name: None,
                at: None,
                times: times(1),
            },
            Stumble::Picture { times: times(2) },
            Stumble::Slow {
                press: Pressed::TakeBack,
                ms: 2400,
                times: times(2),
            },
            Stumble::Unanswered {
                press: Pressed::Ask,
                says: Some(Says::Assign),
                why: Why::Unfit,
                times: times(1),
            },
        ],
    };
    assert_eq!(company.asked::<StumbleRoute>(), [stumbled]);

    let other = page.post("/stumble", &headers(), &named("another", "gone.js"));
    assert_eq!(other.status, "HTTP/1.1 204 No Content");
    assert!(
        company.asked::<StumbleRoute>().is_empty(),
        "a page of other files"
    );
    let early = page.post("/stumble", &headers(), PICTURE);
    assert_eq!(early.status, "HTTP/1.1 204 No Content");
    assert_eq!(
        company.asked::<StumbleRoute>().len(),
        1,
        "a page without its sum yet"
    );
}

/// Breaks, each in turn: ignore an unknown field, take a file the page has not or that is no script, take the faults of a
/// browser that is not signed in or of another site's page.
#[test]
fn what_does_not_fit_is_refused_whole() {
    let company = company();
    let installed = Installed::open();
    let error = |more: &str| {
        format!(
            r#"{{"stumbles":[{{"kind":"picture","times":1}},{{"kind":"error","times":1{more}}}]}}"#
        )
    };
    let at =
        |file: &str| error(&format!(r#","at":{{"file":"{file}","line":1,"column":1}}"#));
    let many = format!(
        r#"{{"stumbles":[{}]}}"#,
        [r#"{"kind":"picture","times":1}"#; 21].join(",")
    );
    let bad = "400 Bad Request";
    let own = headers();
    for (headers, body, status) in [
        (&own, error(r#","message":"secret""#), bad),
        (&own, error(r#","name":"MyError""#), bad),
        (&own, error(r#","ms":4"#), bad),
        (&own, error(r#","at":{"file":"main.js","line":1}"#), bad),
        (
            &own,
            error(r#","at":{"file":"main.js","line":1,"column":1,"text":"x"}"#),
            bad,
        ),
        (&own, error(r#","times":2"#), bad),
        (&own, at("stranger.js"), bad),
        (&own, at("/main.js"), bad),
        (&own, at("deep/er/look.css"), bad),
        (&own, r#"{"stumbles":[{"kind":"picture","times":0}]}"#.to_owned(), bad),
        (
            &own,
            r#"{"stumbles":[{"kind":"slow","press":"merge","ms":1,"times":1}]}"#.to_owned(),
            bad,
        ),
        (
            &own,
            r#"{"stumbles":[{"kind":"unanswered","press":"ask","says":"secret","why":"lost","times":1}]}"#.to_owned(),
            bad,
        ),
        (&own, r#"{"stumbles":[]}"#.to_owned(), bad),
        (&own, many, bad),
        (&format!("{own}Content-Encoding: gzip\r\n"), PICTURE.to_owned(), bad),
        (&cookie(), PICTURE.to_owned(), "403 Forbidden"),
        (&JSON.to_owned(), PICTURE.to_owned(), "403 Forbidden"),
    ] {
        // A page of its own each, so that no list is the eleventh.
        let answer = installed.page(company.clone()).post("/stumble", headers, &body);
        assert_eq!(answer.status, format!("HTTP/1.1 {status}"), "{headers}{body}");
        assert_eq!(answer.body, "", "{body}");
    }
    // Its body never comes: a server that waits for it gives no answer.
    let long = format!(
        "POST /stumble HTTP/1.1\r\n{OWNER}{own}Origin: https://page.test\r\nSec-Fetch-Site: same-origin\r\n\
         Content-Length: 5000\r\n\r\n"
    );
    assert_eq!(
        installed.page(company.clone()).send(&long).status,
        format!("HTTP/1.1 {bad}")
    );
    let elsewhere = format!(
        "POST /stumble HTTP/1.1\r\n{OWNER}{own}Origin: https://stranger.test\r\nSec-Fetch-Site: cross-site\r\n\
         Content-Length: {}\r\n\r\n{PICTURE}",
        PICTURE.len()
    );
    assert_eq!(
        installed.page(company.clone()).send(&elsewhere).status,
        "HTTP/1.1 403 Forbidden"
    );
    assert!(company.asked::<StumbleRoute>().is_empty());
}

/// Break: count no lists.
#[test]
fn the_eleventh_list_in_a_minute_is_not_read() {
    let company = company();
    let page = Installed::open().page(company.clone());
    for _ in 0..10 {
        assert_eq!(
            page.post("/stumble", &headers(), PICTURE).status,
            "HTTP/1.1 204 No Content"
        );
    }
    let answer = page.post("/stumble", &headers(), PICTURE);
    assert_eq!(answer.status, "HTTP/1.1 429 Too Many Requests");
    assert_eq!(company.asked::<StumbleRoute>().len(), 10);
}

/// Breaks: write one line a list; write what the browser calls itself. The lines come from the server's threads, so the
/// test runs itself in a child, which has its process's log to itself.
#[test]
fn each_fault_is_a_line_of_the_log_without_a_word_of_the_browser_s() {
    if env::var_os(CHILD).is_none() {
        let ran = Command::new(env::current_exe().expect("this program"))
            .args(["--exact", LOGGED])
            .env(CHILD, "1")
            .output()
            .expect("the test in its own process");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let log = Warnings::everywhere();
    let page = Installed::open().page(Company::default());
    let two = r#"{"stumbles":[{"kind":"error","at":{"file":"main.js","line":210,"column":7},"times":3},{"kind":"picture","times":1}]}"#;
    let answer = page.post("/stumble", &headers(), two);
    assert_eq!(
        answer.status, "HTTP/1.1 204 No Content",
        "a daemon that does not answer"
    );
    let text = log.text();
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("the page stumbled"))
        .collect();
    let [error, picture] = lines[..] else {
        panic!("{text}")
    };
    assert!(
        error.contains("main.js:210:7")
            && error.contains("WebKit")
            && error.contains("1111111"),
        "{text}"
    );
    assert!(
        picture.contains("drawing") && !text.contains("Mozilla"),
        "{text}"
    );
}
