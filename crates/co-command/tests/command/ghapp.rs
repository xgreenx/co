//! The GitHub App's tokens, `build/tests/test_ghapp.py` case for case: scoped to one repository and kept while valid,
//! refused without a usable key, git's credential helper, and git run with the session's settings. Each test signs
//! with an RSA key that `openssl genrsa` writes into the test's own temporary folder; the App's real key is never
//! read.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::VecDeque,
    ffi::OsString,
    fmt,
    fs::{
        self,
        DirBuilder,
        File,
    },
    io::{
        self,
        BufRead,
        BufReader,
        Write,
    },
    net::TcpListener,
    num::NonZeroU16,
    os::unix::{
        fs::{
            DirBuilderExt,
            FileTypeExt,
            PermissionsExt,
            symlink,
        },
        net::UnixListener,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command as Process,
        Output,
        Stdio,
    },
    sync::{
        Arc,
        LazyLock,
        Mutex,
        mpsc,
        mpsc::SyncSender,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use base64::{
    Engine,
    engine::general_purpose::URL_SAFE_NO_PAD,
};
use co_command::{
    ghapp::{
        Age,
        Answer,
        App,
        AppConfig,
        AppError,
        AppKey,
        Asked,
        Claims,
        Curl,
        Http,
        InstallationToken,
        JwtHead,
        LEFT,
        Mint,
        Operation,
        Permissions,
        Scope,
        Scoped,
        Signals,
        TokenAsk,
        TokenCache,
        Waits,
    },
    git::GitSettings,
};
use co_core::{
    Acts,
    ActsError,
    Build,
    Command,
    CommandRunner,
    Env,
    System,
    company::{
        CHECKOUT,
        OWNER,
    },
};
use co_fixtures::{
    Program,
    clock::StoppedAt,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use nix::{
    fcntl::{
        Flock,
        FlockArg,
    },
    unistd::{
        Uid,
        getuid,
    },
};
use serde::Serialize;
use tempfile::TempDir;

const REPO: &str = "ada/company";

/// The programs the App runs, as it finds them.
const SYSTEM_PATH: &str = "/bin:/usr/bin";

/// An App installed on three accounts.
static CONFIG: LazyLock<AppConfig> = LazyLock::new(|| {
    let build = tempfile::tempdir().expect("a build folder");
    let app = "id = 7\nkey = \"/none/app.pem\"\n[installations]\nada = 11\nacme = 22\nacme-labs = 33\n";
    fs::write(build.path().join("app.toml"), app).expect("the App's settings");
    AppConfig::load(&Build::at(build.path())).expect("the App's config")
});

/// One request the App made: its method, URL and body.
type Call = (String, String, Option<TokenAsk>);

/// Answers the App's token request with a new token each time, for the repository asked, and records it. Its tokens
/// end `valid_s` after `now`, the time the App's clock tells.
struct FakeGitHub {
    calls: RefCell<Vec<Call>>,
    scoped: Option<Vec<String>>,
    /// What it grants; none for just what each request asks.
    granted: Option<Permissions>,
    valid_s: i64,
    now: Timestamp,
}

impl FakeGitHub {
    fn new() -> FakeGitHub {
        let now =
            Timestamp::from_second(Timestamp::now().as_second()).expect("now is a time");
        FakeGitHub {
            calls: RefCell::default(),
            scoped: None,
            granted: None,
            valid_s: 3600,
            now,
        }
    }

    fn scoped(self, repos: &[&str]) -> FakeGitHub {
        FakeGitHub {
            scoped: Some(repos.iter().map(|r| (*r).to_owned()).collect()),
            ..self
        }
    }

    fn granted(self, granted: Permissions) -> FakeGitHub {
        FakeGitHub {
            granted: Some(granted),
            ..self
        }
    }

    fn valid_s(self, valid_s: i64) -> FakeGitHub {
        FakeGitHub { valid_s, ..self }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }
}

impl Http for &FakeGitHub {
    fn call(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<Answer, AppError> {
        let asked: Option<TokenAsk> =
            body.map(|body| serde_json::from_str(body).expect("a token request"));
        self.calls
            .borrow_mut()
            .push((method.to_owned(), url.to_owned(), asked.clone()));
        assert!(
            headers
                .iter()
                .any(|(name, value)| *name == "Authorization"
                    && value.starts_with("Bearer ")),
            "a bearer token"
        );
        let (owner, _) = CONFIG
            .installations
            .iter()
            .find(|(_, installation)| url.contains(&format!("/{installation}/")))
            .expect("an installation of the App");
        let TokenAsk {
            repositories,
            permissions,
        } = asked.expect("a token request");
        let names = repositories.unwrap_or_default();
        let scoped = self.scoped.clone().unwrap_or_else(|| {
            names.iter().map(|name| format!("{owner}/{name}")).collect()
        });
        let ends = Timestamp::from_second(self.now.as_second() + self.valid_s)
            .expect("an end in range");
        let granted = InstallationToken {
            token: token(self.calls.borrow().len()),
            repositories: scoped
                .into_iter()
                .map(|full_name| Scoped { full_name })
                .collect(),
            permissions: self
                .granted
                .clone()
                .unwrap_or_else(|| permissions.granted()),
            expires_at: Some(ends),
        };
        let body = serde_json::to_string(&granted).expect("an answer");
        Ok(Answer { body, next: None })
    }
}

/// What a run warned, as the tracing subscriber writes it.
#[derive(Clone, Default)]
struct Warned(Arc<Mutex<Vec<u8>>>);

impl Warned {
    /// `run` under a subscriber that writes here, and what it warned.
    fn during<T>(run: impl FnOnce() -> T) -> (T, String) {
        let warned = Warned::default();
        let writer = warned.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .without_time()
            .finish();
        let out = tracing::subscriber::with_default(subscriber, run);
        let text =
            String::from_utf8_lossy(&warned.0.lock().expect("the log")).into_owned();
        (out, text)
    }
}

impl Write for Warned {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log").extend_from_slice(text);
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The nth token a FakeGitHub mints.
fn token(n: usize) -> String {
    format!("ghs_{n:036}")
}

/// A throwaway RSA key at mode 600, as the App's would be, in a folder of its own beside the App's token cache.
struct Key {
    dir: TempDir,
    key: PathBuf,
    config: AppConfig,
}

impl Key {
    fn new() -> Key {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let key = dir.path().join("app.pem");
        let made = Process::new("openssl")
            .env("PATH", SYSTEM_PATH)
            .args(["genrsa", "-out"])
            .arg(&key)
            .arg("2048")
            .output()
            .expect("openssl runs");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600))
            .expect("the key's mode is set");
        let config = AppConfig {
            key: key.clone(),
            ..CONFIG.clone()
        };
        Key { dir, key, config }
    }

    /// The App with this key, asking `github` at the time it tells.
    fn app<'g>(&self, github: &'g FakeGitHub) -> App<&'g FakeGitHub, StoppedAt> {
        App::with(self.config.clone(), github, StoppedAt(github.now))
    }

    /// A token for `repo` from another process's App: what it keeps is in the cache.
    fn minted(&self, github: &FakeGitHub, repo: &str) -> Result<String, AppError> {
        self.app(github).token(repo, Scope::Everything)
    }

    fn socket(&self) -> PathBuf {
        self.dir.path().join("tokens").join("socket")
    }

    fn end_cache(&self) {
        let argv = [
            "git",
            "credential-cache",
            &format!("--socket={}", self.socket().display()),
            "exit",
        ];
        let system = Env([(OsString::from("PATH"), OsString::from(SYSTEM_PATH))].into());
        let command =
            Command::new(argv.map(str::to_owned), Duration::from_secs(10)).env(system);
        // A cache that never started has nothing to end.
        let _ended = System::default().run(&command);
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        self.end_cache();
    }
}

/// What a test reads of a folder.
trait Tree {
    /// The file names under it, at any depth, sorted.
    fn names(&self) -> Vec<String>;
}

impl Tree for Path {
    fn names(&self) -> Vec<String> {
        let mut found = Vec::new();
        for entry in fs::read_dir(self).expect("the folder reads") {
            let entry = entry.expect("an entry");
            found.push(entry.file_name().to_string_lossy().into_owned());
            if entry.file_type().expect("its type").is_dir() {
                found.extend(entry.path().names());
            }
        }
        found.sort();
        found
    }
}

/// A result the App refused.
trait Refused {
    /// The error it holds.
    fn refusal(self) -> String;
}

impl<T: fmt::Debug> Refused for Result<T, AppError> {
    fn refusal(self) -> String {
        self.expect_err("a refusal").to_string()
    }
}

/// TestToken.test_a_token_is_requested_for_the_one_repository_and_refused_when_scoped_wider
#[test]
fn a_token_is_requested_for_the_one_repository_and_refused_when_scoped_wider() {
    let key = Key::new();
    let github = FakeGitHub::new();
    assert_eq!(key.minted(&github, REPO).expect("a token"), token(1));
    assert_eq!(
        github.calls(),
        vec![(
            "POST".to_owned(),
            "https://api.github.com/app/installations/11/access_tokens".to_owned(),
            Some(TokenAsk {
                repositories: Some(vec!["company".to_owned()]),
                permissions: Permissions::of(&[
                    ("contents", "write"),
                    ("issues", "write"),
                    ("pull_requests", "write")
                ]),
            }),
        )]
    );
    let github = FakeGitHub::new();
    key.minted(&github, "acme-labs/printer").expect("a token");
    assert_eq!(
        github.calls()[0].1,
        "https://api.github.com/app/installations/33/access_tokens"
    );
    for scope in [&[][..], &[REPO, "ada/personality"][..]] {
        let github = FakeGitHub::new().scoped(scope);
        assert!(
            key.minted(&github, "ada/other")
                .refusal()
                .ends_with("refusing it"),
            "{scope:?}"
        );
    }
}

/// TestToken.test_a_token_asks_for_code_pull_requests_and_issues_and_is_refused_with_any_other_permissions
#[test]
fn a_token_asks_for_code_pull_requests_and_issues_and_is_refused_with_any_other_permissions()
 {
    let key = Key::new();
    let granted = Scope::Everything.asks().granted();
    let mut wider = granted.clone();
    wider.0.insert("actions".to_owned(), "read".to_owned());
    let mut narrower = granted.clone();
    narrower.0.shift_remove("issues");
    let mut read = granted.clone();
    read.0.insert("contents".to_owned(), "read".to_owned());
    for granted in [wider, narrower, read, Permissions::default()] {
        let github = FakeGitHub::new().granted(granted.clone());
        let refused = key.minted(&github, REPO).refusal();
        assert!(
            refused.starts_with("GitHub granted ") && refused.ends_with("; refusing it"),
            "{granted:?}: {refused}"
        );
    }
    let reversed = Permissions(granted.0.into_iter().rev().collect());
    let github = FakeGitHub::new().granted(reversed);
    assert_eq!(
        key.minted(&github, REPO).expect("a grant in any order"),
        token(1)
    );
}

/// A reading token: every repository of the account, and no right to write. Break: ask with the rights of a write, or
/// take any grant.
#[test]
fn a_reading_token_asks_for_no_write_and_is_refused_with_one() {
    let key = Key::new();
    let github = FakeGitHub::new().granted(Permissions::reading());
    assert_eq!(
        key.app(&github)
            .reading("Acme-Labs", Age::Kept)
            .expect("a token"),
        token(1)
    );
    assert!(
        Permissions::reading()
            .0
            .values()
            .all(|access| access == "read")
    );
    assert_eq!(
        github.calls(),
        vec![(
            "POST".to_owned(),
            "https://api.github.com/app/installations/33/access_tokens".to_owned(),
            Some(TokenAsk {
                repositories: None,
                permissions: Permissions::reading(),
            }),
        )]
    );
    let mut writes = Permissions::reading();
    writes.0.insert("contents".to_owned(), "write".to_owned());
    let mut narrower = Permissions::reading();
    narrower.0.shift_remove("checks");
    for granted in [writes, narrower, Scope::Everything.asks().granted()] {
        let github = FakeGitHub::new().granted(granted.clone());
        let refused = key.app(&github).reading("ada", Age::Kept).refusal();
        assert!(refused.ends_with("; refusing it"), "{granted:?}: {refused}");
    }
    let github = FakeGitHub::new();
    let refused = key.app(&github).reading("elsewhere", Age::Kept).refusal();
    assert!(refused.ends_with("not elsewhere"), "{refused}");
    assert_eq!(github.calls(), []);
}

/// Each token may do what its call needs and no more, and one that may do less never answers a call that needs more.
/// Break: keep all of a repository's under its name, and a push goes out with a token that may not write code.
#[test]
fn a_token_may_do_what_its_call_needs_alone() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let app = key.app(&github);
    let minted = |scope: Scope| app.token(REPO, scope).expect("a token");
    assert_eq!(Scope::ALL.map(minted), [token(1), token(2), token(3)]);
    assert_eq!(
        Scope::ALL.map(minted),
        [token(1), token(2), token(3)],
        "each is kept"
    );
    let asked = github
        .calls()
        .into_iter()
        .map(|(_, _, ask)| ask.expect("an ask").permissions);
    assert_eq!(
        asked.collect::<Vec<_>>(),
        [
            Permissions::of(&[("contents", "write")]),
            Permissions::of(&[
                ("contents", "read"),
                ("issues", "write"),
                ("pull_requests", "write")
            ]),
            Permissions::of(&[
                ("contents", "write"),
                ("issues", "write"),
                ("pull_requests", "write")
            ]),
        ]
    );
    let request = "protocol=https\nhost=github.com\npath=ada/company\n";
    let login = app.credential(&pushes(""), request).expect("a login");
    assert!(login.contains(&token(1)), "git's is the one that pushes");
    app.forget(REPO, &token(1)).expect("it is forgotten");
    assert_eq!(Scope::ALL.map(minted), [token(4), token(2), token(3)]);
}

/// The reading token and the writing one stand apart in the cache. Break: keep the reading one under a repository's
/// name, and a push goes out with a token that may not write.
#[test]
fn a_kept_reading_token_answers_no_write() {
    let key = Key::new();
    let reads = FakeGitHub::new().granted(Permissions::reading());
    for _ in 0..2 {
        assert_eq!(
            key.app(&reads).reading("ada", Age::Kept).expect("a token"),
            token(1)
        );
    }
    assert_eq!(reads.calls().len(), 1);
    // The kept one may have ten minutes left. Break: answer it here too.
    key.app(&reads).reading("ada", Age::New).expect("a token");
    assert_eq!(reads.calls().len(), 2);
    let writes = FakeGitHub::new();
    assert_eq!(key.minted(&writes, REPO).expect("a token"), token(1));
    assert_eq!(writes.calls().len(), 1);
    let refused = key
        .app(&reads)
        .credential(&pushes(""), "protocol=https\nhost=github.com\npath=ada\n");
    assert!(refused.refusal().starts_with("git named no repository"));
}

/// TestToken.test_a_key_that_is_missing_a_link_another_users_or_not_mode_600_is_refused_before_any_request
#[test]
fn a_key_that_is_missing_a_link_another_users_or_not_mode_600_is_refused_before_any_request()
 {
    let key = Key::new();
    let github = FakeGitHub::new();
    let with_key = |path: PathBuf| {
        App::with(
            AppConfig {
                key: path,
                ..key.config.clone()
            },
            &github,
            StoppedAt(github.now),
        )
    };
    let missing = with_key(key.dir.path().join("missing.pem"))
        .token(REPO, Scope::Everything)
        .refusal();
    assert!(
        missing.starts_with("no App key at ")
            && missing.contains(&format!(
                ": {OWNER} downloads a private key on the App's page and puts it there"
            )),
        "{missing}"
    );
    let link = key.dir.path().join("link.pem");
    symlink(&key.key, &link).expect("a link");
    assert!(
        with_key(link)
            .token(REPO, Scope::Everything)
            .refusal()
            .contains("is not a regular file")
    );
    for mode in [0o644, 0o400, 0o640] {
        fs::set_permissions(&key.key, fs::Permissions::from_mode(mode))
            .expect("the key's mode is set");
        let refused = key.minted(&github, REPO).refusal();
        assert!(
            refused.ends_with(&format!("has mode {mode:o}; chmod 600 it")),
            "{refused}"
        );
    }
    fs::set_permissions(&key.key, fs::Permissions::from_mode(0o600))
        .expect("the key's mode is set");
    let another = Uid::from_raw(getuid().as_raw() + 1);
    assert!(
        AppKey(&key.key)
            .usable(another)
            .refusal()
            .contains("belongs to another user")
    );
    assert_eq!(github.calls(), vec![]);
}

/// Break: a field of the build's `app.toml` renamed.
#[test]
fn this_checkout_s_app_toml_loads() {
    let config =
        AppConfig::load(&Build::compiled()).expect("this checkout's app.toml loads");
    assert!(!config.installations.is_empty());
}

/// Break: drop a misspelt key in silence, so that a line of the file does nothing.
#[test]
fn a_key_of_the_app_s_settings_that_nobody_knows_is_named() {
    let build = tempfile::tempdir().expect("a build folder");
    let app = "id = 7\nkey = \"/none/app.pem\"\nprot = 1\n[installations]\nada = 11\n";
    fs::write(build.path().join("app.toml"), app).expect("the App's settings");
    let refused = AppConfig::load(&Build::at(build.path())).expect_err("a typo");
    let why = refused.to_string();
    assert!(why.contains("unknown field `prot`"), "{why}");
}

/// Breaks: take the port of today for the one the file says; ask an `app.toml` of a company without an App; or let the system
/// choose the port, which no tunnel would find.
#[test]
fn the_webhook_s_port_is_the_one_of_the_settings() {
    let build = tempfile::tempdir().expect("a build folder");
    let port = || AppConfig::port(&Build::at(build.path()));
    assert_eq!(port().expect("no file").get(), 18795);
    let app = "id = 7\nkey = \"/none/app.pem\"\n";
    for (line, says) in [
        ("", Some(18795)),
        ("port = 18801\n", Some(18801)),
        ("port = 0\n", None),
    ] {
        let text = format!("{app}{line}[installations]\n");
        fs::write(build.path().join("app.toml"), text).expect("the App's settings");
        assert_eq!(port().ok().map(NonZeroU16::get), says, "{line}");
    }
}

/// TestToken.test_a_repository_is_owner_slash_name_of_an_account_the_app_is_installed_on
#[test]
fn a_repository_is_owner_slash_name_of_an_account_the_app_is_installed_on() {
    let key = Key::new();
    let github = FakeGitHub::new();
    assert!(
        key.minted(&github, "company")
            .refusal()
            .starts_with("a repository is `owner/name`")
    );
    assert!(
        key.minted(&github, "someone/else")
            .refusal()
            .starts_with("the App is installed on ada, acme, acme-labs, not someone")
    );
    assert_eq!(github.calls(), vec![]);
}

/// TestToken.test_no_token_reaches_any_output_but_the_one_it_was_asked_for: `gh-app`'s exit and its error line are
/// co-cli's; here the error it prints.
#[test]
fn no_token_reaches_any_output_but_the_one_it_was_asked_for() {
    let key = Key::new();
    let github = FakeGitHub::new().scoped(&[REPO, "ada/personality"]);
    let app = key.app(&github);
    let mut out = Vec::new();
    let mut answered =
        |call: Operation, input: &str| call.answer(&app, &pushes(""), input, &mut out);
    let refused = answered(
        Operation::Get,
        "protocol=https\nhost=github.com\npath=ada/company\n",
    )
    .refusal();
    let stored = format!("password={}\n", token(1));
    answered(Operation::Store, &stored).expect("store answers");
    answered(Operation::Erase, &stored).expect("erase answers");
    assert!(!format!("{}{refused}", String::from_utf8_lossy(&out)).contains("ghs_"));
    assert!(refused.contains("refusing it"));
}

/// TestToken.test_the_jwt_is_signed_by_the_key_for_the_app_and_lives_nine_minutes
#[test]
fn the_jwt_is_signed_by_the_key_for_the_app_and_lives_nine_minutes() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let app = App::with(
        key.config.clone(),
        &github,
        StoppedAt(Timestamp::from_second(1_000_000).expect("a time")),
    );
    let jwt = app
        .jwt(app.key().expect("a usable key"))
        .expect("a signed JWT");
    let [head, claims, signature] = jwt.split('.').collect::<Vec<_>>()[..] else {
        panic!("three parts: {jwt}");
    };
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).expect("URL-safe base64");
    assert_eq!(
        decode(head),
        br#"{"alg":"RS256","typ":"JWT"}"#,
        "Python's compact JSON"
    );
    assert_eq!(
        serde_json::from_slice::<JwtHead>(&decode(head)).expect("the head"),
        JwtHead {
            alg: "RS256".to_owned(),
            typ: "JWT".to_owned()
        }
    );
    assert_eq!(
        serde_json::from_slice::<Claims>(&decode(claims)).expect("the claims"),
        Claims {
            iat: 999_940,
            exp: 1_000_540,
            iss: "7".to_owned()
        }
    );
    let public = key.dir.path().join("public.pem");
    let exported = Process::new("openssl")
        .env("PATH", SYSTEM_PATH)
        .args(["rsa", "-in"])
        .arg(&key.key)
        .arg("-pubout")
        .arg("-out")
        .arg(&public)
        .output()
        .expect("openssl runs");
    assert!(exported.status.success());
    let signed = key.dir.path().join("signature");
    fs::write(&signed, decode(signature)).expect("the signature is written");
    let mut verify = Process::new("openssl")
        .env("PATH", SYSTEM_PATH)
        .args(["dgst", "-sha256", "-verify"])
        .arg(&public)
        .arg("-signature")
        .arg(&signed)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("openssl runs");
    verify
        .stdin
        .take()
        .expect("its input")
        .write_all(format!("{head}.{claims}").as_bytes())
        .expect("the signed text is written");
    let verified = verify.wait_with_output().expect("openssl ends");
    assert!(
        verified.status.success(),
        "{}",
        String::from_utf8_lossy(&verified.stdout)
    );
}

/// TestKept.test_a_token_is_minted_once_while_it_is_valid
#[test]
fn a_token_is_minted_once_while_it_is_valid() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let minted: Vec<String> = (0..3)
        .map(|_| key.minted(&github, REPO).expect("a token"))
        .collect();
    assert_eq!(minted, vec![token(1); 3]);
    assert_eq!(
        key.minted(&github, "Ada/Company").expect("a token"),
        token(1)
    );
    assert_eq!(github.calls().len(), 1);
}

/// TestKept.test_a_kept_token_answers_for_its_own_repository_alone
#[test]
fn a_kept_token_answers_for_its_own_repository_alone() {
    let key = Key::new();
    let github = FakeGitHub::new();
    assert_eq!(key.minted(&github, REPO).expect("a token"), token(1));
    for repo in ["ada/company-work", "ada/comp", "acme-labs/company"] {
        assert_eq!(
            key.minted(&github, repo).expect("a token"),
            token(github.calls().len()),
            "{repo}"
        );
        let asked = github
            .calls()
            .last()
            .and_then(|call| call.2.clone())
            .expect("a body");
        let name = repo.split('/').nth(1).expect("a name");
        assert_eq!(asked.repositories, Some(vec![name.to_owned()]), "{repo}");
    }
    assert_eq!(github.calls().len(), 4);
}

/// TestKept.test_a_token_is_kept_until_ten_minutes_before_it_ends: Python reads the `--timeout` git is given; here
/// the time the token is kept for, which `put` passes git. GitHub and the App share one clock, so a token that ends
/// [`LEFT`] + 2 s from now is kept two seconds, and one that ends [`LEFT`] from now is not kept.
#[test]
fn a_token_is_kept_until_ten_minutes_before_it_ends() {
    assert_eq!(LEFT.as_secs(), 600);
    let github = FakeGitHub::new().valid_s(LEFT.as_secs() + 2);
    let ends = |valid_s: i64| InstallationToken {
        token: token(1),
        repositories: Vec::new(),
        permissions: Scope::Everything.asks().granted(),
        expires_at: Some(
            Timestamp::from_second(github.now.as_second() + valid_s)
                .expect("an end in range"),
        ),
    };
    let kept_for = |valid_s: i64| ends(valid_s).kept_for(github.now).expect("an end");
    assert_eq!(kept_for(LEFT.as_secs() + 2), Duration::from_secs(2));
    assert_eq!(kept_for(LEFT.as_secs()), Duration::ZERO);
    assert_eq!(
        kept_for(LEFT.as_secs() - 60),
        Duration::ZERO,
        "ended inside the ten minutes"
    );
    let no_end = InstallationToken {
        expires_at: None,
        ..ends(0)
    };
    assert!(
        no_end
            .kept_for(github.now)
            .refusal()
            .contains("no expires_at")
    );
    let key = Key::new();
    let minted: Vec<String> = (0..2)
        .map(|_| key.minted(&github, REPO).expect("a token"))
        .collect();
    assert_eq!(minted, vec![token(1); 2]);
    let github = FakeGitHub::new().valid_s(LEFT.as_secs());
    let minted: Vec<String> = (0..2)
        .map(|_| key.minted(&github, "ada/other").expect("a token"))
        .collect();
    assert_eq!(minted, vec![token(1), token(2)]);
}

/// TestKept.test_a_token_the_cache_no_longer_holds_is_minted_again
#[test]
fn a_token_the_cache_no_longer_holds_is_minted_again() {
    let key = Key::new();
    let github = FakeGitHub::new();
    key.minted(&github, REPO).expect("a token");
    key.end_cache();
    let minted: Vec<String> = (0..2)
        .map(|_| key.minted(&github, REPO).expect("a token"))
        .collect();
    assert_eq!(minted, vec![token(2); 2]);
}

thread_local! {
    /// The programs this test started that have ended.
    static ENDED: Cell<u32> = const { Cell::new(0) };
}

/// Break: start git for each question to the cache, of which a daemon asks several a second.
#[test]
fn a_kept_token_is_read_and_dropped_without_a_program() {
    System::tell_ended(|_| ENDED.set(ENDED.get() + 1));
    let key = Key::new();
    let github = FakeGitHub::new();
    let minted = key.minted(&github, REPO).expect("a token");
    let programs = ENDED.get();
    assert!(
        programs > 0,
        "the mint starts openssl, and git to keep the token"
    );
    let app = key.app(&github);
    assert_eq!(app.cache.get(REPO), Some(minted.clone()));
    app.cache.forget(REPO, &minted);
    assert_eq!(app.cache.get(REPO), None);
    assert_eq!(ENDED.get(), programs);
}

/// The stand-in answers a question for a token and closes on one that drops it, each once its empty line came. Break: end a
/// question by the connection's end alone, which macOS does not always tell a reader of, and the kept token is minted anew.
#[test]
fn a_question_to_the_cache_ends_with_an_empty_line() {
    let folder = tempfile::tempdir().expect("a folder");
    let socket = folder.path().join("socket");
    let listener = UnixListener::bind(&socket).expect("a socket");
    let (ends, ended) = mpsc::channel();
    // Nobody waits for it, so a question that never comes holds up no failure.
    thread::spawn(move || {
        for action in ["get", "get", "erase"] {
            let (mut asked, _) = listener.accept().expect("a question");
            let mut lines = BufReader::new(&asked).lines().map_while(Result::ok);
            assert_eq!(lines.next(), Some(format!("action={action}")));
            let by_itself = lines.any(|line| line.is_empty());
            if by_itself && action == "get" {
                asked.write_all(b"password=kept\n").expect("an answer");
            }
            ends.send(by_itself).expect("the test");
        }
    });
    let cache = TokenCache::at(socket);
    assert_eq!(cache.get(REPO).as_deref(), Some("kept"));
    cache.forget(REPO, "kept");
    assert_eq!(ended.try_iter().collect::<Vec<_>>(), [true; 3]);
}

/// TestKept.test_a_token_github_refused_is_kept_no_longer_and_a_newer_one_stays
#[test]
fn a_token_github_refused_is_kept_no_longer_and_a_newer_one_stays() {
    let key = Key::new();
    let github = FakeGitHub::new();
    key.minted(&github, REPO).expect("a token");
    let erase = |host: &str, password: &str| {
        let app = key.app(&github);
        let request = format!(
            "protocol=https\nhost={host}\npath=ada/company.git\nusername=x-access-token\npassword={password}\n"
        );
        Operation::Erase
            .answer(&app, &pushes(""), &request, &mut Vec::new())
            .expect("erase answers");
    };
    for (host, password) in [("gitlab.com", token(1)), ("github.com", token(9))] {
        erase(host, &password);
        assert_eq!(
            key.minted(&github, REPO).expect("a token"),
            token(1),
            "{host}"
        );
    }
    erase("github.com", &token(1));
    assert_eq!(key.minted(&github, REPO).expect("a token"), token(2));
}

/// TestKept.test_a_token_github_scoped_or_granted_wider_is_not_kept
#[test]
fn a_token_github_scoped_or_granted_wider_is_not_kept() {
    let key = Key::new();
    let mut wider = Scope::Everything.asks().granted();
    wider.0.insert("actions".to_owned(), "read".to_owned());
    for github in [
        FakeGitHub::new().scoped(&[REPO, "ada/other"]),
        FakeGitHub::new().granted(wider),
    ] {
        assert!(key.minted(&github, REPO).refusal().ends_with("refusing it"));
        assert_eq!(key.app(&github).cache.get(REPO), None);
    }
}

/// TestKept.test_a_kept_token_is_refused_once_the_key_is_gone_or_no_longer_private
#[test]
fn a_kept_token_is_refused_once_the_key_is_gone_or_no_longer_private() {
    let key = Key::new();
    let github = FakeGitHub::new();
    key.minted(&github, REPO).expect("a token");
    fs::set_permissions(&key.key, fs::Permissions::from_mode(0o644))
        .expect("the key's mode is set");
    assert!(
        key.minted(&github, REPO)
            .refusal()
            .ends_with("has mode 644; chmod 600 it")
    );
    fs::remove_file(&key.key).expect("the key is removed");
    assert!(
        key.minted(&github, REPO)
            .refusal()
            .starts_with("no App key at")
    );
}

/// TestKept.test_a_kept_token_is_in_no_file_and_its_socket_answers_this_user_alone
#[test]
fn a_kept_token_is_in_no_file_and_its_socket_answers_this_user_alone() {
    let key = Key::new();
    key.minted(&FakeGitHub::new(), REPO).expect("a token");
    assert_eq!(key.dir.path().names(), ["app.pem", "socket", "tokens"]);
    let socket = fs::symlink_metadata(key.socket()).expect("the socket");
    assert!(socket.file_type().is_socket());
    let folder = fs::metadata(key.dir.path().join("tokens")).expect("its folder");
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
}

/// TestKept.test_only_the_systems_programs_get_a_token_whatever_the_environment_names: the test binary runs
/// `systems_programs_mint_under_a_named_environment` again as its own process, under an environment that names
/// other programs first.
#[test]
fn only_the_systems_programs_get_a_token_whatever_the_environment_names() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let (taken, programs) = (dir.path().join("taken"), dir.path().join("programs"));
    fs::create_dir(&programs).expect("the programs' folder");
    for name in ["git", "git-credential-cache", "curl", "openssl"] {
        let program = programs.join(name);
        program
            .script(&format!("#!/bin/sh\ncat > \"{}\"\n", taken.display()))
            .expect("a program");
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(programs.clone()).chain(std::env::split_paths(&path)),
    )
    .expect("a PATH");
    let run = Process::new(std::env::current_exe().expect("this test binary"))
        .args([
            "--exact",
            "ghapp::systems_programs_mint_under_a_named_environment",
            "--ignored",
        ])
        .env("GIT_EXEC_PATH", &programs)
        .env("GIT_TRACE2_EVENT", &taken)
        .env("PATH", path)
        .output()
        .expect("the test binary runs");
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
    assert!(!taken.exists());
}

/// The mints and the curl call of `only_the_systems_programs_get_a_token_whatever_the_environment_names`, under the
/// environment it names.
#[test]
#[ignore = "only_the_systems_programs_get_a_token_whatever_the_environment_names runs it under its environment"]
fn systems_programs_mint_under_a_named_environment() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let minted: Vec<String> = (0..2)
        .map(|_| key.minted(&github, REPO).expect("a token"))
        .collect();
    assert_eq!(minted, vec![token(1); 2]);
    let refused = Curl::new()
        .call("GET", "none://github.com", &[], None)
        .refusal();
    assert!(refused.contains("curl: "), "{refused}");
}

/// TestKept.test_one_command_at_a_time_keeps_a_token_and_no_other_waits
#[test]
fn one_command_at_a_time_keeps_a_token_and_no_other_waits() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let ((), warned) = Warned::during(|| {
        let folder = File::open(key.dir.path()).expect("the key's folder");
        let locked = Flock::lock(folder, FlockArg::LockShared)
            .map_err(|(_, e)| e)
            .expect("a shared lock");
        assert_eq!(key.minted(&github, REPO).expect("a token"), token(1));
        assert!(!key.socket().exists());
        drop(locked);
        let minted: Vec<String> = (0..2)
            .map(|_| key.minted(&github, REPO).expect("a token"))
            .collect();
        assert_eq!(minted, vec![token(2); 2]);
    });
    assert_eq!(warned, "");
}

/// TestKept.test_a_cache_git_refuses_to_start_costs_a_mint_and_says_so_without_the_token
#[test]
fn a_cache_git_refuses_to_start_costs_a_mint_and_says_so_without_the_token() {
    let key = Key::new();
    let tokens = key
        .socket()
        .parent()
        .map(Path::to_path_buf)
        .expect("the socket's folder");
    DirBuilder::new()
        .mode(0o755)
        .create(tokens)
        .expect("an open folder");
    let github = FakeGitHub::new();
    let (minted, warned) = Warned::during(|| {
        (0..2)
            .map(|_| key.minted(&github, REPO).expect("a token"))
            .collect::<Vec<String>>()
    });
    assert_eq!(minted, vec![token(1), token(2)]);
    assert!(warned.contains("gh-app: the token is not kept"), "{warned}");
    assert!(
        warned.contains("permissions on your socket directory are too loose"),
        "{warned}"
    );
    assert!(!warned.contains("ghs_"), "{warned}");
}

/// TestKept.test_a_cache_that_never_answers_costs_a_mint_and_says_so_without_the_token
#[test]
fn a_cache_that_never_answers_costs_a_mint_and_says_so_without_the_token() {
    let key = Key::new();
    let tokens = key
        .socket()
        .parent()
        .map(Path::to_path_buf)
        .expect("the socket's folder");
    DirBuilder::new()
        .mode(0o700)
        .create(tokens)
        .expect("a private folder");
    let silent = UnixListener::bind(key.socket()).expect("a socket that never answers");
    let github = FakeGitHub::new();
    let (minted, warned) = Warned::during(|| {
        (0..2)
            .map(|_| {
                let mut app = key.app(&github);
                app.cache.deadline = Duration::from_millis(200);
                app.token(REPO, Scope::Everything).expect("a token")
            })
            .collect::<Vec<String>>()
    });
    assert_eq!(minted, vec![token(1), token(2)]);
    assert!(
        warned.contains("gh-app: the token cache does not answer"),
        "{warned}"
    );
    assert!(!warned.contains("ghs_"), "{warned}");
    drop(silent);
}

/// TestCredential.test_git_gets_the_bot_token_for_the_repository_it_names
#[test]
fn git_gets_the_bot_token_for_the_repository_it_names() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let request = "protocol=https\nhost=github.com\npath=ada/company.git\n";
    assert_eq!(
        key.app(&github)
            .credential(&pushes(""), request)
            .expect("an answer"),
        format!("username=x-access-token\npassword={}\n", token(1))
    );
}

/// The tables of a company with an App whose `acts.toml` holds `text`.
fn pushes(text: &str) -> Result<Acts, ActsError> {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("acts.toml"), text).expect("the table");
    Acts::read(folder.path(), true)
}

/// Break: answer with the App's token whatever the table says.
#[test]
fn git_gets_nothing_where_the_owner_pushes() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let app = key.app(&github);
    let acts = pushes("[act]\npush = { '*' = 'owner', 'ada/company' = 'app' }\n");
    let asked = |path: &str| {
        let request = format!("protocol=https\nhost=github.com\npath={path}\n");
        app.credential(&acts, &request).expect("an answer")
    };
    assert_eq!(asked("ada/site.git"), "");
    assert_eq!(github.calls().len(), 0, "a token was minted for nobody");
    assert!(asked("Ada/Company.git").contains(&token(1)));
}

/// Break: take the App for a table that does not read.
#[test]
fn git_is_refused_where_the_table_does_not_read() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let app = key.app(&github);
    let acts = pushes("[act]\npsuh = 'owner'\n");
    let refused = app
        .credential(
            &acts,
            "protocol=https\nhost=github.com\npath=ada/company.git\n",
        )
        .refusal();
    for part in ["acts.toml", "psuh", "co update"] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
    assert_eq!(github.calls().len(), 0);
    let elsewhere =
        app.credential(&acts, "protocol=https\nhost=gitlab.com\npath=a/b.git\n");
    assert_eq!(elsewhere.expect("another host"), "");
}

/// TestCredential.test_another_host_gets_nothing_and_a_missing_path_is_refused
#[test]
fn another_host_gets_nothing_and_a_missing_path_is_refused() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let app = key.app(&github);
    for request in [
        "protocol=https\nhost=gitlab.com\npath=a/b.git\n",
        "protocol=http\nhost=github.com\npath=a/b.git\n",
        "protocol=https\nhost=github.com.evil.example\npath=ada/company.git\n",
    ] {
        assert_eq!(
            app.credential(&pushes(""), request).expect("an answer"),
            "",
            "{request}"
        );
    }
    assert!(
        app.credential(&pushes(""), "protocol=https\nhost=github.com\n")
            .refusal()
            .contains("git config credential.https://github.com.useHttpPath true")
    );
}

/// TestCredential.test_the_cli_answers_get_and_ignores_store
#[test]
fn the_cli_answers_get_and_ignores_store() {
    let key = Key::new();
    let github = FakeGitHub::new();
    let app = key.app(&github);
    let mut out = Vec::new();
    let request = "protocol=https\nhost=github.com\npath=ada/company\n";
    Operation::Get
        .answer(&app, &pushes(""), request, &mut out)
        .expect("get answers");
    assert!(String::from_utf8_lossy(&out).contains(&format!("password={}", token(1))));
    let mut out = Vec::new();
    Operation::Store
        .answer(&app, &pushes(""), "password=x\n", &mut out)
        .expect("store answers");
    assert_eq!(out, b"");
    for (name, operation) in [
        ("get", Operation::Get),
        ("store", Operation::Store),
        ("erase", Operation::Erase),
    ] {
        assert_eq!(name.parse(), Ok(operation), "{name}");
    }
    let added = "capability".parse::<Operation>().expect("any name");
    assert_eq!(added, Operation::Other("capability".to_owned()));
    let mut out = Vec::new();
    added
        .answer(&app, &pushes(""), request, &mut out)
        .expect("an operation git adds is ignored, as gitcredentials(7) asks");
    assert_eq!(out, b"");
}

/// git run with co's git settings, which `.claude/settings.json` gives every session, in a home whose own config is
/// The owner's identity and credentials.
struct SessionGit {
    home: TempDir,
    env: Vec<(String, String)>,
}

impl SessionGit {
    fn new() -> SessionGit {
        let home = tempfile::tempdir().expect("a temporary home");
        fs::write(
            home.path().join(".gitconfig"),
            "[user]\n\tname = Ada\n\temail = ada@example.com\n[credential]\n\thelper = \"!f() { echo \
             username=ada; echo password=ada-own; }; f\"\n",
        )
        .expect("the owner's config");
        let helper = home.path().join(&*CHECKOUT).join("bin/gh-app");
        fs::create_dir_all(helper.parent().expect("its folder")).expect("its folder");
        helper
            .script(
                "#!/bin/sh\necho \"$@\" > \"$HOME/args\"; cat > \"$HOME/request\"\necho username=x-access-token; echo \
             password=app-token\n",
            )
            .expect("the helper");
        let real = Env::current()
            .real()
            .0
            .remove(&OsString::from("PATH"))
            .unwrap_or_default();
        let mut env = vec![
            ("PATH".to_owned(), real.to_string_lossy().into_owned()),
            ("HOME".to_owned(), home.path().display().to_string()),
            ("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()),
        ];
        env.extend(GitSettings::SESSION.env());
        SessionGit { home, env }
    }

    fn git(&self, args: &[&str], input: &str) -> Output {
        let mut child = Process::new("git")
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .current_dir(self.home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("git runs");
        child
            .stdin
            .take()
            .expect("its input")
            .write_all(input.as_bytes())
            .expect("the input is written");
        child.wait_with_output().expect("git ends")
    }
}

/// TestSessionGit.test_github_credentials_come_from_the_app_helper_for_the_named_repository_never_from_the_owner_s
#[test]
fn github_credentials_come_from_the_app_helper_for_the_named_repository_never_from_the_owner_s()
 {
    let session = SessionGit::new();
    let request = "protocol=https\nhost=github.com\npath=ada/company.git\n\n";
    let done = session.git(&["credential", "fill"], request);
    let stdout = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert!(
        stdout.contains("password=app-token") && !stdout.contains("ada-own"),
        "{stdout}"
    );
    let home = session.home.path();
    assert_eq!(
        fs::read_to_string(home.join("args")).expect("its args"),
        "git-credential get\n"
    );
    assert!(
        fs::read_to_string(home.join("request"))
            .expect("its request")
            .contains("path=ada/company.git")
    );
}

/// TestSessionGit.test_commits_are_authored_and_committed_by_the_owner_from_git_config
#[test]
fn commits_are_authored_and_committed_by_the_owner_from_git_config() {
    let session = SessionGit::new();
    for ident in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
        let done = session.git(&["var", ident], "");
        let stdout = String::from_utf8_lossy(&done.stdout);
        assert!(
            stdout.starts_with("Ada <ada@example.com> "),
            "{ident}: {stdout} {}",
            String::from_utf8_lossy(&done.stderr)
        );
    }
}

/// TestSessionGit.test_ssh_remotes_turn_into_https_and_ssh_itself_is_refused
#[test]
fn ssh_remotes_turn_into_https_and_ssh_itself_is_refused() {
    let session = SessionGit::new();
    for remote in [
        "git@github.com:ada/company.git",
        "ssh://git@github.com/ada/company.git",
    ] {
        let done = session.git(&["ls-remote", "--get-url", remote], "");
        assert_eq!(
            String::from_utf8_lossy(&done.stdout).trim(),
            "https://github.com/ada/company.git",
            "{remote}"
        );
    }
    let done = session.git(&["ls-remote", "ssh://git@example.com/a/b.git"], "");
    assert!(!done.status.success());
    assert!(
        String::from_utf8_lossy(&done.stderr).contains("transport 'ssh' not allowed")
    );
}

/// One attempt to deliver an event, as GitHub lists it.
#[derive(Clone, Serialize)]
struct Listed {
    id: u64,
    guid: String,
    delivered_at: Timestamp,
    status_code: u16,
}

/// GitHub's list of the App's deliveries, newest first, a page of two at a time, and the attempts it is asked for;
/// it refuses the one named `refuses`, and is not reached for the first `down` calls.
struct Deliveries {
    now: Timestamp,
    listed: Vec<Listed>,
    refuses: Option<u64>,
    down: RefCell<usize>,
    pages: RefCell<usize>,
    asked: RefCell<Vec<u64>>,
    /// When each ask read the first page.
    asks: RefCell<Vec<Instant>>,
    /// What each ask tells once it read the first page, the first ask first; after the last, nobody can tell of any.
    tells: RefCell<VecDeque<Vec<SyncSender<()>>>>,
    /// How long GitHub takes to answer each ask, the first ask first; after the last, no time.
    takes: RefCell<VecDeque<Duration>>,
}

const DELIVERIES: &str = "https://api.github.com/app/hook/deliveries";

impl Deliveries {
    /// Attempts by id, event, minutes before now and status.
    fn of(listed: &[(u64, &str, i64, u16)]) -> Deliveries {
        let now = Timestamp::from_second(1_800_000_000).expect("a time");
        let listed = listed.iter().map(|(id, guid, ago, status_code)| Listed {
            id: *id,
            guid: (*guid).to_owned(),
            delivered_at: now - SignedDuration::from_mins(*ago),
            status_code: *status_code,
        });
        Deliveries {
            now,
            listed: listed.collect(),
            refuses: None,
            down: RefCell::default(),
            pages: RefCell::default(),
            asked: RefCell::default(),
            asks: RefCell::default(),
            tells: RefCell::default(),
            takes: RefCell::default(),
        }
    }

    /// An App reading this list, that last asked `ago` minutes before now, and where it keeps that.
    fn app(&self, key: &Key, ago: i64) -> (App<&Deliveries, StoppedAt>, Asked) {
        let asked = Asked::of(key.dir.path());
        let earlier = App::with(
            key.config.clone(),
            self,
            StoppedAt(self.now - SignedDuration::from_mins(ago)),
        );
        assert_eq!(
            earlier.redeliver(&asked).expect("the first ask"),
            0,
            "it only starts the time"
        );
        assert_eq!(*self.pages.borrow(), 0, "and reads nothing");
        (
            App::with(key.config.clone(), self, StoppedAt(self.now)),
            asked,
        )
    }
}

impl Http for &Deliveries {
    fn call(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        _body: Option<&str>,
    ) -> Result<Answer, AppError> {
        let bearer = headers.iter().find(|(name, _)| *name == "Authorization");
        assert!(
            bearer.is_some_and(|(_, value)| value.split('.').count() == 3),
            "the App's own JWT"
        );
        if *self.down.borrow() > 0 {
            *self.down.borrow_mut() -= 1;
            return Err(AppError::Unreached {
                method: method.to_owned(),
                url: url.to_owned(),
                said: "curl: (7) no route".to_owned(),
            });
        }
        let rest = url.strip_prefix(DELIVERIES).expect("the App's deliveries");
        if method == "POST" {
            let id = rest
                .trim_matches('/')
                .strip_suffix("/attempts")
                .expect("another attempt");
            let id = id.parse().expect("an attempt's id");
            if self.refuses == Some(id) {
                let (method, url) = (method.to_owned(), url.to_owned());
                return Err(AppError::Refused {
                    method,
                    url,
                    said: "502".to_owned(),
                });
            }
            self.asked.borrow_mut().push(id);
            return Ok(Answer::default());
        }
        *self.pages.borrow_mut() += 1;
        let start = rest
            .split_once("cursor=")
            .map_or(0, |(_, cursor)| cursor.parse().expect("a cursor"));
        if start == 0 {
            self.asks.borrow_mut().push(Instant::now());
            for told in self.tells.borrow_mut().pop_front().unwrap_or_default() {
                let _ = told.try_send(());
            }
            let takes = self.takes.borrow_mut().pop_front();
            #[expect(clippy::disallowed_methods, reason = "GitHub takes long to answer")]
            thread::sleep(takes.unwrap_or_default());
        }
        let end = self.listed.len().min(start + 2);
        Ok(Answer {
            body: serde_json::to_string(&self.listed[start..end]).expect("a page"),
            next: (end < self.listed.len())
                .then(|| format!("{DELIVERIES}?per_page=100&cursor={end}")),
        })
    }
}

#[test]
fn an_event_no_attempt_brought_is_asked_for_once_oldest_first() {
    let key = Key::new();
    let github = Deliveries::of(&[
        (9, "came", 1, 202),
        (8, "never", 2, 502),
        (7, "came again", 3, 202),
        (6, "down", 4, 503),
        (5, "came again", 5, 503),
        (4, "never", 6, 503),
        (3, "before", 20, 503),
        (2, "long before", 30, 503),
        (1, "long before", 40, 503),
    ]);
    let (app, asked) = github.app(&key, 10);
    assert_eq!(app.redeliver(&asked).expect("the ask"), 2);
    assert_eq!(
        *github.asked.borrow(),
        [6, 8],
        "the last attempt of each event that never came"
    );
    assert_eq!(*github.pages.borrow(), 4, "no page past the last ask");

    let later = Deliveries::of(&[]);
    let app = App::with(
        key.config.clone(),
        &later,
        StoppedAt(github.now + SignedDuration::from_mins(1)),
    );
    assert_eq!(app.redeliver(&asked).expect("the next ask"), 0);
}

#[test]
fn a_refused_attempt_holds_up_no_newer_one_and_the_next_ask_covers_it() {
    let key = Key::new();
    let listed = [
        (3, "third", 1, 503),
        (2, "second", 2, 503),
        (1, "first", 3, 503),
    ];
    let mut github = Deliveries::of(&listed);
    github.refuses = Some(2);
    let (app, asked) = github.app(&key, 10);
    assert_eq!(app.redeliver(&asked).expect("the ask"), 2);
    assert_eq!(*github.asked.borrow(), [1, 3]);

    // The third came meanwhile.
    let github = Deliveries::of(&[(4, "third", 0, 202), listed[0], listed[1], listed[2]]);
    let app = App::with(key.config.clone(), &github, StoppedAt(github.now));
    assert_eq!(app.redeliver(&asked).expect("the next ask"), 1);
    assert_eq!(
        *github.asked.borrow(),
        [2],
        "nothing older than the refused one"
    );
}

/// Waits of a test without a steady ask: a silence begins after `quiet`, and an ask waits `first`, then up to `longest`, in
/// milliseconds.
fn waits(quiet: u64, first: u64, longest: u64) -> Waits {
    let [quiet, first, longest] = [quiet, first, longest].map(Duration::from_millis);
    Waits {
        quiet,
        first,
        longest,
        steady: Duration::from_millis(NEVER),
    }
}

/// No silence begins, and no steady ask runs, in a test that waits this long for one.
const NEVER: u64 = 600_000;

/// Breaks: ask no more after an ask that failed; ask at each event while they fail, without a wait; or once more at the
/// event after one that ended.
#[test]
fn an_ask_that_reached_no_github_runs_again_after_a_wait_until_one_ends() {
    let key = Key::new();
    let github = Deliveries::of(&[(1, "missed", 2, 503)]);
    let (app, asked) = github.app(&key, 10);
    *github.down.borrow_mut() = 2;
    let (arriving, arrived) = mpsc::sync_channel(1);
    let (_missing, missed) = mpsc::sync_channel(1);
    let (_open, never) = mpsc::channel::<()>();
    // Events come all the time, for ten waits.
    let events = thread::spawn(move || {
        for _ in 0..200 {
            let _ = arriving.try_send(());
            let _ = never.recv_timeout(Duration::from_millis(2));
        }
    });
    let start = Instant::now();

    app.follow(&asked, &Signals { arrived, missed }, waits(NEVER, 20, 40));

    events.join().expect("the events end");
    assert_eq!(*github.asked.borrow(), [1]);
    assert_eq!(*github.down.borrow(), 0);
    let asks = github.asks.borrow();
    assert_eq!(asks.len(), 1, "no event after the ask that ended asks");
    assert!(asks[0] - start >= Duration::from_millis(60), "{asks:?}");
}

/// Break: ask at each word of missed events, and a hundred of them are a hundred asks; ask once for good, and the event
/// that failed after the start's ask never comes.
#[test]
fn a_hundred_words_of_missed_events_are_one_ask_after_the_wait() {
    let key = Key::new();
    let github = Deliveries::of(&[(1, "missed", 2, 503)]);
    let (app, asked) = github.app(&key, 1);
    let (missing, missed) = mpsc::sync_channel(1);
    let (arriving, arrived) = mpsc::sync_channel(1);
    for _ in 0..100 {
        let _ = missing.try_send(());
        let _ = arriving.try_send(());
    }
    let waits = waits(NEVER, 20, 20);
    let (telling, second) = mpsc::sync_channel(1);
    *github.tells.borrow_mut() = [vec![], vec![telling]].into();
    let (_open, never) = mpsc::channel::<()>();
    let end = thread::spawn(move || {
        let _ = second.recv_timeout(Duration::from_millis(NEVER));
        // Nothing announces that no further ask comes: the senders stay for five waits more.
        let _ = never.recv_timeout(waits.first * 5);
        drop((missing, arriving));
    });

    app.follow(&asked, &Signals { arrived, missed }, waits);

    end.join().expect("the senders go");
    let asks = github.asks.borrow();
    assert_eq!(asks.len(), 2, "the start's and one more");
    assert!(asks[1] - asks[0] >= waits.first);
}

/// Runs an App at waits.
trait Tried {
    /// How long after the first ask each further one ran, for an App whose asks tell what `tells` makes of the senders
    /// of an arrived and of a missed delivery. It ends once the last of them told.
    fn asked_after(
        self,
        tells: impl FnOnce(SyncSender<()>, SyncSender<()>) -> Vec<Vec<SyncSender<()>>>,
    ) -> Vec<Duration>;
}

impl Tried for Waits {
    fn asked_after(
        self,
        tells: impl FnOnce(SyncSender<()>, SyncSender<()>) -> Vec<Vec<SyncSender<()>>>,
    ) -> Vec<Duration> {
        let key = Key::new();
        let github = Deliveries::of(&[]);
        let (app, asked) = github.app(&key, 1);
        let (missing, missed) = mpsc::sync_channel(1);
        let (arriving, arrived) = mpsc::sync_channel(1);
        *github.tells.borrow_mut() = tells(arriving, missing).into();
        app.follow(&asked, &Signals { arrived, missed }, self);
        let asks = github.asks.borrow();
        asks[1..].iter().map(|ask| *ask - asks[0]).collect()
    }
}

/// Whether there are as many asks as `least`, each at least as many milliseconds after the first ask of all.
fn no_sooner(asks: &[Duration], least: &[u64]) -> bool {
    asks.len() == least.len()
        && asks
            .iter()
            .zip(least)
            .all(|(ask, least)| *ask >= Duration::from_millis(*least))
}

/// Break: wait the first wait each time, and an ask runs at each word.
#[test]
fn the_wait_doubles_up_to_the_longest_while_events_go_on_being_missed() {
    let asks = waits(NEVER, 10, 40).asked_after(|arriving, missing| {
        let mut tells = vec![vec![missing, arriving.clone()]; 4];
        tells.push(vec![arriving]);
        tells
    });
    assert!(no_sooner(&asks, &[10, 30, 70, 110]), "{asks:?}");
}

/// Break: ask by the first wait, or each time after the quiet that begins a silence.
#[test]
fn a_silence_is_asked_about_again_after_as_long_as_it_lasted_up_to_the_longest_wait() {
    let asks = waits(20, NEVER, 40).asked_after(|arriving, _missing| {
        vec![vec![], vec![], vec![], vec![], vec![arriving]]
    });
    assert!(no_sooner(&asks, &[20, 40, 80, 120]), "{asks:?}");
}

/// Break: count a silence by its waits and not by the time that passed, and each wait that ended during a long ask makes
/// one more ask at once.
#[test]
fn an_ask_that_outlasts_several_waits_of_a_silence_is_followed_by_one_after_a_wait() {
    let key = Key::new();
    let github = Deliveries::of(&[]);
    let (app, asked) = github.app(&key, 1);
    let (_missing, missed) = mpsc::sync_channel(1);
    let (arriving, arrived) = mpsc::sync_channel(1);
    *github.tells.borrow_mut() = [vec![], vec![], vec![arriving]].into();
    *github.takes.borrow_mut() = [Duration::ZERO, Duration::from_millis(200)].into();

    app.follow(&asked, &Signals { arrived, missed }, waits(20, NEVER, 40));

    let asks = github.asks.borrow();
    let asks: Vec<Duration> = asks[1..].iter().map(|ask| *ask - asks[0]).collect();
    assert!(no_sooner(&asks, &[20, 260]), "{asks:?}");
}

/// Break: ask about a silence that ended during a long ask for missed events before what came meanwhile is read, and two asks
/// stand in a row.
#[test]
fn an_ask_for_missed_events_that_outlasts_the_quiet_is_followed_by_none() {
    let key = Key::new();
    let github = Deliveries::of(&[]);
    let (app, asked) = github.app(&key, 1);
    let (missing, missed) = mpsc::sync_channel(1);
    let (arriving, arrived) = mpsc::sync_channel(1);
    *github.tells.borrow_mut() = [vec![missing], vec![arriving]].into();
    *github.takes.borrow_mut() = [Duration::ZERO, Duration::from_millis(600)].into();

    app.follow(&asked, &Signals { arrived, missed }, waits(400, 10, 400));

    assert_eq!(
        github.asks.borrow().len(),
        2,
        "the start's and the missed events'"
    );
}

/// Break: ask only in a silence or at a word of missed events, and one lost among others that come never comes again.
#[test]
fn github_is_asked_at_a_steady_pace_though_no_silence_begins() {
    let steady = Waits {
        steady: Duration::from_millis(20),
        ..waits(NEVER, 5, 40)
    };
    let asks =
        steady.asked_after(|arriving, _missing| vec![vec![], vec![], vec![arriving]]);
    assert!(no_sooner(&asks, &[20, 40]), "{asks:?}");
}

/// Break: leave the last attempts of a silence, which GitHub lists only once it gave up on them, to the next silence.
#[test]
fn the_first_delivery_after_a_silence_makes_one_more_ask() {
    let quiet = 400;
    let asks = waits(quiet, 10, 400).asked_after(|arriving, _missing| {
        vec![vec![], vec![arriving.clone()], vec![arriving]]
    });
    assert!(no_sooner(&asks, &[quiet, quiet + 10]), "{asks:?}");
    assert!(
        asks[1] - asks[0] < Duration::from_millis(quiet),
        "before another silence: {asks:?}"
    );
}

/// Break: move the time kept to the ask itself, and an attempt GitHub still waits for then is never asked for.
#[test]
fn an_attempt_still_unanswered_at_one_ask_is_asked_for_at_the_next() {
    let key = Key::new();
    let github = Deliveries::of(&[]);
    let (app, asked) = github.app(&key, 10);
    assert_eq!(app.redeliver(&asked).expect("the ask"), 0);

    let mut later = Deliveries::of(&[(1, "late", 0, 502)]);
    later.listed[0].delivered_at = github.now - SignedDuration::from_secs(9);
    let app = App::with(
        key.config.clone(),
        &later,
        StoppedAt(github.now + SignedDuration::from_secs(10)),
    );
    assert_eq!(app.redeliver(&asked).expect("the next ask"), 1);
}

/// Break: name every failure of curl a refusal, and an ask with no network counts as ended.
#[test]
fn a_server_that_answers_no_refuses_and_one_that_is_not_there_is_unreached() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("its address"));
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("curl connects");
        let mut head = BufReader::new(stream.try_clone().expect("the stream")).lines();
        while head
            .next()
            .is_some_and(|line| !line.expect("a header").is_empty())
        {}
        let answer = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        stream
            .write_all(answer.as_bytes())
            .expect("the answer is sent");
    });
    let curl = Curl::with(Env::default());
    let refused = curl.call("POST", &url, &[], None).expect_err("a 502");
    assert!(matches!(refused, AppError::Refused { .. }), "{refused}");
    // Its listener closed with the thread.
    server.join().expect("the server");
    let unreached = curl
        .call("POST", &url, &[], None)
        .expect_err("nobody listens");
    assert!(
        matches!(unreached, AppError::Unreached { .. }),
        "{unreached}"
    );
}

/// The answer curl reads off a server that sends `link` as its `Link` header.
fn linked(link: &str) -> Answer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("its address"));
    let answer = format!(
        "HTTP/1.1 200 OK\r\nLink: {link}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]"
    );
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("curl connects");
        let mut head = BufReader::new(stream.try_clone().expect("the stream")).lines();
        while head
            .next()
            .is_some_and(|line| !line.expect("a header").is_empty())
        {}
        stream
            .write_all(answer.as_bytes())
            .expect("the answer is sent");
    });
    let read = Curl::with(Env::default())
        .call("GET", &url, &[], None)
        .expect("an answer");
    server.join().expect("the server");
    read
}

#[test]
fn a_lists_next_page_is_read_from_its_link_and_only_on_githubs_api() {
    let next = format!("{DELIVERIES}?per_page=100&cursor=v1_7");
    let answer = linked(&format!(
        "<{DELIVERIES}?cursor=v1_9>; rel=\"prev\", <{next}>; rel=\"next\""
    ));
    assert_eq!(
        answer,
        Answer {
            body: "[]".to_owned(),
            next: Some(next)
        }
    );
    for elsewhere in [
        "https://api.github.com.example.org/app",
        "https://example.org/app",
    ] {
        assert_eq!(linked(&format!("<{elsewhere}>; rel=\"next\"")).next, None);
    }
    assert_eq!(
        linked(&format!("<{DELIVERIES}?cursor=v1_9>; rel=\"prev\"")).next,
        None
    );
}
