//! The App's reads over connections of co's own, against a server on this machine whose certificate the test makes.

use std::{
    collections::{
        BTreeMap,
        VecDeque,
    },
    ffi::OsString,
    fs,
    io::{
        BufRead as _,
        BufReader,
        Read as _,
        Write as _,
    },
    net::{
        TcpListener,
        TcpStream,
    },
    process::Command as Process,
    sync::{
        Arc,
        LazyLock,
        Mutex,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Env,
    PrState,
    PullRequestRef,
};
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    Answers,
    ConnectionError,
    Connections,
    Counts,
    Gh,
    GitHub as _,
    GitHubError,
    Limit,
    Payer,
    Quota,
    Reach,
    ReadTokens,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use rustls::{
    RootCertStore,
    ServerConfig,
    ServerConnection,
    StreamOwned,
    crypto::ring,
    pki_types::{
        CertificateDer,
        PrivateKeyDer,
        pem::PemObject as _,
    },
};

use crate::repo;

const APP: &str = "reads-acme";
const MAIN: &str = r#"{"default_branch": "main"}"#;
const PULL: &str = "https://github.com/acme/r/pull/7";
const OPEN: &str =
    r#"{"data": {"p0": {"pullRequest": {"state": "OPEN", "isDraft": false}}}}"#;

/// An App that is installed on `acme` alone.
struct Installed;

impl ReadTokens for Installed {
    fn token(&self, account: &str) -> Option<String> {
        (account == "acme").then(|| APP.to_owned())
    }
}

/// A certificate for `localhost` with its key.
struct Certificate {
    own: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

impl Certificate {
    fn new() -> Certificate {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let at = |name: &str| dir.path().join(name);
        let config = "[req]\ndistinguished_name = name\nx509_extensions = own\nprompt = no\n[name]\nCN = localhost\n\
                      [own]\nsubjectAltName = DNS:localhost\nbasicConstraints = critical, CA:FALSE\n";
        fs::write(at("config"), config).expect("a writable temporary folder");
        let made = Process::new("openssl")
            .args([
                "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-config",
            ])
            .arg(at("config"))
            .arg("-keyout")
            .arg(at("key"))
            .arg("-out")
            .arg(at("own"))
            .output()
            .expect("openssl runs");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        Certificate {
            own: CertificateDer::from_pem_file(at("own")).expect("a certificate"),
            key: PrivateKeyDer::from_pem_file(at("key")).expect("a key"),
        }
    }

    fn vouches(&self) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        roots.add(self.own.clone()).expect("a certificate to trust");
        roots
    }
}

static CERTIFICATE: LazyLock<Certificate> = LazyLock::new(Certificate::new);

/// What the server does with one request.
#[derive(Clone)]
enum Does {
    /// Writes this and waits for the next request.
    Says(String),
    /// Writes this and ends the connection without a word of it.
    Leaves(String),
    /// Writes nothing, and keeps the connection.
    Waits,
}

/// An answer with `status` and `headers`, its body `body` by its length.
fn says(status: u16, headers: &str, body: &str) -> Does {
    let length = body.len();
    Does::Says(format!(
        "HTTP/1.1 {status} So\r\n{headers}Content-Length: {length}\r\n\r\n{body}"
    ))
}

/// One request: the connection it came on, counted from 0, and its text.
#[derive(Clone, Debug)]
struct Asked {
    on: usize,
    text: String,
}

/// The server: request N gets answer N.
struct Server {
    port: u16,
    does: Arc<Mutex<VecDeque<Does>>>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Server {
    fn new(does: impl IntoIterator<Item = Does>) -> Server {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        #[expect(deprecated, reason = "the only cryptography built in")]
        let provider = ring::default_provider();
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![CERTIFICATE.own.clone()], CERTIFICATE.key.clone_key())
            .expect("a certificate with its key");
        let server = Server {
            port: listener.local_addr().expect("an address").port(),
            does: Arc::new(Mutex::new(does.into_iter().collect())),
            asked: Arc::default(),
        };
        let (config, does, asked) = (
            Arc::new(config),
            Arc::clone(&server.does),
            Arc::clone(&server.asked),
        );
        thread::spawn(move || {
            for (on, stream) in listener.incoming().enumerate() {
                let (config, does, asked) =
                    (Arc::clone(&config), Arc::clone(&does), Arc::clone(&asked));
                let stream = stream.expect("a connection");
                thread::spawn(move || Server::serves(on, stream, config, &does, &asked));
            }
        });
        server
    }

    /// Answers what comes on one connection, until either side ends it.
    fn serves(
        on: usize,
        stream: TcpStream,
        config: Arc<ServerConfig>,
        does: &Mutex<VecDeque<Does>>,
        asked: &Mutex<Vec<Asked>>,
    ) {
        let tls = ServerConnection::new(config).expect("a connection");
        let mut wire = BufReader::new(StreamOwned::new(tls, stream));
        loop {
            let (mut text, mut length) = (String::new(), 0);
            loop {
                let before = text.len();
                if !matches!(wire.read_line(&mut text), Ok(1..)) {
                    return;
                }
                let line = text[before..].trim_end();
                if let Some(bytes) = line.strip_prefix("Content-Length: ") {
                    length = bytes.parse().expect("a length");
                }
                if line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            wire.read_exact(&mut body).expect("the body");
            text.push_str(&String::from_utf8(body).expect("a text"));
            asked.lock().expect("the requests").push(Asked { on, text });
            let does = does
                .lock()
                .expect("the answers")
                .pop_front()
                .expect("an answer for each request");
            let (Does::Says(said) | Does::Leaves(said)) = &does else {
                continue;
            };
            wire.get_mut()
                .write_all(said.as_bytes())
                .expect("the answer is written");
            wire.get_mut().flush().expect("the answer is sent");
            if matches!(does, Does::Leaves(_)) {
                return;
            }
        }
    }

    /// The way to it, for reads of at most `deadline`.
    fn reach(&self, deadline: Duration) -> Reach {
        Reach {
            host: "localhost".to_owned(),
            port: self.port,
            roots: CERTIFICATE.vouches(),
            deadline,
            idle: SignedDuration::from_secs(30),
        }
    }

    /// The reads of `script`, those of the App over connections to this server.
    fn gh(&self, script: &ScriptedGh) -> Gh {
        script.reaching(self.reach(Duration::from_secs(20)))
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().expect("the requests").clone()
    }

    /// The connection that each request came on.
    fn on(&self) -> Vec<usize> {
        self.asked().iter().map(|asked| asked.on).collect()
    }
}

/// A client that goes over connections.
trait Reaching {
    fn reaching(&self, reach: Reach) -> Gh;
}

impl Reaching for ScriptedGh {
    fn reaching(&self, reach: Reach) -> Gh {
        self.gh()
            .reading_with(Installed)
            .over(Connections::to(reach).expect("connections"))
    }
}

/// A `gh` that no read should start.
fn unasked() -> ScriptedGh {
    ScriptedGh::new(&[Answer::failed("no program is asked")])
}

fn pull() -> PullRequestRef {
    PULL.parse().expect("a PR link")
}

/// What a client reads here.
trait Reads {
    /// What the read of the main branch's name says.
    fn main(&self) -> Result<String, GitHubError>;

    /// The seconds a limit's refusal holds the next read.
    fn held_for(&self) -> u64;
}

impl Reads for Gh {
    fn main(&self) -> Result<String, GitHubError> {
        self.repo_default_branch(&repo("acme/r"))
    }

    fn held_for(&self) -> u64 {
        self.pr_states(&[pull()]).expect_err("a refusal");
        match self.pr_states(&[pull()]).and_then(Answers::whole) {
            Err(GitHubError::Paused { left }) => left.as_secs(),
            read => panic!("{read:?}"),
        }
    }
}

/// Why the read got no answer.
fn why(read: Result<String, GitHubError>) -> ConnectionError {
    match read {
        Err(GitHubError::Connection { source, .. }) => source,
        read => panic!("{read:?}"),
    }
}

/// Break: drop the connection after each answer.
#[test]
fn the_app_s_reads_share_one_connection() {
    let server = Server::new([
        says(200, "", MAIN),
        says(200, "", OPEN),
        says(200, "", MAIN),
    ]);
    let script = unasked();
    let gh = server.gh(&script);
    assert_eq!(gh.main().expect("an answer"), "main");
    let states = gh
        .pr_states(&[pull()])
        .and_then(Answers::whole)
        .expect("an answer");
    assert_eq!(states[&pull()], PrState::Open);
    assert_eq!(gh.main().expect("an answer"), "main");
    assert_eq!(server.on(), [0, 0, 0]);
    let asked = server.asked();
    assert!(
        asked[0].text.starts_with("GET /repos/acme/r HTTP/1.1\r\n"),
        "{asked:?}"
    );
    assert!(
        asked[1].text.starts_with("POST /graphql HTTP/1.1\r\n"),
        "{asked:?}"
    );
    assert!(asked.iter().all(|asked| {
        asked
            .text
            .contains("\r\nAuthorization: Bearer reads-acme\r\n")
    }));
    assert!(script.calls().is_empty());
}

/// Two answers of GitHub's own, one of a public repository and one of none, as
/// `curl --http1.1 --raw -i -H 'X-GitHub-Api-Version: 2022-11-28' https://api.github.com/repos/<owner>/<name>` wrote them.
/// Break: leave a byte of an answer on the connection, or read its status or its body otherwise than GitHub gives them.
#[test]
fn github_s_own_answers_read() {
    let real = [
        include_str!("fixtures/repository.http"),
        include_str!("fixtures/no-repository.http"),
        include_str!("fixtures/repository.http"),
    ];
    let server = Server::new(real.map(|answer| Does::Says(answer.to_owned())));
    let script = ScriptedGh::new(&[Answer::ok(r#"{"default_branch": "trunk"}"#)]);
    let gh = server.gh(&script);
    assert_eq!(gh.main().expect("an answer"), "main");
    // GitHub shows the App no such repository, so the other login is asked.
    assert_eq!(gh.main().expect("an answer"), "trunk");
    assert_eq!(gh.main().expect("an answer"), "main");
    assert_eq!(server.on(), [0, 0, 0]);
    assert_eq!(script.calls().len(), 1);
}

/// Break: ask for every read over the connection, and the login `gh` holds has no token there.
#[test]
fn a_read_on_the_other_login_stays_with_gh() {
    let server = Server::new([says(404, "", r#"{"message": "Not Found"}"#)]);
    let script = ScriptedGh::new(&[Answer::ok(MAIN)]);
    let gh = server.gh(&script);
    assert_eq!(
        gh.repo_default_branch(&repo("else/r")).expect("an answer"),
        "main"
    );
    // What GitHub does not show the App, the other login is asked for.
    assert_eq!(gh.main().expect("an answer"), "main");
    assert_eq!(script.tokens(), ["", ""]);
    assert_eq!(server.on(), [0]);
}

/// GitHub ends a kept connection when it likes. Break: take the end for the read's failure.
#[test]
fn a_read_on_a_connection_that_ended_is_asked_on_a_new_one() {
    let Does::Says(first) = says(200, "", MAIN) else {
        unreachable!()
    };
    let server = Server::new([Does::Leaves(first), says(200, "", MAIN)]);
    let gh = server.gh(&unasked());
    assert_eq!(gh.main().expect("an answer"), "main");
    assert_eq!(gh.main().expect("an answer"), "main");
    assert_eq!(server.on(), [0, 1]);
}

/// Break: ask again after any end.
#[test]
fn a_new_connection_that_ends_without_an_answer_is_the_read_s_failure() {
    let server = Server::new([Does::Leaves(String::new())]);
    let error = why((server.gh(&unasked())).main());
    assert!(matches!(error, ConnectionError::Io(_)), "{error}");
    assert_eq!(server.on(), [0]);
}

/// Break: keep a connection for good, and after the machine slept a read waits out its deadline on a dead one.
#[test]
fn a_connection_that_lay_too_long_is_not_used() {
    let server = Server::new([says(200, "", MAIN), says(200, "", MAIN)]);
    let reach = Reach {
        idle: SignedDuration::ZERO,
        ..server.reach(Duration::from_secs(20))
    };
    let gh = unasked().reaching(reach);
    for _ in 0..2 {
        assert_eq!(gh.main().expect("an answer"), "main");
    }
    assert_eq!(server.on(), [0, 1]);
}

/// Break: wait for GitHub as long as it is silent.
#[test]
fn a_read_ends_at_its_deadline() {
    let Does::Says(half) = says(200, "", MAIN) else {
        unreachable!()
    };
    let half = half[..half.len() - 5].to_owned();
    for does in [Does::Waits, Does::Says(half)] {
        let server = Server::new([does, says(200, "", MAIN)]);
        let gh = unasked().reaching(server.reach(Duration::from_secs(1)));
        let began = Instant::now();
        let error = why(gh.main());
        assert!(error.to_string().contains("timed out"), "{error}");
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "{:?}",
            began.elapsed()
        );
        // Break: keep the connection, and the next read takes the rest of this answer for its own.
        assert_eq!(gh.main().expect("an answer"), "main");
        assert_eq!(server.on(), [0, 1]);
    }
}

/// Break, one for each: leave out the check that refuses it.
#[test]
fn an_answer_that_does_not_read_is_an_error_and_ends_its_connection() {
    let long = 64 * 1024 * 1024 + 1;
    let cases = [
        (
            "Content-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n".to_owned(),
            "length does not read",
        ),
        (
            "Content-Length: 2\r\nContent-Length: 4\r\n\r\n{}{}".to_owned(),
            "length does not read",
        ),
        (
            "Content-Length: +2\r\n\r\n{}".to_owned(),
            "length does not read",
        ),
        (
            "Transfer-Encoding: gzip\r\n\r\n{}".to_owned(),
            "length does not read",
        ),
        (
            "Transfer-Encoding: chunked\r\n\r\n-2\r\n{}\r\n0\r\n\r\n".to_owned(),
            "length does not read",
        ),
        (
            "Transfer-Encoding: chunked\r\n\r\nfffffffffffffffff\r\n{}\r\n0\r\n\r\n"
                .to_owned(),
            "length does not read",
        ),
        (
            "Transfer-Encoding: chunked\r\n\r\n1\r\n{}\r\n0\r\n\r\n".to_owned(),
            "length does not read",
        ),
        (format!("Content-Length: {long}\r\n\r\n"), "longer than"),
        (
            format!("Transfer-Encoding: chunked\r\n\r\n{long:x}\r\n"),
            "longer than",
        ),
        (
            format!("Long: {}\r\n\r\n", "a".repeat(64 * 1024)),
            "breaks off",
        ),
    ];
    for (rest, said) in cases {
        let server = Server::new([
            Does::Says(format!("HTTP/1.1 200 OK\r\n{rest}")),
            says(200, "", MAIN),
        ]);
        let gh = server.gh(&unasked());
        let error = why(gh.main()).to_string();
        let shown: String = rest.chars().take(80).collect();
        assert!(error.contains(said), "{shown:?}: {error}");
        assert_eq!(gh.main().expect("an answer"), "main", "{shown:?}");
        assert_eq!(server.on(), [0, 1], "{shown:?}");
    }
}

/// Break: follow any address, and another machine gets the App's token.
#[test]
fn a_redirect_is_followed_on_the_same_machine_alone() {
    let to = |port: u16, host: &str| {
        says(
            301,
            &format!("Location: https://{host}:{port}/repositories/5\r\n"),
            "",
        )
    };
    let server = Server::new([]);
    let port = server.port;
    server
        .does
        .lock()
        .expect("the answers")
        .extend([to(port, "localhost"), says(200, "", MAIN)]);
    let gh = server.gh(&unasked());
    assert_eq!(gh.main().expect("an answer"), "main");
    assert!(
        server.asked()[1]
            .text
            .starts_with("GET /repositories/5 HTTP/1.1\r\n")
    );
    for elsewhere in [
        "example.org",
        "localhost.example.org",
        "localhost@example.org",
    ] {
        let server = Server::new([to(port, elsewhere)]);
        let error = why((server.gh(&unasked())).main());
        assert!(
            matches!(error, ConnectionError::Elsewhere),
            "{elsewhere}: {error}"
        );
    }
    let server = Server::new([]);
    let round = to(server.port, "localhost");
    server
        .does
        .lock()
        .expect("the answers")
        .extend(vec![round; 4]);
    let error = why((server.gh(&unasked())).main());
    assert!(matches!(error, ConnectionError::Elsewhere), "{error}");
}

/// Two pages, the first in chunks, with a comma in an address. Breaks: stop after the first page; or part the links at
/// each comma.
#[test]
fn a_list_is_read_through_all_its_pages() {
    let file = |name: &str| {
        format!(
            r#"[{{"filename": "{name}", "status": "added", "additions": 1, "deletions": 0, "changes": 1, "sha": null}}]"#
        )
    };
    let server = Server::new([]);
    let next = |host: &str| {
        let (port, body) = (server.port, file("a"));
        let (one, two) = body.split_at(9);
        Does::Says(format!(
            "HTTP/1.1 200 OK\r\nLink: <https://{host}:{port}/a?page=1>; rel=\"prev\", <https://{host}:{port}/b?labels=x,y&page=2>; \
             rel=\"next\"\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{one}\r\n{:X};a=b\r\n{two}\r\n0\r\nLast: 1\r\n\r\n",
            one.len(),
            two.len()
        ))
    };
    let does = [
        next("localhost"),
        says(200, "", &file("b")),
        next("example.org"),
    ];
    server.does.lock().expect("the answers").extend(does);
    let gh = server.gh(&unasked());
    let files = gh.pr_files(&pull()).expect("both pages");
    assert_eq!(
        files
            .iter()
            .map(|file| file.filename.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(
        server.asked()[0].text.contains("per_page=100"),
        "{:?}",
        server.asked()
    );
    assert!(
        server.asked()[1]
            .text
            .starts_with("GET /b?labels=x,y&page=2 HTTP/1.1\r\n")
    );
    let error = gh.pr_files(&pull()).expect_err("a page elsewhere");
    assert!(
        matches!(
            error,
            GitHubError::Connection {
                source: ConnectionError::Elsewhere,
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(server.on(), [0, 0, 0]);
}

/// Break: count a list as one call, whatever pages it has; or lose what a refusal says of the limit.
#[test]
fn each_page_counts_and_a_refusal_tells_its_limit() {
    let server = Server::new([]);
    let head = |used: u64, reset: i64| {
        format!(
            "X-RateLimit-Resource: core\r\nX-RateLimit-Limit: 5000\r\nX-RateLimit-Used: {used}\r\n\
             X-RateLimit-Remaining: {}\r\nX-RateLimit-Reset: {reset}\r\n",
            5000 - used
        )
    };
    let next = format!(
        "{}Link: <https://localhost:{}/b?page=2>; rel=\"next\"\r\n",
        head(3, 1_800_000_000),
        server.port
    );
    server.does.lock().expect("the answers").extend([
        says(200, &next, "[]"),
        says(200, &head(4, 1_800_000_001), "[]"),
        says(
            403,
            &head(5000, 1_800_003_000),
            r#"{"message": "API rate limit exceeded"}"#,
        ),
    ]);
    let counts = Counts::default();
    let gh = server.gh(&unasked()).counted_in(counts.clone());
    gh.pr_files(&pull()).expect("both pages");
    gh.main().expect_err("a refusal");

    let calls: u64 = counts.take().values().map(|times| times.calls).sum();
    assert_eq!(calls, 3);
    let told = counts.told(&Payer::App("acme".to_owned()));
    let used: Vec<u64> = told[&Quota::Rest].iter().map(|limit| limit.used).collect();
    assert_eq!(used, [4, 5000], "one count's end comes a second apart");
}

/// Break, one for each status: read it on the connection otherwise than from `gh`.
#[test]
fn a_refusal_means_the_same_on_both_ways() {
    let cases = [
        (401, "Bad credentials"),
        (403, "Resource not accessible by integration"),
        (403, "API rate limit exceeded for installation ID 1."),
        (404, "Not Found"),
        (422, "Validation Failed"),
        (429, "You have exceeded a secondary rate limit."),
        (502, "Server Error"),
    ];
    for (status, message) in cases {
        // Whether an answer came from the other login; whether the refusal is GitHub's answer; whether the next read of
        // the App's waits.
        let outcome = |gh: &Gh| match gh.main() {
            Ok(_) => (true, false, false),
            Err(error) => {
                let waits = matches!(gh.main(), Err(GitHubError::Paused { .. }));
                (false, error.answered(), waits)
            }
        };
        let refused = Answer::failed(format!("gh: {message} (HTTP {status})"));
        let other = if matches!(status, 401 | 404) {
            Answer::ok(MAIN)
        } else {
            refused.clone()
        };
        let program = ScriptedGh::new(&[refused, other]);
        let by_gh = outcome(&program.gh().reading_with(Installed));
        let server = Server::new(vec![
            says(
                status,
                "",
                &format!(r#"{{"message": "{message}"}}"#)
            );
            2
        ]);
        let over = outcome(&server.gh(&ScriptedGh::new(&[Answer::ok(MAIN)])));
        assert_eq!(over, by_gh, "{status} {message}");
    }
}

/// GraphQL says it with 200. Break: read the status alone; or wait a minute whatever GitHub says; or wait for ever.
#[test]
fn a_used_up_limit_holds_as_long_as_github_says() {
    let limited = |kind: &str| {
        format!(
            r#"{{"errors": [{{"type": "{kind}", "message": "API rate limit already exceeded"}}]}}"#
        )
    };
    let reset = |seconds: i64| Timestamp::now().as_second() + seconds;
    let spent = |seconds| {
        format!(
            "X-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {}\r\n",
            reset(seconds)
        )
    };
    let cases = [
        (String::new(), 50..=60),
        (spent(600), 590..=600),
        (format!("Retry-After: 120\r\n{}", spent(600)), 110..=120),
        (spent(1_000_000), 3590..=3600),
        (
            format!(
                "X-RateLimit-Remaining: 9\r\nX-RateLimit-Reset: {}\r\n",
                reset(600)
            ),
            50..=60,
        ),
    ];
    for (headers, holds) in cases {
        for kind in ["RATE_LIMITED", "RATE_LIMIT"] {
            let gh = Server::new([says(200, &headers, &limited(kind))]).gh(&unasked());
            let held = gh.held_for();
            assert!(holds.contains(&held), "{kind}, {headers:?}: {held} s");
        }
    }
}

/// Break: tell what an answer said more than once.
#[test]
fn the_answers_tell_the_limits() {
    let rate = |kind: &str, used: u64| {
        format!(
            "X-RateLimit-Resource: {kind}\r\nX-RateLimit-Limit: 5000\r\nX-RateLimit-Used: {used}\r\n\
             X-RateLimit-Remaining: 100\r\nX-RateLimit-Reset: 1800000000\r\n"
        )
    };
    let limit = |used| Limit {
        limit: 5000,
        used,
        reset: 1_800_000_000,
    };
    let asked = r#"{"resources": {"core": {"limit": 5000, "used": 7, "remaining": 1, "reset": 1800000000},
        "graphql": {"limit": 5000, "used": 8, "remaining": 1, "reset": 1800000000}}}"#;
    let server = Server::new([
        says(200, &rate("core", 3), MAIN),
        says(200, &rate("graphql", 4), OPEN),
        says(200, "", asked),
    ]);
    let counts = Counts::default();
    let gh = server.gh(&unasked()).counted_in(counts.clone());
    gh.main().expect("an answer");
    gh.pr_states(&[pull()])
        .and_then(Answers::whole)
        .expect("an answer");
    let payer = Payer::App("acme".to_owned());
    let told = counts.told(&payer);
    assert_eq!(
        told,
        [
            (Quota::GraphQl, vec![limit(4)]),
            (Quota::Rest, vec![limit(3)])
        ]
        .into()
    );
    assert_eq!(counts.told(&payer), BTreeMap::new());
    assert_eq!(server.on().len(), 2);
    let told = gh.limits(&payer).expect("the limits").expect("the App's");
    assert_eq!((told.rest, told.graphql), (limit(7), limit(8)));
    assert!(
        server.asked()[2]
            .text
            .starts_with("GET /rate_limit HTTP/1.1\r\n")
    );
}

/// Break: trust any certificate.
#[test]
fn a_machine_nobody_vouches_for_gets_no_request() {
    let server = Server::new([]);
    let reach = Reach {
        roots: Certificate::new().vouches(),
        ..server.reach(Duration::from_secs(20))
    };
    let error = why(unasked().reaching(reach).main()).to_string();
    assert!(error.contains("certificate"), "{error}");
    let reach = Reach {
        host: "127.0.0.1".to_owned(),
        ..server.reach(Duration::from_secs(20))
    };
    let error = why(unasked().reaching(reach).main()).to_string();
    assert!(error.contains("certificate"), "{error}");
    assert!(server.asked().is_empty());
}

/// `gh` goes through the proxy, a connection would not. Break: open one all the same.
#[test]
fn an_environment_with_a_proxy_leaves_the_reads_to_gh() {
    for name in ["HTTPS_PROXY", "https_proxy"] {
        let env =
            Env([(OsString::from(name), OsString::from("http://127.0.0.1:1"))].into());
        let error = Reach::github(&env).expect_err("a proxy");
        assert!(matches!(error, ConnectionError::Proxy), "{error}");
    }
}

/// Break: write the route as it is, and an address that GitHub names ends the request's first line.
#[test]
fn a_route_stays_in_the_request_s_first_line() {
    let server = Server::new([]);
    let to = format!(
        "Location: https://localhost:{}/a HTTP/1.0 ü\r\n",
        server.port
    );
    let does = [says(301, &to, ""), says(200, "", MAIN)];
    server.does.lock().expect("the answers").extend(does);
    assert_eq!((server.gh(&unasked())).main().expect("an answer"), "main");
    let asked = server.asked();
    assert!(
        asked[1]
            .text
            .starts_with("GET /a%20HTTP/1.0%20%C3%BC HTTP/1.1\r\n"),
        "{asked:?}"
    );
}
