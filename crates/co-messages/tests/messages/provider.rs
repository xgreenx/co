//! What a provider vouches for, and what the daemon sends it.

use std::{
    fs::{
        self,
        Permissions,
    },
    net::{
        IpAddr,
        Ipv4Addr,
    },
    os::unix::fs::PermissionsExt as _,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::Duration,
};

use base64::{
    Engine as _,
    engine::general_purpose::{
        STANDARD,
        URL_SAFE_NO_PAD,
    },
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    EachWay,
    Env,
    ProviderId,
    RunError,
    Way,
};
use co_fixtures::clock::Hands;
use co_messages::door::{
    BACK,
    Claim,
    Errand,
    NotASecret,
    PageSecret,
    Pass,
    ProviderError,
    Providers,
    Returns,
    Trip,
    Turns,
    Vouched,
};
use co_shown::{
    Identity,
    Provider,
};
use serde::Serialize;
use sha2::{
    Digest as _,
    Sha256,
};
use tempfile::TempDir;

const NOW: &str = "2026-12-18T12:00:00Z";
const CLIENT: &str = "12-ab.id.example";
/// Where the browsers come from.
const SENDER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));

/// A provider that gives one answer, and what it was asked.
struct Answers {
    answer: Vec<u8>,
    asked: Mutex<Vec<Command<'static>>>,
}

impl CommandRunner for Answers {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let asked = self.asked.lock().expect("the asks");
        assert!(
            asked.iter().all(|expected| expected == command),
            "{:?}",
            command.argv()
        );
        Ok(Done {
            program: "curl".to_owned(),
            code: Some(0),
            signal: None,
            stdout: self.answer.clone(),
            stderr: Vec::new(),
        })
    }
}

/// What the `id_token` of an answer says.
#[derive(Clone, Serialize)]
pub(crate) struct Says {
    iss: &'static str,
    aud: Aud,
    exp: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    nonce: Option<String>,
    sub: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<&'static str>,
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
enum Aud {
    One(&'static str),
    Many(Vec<&'static str>),
}

/// An answer to a code.
#[derive(Serialize)]
struct Token {
    id_token: String,
}

fn id() -> ProviderId {
    "mail".parse().expect("a provider's name")
}

fn pass(digit: &str) -> Pass {
    digit.repeat(64).try_into().expect("a pass")
}

fn trip(errand: Errand) -> Trip {
    Trip {
        provider: id(),
        errand,
        state: pass("a"),
        nonce: pass("b"),
        verifier: pass("c"),
    }
}

pub(crate) fn back(errand: Errand) -> Returns {
    Returns {
        trip: trip(errand),
        state: pass("a"),
        code: "4/0A&x\"=".to_owned().try_into().expect("a code"),
    }
}

pub(crate) fn says() -> Says {
    let now: jiff::Timestamp = NOW.parse().expect("a moment");
    Says {
        iss: "https://id.example",
        aud: Aud::One(CLIENT),
        exp: now.as_second() + 1,
        nonce: Some("b".repeat(64)),
        sub: "1\"23",
        email: Some("ada@mail.example"),
    }
}

/// The page's side, with the page's secret at the provider in a folder of its own.
pub(crate) struct Page {
    pub(crate) providers: Providers,
    /// The folder of its secret.
    pub(crate) secrets: TempDir,
}

impl Page {
    fn of(answer: Vec<u8>, asked: Vec<Command<'static>>) -> Page {
        let folder = tempfile::tempdir().expect("a folder");
        let secret: PageSecret = " s3-cr/et\n".parse().expect("a secret");
        secret.keep(folder.path(), &id()).expect("it is kept");
        let provider = r#"{"name": "Mail", "issuer": "https://id.example", "authorize": "https://id.example/auth",
            "token": "https://id.example/token", "client": "12-ab.id.example", "shows": "email"}"#;
        let provider: Provider = serde_json::from_str(provider).expect("a provider");
        Page {
            providers: Providers {
                all: [(id(), provider)].into(),
                hosts: EachWay {
                    inside: "page.example:8444".parse().expect("a host"),
                    internet: Some("page.example:10000".parse().expect("a host")),
                },
                secrets: folder.path().to_path_buf(),
                runner: Arc::new(Answers {
                    answer,
                    asked: Mutex::new(asked),
                }),
                turns: Turns::default(),
                clock: Arc::new(Hands::at(NOW.parse().expect("a moment"))),
            },
            secrets: folder,
        }
    }

    pub(crate) fn told(says: &Says) -> Page {
        let claims =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(says).expect("the claims"));
        let token = Token {
            id_token: format!("e30.{claims}.c2ln"),
        };
        Page::of(serde_json::to_vec(&token).expect("an answer"), Vec::new())
    }
}

/// The account `number` of `provider`, as it vouches for it on the way back from `errand`.
pub(crate) fn vouched(provider: &str, number: &'static str, errand: Errand) -> Vouched {
    let mut page = Page::told(&Says {
        sub: number,
        ..says()
    });
    let provider: ProviderId = provider.parse().expect("a provider's name");
    let mail = page.providers.all.remove(&id()).expect("the provider");
    page.providers.all.insert(provider.clone(), mail);
    let secret: PageSecret = "s3-cr".parse().expect("a secret");
    secret
        .keep(page.secrets.path(), &provider)
        .expect("it is kept");
    let mut back = back(errand);
    back.trip.provider = provider;
    let answer = page.providers.account(Way::Inside, SENDER, &back);
    answer.expect("vouched for")
}

/// Break: send no challenge, or one that is the verifier itself, and whoever sees the address can use the code; or ask at
/// each sign-in for what only the list's page shows.
#[test]
fn a_browser_leaves_with_what_its_way_back_has_to_repeat() {
    let page = Page::told(&says());
    for (errand, scope) in [(Errand::SignIn, "openid"), (Errand::Join, "openid%20email")]
    {
        let left = page
            .providers
            .leave(Way::Internet, &id(), errand)
            .expect("an address");
        let text = |pass: &Pass| String::from(pass.clone());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(text(&left.trip.verifier)));
        let (state, nonce) = (text(&left.trip.state), text(&left.trip.nonce));
        assert_eq!(
            left.address,
            format!(
                "https://id.example/auth?response_type=code&client_id={CLIENT}&redirect_uri=https%3A%2F%2F\
                 page.example%3A10000%2Fdoor%2Fback%2Fmail&scope={scope}&state={state}&nonce={nonce}&\
                 code_challenge={challenge}&code_challenge_method=S256"
            )
        );
        assert_eq!((left.trip.provider, left.trip.errand), (id(), errand));
    }
    assert_eq!(
        page.providers.back(Way::Inside, &id()).expect("an address"),
        format!("https://page.example:8444{BACK}mail")
    );
}

/// Break: put the secret or the code in an argument, which every account of the machine reads; let either end its quotes;
/// or follow the account's own settings of `curl`, a proxy or another scheme.
#[test]
fn the_secret_and_the_code_go_over_standard_input() {
    let argv = [
        "/usr/bin/curl",
        "-q",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--noproxy",
        "*",
        "--max-time",
        "5",
        "--config",
        "-",
    ];
    let input = format!(
        "url = \"https://id.example/token\"\nheader = \"Authorization: Basic {}\"\ndata = \"grant_type=\
         authorization_code&code=4%2F0A%26x%22%3D&redirect_uri=https%3A%2F%2Fpage.example%3A10000%2Fdoor%2Fback%2Fmail&\
         client_id={CLIENT}&code_verifier={}\"\n",
        STANDARD.encode(format!("{CLIENT}:s3-cr%2Fet")),
        "c".repeat(64)
    );
    let asked = Command::new(argv.map(str::to_owned), Duration::from_secs(6))
        .env(Env::default())
        .input(input)
        .guest(64 * 1024);
    let page = Page::of(
        br#"{"error": "invalid_grant", "error_description": "..."}"#.to_vec(),
        vec![asked],
    );
    let refused = page
        .providers
        .account(Way::Internet, SENDER, &back(Errand::SignIn));
    assert!(
        matches!(&refused, Err(ProviderError::Refused { why, .. }) if why == "invalid_grant"),
        "{refused:?}"
    );
}

/// Breaks, one for each line: take an answer made for another page, another sign-in or by another provider, or an old
/// one; or tell of the account at a sign-in too.
#[test]
fn an_account_counts_only_in_an_answer_to_this_page_and_this_sign_in() {
    let account = Identity {
        provider: id(),
        number: "1\"23".parse().expect("a number"),
    };
    for (errand, called) in [
        (Errand::SignIn, None),
        (Errand::Join, Some("ada@mail.example")),
    ] {
        let vouched = Page::told(&says())
            .providers
            .account(Way::Internet, SENDER, &back(errand))
            .expect("vouched for");
        let by = vouched.called().map(|line| line.as_str());
        assert_eq!((vouched.account(), by), (&account, called));
    }
    let now = says().exp - 1;
    let wrong = [
        (
            Says {
                iss: "https://other.example",
                ..says()
            },
            Claim::Issuer,
        ),
        (
            Says {
                aud: Aud::One("other"),
                ..says()
            },
            Claim::Audience,
        ),
        (
            Says {
                aud: Aud::Many(vec![CLIENT, "other"]),
                ..says()
            },
            Claim::Audience,
        ),
        (Says { exp: now, ..says() }, Claim::Expiry),
        (
            Says {
                nonce: Some("a".repeat(64)),
                ..says()
            },
            Claim::Nonce,
        ),
        (
            Says {
                nonce: None,
                ..says()
            },
            Claim::Nonce,
        ),
    ];
    for (says, is) in wrong {
        let refused = Page::told(&says).providers.account(
            Way::Internet,
            SENDER,
            &back(Errand::SignIn),
        );
        assert!(
            matches!(&refused, Err(ProviderError::Claim { claim, .. }) if *claim == is),
            "{refused:?}"
        );
    }
    let one = Says {
        aud: Aud::Many(vec![CLIENT]),
        ..says()
    };
    Page::told(&one)
        .providers
        .account(Way::Internet, SENDER, &back(Errand::SignIn))
        .expect("for this page alone");
}

/// Breaks, each in turn: leave out the state, and another page signs its own account in here; read a secret that others
/// can read; or take a missing nonce where the settings say that the provider sends one.
#[test]
fn another_way_back_an_open_secret_and_an_answer_without_a_shape_are_refused() {
    let mut page = Page::told(&Says {
        nonce: None,
        ..says()
    });
    let mut other = back(Errand::SignIn);
    other.state = pass("d");
    let refused = page.providers.account(Way::Internet, SENDER, &other);
    assert!(matches!(refused, Err(ProviderError::State)), "{refused:?}");

    for provider in page.providers.all.values_mut() {
        provider.nonce = false;
    }
    page.providers
        .account(Way::Internet, SENDER, &back(Errand::SignIn))
        .expect("it sends none");

    let secret = page.providers.secrets.join("mail");
    fs::set_permissions(&secret, Permissions::from_mode(0o640)).expect("its mode");
    let refused = page
        .providers
        .account(Way::Internet, SENDER, &back(Errand::SignIn));
    assert!(
        matches!(refused, Err(ProviderError::Secret { .. })),
        "{refused:?}"
    );

    page.providers.all.clear();
    let refused = page.providers.leave(Way::Inside, &id(), Errand::SignIn);
    assert!(
        matches!(refused, Err(ProviderError::Unknown(_))),
        "{refused:?}"
    );

    for answer in [
        "",
        "{}",
        r#"{"id_token": "a.b"}"#,
        r#"{"id_token": "e30.e30.c2ln"}"#,
    ] {
        let refused = Page::of(answer.into(), Vec::new()).providers.account(
            Way::Internet,
            SENDER,
            &back(Errand::SignIn),
        );
        assert!(
            matches!(refused, Err(ProviderError::Unread(_))),
            "{answer}: {refused:?}"
        );
    }
}

/// A provider that answers no browser until the test lets it, and says when it is asked.
struct Slow {
    asked: Mutex<Sender<()>>,
    goes: Mutex<Receiver<()>>,
}

impl CommandRunner for Slow {
    fn run(&self, _: &Command) -> Result<Done, RunError> {
        self.asked
            .lock()
            .expect("the asks")
            .send(())
            .expect("the test waits");
        let _ = self.goes.lock().expect("the word to go on").recv();
        Ok(Done {
            program: "curl".to_owned(),
            code: Some(0),
            signal: None,
            stdout: b"{}".to_vec(),
            stderr: Vec::new(),
        })
    }
}

/// Breaks, each in turn: count no wait, and a stranger keeps a program running for each request; count an IPv6 address
/// whole, and one sender has more of them than there are places; count both doors as one, and strangers keep the owner out
/// at home; or keep a place after its answer.
#[test]
fn one_browser_an_address_and_eight_at_a_door_wait_for_a_provider() {
    let (asked, asks) = mpsc::channel();
    let (go, goes) = mpsc::channel();
    let mut page = Page::told(&says());
    page.providers.runner = Arc::new(Slow {
        asked: Mutex::new(asked),
        goes: Mutex::new(goes),
    });
    let providers = &page.providers;
    let comes = |way: Way, from: &str| {
        let from = from.parse().expect("an address");
        providers.account(way, from, &back(Errand::SignIn))
    };
    let busy =
        |way: Way, from: &str| matches!(comes(way, from), Err(ProviderError::Busy));
    thread::scope(|scope| {
        let waits = |way: Way, from: &'static str| {
            scope.spawn(move || comes(way, from));
            asks.recv().expect("it is asked");
        };
        waits(Way::Internet, "2001:db8:0:1::1");
        waits(Way::Internet, "192.0.2.1");
        for from in ["2001:db8:0:1:ffff::9", "192.0.2.1", "::ffff:192.0.2.1"] {
            assert!(busy(Way::Internet, from), "{from}");
        }
        waits(Way::Internet, "2001:db8:0:2::1");
        for from in [
            "192.0.2.2",
            "192.0.2.3",
            "192.0.2.4",
            "192.0.2.5",
            "192.0.2.6",
        ] {
            waits(Way::Internet, from);
        }
        assert!(busy(Way::Internet, "192.0.2.9"), "a ninth");
        waits(Way::Inside, "192.0.2.9");
        drop(go);
    });
    let after = comes(Way::Internet, "192.0.2.1");
    assert!(matches!(after, Err(ProviderError::Unread(_))), "{after:?}");
}

/// Break: take what is left of a paste that went wrong, and no sign-in goes through until somebody finds out why.
#[test]
fn a_text_that_is_no_secret_is_refused() {
    for text in ["", " \n", "two words", "s3\u{e9}", &"s".repeat(1025)] {
        assert_eq!(
            text.parse::<PageSecret>().err(),
            Some(NotASecret),
            "{text:?}"
        );
    }
}
