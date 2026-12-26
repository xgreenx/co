//! The server of the owner's page, asked over its socket as a proxy asks it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs::DirEntry,
    io::{
        Read,
        Write,
    },
    net::Shutdown,
    os::unix::net::{
        UnixListener,
        UnixStream,
    },
    path::PathBuf,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Way,
    daemon::{
        Daemon,
        Reply,
        Route,
        Unanswered,
    },
};
use co_fixtures::crowded::{
    At,
    Crowded,
};
use co_messages::{
    button::{
        Sent,
        Stand,
    },
    door::{
        AnswersRoute,
        BringRoute,
        Brings,
        Brought,
        BroughtBy,
        Encoded,
        Errand,
        Holds,
        Joined,
        Joins,
        JoinsRoute,
        Knock,
        LeaveRoute,
        Leaves,
        Leaving,
        Let,
        Look,
        LookRoute,
        Pass,
        ProofKind,
        ProveRoute,
        ProvenWith,
        Proves,
        Returns,
        SignInStart,
        SignOut,
        SignOutRoute,
        Signed,
        SignedOut,
        SignsOut,
        StartRoute,
        Stood,
        Through,
        Trip,
    },
    envelope::Seq,
    files::{
        FileKind,
        Files,
        LARGEST,
        Stored,
    },
    msg::press::routes::{
        Became,
        ChallengeRoute,
        FromBrowser,
        PressRoute,
    },
    traffic::{
        Moves,
        Start,
        TrafficRoute,
    },
    word::{
        FileRoom,
        FileRoomRoute,
        LONGEST,
    },
};
use co_page::{
    OneTask,
    day::{
        Ask,
        Day,
        DayRoute,
    },
    decisions::{
        self,
        Decisions,
        DecisionsRoute,
    },
    disk::{
        AskDisk,
        DiskFacts,
        DiskRoute,
        DiskStands,
    },
    follow::{
        Follow,
        FollowRoute,
        Followed,
        Marks,
    },
    gripes::{
        Griped,
        GripesRoute,
    },
    history::{
        self,
        HistoryRoute,
    },
    look,
    members::{
        Crew,
        MembersRoute,
    },
    notes::{
        Learned,
        NotesRoute,
    },
    place::PartOf,
    roles::{
        RolesRoute,
        Setups,
    },
    rows::{
        Rows,
        RowsRoute,
    },
    steps::{
        StepsRoute,
        Walked,
    },
    stream::{
        Changes,
        Held,
        Key,
        Stream,
        StreamRoute,
        Topic,
        TopicChange,
    },
    switches::{
        Quiet,
        Switches,
        SwitchesRoute,
    },
    talk::{
        self,
        TalkRoute,
    },
    tasks::{
        Standing,
        TasksRoute,
    },
    waits::{
        OnOwner,
        WaitsRoute,
    },
    wishes::{
        Wishes,
        WishesRoute,
    },
};
use co_shown::{
    PageLook,
    SignIn,
    Site,
    Speech,
};
use co_watch::versions::{
    Document,
    Failed,
    VersionsRoute,
};
use co_web::{
    AtDoor,
    CONNECTIONS,
    PAGES,
    Server,
    WebPage,
};
use flate2::read::GzDecoder;
use serde_json::value::RawValue;
use tempfile::TempDir;

mod entry;
mod sample;
#[cfg(target_os = "macos")]
mod speech;
mod stumble;
mod web_page;

use web_page::Laid;

/// The door of a daemon where one browser is signed in, and that keeps each look of it.
#[derive(Clone, Default)]
struct Door {
    shut: Arc<AtomicBool>,
    silent: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    looks: Arc<Mutex<Vec<Look>>>,
}

impl Door {
    /// The pass that the browser looks with.
    fn pass() -> Pass {
        "a".repeat(64).try_into().expect("a pass")
    }

    /// Ends the sign-in of the browser.
    fn shut(&self) {
        self.shut.store(true, Ordering::SeqCst);
    }

    /// Whether each look since the last call was a use of the page.
    fn uses(&self) -> Vec<bool> {
        let looks = std::mem::take(&mut *self.looks.lock().expect("the looks"));
        looks.into_iter().map(|look| look.uses).collect()
    }

    /// Answers no look from now on, as a daemon that starts anew.
    fn falls_silent(&self) {
        self.silent.store(true, Ordering::SeqCst);
    }

    /// Closes the page to the internet.
    fn closes(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// The answer to one of the door's own routes; none to any other.
    fn takes(
        &self,
        route: &str,
        ask: &RawValue,
    ) -> Option<Result<Box<RawValue>, Unanswered>> {
        match route {
            LookRoute::NAME => Some(self.answer(ask)),
            AnswersRoute::NAME => Some(self.answers(ask)),
            _ => None,
        }
    }

    fn answers(&self, ask: &RawValue) -> Result<Box<RawValue>, Unanswered> {
        let Through { way, ask: () } =
            serde_json::from_str(ask.get()).expect("the route's own ask");
        assert_eq!(way, Way::Internet, "the inner door is never closed");
        let reply = match self.closed.load(Ordering::SeqCst) {
            true => Reply::Refused("the page is closed".to_owned()),
            false => Reply::Answer(()),
        };
        Ok(RawValue::from_string(
            serde_json::to_string(&reply).expect("a reply is JSON"),
        )?)
    }

    fn answer(&self, ask: &RawValue) -> Result<Box<RawValue>, Unanswered> {
        if self.silent.load(Ordering::SeqCst) {
            return Err(Unanswered::NotRunning);
        }
        let Through { ask: look, .. }: Through<Look> =
            serde_json::from_str(ask.get()).expect("the route's own ask");
        let inside = look.pass == Door::pass() && !self.shut.load(Ordering::SeqCst);
        self.looks.lock().expect("the looks").push(look);
        let name = inside.then(|| "Safari at home".parse().expect("a name"));
        let reply =
            serde_json::to_string(&Reply::<<LookRoute as Route>::Answer>::Answer(name))
                .expect("a reply is JSON");
        Ok(RawValue::from_string(reply)?)
    }
}

/// A daemon that gives each route one reply and keeps what it was asked.
#[derive(Clone, Default)]
struct Company {
    replies: BTreeMap<&'static str, String>,
    asked: Arc<Mutex<Vec<(String, String)>>>,
    door: Door,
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

    /// What browsers asked of a route since the last call, each by `way`.
    fn asked_by<R: Route<Ask = Through<A>>, A>(&self, way: Way) -> Vec<A> {
        let own = |through: Through<A>| {
            assert_eq!(through.way, way);
            through.ask
        };
        self.asked::<R>().into_iter().map(own).collect()
    }
}

impl Daemon for Company {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        if let Some(answer) = self.door.takes(route, ask) {
            return answer;
        }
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
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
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

/// A daemon client that fails the first waits for a change with a panic, then has marks.
#[derive(Default)]
struct Breaks {
    door: Door,
    waits: AtomicUsize,
}

impl Daemon for Breaks {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        if let Some(answer) = self.door.takes(route, ask) {
            return answer;
        }
        let waited = self.waits.fetch_add(1, Ordering::Relaxed);
        assert!(waited >= PAGES, "the test breaks this ask");
        let reply = serde_json::to_string(&Reply::Answer(Followed::Marks(marks(1))))
            .expect("a reply is JSON");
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
        disk: 0,
        deploys: 0,
        runs: 0,
    }
}

/// The question of a page that holds the marks after `moves` changes.
fn follows(moves: u64) -> String {
    format!(
        "/answers/page.follow?started=2026-05-04T09%3A00%3A00%2B00%3A00&mail=7&store={moves}&staff=0&waits=3&prs=0&unnamed=1&quiet=0&disk=0&deploys=0&runs=0"
    )
}

/// The headers of a request that the proxy brings from the owner's device: for a socket file it writes `Host` anew.
const OWNER: &str = "Host: localhost\r\nProxy-Host: page.test\r\nProxy-Login: owner@page.test\r\nX-Forwarded-For: 192.0.2.7\r\n";

/// The cookie of the browser that is signed in.
fn cookie() -> String {
    format!(
        "Cookie: other=1; __Host-look={}\r\n",
        String::from(Door::pass())
    )
}

/// A server on a socket of its own, until the test ends.
struct Page {
    socket: PathBuf,
    folder: TempDir,
}

/// What the server answered.
struct Answered {
    status: String,
    headers: BTreeMap<String, String>,
    /// The cookies it sets.
    cookies: Vec<String>,
    body: String,
}

impl Page {
    fn open() -> Page {
        Page::of(Company::default())
    }

    fn site() -> Site {
        Site {
            host: "page.test".parse().expect("a host"),
            owner: "Owner@page.test".parse().expect("a login"),
            asked: "Proxy-Host".parse().expect("a header"),
            login: "Proxy-Login".parse().expect("a header"),
            outside: "Proxy-Outside".parse().expect("a header"),
            sign_in: Some(SignIn {
                new: 2,
                known: 1,
                providers: BTreeMap::new(),
                internet: Some("page.test:10000".parse().expect("a host")),
            }),
        }
    }

    /// The page of a company, as the proxy brings browsers of the owner's own network to it.
    fn of(company: impl Daemon + Send + Sync + 'static) -> Page {
        Page::by(Way::Inside, company)
    }

    /// The page of a company at the door of `way`.
    fn by(way: Way, company: impl Daemon + Send + Sync + 'static) -> Page {
        Page::laid(way, Some(Laid::small().read().expect("a page")), company)
    }

    /// The page of a company with the files of `laid`, or with none.
    fn laid(
        way: Way,
        laid: Option<WebPage>,
        company: impl Daemon + Send + Sync + 'static,
    ) -> Page {
        Page::serving(way, laid, company, None)
    }

    /// The page of a company with the files of `laid`, or with none, and the microphone of `speech`.
    fn serving(
        way: Way,
        laid: Option<WebPage>,
        company: impl Daemon + Send + Sync + 'static,
        speech: Option<Speech>,
    ) -> Page {
        Page::at(Page::site(), way, laid, company, speech)
    }

    /// The page of a company that stands at `site`.
    fn at(
        site: Site,
        way: Way,
        laid: Option<WebPage>,
        company: impl Daemon + Send + Sync + 'static,
        speech: Option<Speech>,
    ) -> Page {
        let folder = tempfile::tempdir().expect("a folder");
        let socket = folder.path().join("page.sock");
        let listener = UnixListener::bind(&socket).expect("the socket binds");
        let files = Files::beside(folder.path());
        thread::spawn(move || {
            Server::new(site, laid, company, files, speech).serve(way, &listener)
        });
        Page { socket, folder }
    }

    /// The answer to `request`, sent as it stands.
    fn send(&self, request: &str) -> Answered {
        let answer = self.exchange(request);
        let (head, body) = answer.split_once("\r\n\r\n").expect("a whole head");
        let mut lines = head.lines();
        let status = lines.next().expect("a status line").to_owned();
        let (cookies, headers): (Vec<_>, Vec<_>) = lines
            .filter_map(|line| line.split_once(": "))
            .partition(|(name, _)| *name == "Set-Cookie");
        Answered {
            status,
            cookies: cookies
                .into_iter()
                .map(|(_, value)| value.to_owned())
                .collect(),
            headers: headers
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            body: body.to_owned(),
        }
    }

    /// What the server wrote until it closed the connection, as text.
    fn exchange(&self, request: &str) -> String {
        String::from_utf8(self.bytes(request)).expect("the answer is text")
    }

    /// What the server wrote until it closed the connection.
    fn bytes(&self, request: &str) -> Vec<u8> {
        let mut stream = UnixStream::connect(&self.socket).expect("a connection");
        stream
            .write_all(request.as_bytes())
            .expect("the request is sent");
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).expect("the whole answer");
        answer
    }

    /// What the browser that is let in gets.
    fn get(&self, path: &str) -> Answered {
        self.send(&format!("GET {path} HTTP/1.1\r\n{OWNER}{}\r\n", cookie()))
    }

    /// What a page of this site gets for `body`, sent with `more` headers of its browser.
    fn post(&self, path: &str, more: &str, body: &str) -> Answered {
        let own = "Origin: https://page.test\r\nSec-Fetch-Site: same-origin\r\n";
        let length = body.len();
        self.send(&format!(
            "POST {path} HTTP/1.1\r\n{OWNER}{own}{more}Content-Length: {length}\r\n\r\n{body}"
        ))
    }
}

/// Break: look a path up on the disk, or decode it, and the repository's other files are read through the page.
#[test]
fn nothing_else_is_served() {
    let page = Page::open();
    for path in [
        "/start.html",
        "/page.json",
        "/look.css",
        "/../page.json",
        "/deep/../hello.js",
        "/%68ello.js",
        "//hello.js",
        "/hello.js/",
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
    for path in ["/", "/answers/page.tasks"] {
        for method in ["HEAD", "get"] {
            let answer = page.send(&format!(
                "{method} {path} HTTP/1.1\r\n{OWNER}{}\r\n",
                cookie()
            ));
            assert_eq!(answer.status, "HTTP/1.1 404 Not Found", "{method} {path}");
        }
        assert_eq!(
            page.post(path, &cookie(), "").status,
            "HTTP/1.1 404 Not Found",
            "{path}"
        );
    }
    assert_eq!(page.get("/hello.js?v=2").status, "HTTP/1.1 200 OK");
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
        assert_eq!(
            page.send(request).status,
            "HTTP/1.1 400 Bad Request",
            "{request:?}"
        );
    }
}

/// Breaks, each in turn: answer any host, and a stranger's name that is led to this machine reads the page as its own; or
/// read `Host`, which the proxy writes anew, and the owner gets nothing.
#[test]
fn a_request_to_another_host_gets_nothing() {
    let page = Page::open();
    for host in [
        "",
        "Host: localhost\r\n",
        "Host: page.test\r\n",
        "Host: page.test\r\nProxy-Host: stranger.test\r\n",
        "Host: localhost\r\nProxy-Host: page.test.stranger.test\r\n",
        "Host: localhost\r\nProxy-Host: page.test:8443\r\n",
    ] {
        for path in ["/", "/answers/page.tasks", "/none"] {
            let owner = "Proxy-Login: owner@page.test\r\n";
            let answer = page.send(&format!(
                "GET {path} HTTP/1.1\r\n{host}{owner}{}\r\n",
                cookie()
            ));
            assert_eq!(
                (answer.status.as_str(), answer.body.as_str()),
                ("HTTP/1.1 403 Forbidden", ""),
                "{path} {host}"
            );
        }
    }
    let twice = page.send(
        "GET / HTTP/1.1\r\nProxy-Host: page.test\r\nProxy-Host: stranger.test\r\n\r\n",
    );
    assert_eq!(twice.status, "HTTP/1.1 400 Bad Request");
    let capitals =
        page.send("GET / HTTP/1.1\r\nHost: localhost\r\nproxy-host: Page.Test\r\nproxy-login: owner@page.test\r\n\r\n");
    assert_eq!(capitals.status, "HTTP/1.1 200 OK");
}

/// Break: leave out the look at `Sec-Fetch-Site`, and any site the owner opens keeps the daemon busy.
#[test]
fn a_question_from_another_sites_page_never_reaches_the_daemon() {
    let standing = Standing::default();
    let company = Company::default().replies::<TasksRoute>(&Reply::Answer(standing));
    let page = Page::of(company.clone());
    let from = |site: &str, path: &str| {
        let request = format!(
            "GET {path} HTTP/1.1\r\n{OWNER}{}Sec-Fetch-Site: {site}\r\n\r\n",
            cookie()
        );
        page.send(&request).status
    };
    for site in ["cross-site", "same-site", "none"] {
        assert_eq!(
            from(site, "/answers/page.tasks"),
            "HTTP/1.1 403 Forbidden",
            "{site}"
        );
        // A link to the page works from anywhere.
        assert_eq!(from(site, "/"), "HTTP/1.1 200 OK", "{site}");
    }
    assert_eq!(company.asked::<TasksRoute>().len(), 0);
    assert_eq!(
        from("same-origin", "/answers/page.tasks"),
        "HTTP/1.1 200 OK"
    );
    assert_eq!(company.asked::<TasksRoute>().len(), 1);
}

/// Break: leave out the proxy's word, and the page opens to whoever reaches its address.
#[test]
fn a_request_that_the_proxy_does_not_bring_from_the_owner_gets_nothing() {
    let company = Company::default().replies::<StartRoute>(&Reply::Answer(begun()));
    let page = Page::of(company.clone());
    for headers in [
        "",
        "Proxy-Login: stranger@page.test\r\n",
        "Proxy-Login: owner@page.test\r\nProxy-Outside: ?1\r\n",
    ] {
        for start in [
            "GET / HTTP/1.1",
            "GET /hello.js HTTP/1.1",
            "POST /door/start HTTP/1.1",
        ] {
            let answer = page.send(&format!(
                "{start}\r\nHost: localhost\r\nProxy-Host: page.test\r\n{headers}{}\r\n",
                cookie()
            ));
            assert_eq!(
                (answer.status.as_str(), answer.body.as_str()),
                ("HTTP/1.1 403 Forbidden", ""),
                "{start} {headers}"
            );
        }
    }
    assert!(company.asked_by::<StartRoute, _>(Way::Inside).is_empty());
    assert!(company.door.uses().is_empty());
}

/// What a page needs to ask for proofs.
fn begun() -> SignInStart {
    serde_json::from_str(
        r#"{"challenge":"AQID","providers":[{"provider":"mail","name":"Mail"}]}"#,
    )
    .expect("a start")
}

/// A pass of one digit.
fn pass(digit: &str) -> Pass {
    digit.repeat(64).try_into().expect("a pass")
}

/// Break: answer a question before the look, and a browser that showed nothing reads what the daemon says.
#[test]
fn a_browser_that_is_not_signed_in_sees_the_door_alone() {
    let standing = Standing::default();
    let company = Company::default().replies::<TasksRoute>(&Reply::Answer(standing));
    let page = Page::of(company.clone());
    let door = page.get("/hello.html").body;
    assert_ne!(page.get("/").body, door);
    let strange = format!("__Host-look={}", "b".repeat(64));
    for cookie in ["", "look=1", "__Host-look=", "__Host-look=x", &strange] {
        let get = |path: &str| {
            page.send(&format!(
                "GET {path} HTTP/1.1\r\n{OWNER}Cookie: {cookie}\r\n\r\n"
            ))
        };
        for path in ["/", "/door/new", "/door/back/mail?state=x&code=y"] {
            assert_eq!(get(path).body, door, "{path} {cookie}");
        }
        for path in ["/main.js", "/deep/er/look.css", "/none"] {
            assert_eq!(get(path).body, door, "{path} {cookie}");
        }
        for path in ["/answers/page.tasks", "/answers/page.none"] {
            assert_eq!(
                get(path).status,
                "HTTP/1.1 403 Forbidden",
                "{path} {cookie}"
            );
        }
        assert_eq!(get("/hello.js").body, "open", "{cookie}");
    }
    assert!(company.asked::<TasksRoute>().is_empty());

    company.door.shut();
    assert_eq!(page.get("/").body, door);
    assert_eq!(
        page.get("/answers/page.tasks").status,
        "HTTP/1.1 403 Forbidden"
    );
}

/// Break: count each question as a use, and a page that stands open somewhere keeps its browser signed in for good.
#[test]
fn a_load_of_the_page_is_a_use_and_a_question_is_none() {
    let standing = Standing::default();
    let company = Company::default().replies::<TasksRoute>(&Reply::Answer(standing));
    let page = Page::of(company.clone());
    page.get("/");
    page.get("/hello.js");
    page.get("/answers/page.tasks");
    assert_eq!(company.door.uses(), [true, false]);
    page.get("/main.js");
    assert_eq!(company.door.uses(), [false]);
}

/// Break: look only as the wait begins, and a browser whose sign-in ended meanwhile hears of the next change; or take a daemon that
/// starts anew for a no, and its page goes to a door that nobody opens.
#[test]
fn a_wait_ends_with_another_look() {
    for (meanwhile, status) in [
        (Door::shut as fn(&Door), "HTTP/1.1 403 Forbidden"),
        (Door::falls_silent, "HTTP/1.1 502 Bad Gateway"),
    ] {
        let (daemon, asks, reply) = Waits::new(Company::default());
        let door = daemon.company.door.clone();
        let page = Page::of(daemon);
        thread::scope(|scope| {
            let waits = scope.spawn(|| page.get("/answers/page.follow"));
            asks.recv().expect("the ask");
            meanwhile(&door);
            reply
                .send(Reply::Answer(Followed::Marks(marks(1))))
                .expect("a reply");
            assert_eq!(waits.join().expect("the page").status, status);
        });
    }
}

/// A public key on the curve secp256r1, as a browser writes one: the curve's own base point.
const KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEaxfR8uEsQkf4vOblY6RA8ncDfYEt6zOg9KE5RdiYwpZP40Li_hp_m47n60p8D54WK84zV2sxXs7LtkBoN79R9Q";

/// What the browsers send of themselves.
const SAFARI: &str = "User-Agent: Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15\r\n";
const CHROME: &str = "User-Agent: Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36\r\n";

impl Answered {
    /// Where the browser stands after a step at the door.
    fn at_door(&self) -> AtDoor {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|e| panic!("{} {}: {e}", self.status, self.body))
    }
}

/// The cookie `name` that a browser keeps for `seconds`.
fn keeps(name: &str, value: &str, seconds: u32) -> String {
    format!(
        "__Host-{name}={value}; Path=/; Max-Age={seconds}; Secure; HttpOnly; SameSite=Lax"
    )
}

/// Breaks: leave a cookie in the browser that signed out, and its next sign-in takes one proof less; or tell one that is
/// signed in no more that it ended what still stands; or keep to itself that a restart undoes what ended.
#[test]
fn a_browser_signs_out_and_keeps_nothing() {
    let look = format!("Cookie: __Host-look={}\r\n", "b".repeat(64));
    let gone = [keeps("look", "", 0), keeps("known", "", 0)];
    for (body, ends) in [
        ("\"here\"", SignsOut::Here),
        ("\"all\"", SignsOut::All),
        ("\"page\"", SignsOut::Page),
    ] {
        for did in [SignedOut::Written, SignedOut::Unwritten, SignedOut::Nothing] {
            let company = Company::default().replies::<SignOutRoute>(&Reply::Answer(did));
            let answer = Page::of(company.clone()).post("/door/out", &look, body);
            if did != SignedOut::Nothing || ends == SignsOut::Here {
                let written = did != SignedOut::Unwritten;
                assert_eq!(answer.at_door(), AtDoor::Out { written });
                assert_eq!(answer.cookies, gone);
            } else {
                assert_eq!(answer.at_door(), AtDoor::Gone);
                assert_eq!(answer.cookies, [""; 0]);
            }
            let asked = company.asked_by::<SignOutRoute, _>(Way::Inside);
            assert_eq!(
                asked,
                [SignOut {
                    pass: pass("b"),
                    ends
                }]
            );
        }
    }
    for (body, at) in [
        ("\"here\"", AtDoor::Out { written: true }),
        ("\"all\"", AtDoor::Gone),
        ("\"page\"", AtDoor::Gone),
    ] {
        let answer = Page::of(Company::default()).post("/door/out", "", body);
        assert_eq!(answer.at_door(), at);
    }
}

/// Break: take the browser's name from `User-Agent` alone, and Brave passes for Chrome, or Chrome for Safari.
#[test]
fn a_browser_at_the_door_is_named_by_what_it_sends() {
    let until = "2026-05-04T10:00:00+00:00".parse().expect("a moment");
    let shown = BTreeSet::from([ProofKind::Passkey]);
    let more = Stood::OneMore {
        halfway: pass("b"),
        shown: shown.clone(),
        until,
    };
    let company = Company::default().replies::<ProveRoute>(&Reply::Answer(more));
    let page = Page::of(company.clone());
    let signed =
        r#"{"number":"CQ","told":{"client":"AQID","device":"BQ"},"signature":"__4"}"#;
    let brave =
        format!("{CHROME}Sec-CH-UA: \"Brave\";v=\"143\", \"Chromium\";v=\"143\"\r\n");
    let chrome = format!(
        "{CHROME}Sec-CH-UA: \"Google Chrome\";v=\"143\", \"Chromium\";v=\"143\"\r\n"
    );
    let posing = format!(
        "{SAFARI}Sec-CH-UA: \"Google Chrome\";v=\"143\", \"Chromium\";v=\"143\"\r\n"
    );
    for (headers, name) in [
        (SAFARI, "Safari, Mac"),
        (posing.as_str(), "Chrome, Mac"),
        (brave.as_str(), "Brave, Mac"),
        (chrome.as_str(), "Chrome, Mac"),
        (
            "User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:146.0) Gecko/20100101 Firefox/146.0\r\n",
            "Firefox, Windows",
        ),
        ("", "A browser, unknown system"),
    ] {
        let answer = page.post("/door/passkey", headers, signed);
        let shown = shown.clone();
        assert_eq!(answer.at_door(), AtDoor::OneMore { shown, until }, "{name}");
        assert_eq!(
            answer.cookies,
            [keeps("halfway", &"b".repeat(64), 600), keeps("trip", "", 0)]
        );
        let proves = Proves {
            knock: Knock {
                device: "192.0.2.7".parse().expect("a device"),
                browser: name.parse().expect("a browser"),
            },
            holds: Holds::default(),
            with: ProvenWith::Passkey(
                serde_json::from_str::<Signed>(signed).expect("a signature"),
            ),
        };
        assert_eq!(company.asked_by::<ProveRoute, _>(Way::Inside), [proves]);
    }
}

/// Breaks: hand the page any pass but the one for presses, and a script on it can take that pass elsewhere; or keep the
/// cookies of the way in, and the next sign-in starts with what this one left.
#[test]
fn a_browser_comes_back_from_a_provider_and_signs_in() {
    let trip = Trip {
        provider: "mail".parse().expect("a provider"),
        errand: Errand::SignIn,
        state: pass("1"),
        nonce: pass("2"),
        verifier: pass("3"),
    };
    let leaves = Leaves {
        address: "https://mail.test/auth?client_id=page".to_owned(),
        trip: trip.clone(),
    };
    let passes = Let {
        look: pass("d"),
        press: pass("c"),
        known: pass("e"),
    };
    let shown = BTreeSet::new();
    let company = Company::default()
        .replies::<LeaveRoute>(&Reply::Answer(leaves.clone()))
        .replies::<ProveRoute>(&Reply::Answer(Stood::In { passes, shown }));
    let page = Page::of(company.clone());

    let left = page.post(
        "/door/leave",
        SAFARI,
        r#"{"provider":"mail","errand":"sign_in"}"#,
    );
    assert_eq!(left.at_door(), AtDoor::Leaves { to: leaves.address });
    let leaving = Leaving {
        provider: trip.provider.clone(),
        errand: Errand::SignIn,
    };
    assert_eq!(company.asked_by::<LeaveRoute, _>(Way::Inside), [leaving]);
    let [cookie] = left.cookies.as_slice() else {
        panic!("one cookie: {:?}", left.cookies)
    };
    let (kept, how) = cookie.split_once(';').expect("how it is kept");
    assert_eq!(how, " Path=/; Max-Age=600; Secure; HttpOnly; SameSite=Lax");
    assert!(!left.body.contains(&"3".repeat(64)), "{}", left.body);

    let back = format!(r#"{{"state":"{}","code":"c-1"}}"#, "1".repeat(64));
    let holds = format!(
        "{SAFARI}Cookie: {kept}; __Host-halfway={}; __Host-known={}\r\n",
        "8".repeat(64),
        "9".repeat(64)
    );
    let signed_in = page.post("/door/back", &holds, &back);
    assert_eq!(signed_in.at_door(), AtDoor::In { press: pass("c") });
    let set = [
        keeps("look", &"d".repeat(64), 34_560_000),
        keeps("known", &"e".repeat(64), 34_560_000),
        keeps("halfway", "", 0),
        keeps("joining", "", 0),
        keeps("trip", "", 0),
    ];
    assert_eq!(signed_in.cookies, set);
    for secret in ["d", "e"] {
        assert!(
            !signed_in.body.contains(&secret.repeat(64)),
            "{}",
            signed_in.body
        );
    }
    let proves = Proves {
        knock: safari(),
        holds: Holds {
            halfway: Some(pass("8")),
            known: Some(pass("9")),
        },
        with: ProvenWith::Account(Returns {
            trip,
            state: pass("1"),
            code: "c-1".to_owned().try_into().expect("a code"),
        }),
    };
    assert_eq!(company.asked_by::<ProveRoute, _>(Way::Inside), [proves]);

    for (headers, body) in [
        (SAFARI, back.as_str()),
        ("Cookie: __Host-trip=e30\r\n", &back),
        ("Cookie: __Host-trip=%\r\n", &back),
        (&holds, ""),
        (&holds, r#"{"state":"x","code":"c-1"}"#),
    ] {
        let answer = page.post("/door/back", headers, body);
        assert_eq!(
            answer.status, "HTTP/1.1 400 Bad Request",
            "{headers} {body}"
        );
        assert!(answer.cookies.is_empty());
    }
    // The head alone: the server answers a body that is too long before it reads it.
    let own = "Origin: https://page.test\r\nSec-Fetch-Site: same-origin\r\n";
    let long = page.send(&format!(
        "POST /door/back HTTP/1.1\r\n{OWNER}{own}{holds}Content-Length: 4097\r\n\r\n"
    ));
    assert_eq!(long.status, "HTTP/1.1 400 Bad Request");
    assert!(company.asked_by::<ProveRoute, _>(Way::Inside).is_empty());
}

fn safari() -> Knock {
    Knock {
        device: "192.0.2.7".parse().expect("a device"),
        browser: "Safari, Mac".parse().expect("a browser"),
    }
}

/// Break: answer the page with the pass that the code is worth, and a script on it signs another browser in.
#[test]
fn a_browser_brings_new_proofs_and_waits_for_their_code() {
    let until = "2026-05-04T10:00:00+00:00".parse().expect("a moment");
    let brought = vec![Brought {
        kind: ProofKind::Passkey,
        called: None,
    }];
    let joined = Joined {
        code: "K7P4-Q2MX".parse().expect("a code"),
        pass: pass("5"),
        brought: brought.clone(),
        until,
    };
    let code = AtDoor::Code {
        code: joined.code.clone(),
        brought,
        until,
    };
    let made = r#"{"passkey":{"number":"CQ","key":"KEY"},"told":{"client":"AQID","device":"BQ"}}"#.replace("KEY", KEY);
    let with = BroughtBy::Passkey(serde_json::from_str(&made).expect("a passkey"));
    let company = Company::default().replies::<BringRoute>(&Reply::Answer(joined));
    let page = Page::of(company.clone());
    let answer = page.post("/door/new-passkey", SAFARI, &made);
    assert_eq!(answer.at_door(), code);
    let joining = keeps("joining", &"5".repeat(64), 600);
    assert_eq!(answer.cookies, [joining, keeps("trip", "", 0)]);
    assert!(!answer.body.contains(&"5".repeat(64)), "{}", answer.body);
    let holds = format!("{SAFARI}Cookie: __Host-joining={}\r\n", "5".repeat(64));
    page.post("/door/new-passkey", &holds, &made);
    let brings = |pass| Brings {
        knock: safari(),
        pass,
        with: with.clone(),
    };
    assert_eq!(
        company.asked_by::<BringRoute, _>(Way::Inside),
        [brings(None), brings(Some(pass("5")))]
    );

    let passes = Let {
        look: pass("d"),
        press: pass("c"),
        known: pass("e"),
    };
    for (joins, told, set) in [
        (Joins::Waits { until }, AtDoor::Waits { until }, 0),
        (Joins::In { passes }, AtDoor::In { press: pass("c") }, 5),
        (Joins::Gone, AtDoor::Gone, 1),
    ] {
        let company = Company::default().replies::<JoinsRoute>(&Reply::Answer(joins));
        let page = Page::of(company.clone());
        let answer = page.post("/door/joins", &holds, "");
        assert_eq!((answer.at_door(), answer.cookies.len()), (told, set));
        assert_eq!(company.asked_by::<JoinsRoute, _>(Way::Inside), [pass("5")]);
        assert_eq!(page.post("/door/joins", SAFARI, "").at_door(), AtDoor::Gone);
        assert!(company.asked_by::<JoinsRoute, _>(Way::Inside).is_empty());
    }
}

/// Break: take a missing `Origin` or `Sec-Fetch-Site` for the page's own, and another site's page starts a sign-in.
#[test]
fn a_step_at_the_door_comes_from_a_page_of_this_site_alone() {
    let company = Company::default().replies::<StartRoute>(&Reply::Answer(begun()));
    let page = Page::of(company.clone());
    let answer = page.post("/door/start", SAFARI, r#""join""#);
    assert_eq!(
        serde_json::from_str::<SignInStart>(&answer.body).expect("a start"),
        begun()
    );
    assert_eq!(
        company.asked_by::<StartRoute, _>(Way::Inside),
        [Errand::Join]
    );
    assert_eq!(
        page.post("/door/none", SAFARI, "").status,
        "HTTP/1.1 404 Not Found"
    );
    for from in [
        "",
        "Origin: https://page.test\r\n",
        "Sec-Fetch-Site: same-origin\r\n",
        "Origin: null\r\nSec-Fetch-Site: same-origin\r\n",
        "Origin: http://page.test\r\nSec-Fetch-Site: same-origin\r\n",
        "Origin: https://page.test:8443\r\nSec-Fetch-Site: same-origin\r\n",
        "Origin: https://page.test\r\nSec-Fetch-Site: same-site\r\n",
        "Origin: https://stranger.test\r\nSec-Fetch-Site: cross-site\r\n",
    ] {
        let request = format!(
            "POST /door/start HTTP/1.1\r\n{OWNER}{SAFARI}{from}Content-Length: 9\r\n\r\n\"sign_in\""
        );
        assert_eq!(
            page.send(&request).status,
            "HTTP/1.1 403 Forbidden",
            "{from}"
        );
    }
    assert!(company.asked_by::<StartRoute, _>(Way::Inside).is_empty());
}

/// Break: compare with `https` whatever the host, and a page on the owner's own machine is refused each press.
#[test]
fn a_page_on_this_machine_takes_what_it_sent_over_http() {
    let company = Company::default().replies::<StartRoute>(&Reply::Answer(begun()));
    let host = "co.localhost:8444";
    let site = Site {
        host: host.parse().expect("a host"),
        ..Page::site()
    };
    let page = Page::at(site, Way::Inside, None, company, None);
    let owner = OWNER.replace("Proxy-Host: page.test", &format!("Proxy-Host: {host}"));
    let sent = |scheme: &str| {
        page.send(&format!(
            "POST /door/start HTTP/1.1\r\n{owner}{SAFARI}Origin: {scheme}://{host}\r\nSec-Fetch-Site: same-origin\r\n\
             Content-Length: 6\r\n\r\n\"join\""
        ))
    };
    assert_eq!(sent("http").status, "HTTP/1.1 200 OK");
    assert_eq!(sent("https").status, "HTTP/1.1 403 Forbidden");
}

/// Breaks: take the cookie for the pass, and what the browser sends of itself presses; answer a press that the daemon
/// refused as one that is on its way; or read no more than 1 KB, and the owner's longest text does not arrive.
#[test]
fn a_press_brings_its_own_pass_and_the_daemon_says_whether_it_is_good() {
    let at = "2026-05-04T12:00:00+00:00".parse().expect("a moment");
    let stand = Stand::Pressed {
        at,
        link: None,
        waits: None,
    };
    let took = Reply::Answer(Some(Became::One(stand.clone())));
    let company = Company::default().replies::<PressRoute>(&took);
    let page = Page::of(company.clone());
    let pass = "c".repeat(64);
    let own = format!("{}Press-Pass: {pass}\r\n", cookie());
    let mark = "e".repeat(64);
    let end = r#"{"send":"end","list":3}"#;
    let longest = "\u{1f3a8}".repeat(LONGEST);
    for body in [
        &format!(r#"{{"send":"ask","word":{{"says":"task","text":"{longest}"}}}}"#),
        &format!(r#"{{"send":"press","item":4,"mark":"{mark}"}}"#),
        end,
    ] {
        let answer = page.post("/press", &own, body);
        assert_eq!(answer.status, "HTTP/1.1 200 OK", "{body}");
        let became: Stand =
            serde_json::from_str(&answer.body).expect("where the button stands");
        assert_eq!(became, stand);
        let ask = FromBrowser {
            pass: pass.clone().try_into().expect("a pass"),
            sent: serde_json::from_str::<Sent>(body).expect("a press"),
            signed: None,
        };
        assert_eq!(company.asked_by::<PressRoute, _>(Way::Inside), [ask]);
    }

    let twice = format!("{own}Press-Pass: {pass}\r\n");
    for (headers, body, status) in [
        (cookie().as_str(), end, "403 Forbidden"),
        ("Press-Pass: abc\r\n", end, "403 Forbidden"),
        (twice.as_str(), end, "400 Bad Request"),
        (own.as_str(), "", "400 Bad Request"),
        (
            own.as_str(),
            r#"{"send":"merge","item":4}"#,
            "400 Bad Request",
        ),
        (
            own.as_str(),
            r#"{"send":"end","list":3,"browser":"mine"}"#,
            "400 Bad Request",
        ),
    ] {
        let answer = page.post("/press", headers, body);
        assert_eq!(
            answer.status,
            format!("HTTP/1.1 {status}"),
            "{headers} {body}"
        );
    }
    let elsewhere = format!(
        "POST /press HTTP/1.1\r\n{OWNER}{own}Origin: https://stranger.test\r\nSec-Fetch-Site: cross-site\r\n\
         Content-Length: {}\r\n\r\n{end}",
        end.len()
    );
    assert_eq!(page.send(&elsewhere).status, "HTTP/1.1 403 Forbidden");
    assert!(company.asked_by::<PressRoute, _>(Way::Inside).is_empty());

    for (reply, status) in [
        (Reply::Answer(None), "403 Forbidden"),
        (
            Reply::Refused("item 4 has changed".to_owned()),
            "502 Bad Gateway",
        ),
    ] {
        let page = Page::of(Company::default().replies::<PressRoute>(&reply));
        let answer = page.post("/press", &own, end);
        assert_eq!(answer.status, format!("HTTP/1.1 {status}"));
        assert!(!answer.body.contains("item 4"), "{}", answer.body);
    }
}

/// Breaks: leave what the passkey signed on the way, and no press over the internet counts for more than a click; or take
/// a header that does not read for none.
#[test]
fn a_press_carries_what_the_passkey_signed() {
    let challenge = Encoded::from(b"abc".to_vec());
    let company = Company::default()
        .replies::<ChallengeRoute>(&Reply::Answer(Some(challenge.clone())))
        .replies::<PressRoute>(&Reply::Answer(None));
    let page = Page::of(company.clone());
    let pass = "c".repeat(64);
    let own = format!("{}Press-Pass: {pass}\r\n", cookie());
    let body = format!(r#"{{"send":"press","item":4,"mark":"{}"}}"#, "e".repeat(64));
    let answer = page.post("/press/challenge", &own, &body);
    assert_eq!(
        serde_json::from_str::<Option<Encoded>>(&answer.body).expect("a challenge"),
        Some(challenge)
    );
    let asked = company.asked_by::<ChallengeRoute, _>(Way::Inside);
    assert_eq!(
        asked
            .iter()
            .filter(|ask: &&FromBrowser| ask.signed.is_none())
            .count(),
        1
    );

    let signed =
        r#"{"number":"CQ","told":{"client":"AQID","device":"BQ"},"signature":"__4"}"#;
    let header = |text: &str| {
        format!(
            "{own}Press-Signed: {}\r\n",
            Encoded::from(text.as_bytes().to_vec())
        )
    };
    page.post("/press", &header(signed), &body);
    let asked = company.asked_by::<PressRoute, _>(Way::Inside);
    let expected: Signed = serde_json::from_str(signed).expect("what a passkey signs");
    assert_eq!(
        asked
            .iter()
            .map(|ask: &FromBrowser| ask.signed.clone())
            .collect::<Vec<_>>(),
        [Some(expected)]
    );

    for unread in [header("{}"), format!("{own}Press-Signed: ?\r\n")] {
        let answer = page.post("/press", &unread, &body);
        assert_eq!(answer.status, "HTTP/1.1 400 Bad Request", "{unread}");
    }
    assert!(company.asked_by::<PressRoute, _>(Way::Inside).is_empty());
}

/// Break: send the headers with the files alone, and a refusal can be framed or cached.
#[test]
fn every_answer_says_that_it_stands_in_no_frame_and_stays_in_no_cache() {
    let page = Page::open();
    let (start, door) = (page.get("/"), page.get("/hello.html"));
    let policy = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src blob:; \
                  base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    for answer in [
        start,
        door,
        page.get("/none"),
        page.send("no request\r\n\r\n"),
    ] {
        assert_eq!(answer.headers["Content-Security-Policy"], policy);
        assert_eq!(answer.headers["Cache-Control"], "no-store");
        assert_eq!(answer.headers["X-Content-Type-Options"], "nosniff");
        assert_eq!(
            answer.headers["Cross-Origin-Resource-Policy"],
            "same-origin"
        );
        assert_eq!(answer.headers["Referrer-Policy"], "no-referrer");
    }
}

/// Break: ask the daemon without the query, and a page that names a moment gets everything.
#[test]
fn a_question_reaches_the_daemon_as_the_routes_own_ask() {
    let day = Day {
        events: Vec::new(),
        titles: BTreeMap::new(),
        next: Some("2026-05-04T10:00:00+00:00".parse().expect("a moment")),
        unread: 1,
    };
    let standing = Standing {
        unread: 2,
        ..Standing::default()
    };
    let crew = Crew {
        members: Vec::new(),
    };
    let waits = OnOwner {
        items: Vec::new(),
        blockers: Vec::new(),
        lists: Vec::new(),
        hidden: 3,
        later: Vec::new(),
        later_hidden: 0,
        unread: 4,
    };
    let moves = Moves {
        asks: Vec::new(),
        older: Some(6),
        messages: Vec::new(),
        more: true,
    };
    let switches = Switches {
        stopped: day.next,
        quiet: Some(Quiet { since: None }),
    };
    let talk = PartOf {
        entries: Vec::new(),
        next: Some("2026-05-04T09:30:00/W-0001".parse().expect("a place")),
        hidden: 5,
    };
    let plan = Rows {
        rows: Vec::new(),
        spec: None,
    };
    let past = PartOf {
        entries: Vec::new(),
        next: Some(
            "2026-05-04T09:30:00/https://github.com/acme/shop/pull/7"
                .parse()
                .expect("a place"),
        ),
        hidden: 1,
    };
    let company = Company::default()
        .replies::<TalkRoute>(&Reply::Answer(talk.clone()))
        .replies::<HistoryRoute>(&Reply::Answer(past.clone()))
        .replies::<SwitchesRoute>(&Reply::Answer(switches.clone()))
        .replies::<TasksRoute>(&Reply::Answer(standing.clone()))
        .replies::<WaitsRoute>(&Reply::Answer(waits.clone()))
        .replies::<MembersRoute>(&Reply::Answer(crew.clone()))
        .replies::<DayRoute>(&Reply::Answer(day.clone()))
        .replies::<TrafficRoute>(&Reply::Answer(moves.clone()))
        .replies::<RowsRoute>(&Reply::Answer(plan.clone()));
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
    assert_eq!(
        serde_json::from_str::<Crew>(&answer.body).expect("the answer"),
        crew
    );
    assert_eq!(company.asked::<MembersRoute>(), [()]);

    let since = "2026-05-04T09:30:00+00:00".parse().expect("a moment");
    let answer =
        page.get("/answers/page.day?since=2026-05-04T09%3A30%3A00%2B00%3A00&task=T-0001");
    assert_eq!(
        serde_json::from_str::<Day>(&answer.body).expect("the answer"),
        day
    );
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
    assert_eq!(
        serde_json::from_str::<Moves>(&answer.body).expect("the answer"),
        moves
    );
    assert_eq!(company.asked::<TrafficRoute>(), [Start::Since(since)]);
    page.get("/answers/msg.traffic?messages_since=2026-05-04T09:30:00%2B00:00");
    page.get("/answers/msg.traffic?messages_after=M-0001");
    let last = "M-0001".parse().expect("a message's id");
    assert_eq!(
        company.asked::<TrafficRoute>(),
        [Start::MessagesSince(since), Start::MessagesAfter(last)]
    );

    let answer = page.get("/answers/page.switches");
    let read: Switches = serde_json::from_str(&answer.body).expect("the answer");
    assert_eq!(read, switches);
    assert_eq!(company.asked::<SwitchesRoute>(), [()]);

    let answer = page
        .get("/answers/page.talk?task=T-0001&before=2026-05-04T09%3A30%3A00%2FW-0001");
    assert_eq!(
        serde_json::from_str::<PartOf<talk::Entry>>(&answer.body).expect("the answer"),
        talk
    );
    let ask = talk::Ask {
        task: Some("T-0001".parse().expect("a task")),
        row: None,
        before: talk.next,
    };
    assert_eq!(company.asked::<TalkRoute>(), [ask]);

    let answer = page.get("/answers/page.rows?task=T-0001");
    assert_eq!(
        serde_json::from_str::<Rows>(&answer.body).expect("the answer"),
        plan
    );
    let task = "T-0001".parse().expect("a task");
    assert_eq!(company.asked::<RowsRoute>(), [OneTask { task }]);

    let place =
        "2026-05-04T09%3A30%3A00%2Fhttps%3A%2F%2Fgithub.com%2Facme%2Fshop%2Fpull%2F7";
    let answer = page.get(&format!("/answers/page.history?task=T-0001&before={place}"));
    assert_eq!(
        serde_json::from_str::<PartOf<history::Done>>(&answer.body).expect("the answer"),
        past
    );
    let ask = history::Ask {
        task: "T-0001".parse().expect("a task"),
        before: past.next,
    };
    assert_eq!(company.asked::<HistoryRoute>(), [ask]);
}

/// Break: leave the route of a view out of the questions, and the view opens empty.
#[test]
fn each_view_that_loads_by_itself_gets_its_answer() {
    let learned = Learned {
        notes: Vec::new(),
        waiting: 1,
        unread: 2,
    };
    let decided = Decisions {
        decisions: Vec::new(),
        next: Some("P-0007".parse().expect("a decision")),
        unread: 3,
    };
    let setups = Setups {
        roles: Vec::new(),
        unread: 4,
    };
    let versions = Document {
        report: None,
        failed: Some(Failed { why: None }),
    };
    let look = look::Look {
        drawn: PageLook {
            creatures: BTreeMap::from([("writer".to_owned(), "moth".to_owned())]),
            sigils: BTreeMap::from([("writer".to_owned(), "flag".to_owned())]),
            orbits: BTreeMap::new(),
        },
        names: BTreeMap::from([("writer".to_owned(), "author".to_owned())]),
    };
    let wishes = Wishes {
        wishes: Vec::new(),
        unread: 5,
    };
    let griped = Griped { gripes: Vec::new() };
    let walked = Walked {
        steps: Vec::new(),
        ahead: Vec::new(),
    };
    let company = Company::default()
        .replies::<GripesRoute>(&Reply::Answer(griped.clone()))
        .replies::<NotesRoute>(&Reply::Answer(learned.clone()))
        .replies::<DecisionsRoute>(&Reply::Answer(decided.clone()))
        .replies::<RolesRoute>(&Reply::Answer(setups.clone()))
        .replies::<VersionsRoute>(&Reply::Answer(versions.clone()))
        .replies::<look::LookRoute>(&Reply::Answer(look.clone()))
        .replies::<StepsRoute>(&Reply::Answer(walked.clone()))
        .replies::<WishesRoute>(&Reply::Answer(wishes.clone()));
    let page = Page::of(company.clone());

    let answer = page.get("/answers/page.steps?task=T-0001");
    assert_eq!(
        serde_json::from_str::<Walked>(&answer.body).expect("the answer"),
        walked
    );
    let task = "T-0001".parse().expect("a task");
    assert_eq!(company.asked::<StepsRoute>(), [OneTask { task }]);

    let answer = page.get("/answers/page.gripes");
    assert_eq!(
        serde_json::from_str::<Griped>(&answer.body).expect("the answer"),
        griped
    );
    assert_eq!(company.asked::<GripesRoute>(), [()]);

    let answer = page.get("/answers/page.notes");
    assert_eq!(
        serde_json::from_str::<Learned>(&answer.body).expect("the answer"),
        learned
    );
    assert_eq!(company.asked::<NotesRoute>(), [()]);

    let answer = page.get("/answers/page.decisions?task=T-0001&before=P-0009");
    assert_eq!(
        serde_json::from_str::<Decisions>(&answer.body).expect("the answer"),
        decided
    );
    let ask = decisions::Ask {
        task: Some("T-0001".parse().expect("a task")),
        before: Some("P-0009".parse().expect("a decision")),
    };
    assert_eq!(company.asked::<DecisionsRoute>(), [ask]);

    let answer = page.get("/answers/page.roles");
    assert_eq!(
        serde_json::from_str::<Setups>(&answer.body).expect("the answer"),
        setups
    );
    assert_eq!(company.asked::<RolesRoute>(), [()]);

    let answer = page.get("/answers/versions.read");
    assert_eq!(
        serde_json::from_str::<Document>(&answer.body).expect("the answer"),
        versions
    );
    assert_eq!(company.asked::<VersionsRoute>(), [()]);

    let answer = page.get("/answers/page.look");
    assert_eq!(
        serde_json::from_str::<look::Look>(&answer.body).expect("the answer"),
        look
    );
    assert_eq!(company.asked::<look::LookRoute>(), [()]);

    let answer = page.get("/answers/page.wishes");
    assert_eq!(
        serde_json::from_str::<Wishes>(&answer.body).expect("the answer"),
        wishes
    );
    assert_eq!(company.asked::<WishesRoute>(), [()]);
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
        "page.stream?change=1",
        "page.stream?started=2026-05-04T09:00:00%2B00:00&change=-1&of=table",
        "page.stream?started=2026-05-04T09:00:00%2B00:00&change=1&of=table&poll=9",
        "page.stream?of=table",
        "page.stream?started=2026-05-04T09:00:00%2B00:00&change=1&of=",
        "page.stream?topics=",
        "page.stream?topics=table,secret",
        "page.follow?started=2026-05-04T09:00:00%2B00:00&mail=7&store=-1&staff=0&waits=3&prs=0&unnamed=1&quiet=0&disk=0&deploys=0&runs=0",
        "page.follow?started=2026-05-04T09:00:00%2B00:00&mail=7&store=1&staff=0&waits=3&prs=0&unnamed=1&quiet=0&disk=0&deploys=0&runs=0&poll=9",
    ] {
        let answer = page.get(&format!("/answers/{question}"));
        assert_eq!(
            (answer.status.as_str(), answer.body.as_str()),
            (
                "HTTP/1.1 400 Bad Request",
                "the question does not fit its route"
            ),
            "{question}"
        );
    }
    assert!(company.asked::<DayRoute>().is_empty());
}

/// Break: hand the daemon's own words on, and a refusal tells the browser what the page may not show.
#[test]
fn a_daemon_without_an_answer_is_told_apart_and_not_quoted() {
    let page = Page::of(
        Company::default().replies::<TasksRoute>(&Reply::Refused("secret".to_owned())),
    );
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
        reply
            .send(Reply::Answer(Followed::Marks(marks(1))))
            .expect("a reply");
        assert_eq!(first.join().expect("the first page"), marks(1));
        // A page that holds none has these at once.
        assert_eq!(read("/answers/page.follow"), marks(1));

        let pages: Vec<_> = (0..3).map(|_| scope.spawn(|| read(&follows(1)))).collect();
        let known = Some(marks(1));
        assert_eq!(asks.recv(), Ok(Follow { known, poll }));
        assert!(
            moved.elapsed() >= Duration::from_secs(2),
            "asked again too soon"
        );
        reply
            .send(Reply::Answer(Followed::Marks(marks(2))))
            .expect("a reply");
        for page in pages {
            assert_eq!(page.join().expect("a page"), marks(2));
        }
        assert!(asks.try_recv().is_err(), "a page asked for itself");

        // The daemon's wait ends without a change: the page has the marks that it holds.
        let still = scope.spawn(|| read(&follows(2)));
        asks.recv().expect("the ask");
        reply
            .send(Reply::Answer(Followed::Unchanged))
            .expect("a reply");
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
            scope.spawn(move || {
                tell.send(page.get(&follows(1))).expect("the test listens")
            });
        }
        asks.recv().expect("the ask");
        let full = answers.recv().expect("an answer");
        assert_eq!(full.status, "HTTP/1.1 503 Service Unavailable");
        assert_eq!(full.body, "too many pages wait");
        assert_eq!(page.get("/hello.js").status, "HTTP/1.1 200 OK");

        reply
            .send(Reply::Refused("secret".to_owned()))
            .expect("a reply");
        for answer in answers.iter().take(PAGES) {
            assert_eq!(answer.status, "HTTP/1.1 502 Bad Gateway");
            assert_eq!(answer.body, "the daemon refused the question");
        }
        let after = scope.spawn(|| page.get("/answers/page.follow"));
        asks.recv().expect("the next ask");
        reply
            .send(Reply::Answer(Followed::Marks(marks(1))))
            .expect("a reply");
        assert_eq!(after.join().expect("a page").status, "HTTP/1.1 200 OK");
    });
}

/// Break: leave out what the page holds, and it gets the whole state at every change; or keep a copy of the answer, and
/// a page that waits gets an old one at once; or refuse or answer whole a page that knows no topics; or let one that asks
/// for a new look wait for a change; or refuse the word of one that says it holds each topic by
/// itself.
#[test]
fn a_page_that_waits_for_changes_names_the_state_it_holds() {
    let held = Held {
        started: "2026-05-04T09:00:00+00:00".parse().expect("a moment"),
        change: 7,
        topics: [Topic::Table, Topic::Staff].into(),
    };
    let changes = Changes {
        held: Held {
            change: 8,
            ..held.clone()
        },
        topics: [(
            Topic::Table,
            TopicChange {
                gone: vec![Key::Epic("T-0001".parse().expect("a task"))],
                ..TopicChange::default()
            },
        )]
        .into(),
    };
    let company =
        Company::default().replies::<StreamRoute>(&Reply::Answer(changes.clone()));
    let page = Page::of(company.clone());

    let known = "started=2026-05-04T09:00:00%2B00:00&change=7&of=table,staff";
    let staff = || BTreeSet::from([Topic::Staff]);
    let table = || BTreeSet::from([Topic::Table]);
    let without_topics = Held {
        topics: table(),
        ..held
    };
    for (query, known, topics) in [
        (String::new(), None, table()),
        ("?topics=staff".to_owned(), None, staff()),
        (
            "?started=2026-05-04T09:00:00%2B00:00&change=7".to_owned(),
            Some(without_topics),
            table(),
        ),
        (
            format!("?{known}&topics=staff"),
            Some(held.clone()),
            staff(),
        ),
        (
            format!("?{known}&topics=staff"),
            Some(held.clone()),
            staff(),
        ),
    ] {
        let answer = page.get(&format!("/answers/page.stream{query}"));
        assert_eq!(
            serde_json::from_str::<Changes>(&answer.body).expect("the answer"),
            changes
        );
        let poll = StreamRoute::POLL;
        let anew = false;
        assert_eq!(
            company.asked::<StreamRoute>(),
            [Stream {
                known,
                topics,
                poll,
                anew,
            }]
        );
    }
    page.get(&format!(
        "/answers/page.stream?{known}&topics=staff&anew=true"
    ));
    let asked = Stream {
        known: Some(held),
        topics: staff(),
        poll: Duration::ZERO,
        anew: true,
    };
    assert_eq!(company.asked::<StreamRoute>(), slice::from_ref(&asked));

    page.get(&format!(
        "/answers/page.stream?{known}&topics=staff&anew=true&by_topic=true"
    ));
    assert_eq!(company.asked::<StreamRoute>(), [asked]);
}

/// Breaks, each in turn: keep the copies when the marks move, and a page that a change woke draws what stood before it;
/// or keep the copies when the page sent something, and it reads its own word as not there.
#[test]
fn what_one_page_read_serves_the_others_until_something_changes() {
    let standing = Standing::default();
    let company = Company::default().replies::<TasksRoute>(&Reply::Answer(standing));
    let (daemon, asks, reply) = Waits::new(company.clone());
    let page = Page::of(daemon);
    let reads = || {
        for _ in 0..3 {
            assert_eq!(page.get("/answers/page.tasks").status, "HTTP/1.1 200 OK");
        }
        // Another ask of the same route has an answer of its own.
        assert_eq!(
            page.get("/answers/page.tasks?a=1").status,
            "HTTP/1.1 400 Bad Request"
        );
        company.asked::<TasksRoute>().len()
    };
    thread::scope(|scope| {
        // Gone with a failed check too, so that no page waits on for a reply.
        let reply = reply;
        assert_eq!(
            reads(),
            3,
            "no marks yet, so nobody knows how old a copy is"
        );
        let first = scope.spawn(|| page.get("/answers/page.follow"));
        asks.recv().expect("the ask");
        reply
            .send(Reply::Answer(Followed::Marks(marks(1))))
            .expect("a reply");
        first.join().expect("a page");

        let woken = scope.spawn(|| page.get(&follows(1)));
        asks.recv().expect("the next ask");
        assert_eq!(reads(), 1);
        let own = format!("{}Press-Pass: {}\r\n", cookie(), "c".repeat(64));
        page.post("/press", &cookie(), r#"{"send":"end","list":3}"#);
        assert_eq!(
            reads(),
            0,
            "a sender without a pass makes nobody read again"
        );
        page.post("/press", &own, r#"{"send":"end","list":3}"#);
        assert_eq!(company.asked_by::<PressRoute, _>(Way::Inside).len(), 1);
        assert_eq!(reads(), 1, "read again after the page sent something");
        reply
            .send(Reply::Answer(Followed::Marks(marks(2))))
            .expect("a reply");
        woken.join().expect("a page");
        assert_eq!(reads(), 1, "read again after the change");
    });
}

/// Breaks: pack without asking what the browser takes; or pack what waits, which holds the marks a press must carry, in an
/// answer of its own or among the topics of the stream.
#[test]
fn an_answer_is_packed_for_a_browser_that_takes_it_but_one_with_a_secret_never_is() {
    let standing = Standing {
        unread: 3,
        ..Standing::default()
    };
    let waits = OnOwner {
        items: Vec::new(),
        blockers: Vec::new(),
        lists: Vec::new(),
        hidden: 3,
        later: Vec::new(),
        later_hidden: 0,
        unread: 4,
    };
    let changes = Changes {
        held: Held {
            started: "2026-05-04T09:00:00+00:00".parse().expect("a moment"),
            change: 7,
            topics: [Topic::Table].into(),
        },
        topics: [(
            Topic::Table,
            TopicChange {
                whole: true,
                gone: (1..100).map(Key::Item).collect(),
                ..TopicChange::default()
            },
        )]
        .into(),
    };
    let page = Page::of(
        Company::default()
            .replies::<TasksRoute>(&Reply::Answer(standing))
            .replies::<WaitsRoute>(&Reply::Answer(waits))
            .replies::<StreamRoute>(&Reply::Answer(changes)),
    );
    let takes = |path: &str, encodings: &str| {
        let answer = page.bytes(&format!(
            "GET {path} HTTP/1.1\r\n{OWNER}{}Accept-Encoding: {encodings}\r\n\r\n",
            cookie()
        ));
        let end = answer
            .windows(4)
            .position(|end| end == b"\r\n\r\n")
            .expect("a whole head")
            + 4;
        let (head, body) = answer.split_at(end);
        let head = String::from_utf8(head.to_vec()).expect("a head is text");
        assert!(
            head.contains(&format!("Content-Length: {}\r\n", body.len())),
            "{head}"
        );
        (head.contains("Content-Encoding: gzip\r\n"), body.to_vec())
    };
    let plain = page.get("/answers/page.tasks").body;
    let (packed, body) = takes("/answers/page.tasks", "gzip, deflate, br, zstd");
    assert!(packed);
    let mut read = String::new();
    GzDecoder::new(&body[..])
        .read_to_string(&mut read)
        .expect("gzip");
    assert_eq!(read, plain);

    for encodings in ["br", "gzip;q=0"] {
        assert_eq!(
            takes("/answers/page.tasks", encodings),
            (false, plain.clone().into_bytes()),
            "{encodings}"
        );
    }
    let waits = page.get("/answers/page.waits").body;
    assert_eq!(
        takes("/answers/page.waits", "gzip"),
        (false, waits.into_bytes())
    );

    for (topics, packs) in [
        ("", true),
        ("?topics=staff,table", true),
        ("?topics=waits", false),
        ("?topics=table,disk", false),
        (
            "?started=2026-05-04T09:00:00%2B00:00&change=7&of=waits&topics=waits",
            false,
        ),
    ] {
        let path = format!("/answers/page.stream{topics}");
        assert_eq!(takes(&path, "gzip, br").0, packs, "{topics}");
    }
}

/// Breaks, each in turn: answer 304 whatever tag comes; look at the tag before the sign-in; let the browser keep the
/// answer; leave the sum of the page's files, or the missing speech program, out of a 304.
#[test]
fn an_answer_the_page_holds_is_not_sent_again() {
    let laid = Laid::small();
    let standing = |unread| Standing {
        unread,
        ..Standing::default()
    };
    let holding = |unread| {
        Company::default().replies::<TasksRoute>(&Reply::Answer(standing(unread)))
    };
    let company = holding(3);
    let door = company.door.clone();
    let of =
        |company| Page::laid(Way::Inside, Some(laid.read().expect("a page")), company);
    let page = of(company);
    let first = page.get("/answers/page.tasks");
    let tag = &first.headers["ETag"];
    let holds = |page: &Page| {
        page.send(&format!(
            "GET /answers/page.tasks HTTP/1.1\r\n{OWNER}{}If-None-Match: {tag}\r\n\r\n",
            cookie()
        ))
    };
    let same = holds(&page);
    assert_eq!(
        (same.status.as_str(), same.body.as_str()),
        ("HTTP/1.1 304 Not Modified", "")
    );
    assert!(!same.headers.contains_key("Content-Length"));
    assert_eq!(same.headers["Cache-Control"], "no-store");
    for kept in [
        "ETag",
        "Page-Sum",
        "Speech",
        "Cache-Control",
        "Content-Security-Policy",
    ] {
        assert_eq!(same.headers[kept], first.headers[kept], "{kept}");
    }

    let changed = holds(&of(holding(4)));
    assert_eq!(changed.status, "HTTP/1.1 200 OK");
    assert_ne!(&changed.headers["ETag"], tag);

    door.shut();
    assert_eq!(holds(&page).status, "HTTP/1.1 403 Forbidden");
}

/// Break: free a page's place only after its ask came back, and each panic takes one place for good.
#[test]
fn an_ask_that_panics_gives_its_place_back() {
    let page = Page::of(Breaks::default());
    for _ in 0..PAGES {
        let lost = page.exchange(&format!(
            "GET /answers/page.follow HTTP/1.1\r\n{OWNER}{}\r\n",
            cookie()
        ));
        assert_eq!(lost, "");
    }
    assert_eq!(page.get("/answers/page.follow").status, "HTTP/1.1 200 OK");
}

/// The headers of a page of this site that sends a file with the pass for presses.
fn sends() -> String {
    format!("{}Press-Pass: {}\r\n", cookie(), "c".repeat(64))
}

impl Page {
    /// A page whose daemon answers `room` to each file, and that daemon.
    fn with_room(room: FileRoom) -> (Page, Company) {
        let company = Company::default().replies::<FileRoomRoute>(&Reply::Answer(room));
        (Page::of(company.clone()), company)
    }

    /// The names of the files kept.
    fn kept(&self) -> Vec<String> {
        let Ok(listed) = std::fs::read_dir(self.folder.path().join("files")) else {
            return Vec::new();
        };
        let name = |entry: DirEntry| entry.file_name().into_string().expect("a name");
        listed.map(|entry| name(entry.expect("an entry"))).collect()
    }

    /// Stores the file `body`.
    fn store(&self, body: &str) -> Stored {
        let answer = self.post("/files", &sends(), body);
        assert_eq!(answer.status, "HTTP/1.1 200 OK");
        serde_json::from_str(&answer.body).expect("what it is")
    }

    /// What the page gets for the file `sum`, asked for as `from` says.
    fn file(&self, sum: &str, from: &str) -> Answered {
        self.send(&format!(
            "GET /files/{sum} HTTP/1.1\r\n{OWNER}{}Sec-Fetch-Site: {from}\r\n\r\n",
            cookie()
        ))
    }
}

/// Breaks: give a file the page's own policy, and one that holds a program runs as the page; name its type by anything
/// but its bytes; or have a PDF saved, which a browser shows.
#[test]
fn a_file_comes_back_as_what_it_is_and_may_do_nothing() {
    let (page, _) = Page::with_room(FileRoom::Free);
    let html = "<script>alert(1)</script>";
    let text = page.store(html);
    assert_eq!((text.kind, text.size), (FileKind::Text, 25));
    let pdf = page.store("%PDF-1.7");
    let other = page.store("\u{1}");
    for (stored, kind, saved, body) in [
        (&text, "text/plain; charset=utf-8", None, html),
        (&pdf, "application/pdf", None, "%PDF-1.7"),
        (
            &other,
            "application/octet-stream",
            Some("attachment"),
            "\u{1}",
        ),
    ] {
        let answer = page.file(&stored.sum.to_string(), "same-origin");
        assert_eq!(
            (answer.status.as_str(), answer.body.as_str()),
            ("HTTP/1.1 200 OK", body)
        );
        assert_eq!(answer.headers["Content-Type"], kind);
        assert_eq!(
            answer
                .headers
                .get("Content-Disposition")
                .map(String::as_str),
            saved
        );
        let policy = "sandbox; default-src 'none'; frame-ancestors 'none'";
        assert_eq!(answer.headers["Content-Security-Policy"], policy);
        assert_eq!(answer.headers["X-Content-Type-Options"], "nosniff");
        assert_eq!(answer.headers["Cache-Control"], "no-store");
    }
}

/// Breaks: give a file to another site's page, to a browser whose sign-in ended, or for a name that is no sum.
#[test]
fn a_file_goes_to_this_page_in_a_browser_that_is_let_in_alone() {
    let (page, company) = Page::with_room(FileRoom::Free);
    let sum = page.store("a note").sum.to_string();
    for (name, from, status) in [
        (sum.as_str(), "cross-site", "403 Forbidden"),
        (&sum, "none", "403 Forbidden"),
        ("../../words.jsonl", "same-origin", "404 Not Found"),
        (&"a".repeat(64), "same-origin", "404 Not Found"),
    ] {
        assert_eq!(
            page.file(name, from).status,
            format!("HTTP/1.1 {status}"),
            "{name} {from}"
        );
    }
    company.door.shut();
    assert_eq!(
        page.file(&sum, "same-origin").status,
        "HTTP/1.1 403 Forbidden"
    );
}

/// Break: read the body first. It never comes here, so a server that waits for it gives no answer.
#[test]
fn a_file_is_judged_before_its_first_byte() {
    let own = "Origin: https://page.test\r\nSec-Fetch-Site: same-origin\r\n";
    let largest = LARGEST.to_string();
    let over = (LARGEST + 1).to_string();
    for (room, headers, length, status) in [
        (
            FileRoom::Stranger,
            format!("{own}{}", sends()),
            &largest,
            "403 Forbidden",
        ),
        (
            FileRoom::Full,
            format!("{own}{}", sends()),
            &largest,
            "507 Insufficient Storage",
        ),
        (
            FileRoom::Free,
            format!("{own}{}", cookie()),
            &largest,
            "403 Forbidden",
        ),
        (FileRoom::Free, sends(), &largest, "403 Forbidden"),
        (
            FileRoom::Free,
            format!("{own}{}", sends()),
            &over,
            "400 Bad Request",
        ),
        (
            FileRoom::Free,
            format!("{own}{}", sends()),
            &"0".to_owned(),
            "400 Bad Request",
        ),
    ] {
        let (page, _) = Page::with_room(room);
        let answer = page.send(&format!(
            "POST /files HTTP/1.1\r\n{OWNER}{headers}Content-Length: {length}\r\n\r\n"
        ));
        assert_eq!(
            answer.status,
            format!("HTTP/1.1 {status}"),
            "{room:?} {length}"
        );
        assert_eq!(page.kept(), Vec::<String>::new());
    }
}

/// Break: name the owner's own network to the daemon, or look for its cookie, whichever door a file came by.
#[test]
fn a_file_passes_the_internet_s_door_with_that_door_s_passes_alone() {
    let company =
        Company::default().replies::<FileRoomRoute>(&Reply::Answer(FileRoom::Free));
    let page = Page::by(Way::Internet, company.clone());
    let sent = page.send(&format!(
        "POST /files HTTP/1.1\r\n{STRANGER}Origin: https://page.test:10000\r\nSec-Fetch-Site: same-origin\r\n\
         Press-Pass: {}\r\nContent-Length: 6\r\n\r\na note",
        "c".repeat(64)
    ));
    assert_eq!(sent.status, "HTTP/1.1 200 OK");
    assert_eq!(
        company.asked_by::<FileRoomRoute, _>(Way::Internet),
        [pass("c")]
    );
    let sum = serde_json::from_str::<Stored>(&sent.body)
        .expect("what it is")
        .sum;
    let away = format!(
        "Cookie: __Host-away-look={}\r\n",
        String::from(Door::pass())
    );
    for (cookies, status) in [(away, "200 OK"), (cookie(), "403 Forbidden")] {
        let got = page.send(&format!(
            "GET /files/{sum} HTTP/1.1\r\n{STRANGER}{cookies}Sec-Fetch-Site: same-origin\r\n\r\n"
        ));
        assert_eq!(got.status, format!("HTTP/1.1 {status}"), "{cookies}");
    }
}

/// Break: take a file that stops halfway for a whole one.
#[test]
fn a_file_that_stops_halfway_leaves_nothing() {
    let (page, _) = Page::with_room(FileRoom::Free);
    let mut stream = UnixStream::connect(&page.socket).expect("a connection");
    let head = format!(
        "POST /files HTTP/1.1\r\n{OWNER}Origin: https://page.test\r\nSec-Fetch-Site: same-origin\r\n{}\
         Content-Length: 10\r\n\r\nhalf",
        sends()
    );
    stream
        .write_all(head.as_bytes())
        .expect("the request is sent");
    stream.shutdown(Shutdown::Write).expect("it stops");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("the answer");
    assert!(answer.starts_with("HTTP/1.1 400 Bad Request"), "{answer}");
    assert_eq!(page.kept(), Vec::<String>::new());
}

/// The headers of a request that the proxy brings from the internet.
const STRANGER: &str =
    "Host: localhost\r\nProxy-Host: page.test:10000\r\nX-Forwarded-For: 198.51.100.4\r\n";

/// Breaks, each in turn: believe what a stranger says of itself, and a header of theirs opens the page; tell one address from
/// another before the sign-in, and a stranger learns which files and questions the page has; or serve the owner's own
/// address there.
#[test]
fn whoever_comes_over_the_internet_is_a_stranger_until_signed_in() {
    let standing = Standing::default();
    let company = Company::default().replies::<TasksRoute>(&Reply::Answer(standing));
    let page = Page::by(Way::Internet, company.clone());
    let get = |path: &str, more: &str| {
        page.send(&format!("GET {path} HTTP/1.1\r\n{STRANGER}{more}\r\n"))
    };
    let door = get("/hello.html", "").body;
    let inner = cookie();
    for more in [
        "",
        "Proxy-Login: owner@page.test\r\n",
        "Proxy-Login: owner@page.test\r\nProxy-Outside: ?1\r\n",
        inner.as_str(),
    ] {
        for path in ["/", "/main.js", "/none", "/door/new", "/start.html"] {
            let answer = get(path, more);
            assert_eq!(
                (answer.status.as_str(), &answer.body),
                ("HTTP/1.1 200 OK", &door),
                "{path} {more}"
            );
        }
        for path in ["/answers/page.tasks", "/answers/page.none"] {
            assert_eq!(
                get(path, more).status,
                "HTTP/1.1 403 Forbidden",
                "{path} {more}"
            );
        }
    }
    let own = page.send(&format!("GET / HTTP/1.1\r\n{OWNER}\r\n"));
    assert_eq!(
        (own.status.as_str(), own.body.as_str()),
        ("HTTP/1.1 403 Forbidden", "")
    );
    assert!(company.asked::<TasksRoute>().is_empty());

    let away = format!(
        "Cookie: __Host-away-look={}\r\n",
        String::from(Door::pass())
    );
    assert_ne!(get("/", &away).body, door);
    assert_eq!(get("/answers/page.tasks", &away).status, "HTTP/1.1 200 OK");
}

/// Breaks, each in turn: ask whether the page is open once as the server starts, or for its answers alone; or take a daemon
/// that does not say for one that says yes.
#[test]
fn a_closed_page_gives_the_internet_nothing() {
    let company = Company::default().replies::<StartRoute>(&Reply::Answer(begun()));
    let page = Page::by(Way::Internet, company.clone());
    let own = "Origin: https://page.test:10000\r\nSec-Fetch-Site: same-origin\r\nContent-Length: 9\r\n";
    let away = format!(
        "Cookie: __Host-away-look={}\r\n",
        String::from(Door::pass())
    );
    let start =
        format!("POST /door/start HTTP/1.1\r\n{STRANGER}{SAFARI}{own}\r\n\"sign_in\"");
    let asks = [
        start.clone(),
        format!("GET / HTTP/1.1\r\n{STRANGER}\r\n"),
        format!("GET /hello.js HTTP/1.1\r\n{STRANGER}\r\n"),
        format!("GET /answers/page.tasks HTTP/1.1\r\n{STRANGER}{away}\r\n"),
    ];
    assert_eq!(page.send(&start).status, "HTTP/1.1 200 OK");
    assert_eq!(
        company.asked_by::<StartRoute, _>(Way::Internet),
        [Errand::SignIn]
    );
    company.door.closes();
    let inside = Page::of(company.clone());
    for ask in asks {
        let answer = page.send(&ask);
        assert_eq!(
            (answer.status.as_str(), answer.body.as_str()),
            ("HTTP/1.1 403 Forbidden", ""),
            "{ask}"
        );
    }
    assert!(company.asked_by::<StartRoute, _>(Way::Internet).is_empty());
    assert_eq!(inside.get("/").status, "HTTP/1.1 200 OK");
}

/// Break: set the cookies of both doors by one name, and a sign-in at one ends the browser's sign-in at the other.
#[test]
fn a_browser_keeps_the_cookies_of_the_two_doors_apart() {
    let passes = Let {
        look: pass("d"),
        press: pass("c"),
        known: pass("e"),
    };
    let shown = BTreeSet::new();
    let company = Company::default()
        .replies::<ProveRoute>(&Reply::Answer(Stood::In { passes, shown }));
    let page = Page::by(Way::Internet, company.clone());
    let signed =
        r#"{"number":"CQ","told":{"client":"AQID","device":"BQ"},"signature":"__4"}"#;
    let both = format!(
        "Cookie: __Host-known={}; __Host-away-known={}\r\n",
        "8".repeat(64),
        "9".repeat(64)
    );
    let signed_in = page.send(&format!(
        "POST /door/passkey HTTP/1.1\r\n{STRANGER}{SAFARI}{both}Origin: https://page.test:10000\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Length: {}\r\n\r\n{signed}",
        signed.len()
    ));
    assert_eq!(signed_in.at_door(), AtDoor::In { press: pass("c") });
    assert!(
        signed_in
            .cookies
            .iter()
            .all(|cookie| cookie.starts_with("__Host-away-")),
        "{:?}",
        signed_in.cookies
    );
    let asked = company.asked_by::<ProveRoute, _>(Way::Internet);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].holds.known, Some(pass("9")));
}

/// Break: count the connections of both doors together, and whoever holds the internet's open keeps the owner out at home.
#[test]
fn the_owner_s_own_network_is_served_while_the_internet_s_connections_are_held() {
    let folder = tempfile::tempdir().expect("a folder");
    let at = |name: &str| {
        let socket = folder.path().join(name);
        let listener = UnixListener::bind(&socket).expect("the socket binds");
        (socket, listener)
    };
    let ((inner, inside), (outer, internet)) =
        (at("page.sock"), at("page-internet.sock"));
    let files = Files::beside(folder.path());
    let laid = Laid::small().read().expect("a page");
    let server = Arc::new(Server::new(
        Page::site(),
        Some(laid),
        Company::default(),
        files,
        None,
    ));
    for (way, listener) in [(Way::Inside, inside), (Way::Internet, internet)] {
        let server = Arc::clone(&server);
        thread::spawn(move || server.serve(way, &listener));
    }
    let held: Vec<UnixStream> = (0..CONNECTIONS)
        .map(|_| UnixStream::connect(&outer).expect("a connection"))
        .collect();
    let page = Page {
        socket: inner,
        folder,
    };
    assert_eq!(page.get("/").status, "HTTP/1.1 200 OK");
    drop(held);
}

/// Break: keep a copy of the answer, and the second press on "Look again" begins no look.
#[test]
fn each_ask_for_a_new_look_at_the_disk_reaches_the_daemon() {
    let stands = DiskStands {
        facts: DiskFacts {
            looked_at: None,
            looking: true,
            failed: None,
            free: 7,
            docker_off: false,
            by_settings: false,
            freeing: None,
            run: None,
            run_failed: None,
            docker: None,
        },
        kinds: Vec::new(),
    };
    let company = Company::default().replies::<DiskRoute>(&Reply::Answer(stands.clone()));
    let page = Page::of(company.clone());

    for _ in 0..2 {
        let answer = page.get("/answers/disk.look?again=true");
        assert_eq!(
            serde_json::from_str::<DiskStands>(&answer.body).expect("the answer"),
            stands
        );
        assert_eq!(company.asked::<DiskRoute>(), [AskDisk { again: true }]);
    }
    page.get("/answers/disk.look");
    assert_eq!(company.asked::<DiskRoute>(), [AskDisk { again: false }]);
}

/// Break: end the server at the first accept that fails for want of a descriptor.
#[test]
fn a_server_out_of_descriptors_serves_again_once_some_close() {
    let Some(process) =
        Crowded::child("a_server_out_of_descriptors_serves_again_once_some_close")
    else {
        return;
    };
    let page = Page::of(Company::default());

    let knock = process.knock(&At::Unix(&page.socket));
    process.turned_away();
    drop(knock);

    assert_eq!(page.get("/").status, "HTTP/1.1 200 OK");
}
