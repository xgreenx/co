//! The server of the owner's page, asked over its socket as a proxy asks it.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use co_core::daemon::{Daemon, Reply, Route, Unanswered};
use co_messages::envelope::Seq;
use co_messages::traffic::{Moves, Start, TrafficRoute};
use co_page::day::{Ask, Day, DayRoute};
use co_page::follow::{Follow, FollowRoute, Followed, Marks};
use co_page::members::{Crew, MembersRoute};
use co_page::switches::{Quiet, Switches, SwitchesRoute};
use co_page::tasks::{Standing, TasksRoute};
use co_page::waits::{OnOwner, WaitsRoute};
use co_web::{PAGES, Server};
use regex::Regex;
use serde_json::value::RawValue;
use tempfile::TempDir;

/// A daemon that gives each route one reply and keeps what it was asked.
#[derive(Clone, Default)]
struct Company {
    replies: BTreeMap<&'static str, String>,
    asked: Arc<Mutex<Vec<(String, String)>>>,
}

impl Company {
    /// This company, whose daemon replies `reply` to a route.
    fn replies<R: Route>(mut self, reply: &Reply<R::Answer>) -> Company {
        let reply = serde_json::to_string(reply).expect("a reply is JSON");
        self.replies.insert(R::NAME, reply);
        self
    }

    /// The asks of a route since the last call.
    fn asked<R: Route>(&self) -> Vec<R::Ask> {
        let asked = std::mem::take(&mut *self.asked.lock().expect("the asks"));
        let of = |(route, ask): (String, String)| {
            assert_eq!(route, R::NAME);
            serde_json::from_str(&ask).expect("the route's own ask")
        };
        asked.into_iter().map(of).collect()
    }
}

impl Daemon for Company {
    fn ask_line(&self, route: &str, ask: &RawValue, _: Duration) -> Result<Box<RawValue>, Unanswered> {
        let mut asked = self.asked.lock().expect("the asks");
        asked.push((route.to_owned(), ask.get().to_owned()));
        let reply = self.replies.get(route).ok_or(Unanswered::NotRunning)?;
        Ok(RawValue::from_string(reply.clone())?)
    }
}

/// A daemon whose wait for a change ends when the test says so. The rest it answers as its company does.
struct Waits {
    company: Company,
    asked: Sender<Follow>,
    replies: Mutex<Receiver<Reply<Followed>>>,
}

impl Waits {
    /// The daemon, what it is asked, and where the test replies.
    fn new(company: Company) -> (Waits, Receiver<Follow>, Sender<Reply<Followed>>) {
        let (asked, asks) = mpsc::channel();
        let (reply, replies) = mpsc::channel();
        let replies = Mutex::new(replies);
        let waits = Waits {
            company,
            asked,
            replies,
        };
        (waits, asks, reply)
    }
}

impl Daemon for Waits {
    fn ask_line(&self, route: &str, ask: &RawValue, deadline: Duration) -> Result<Box<RawValue>, Unanswered> {
        if route != FollowRoute::NAME {
            return self.company.ask_line(route, ask, deadline);
        }
        let ask = serde_json::from_str(ask.get()).expect("the route's own ask");
        self.asked.send(ask).map_err(|_| Unanswered::NotRunning)?;
        let replies = self.replies.lock().expect("the replies");
        let reply = replies.recv().map_err(|_| Unanswered::NotRunning)?;
        let reply = serde_json::to_string(&reply).expect("a reply is JSON");
        Ok(RawValue::from_string(reply)?)
    }
}

/// A daemon client that fails the first asks with a panic, then has marks.
struct Breaks(AtomicUsize);

impl Daemon for Breaks {
    fn ask_line(&self, _: &str, _: &RawValue, _: Duration) -> Result<Box<RawValue>, Unanswered> {
        let asked = self.0.fetch_add(1, Ordering::Relaxed);
        assert!(asked >= PAGES, "the test breaks this ask");
        let reply = serde_json::to_string(&Reply::Answer(Followed::Marks(marks(1)))).expect("a reply is JSON");
        Ok(RawValue::from_string(reply)?)
    }
}

/// The marks after `moves` changes of the tasks.
fn marks(moves: u64) -> Marks {
    Marks {
        started: "2026-05-04T09:00:00+00:00".parse().expect("a moment"),
        mail: Seq(7),
        store: moves,
        staff: 0,
        waits: 3,
        prs: 0,
        unnamed: 1,
        quiet: 0,
    }
}

/// The question of a page that holds the marks after `moves` changes.
fn follows(moves: u64) -> String {
    format!(
        "/answers/page.follow?started=2026-05-04T09%3A00%3A00%2B00%3A00&mail=7&store={moves}&staff=0&waits=3&prs=0&unnamed=1&quiet=0"
    )
}

/// A server on a socket of its own, until the test ends.
struct Page {
    socket: PathBuf,
    _folder: TempDir,
}

/// What the server answered.
struct Answered {
    status: String,
    headers: BTreeMap<String, String>,
    body: String,
}

impl Page {
    fn open() -> Page {
        Page::of(Company::default())
    }

    /// The page of a company.
    fn of(company: impl Daemon + Send + Sync + 'static) -> Page {
        let folder = tempfile::tempdir().expect("a folder");
        let socket = folder.path().join("page.sock");
        let listener = UnixListener::bind(&socket).expect("the socket binds");
        thread::spawn(move || Server::new("page.test".to_owned(), company).serve(&listener));
        Page {
            socket,
            _folder: folder,
        }
    }

    /// The answer to `request`, sent as it stands.
    fn send(&self, request: &str) -> Answered {
        let answer = self.exchange(request);
        let (head, body) = answer.split_once("\r\n\r\n").expect("a whole head");
        let mut lines = head.lines();
        let status = lines.next().expect("a status line").to_owned();
        let headers = lines.filter_map(|line| line.split_once(": "));
        Answered {
            status,
            headers: headers
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            body: body.to_owned(),
        }
    }

    /// What the server wrote until it closed the connection.
    fn exchange(&self, request: &str) -> String {
        let mut stream = UnixStream::connect(&self.socket).expect("a connection");
        stream.write_all(request.as_bytes()).expect("the request is sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("the answer is text");
        answer
    }

    fn get(&self, path: &str) -> Answered {
        self.send(&format!("GET {path} HTTP/1.1\r\nHost: page.test\r\n\r\n"))
    }
}

/// The path `named` stands for in the file at `from`: a browser resolves both kinds, `/look.css` and `../dom.js`.
fn resolved(from: &str, named: &str) -> String {
    let mut folders: Vec<&str> = match named.starts_with('/') {
        true => Vec::new(),
        false => from.split('/').collect(),
    };
    folders.pop();
    for part in named.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                folders.pop();
            }
            part => folders.push(part),
        }
    }
    let path = folders.into_iter().filter(|part| !part.is_empty());
    path.fold(String::new(), |path, part| path + "/" + part)
}

/// Break: name the folder `map` in `APART` of `build.rs`, and a browser gets 404 for its files.
#[test]
fn every_file_the_page_loads_is_served_as_what_it_is() {
    let page = Page::open();
    let names = Regex::new(
        r#"(?m)<(?:link|script)[^>]*\s(?:href|src)="([^"]+)"|^(?:import|export|\})[^'"\n]*'(\.[^']+)'|import\('([^']+)'\)"#,
    )
    .expect("a pattern");
    let mut left = vec!["/".to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(path) = left.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let file = page.get(&path);
        assert_eq!(file.status, "HTTP/1.1 200 OK", "{path}");
        let kind = match path.rsplit_once('.') {
            None => "text/html; charset=utf-8",
            Some((_, "css")) => "text/css; charset=utf-8",
            Some((_, "js")) => "text/javascript; charset=utf-8",
            Some(_) => panic!("{path} is of a kind this test does not know"),
        };
        assert_eq!(file.headers["Content-Type"], kind, "{path}");
        assert_eq!(file.headers["Content-Length"], file.body.len().to_string(), "{path}");
        for name in names.captures_iter(&file.body) {
            let name = name.iter().skip(1).flatten().next().expect("one of the names");
            left.push(resolved(&path, name.as_str()));
        }
    }
    // The page names its scripts and its styles, and a script names one in a folder.
    for path in ["/look.css", "/main.js", "/dom.js", "/map/map.js"] {
        assert!(seen.contains(path), "{path} was not reached: {seen:?}");
    }
}

/// Break: look a path up on the disk, or decode it, and the repository's other files are read through the page.
#[test]
fn nothing_else_is_served() {
    let page = Page::open();
    for path in [
        "/index.html",
        "/package.json",
        "/answers.d.ts",
        "/tests/open.ts",
        "/../Cargo.toml",
        "/shapes/../look.css",
        "/%6cook.css",
        "//look.css",
        "/look.css/",
        "/answers/",
        "/answers/page.tasks/",
        "/answers/page.none",
        "/answers/msg.send",
        "*",
    ] {
        let answer = page.get(path);
        assert_eq!(
            (answer.status.as_str(), answer.body.as_str()),
            ("HTTP/1.1 404 Not Found", ""),
            "{path}"
        );
    }
    for method in ["POST", "HEAD", "get"] {
        for path in ["/", "/answers/page.tasks"] {
            let answer = page.send(&format!("{method} {path} HTTP/1.1\r\nHost: page.test\r\n\r\n"));
            assert_eq!(answer.status, "HTTP/1.1 404 Not Found", "{method} {path}");
        }
    }
    assert_eq!(page.get("/look.css?v=2").status, "HTTP/1.1 200 OK");
}

/// Break: leave the bytes past a head unread, and what a proxy takes for one request holds two.
#[test]
fn a_request_with_a_body_is_refused() {
    let page = Page::open();
    for request in [
        "GET / HTTP/1.1\r\nContent-Length: 2\r\n\r\nhi",
        "GET / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "GET / HTTP/1.1\r\n\r\nGET / HTTP/1.1\r\n\r\n",
        "no request\r\n\r\n",
    ] {
        assert_eq!(page.send(request).status, "HTTP/1.1 400 Bad Request", "{request:?}");
    }
}

/// Break: answer any `Host`, and a stranger's name that is led to this machine reads the page as its own.
#[test]
fn a_request_to_another_host_gets_nothing() {
    let page = Page::open();
    for host in [
        "",
        "Host: stranger.test\r\n",
        "Host: page.test.stranger.test\r\n",
        "Host: page.test:8443\r\n",
        "X-Forwarded-Host: page.test\r\n",
    ] {
        for path in ["/", "/answers/page.tasks", "/none"] {
            let answer = page.send(&format!("GET {path} HTTP/1.1\r\n{host}\r\n"));
            assert_eq!(
                (answer.status.as_str(), answer.body.as_str()),
                ("HTTP/1.1 403 Forbidden", ""),
                "{path} {host}"
            );
        }
    }
    let twice = page.send("GET / HTTP/1.1\r\nHost: page.test\r\nHost: stranger.test\r\n\r\n");
    assert_eq!(twice.status, "HTTP/1.1 400 Bad Request");
    let capitals = page.send("GET / HTTP/1.1\r\nHost: Page.Test\r\n\r\n");
    assert_eq!(capitals.status, "HTTP/1.1 200 OK");
}

/// Break: leave out the look at `Sec-Fetch-Site`, and any site the owner opens keeps the daemon busy.
#[test]
fn a_question_from_another_sites_page_never_reaches_the_daemon() {
    let standing = Standing {
        tasks: Vec::new(),
        unread: 0,
    };
    let company = Company::default().replies::<TasksRoute>(&Reply::Answer(standing));
    let page = Page::of(company.clone());
    let from = |site: &str, path: &str| {
        let request = format!("GET {path} HTTP/1.1\r\nHost: page.test\r\nSec-Fetch-Site: {site}\r\n\r\n");
        page.send(&request).status
    };
    for site in ["cross-site", "same-site", "none"] {
        assert_eq!(from(site, "/answers/page.tasks"), "HTTP/1.1 403 Forbidden", "{site}");
        // A link to the page works from anywhere.
        assert_eq!(from(site, "/"), "HTTP/1.1 200 OK", "{site}");
    }
    assert_eq!(company.asked::<TasksRoute>().len(), 0);
    assert_eq!(from("same-origin", "/answers/page.tasks"), "HTTP/1.1 200 OK");
    assert_eq!(company.asked::<TasksRoute>().len(), 1);
}

/// Break: send the headers with the files alone, and a refusal can be framed or cached.
#[test]
fn every_answer_says_that_it_stands_in_no_frame_and_stays_in_no_cache() {
    let page = Page::open();
    let start = page.get("/");
    let meta = Regex::new(r#"http-equiv="Content-Security-Policy" content="([^"]+)""#).expect("a pattern");
    let own = meta.captures(&start.body).and_then(|found| found.get(1));
    let policy = format!(
        "{}; frame-ancestors 'none'",
        own.expect("the page's own policy").as_str()
    );
    for answer in [start, page.get("/none"), page.send("no request\r\n\r\n")] {
        assert_eq!(answer.headers["Content-Security-Policy"], policy);
        assert_eq!(answer.headers["Cache-Control"], "no-store");
        assert_eq!(answer.headers["X-Content-Type-Options"], "nosniff");
        assert_eq!(answer.headers["Cross-Origin-Resource-Policy"], "same-origin");
        assert_eq!(answer.headers["Referrer-Policy"], "no-referrer");
    }
}

/// Break: ask the daemon without the query, and a page that names a moment gets everything.
#[test]
fn a_question_reaches_the_daemon_as_the_routes_own_ask() {
    let day = Day {
        events: Vec::new(),
        next: Some("2026-05-04T10:00:00+00:00".parse().expect("a moment")),
        unread: 1,
    };
    let standing = Standing {
        tasks: Vec::new(),
        unread: 2,
    };
    let crew = Crew { members: Vec::new() };
    let waits = OnOwner {
        items: Vec::new(),
        blockers: Vec::new(),
        hidden: 3,
        unread: 4,
    };
    let moves = Moves {
        asks: Vec::new(),
        messages: Vec::new(),
        more: true,
    };
    let switches = Switches {
        stopped: day.next,
        quiet: Some(Quiet { since: None }),
    };
    let company = Company::default()
        .replies::<SwitchesRoute>(&Reply::Answer(switches.clone()))
        .replies::<TasksRoute>(&Reply::Answer(standing.clone()))
        .replies::<WaitsRoute>(&Reply::Answer(waits.clone()))
        .replies::<MembersRoute>(&Reply::Answer(crew.clone()))
        .replies::<DayRoute>(&Reply::Answer(day.clone()))
        .replies::<TrafficRoute>(&Reply::Answer(moves.clone()));
    let page = Page::of(company.clone());

    let tasks = page.get("/answers/page.tasks");
    assert_eq!(tasks.status, "HTTP/1.1 200 OK");
    assert_eq!(tasks.headers["Content-Type"], "application/json");
    assert_eq!(
        serde_json::from_str::<Standing>(&tasks.body).expect("the answer"),
        standing
    );
    assert_eq!(company.asked::<TasksRoute>(), [()]);

    let answer = page.get("/answers/page.waits");
    assert_eq!(
        serde_json::from_str::<OnOwner>(&answer.body).expect("the answer"),
        waits
    );
    assert_eq!(company.asked::<WaitsRoute>(), [()]);

    let answer = page.get("/answers/page.members");
    assert_eq!(serde_json::from_str::<Crew>(&answer.body).expect("the answer"), crew);
    assert_eq!(company.asked::<MembersRoute>(), [()]);

    let since = "2026-05-04T09:30:00+00:00".parse().expect("a moment");
    let answer = page.get("/answers/page.day?since=2026-05-04T09%3A30%3A00%2B00%3A00&task=T-0001");
    assert_eq!(serde_json::from_str::<Day>(&answer.body).expect("the answer"), day);
    let task = Some("T-0001".parse().expect("a task"));
    let asks = company.asked::<DayRoute>();
    assert_eq!(
        asks,
        [Ask {
            task,
            since: Some(since)
        }]
    );
    page.get("/answers/page.day");
    assert_eq!(company.asked::<DayRoute>(), [Ask::default()]);

    let answer = page.get("/answers/msg.traffic?since=2026-05-04T09:30:00%2B00:00");
    assert_eq!(serde_json::from_str::<Moves>(&answer.body).expect("the answer"), moves);
    assert_eq!(company.asked::<TrafficRoute>(), [Start::Since(since)]);

    let answer = page.get("/answers/page.switches");
    let read: Switches = serde_json::from_str(&answer.body).expect("the answer");
    assert_eq!(read, switches);
}

/// Break: pass on a field that the ask does not know, or the last of two, and the address asks what nobody checked.
#[test]
fn a_question_that_does_not_fit_its_route_is_refused_without_its_words() {
    let company = Company::default();
    let page = Page::of(company.clone());
    for question in [
        "page.tasks?task=T-0001",
        "page.waits?task=T-0001",
        "page.day?secret=1",
        "page.day?since=secret",
        "page.day?since=2026-05-04T09:30:00Z",
        "page.day?since",
        "page.day?task=T-0001&task=T-0002",
        "page.day?task=T-0001&%74ask=T-0002",
        "page.day?task=%FF",
        "msg.traffic",
        "msg.traffic?since=2026-05-04T09:30:00%2B00:00&after=M-000001",
        "page.follow?store=1",
        "page.follow?started=2026-05-04T09:00:00%2B00:00&mail=7&store=-1&staff=0&waits=3&prs=0&unnamed=1&quiet=0",
        "page.follow?started=2026-05-04T09:00:00%2B00:00&mail=7&store=1&staff=0&waits=3&prs=0&unnamed=1&quiet=0&poll=9",
    ] {
        let answer = page.get(&format!("/answers/{question}"));
        assert_eq!(
            (answer.status.as_str(), answer.body.as_str()),
            ("HTTP/1.1 400 Bad Request", "the question does not fit its route"),
            "{question}"
        );
    }
    assert!(company.asked::<DayRoute>().is_empty());
}

/// Break: hand the daemon's own words on, and a refusal tells the browser what the page may not show.
#[test]
fn a_daemon_without_an_answer_is_told_apart_and_not_quoted() {
    let page = Page::of(Company::default().replies::<TasksRoute>(&Reply::Refused("secret".to_owned())));
    let refused = page.get("/answers/page.tasks");
    assert_eq!(refused.status, "HTTP/1.1 502 Bad Gateway");
    assert_eq!(refused.body, "the daemon refused the question");
    let silent = page.get("/answers/page.day");
    assert_eq!(silent.status, "HTTP/1.1 502 Bad Gateway");
    assert_eq!(silent.body, "the daemon gave no answer");
}

/// Break: ask the daemon for each page, and the second page takes a place there of its own.
#[test]
fn all_pages_wait_behind_one_ask_and_changes_come_at_a_pace() {
    let (daemon, asks, reply) = Waits::new(Company::default());
    let page = Page::of(daemon);
    let poll = FollowRoute::POLL;
    let read = |path: &str| {
        let answer = page.get(path);
        assert_eq!(answer.status, "HTTP/1.1 200 OK");
        serde_json::from_str::<Marks>(&answer.body).expect("the marks")
    };
    thread::scope(|scope| {
        let first = scope.spawn(|| read("/answers/page.follow"));
        assert_eq!(asks.recv(), Ok(Follow { known: None, poll }));
        let moved = Instant::now();
        reply.send(Reply::Answer(Followed::Marks(marks(1)))).expect("a reply");
        assert_eq!(first.join().expect("the first page"), marks(1));
        // A page that holds none has these at once.
        assert_eq!(read("/answers/page.follow"), marks(1));

        let pages: Vec<_> = (0..3).map(|_| scope.spawn(|| read(&follows(1)))).collect();
        let known = Some(marks(1));
        assert_eq!(asks.recv(), Ok(Follow { known, poll }));
        assert!(moved.elapsed() >= Duration::from_secs(2), "asked again too soon");
        reply.send(Reply::Answer(Followed::Marks(marks(2)))).expect("a reply");
        for page in pages {
            assert_eq!(page.join().expect("a page"), marks(2));
        }
        assert!(asks.try_recv().is_err(), "a page asked for itself");

        // The daemon's wait ends without a change: the page has the marks that it holds.
        let still = scope.spawn(|| read(&follows(2)));
        asks.recv().expect("the ask");
        reply.send(Reply::Answer(Followed::Unchanged)).expect("a reply");
        assert_eq!(still.join().expect("a page"), marks(2));
    });
}

/// Break: let every page wait, and those that wait take each connection there is.
#[test]
fn one_page_too_many_is_told_so_and_a_failed_ask_ends_the_wait_of_all() {
    let (daemon, asks, reply) = Waits::new(Company::default());
    let page = Page::of(daemon);
    let (tell, answers) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..=PAGES {
            let tell = tell.clone();
            let page = &page;
            scope.spawn(move || tell.send(page.get(&follows(1))).expect("the test listens"));
        }
        asks.recv().expect("the ask");
        let full = answers.recv().expect("an answer");
        assert_eq!(full.status, "HTTP/1.1 503 Service Unavailable");
        assert_eq!(full.body, "too many pages wait");
        assert_eq!(page.get("/look.css").status, "HTTP/1.1 200 OK");

        reply.send(Reply::Refused("secret".to_owned())).expect("a reply");
        for answer in answers.iter().take(PAGES) {
            assert_eq!(answer.status, "HTTP/1.1 502 Bad Gateway");
            assert_eq!(answer.body, "the daemon refused the question");
        }
        let after = scope.spawn(|| page.get("/answers/page.follow"));
        asks.recv().expect("the next ask");
        reply.send(Reply::Answer(Followed::Marks(marks(1)))).expect("a reply");
        assert_eq!(after.join().expect("a page").status, "HTTP/1.1 200 OK");
    });
}

/// Break: keep the copies when the marks move, and a page that a change woke draws what stood before it.
#[test]
fn what_one_page_read_serves_the_others_until_something_changes() {
    let standing = Standing {
        tasks: Vec::new(),
        unread: 0,
    };
    let company = Company::default().replies::<TasksRoute>(&Reply::Answer(standing));
    let (daemon, asks, reply) = Waits::new(company.clone());
    let page = Page::of(daemon);
    let reads = || {
        for _ in 0..3 {
            assert_eq!(page.get("/answers/page.tasks").status, "HTTP/1.1 200 OK");
        }
        // Another ask of the same route has an answer of its own.
        assert_eq!(page.get("/answers/page.tasks?a=1").status, "HTTP/1.1 400 Bad Request");
        company.asked::<TasksRoute>().len()
    };
    thread::scope(|scope| {
        assert_eq!(reads(), 3, "no marks yet, so nobody knows how old a copy is");
        let first = scope.spawn(|| page.get("/answers/page.follow"));
        asks.recv().expect("the ask");
        reply.send(Reply::Answer(Followed::Marks(marks(1)))).expect("a reply");
        first.join().expect("a page");

        let woken = scope.spawn(|| page.get(&follows(1)));
        asks.recv().expect("the next ask");
        assert_eq!(reads(), 1);
        reply.send(Reply::Answer(Followed::Marks(marks(2)))).expect("a reply");
        woken.join().expect("a page");
        assert_eq!(reads(), 1, "read again after the change");
    });
}

/// Break: free a page's place only after its ask came back, and each panic takes one place for good.
#[test]
fn an_ask_that_panics_gives_its_place_back() {
    let page = Page::of(Breaks(AtomicUsize::new(0)));
    for _ in 0..PAGES {
        let lost = page.exchange("GET /answers/page.follow HTTP/1.1\r\nHost: page.test\r\n\r\n");
        assert_eq!(lost, "");
    }
    assert_eq!(page.get("/answers/page.follow").status, "HTTP/1.1 200 OK");
}
