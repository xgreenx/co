//! Whose reads on the owner's login the daemon runs, and what it says to the others.

use std::{
    collections::HashMap,
    fs,
    io,
    process::{
        self,
        Command as Program,
        Stdio,
    },
    sync::Arc,
};

use co_cli::cmd::daemon::{
    installed::Installed,
    reads::{
        Counting,
        OwnersReads,
    },
};
use co_command::reads::{
    Answered,
    OwnersGh,
    ReadRoute,
    Shown,
};
use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Refusal,
    Repo,
    RunError,
    Sha,
    SystemClock,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Route as _,
    },
};
use co_fixtures::{
    github::{
        Answer,
        ScriptedGh,
    },
    logs::Warnings,
};
use co_github::{
    Compare,
    Counts,
    GitHubError,
    GitHubReadRoute,
    Payer,
    Read,
    TellsCompares,
    Told,
};
use co_messages::answer::{
    Asking,
    Identify,
};
use co_sys::Process;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

/// No caller has a session.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("nobody's session"))
    }
}

/// Copies in which each two commits are alike.
#[derive(Debug)]
struct Alike;

impl TellsCompares for Alike {
    fn compare(
        &self,
        _: &Repo,
        (base, _): (&Sha, &Sha),
    ) -> Result<Arc<Compare>, GitHubError> {
        Ok(Arc::new(Compare {
            files: Vec::new(),
            merge_base: base.to_string(),
        }))
    }

    fn listed(
        &self,
        repo: &Repo,
        pair: (&Sha, &Sha),
    ) -> Result<Arc<Compare>, GitHubError> {
        self.compare(repo, pair)
    }

    fn holds(&self, _: &Repo, _: &Sha, _: &Sha) -> Result<bool, GitHubError> {
        Ok(true)
    }

    fn fork(&self, _: &Repo, (base, _): (&Sha, &Sha)) -> Result<Sha, GitHubError> {
        Ok(base.clone())
    }

    fn parents(&self, _: &Repo, _: &Sha) -> Result<Vec<Sha>, GitHubError> {
        Ok(Vec::new())
    }

    fn commits(
        &self,
        _: &Repo,
        (_, head): (&Sha, &Sha),
    ) -> Result<Vec<Sha>, GitHubError> {
        Ok(vec![head.clone()])
    }

    fn ahead(&self, _: &Repo, _: (&Sha, &Sha)) -> Result<u64, GitHubError> {
        Ok(1)
    }

    /// Each file holds the commit it is read at.
    fn texts(
        &self,
        _: &Repo,
        at: &Sha,
        paths: &[&str],
    ) -> Result<HashMap<String, Option<String>>, GitHubError> {
        let text = |path: &&str| ((*path).to_owned(), Some(at.to_string()));
        Ok(paths.iter().map(text).collect())
    }
}

/// The settings of an App on ada's account alone.
const APP: &str = "id = 1\nkey = \"/no/key.pem\"\n\n[installations]\nada = 2\n";

/// A gh that prints its words.
struct Echo;

impl CommandRunner for Echo {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(0),
            signal: None,
            stdout: command.argv().join(" ").into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// A gh to which every repository is public.
struct Open;

impl CommandRunner for Open {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let stdout = b"public".to_vec();
        Echo.run(command).map(|done| Done { stdout, ..done })
    }
}

/// A gh that does not start.
struct NoGh;

impl CommandRunner for NoGh {
    fn run(&self, _: &Command) -> Result<Done, RunError> {
        Err(RunError::Spawn {
            program: "gh".to_owned(),
            source: io::ErrorKind::NotFound.into(),
        })
    }
}

/// A gh whose every page names a next one.
struct Endless;

impl CommandRunner for Endless {
    fn run(&self, _: &Command) -> Result<Done, RunError> {
        let next = "<https://api.github.com/repositories/1/pulls?page=2>; rel=\"next\"";
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(0),
            signal: None,
            stdout: format!("HTTP/2.0 200 OK\r\nLink: {next}\r\n\r\n[1]").into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// The daemon's handler, in a company with an App.
struct Desk<R = Echo> {
    reads: OwnersReads<Counting<R>, SystemClock>,
    build: TempDir,
    counts: Counts,
    /// Its program goes with it.
    _github: ScriptedGh,
}

impl Desk {
    fn new() -> Desk {
        Desk::over(Echo)
    }
}

impl<R: CommandRunner + Send + Sync> Desk<R> {
    /// The same over the gh `runner`.
    fn over(runner: R) -> Desk<R> {
        let build = tempfile::tempdir().expect("a build folder");
        fs::write(build.path().join("app.toml"), APP).expect("the App's settings");
        let counts = Counts::default();
        let runner = Counting {
            runner,
            counts: counts.clone(),
        };
        let github = ScriptedGh::new(&[Answer::ok(r#"{"default_branch": "main"}"#)]);
        Desk {
            reads: OwnersReads {
                gh: Some(OwnersGh::of(
                    runner,
                    SystemClock,
                    "gh".into(),
                    "/home/ada".into(),
                )),
                github: github.gh().counted_in(counts.clone()),
                compares: Arc::new(Alike),
                build: Build::at(build.path()),
                installed: Installed {
                    identify: Arc::new(Nobody),
                },
            },
            build,
            counts,
            _github: github,
        }
    }

    /// The reply to `words` of the process `pid`.
    fn ask(&self, pid: u32, words: &[&str]) -> Result<Answered, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let ask = to_raw_value(words).expect("an ask");
        match self.reads.handle(&caller, ReadRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).expect("an answer"))
            }
            Reply::Refused(why) => Err(why),
        }
    }
}

impl<R: CommandRunner + Send + Sync> Desk<R> {
    /// The reply to the read `read` of co's own, by the process `pid`.
    fn own(&self, pid: u32, read: &Read) -> Result<Told, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let ask = to_raw_value(read).expect("an ask");
        match self.reads.handle(&caller, GitHubReadRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).expect("an answer"))
            }
            Reply::Refused(why) => Err(why),
        }
    }
}

/// The main branch of `repo`.
fn trunk(repo: &str) -> Read {
    Read::RepoDefaultBranch {
        repo: repo.parse().expect("a repository"),
    }
}

const VIEW: [&str; 5] = ["pr", "view", "9", "-R", "ada/company"];

/// Break: answer another program, or run words that are no read.
#[test]
fn the_installed_co_alone_gets_a_read() {
    let desk = Desk::new();
    let shown = Answered::Shown(Shown {
        out: "gh pr view --repo=ada/company -- 9".to_owned(),
        err: String::new(),
        code: 0,
    });
    assert_eq!(desk.ask(process::id(), &VIEW), Ok(shown));
    let merge = desk.ask(process::id(), &["pr", "merge", "9", "-R", "ada/company"]);
    assert!(
        merge
            .as_ref()
            .is_err_and(|why| why.contains("no `gh pr merge`")),
        "{merge:?}"
    );

    let mut other = Program::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .expect("another program");
    let refused = desk.ask(other.id(), &VIEW);
    drop(other.stdin.take());
    other.wait().expect("it ends");
    let why = refused.expect_err("a refusal");
    assert!(why.contains("the installed co alone"), "{why}");
}

/// Its own gh then reads, where the login is open to it. Break: answer with an empty text.
#[test]
fn a_daemon_that_reads_nothing_leaves_it_to_the_caller() {
    let mut desk = Desk::new();
    let outside = desk.ask(process::id(), &["repo", "list", "someone"]);
    assert!(
        outside.as_ref().is_err_and(|why| why.contains("someone")),
        "{outside:?}"
    );
    fs::remove_file(desk.build.path().join("app.toml")).expect("no App");
    assert!(desk.ask(process::id(), &VIEW).is_err());
    fs::write(desk.build.path().join("app.toml"), APP).expect("the App's settings");
    desk.reads.gh = None;
    assert!(desk.ask(process::id(), &VIEW).is_err());
}

/// `co github` shows them. Break: count for the route that runs them, or not at all.
#[test]
fn each_call_is_counted_for_the_member() {
    let desk = Desk::new();
    for words in [
        VIEW.as_slice(),
        &VIEW,
        &["api", "repos/ada/company/pulls/9"],
        &["api", "rate_limit"],
    ] {
        assert!(desk.ask(process::id(), words).is_ok(), "{words:?}");
    }
    let counted = desk.counts.take();
    let told: Vec<_> = counted
        .iter()
        .map(|(asked, times)| {
            (asked.part.to_string(), asked.route.to_string(), times.calls)
        })
        .collect();
    let member = || "member without a session".to_owned();
    assert_eq!(
        told,
        [
            (member(), "pr view".to_owned(), 2),
            (member(), "pulls/N".to_owned(), 1)
        ]
    );
    assert!(counted.keys().all(|asked| asked.payer == Payer::Holder));
}

/// Break: answer another program, or a read of which one repository is neither ours nor public; or count for the route.
#[test]
fn a_read_of_cos_own_has_the_same_bounds() {
    let desk = Desk::new();
    let own = desk.own(process::id(), &trunk("ada/company"));
    assert!(matches!(own, Ok(Told::Read(_))), "{own:?}");
    let counted = desk.counts.take();
    let parts: Vec<_> = counted.keys().map(|asked| asked.part.to_string()).collect();
    assert_eq!(parts, ["member without a session"]);
    let outside = desk.own(process::id(), &trunk("eve/secret"));
    assert!(
        outside
            .as_ref()
            .is_err_and(|why| why.contains("eve/secret")),
        "{outside:?}"
    );
    let links = [
        "https://github.com/ada/company/pull/1",
        "https://github.com/eve/secret/pull/1",
    ];
    let prs = links.map(|link| link.parse().expect("a link")).into();
    let mixed = desk.own(process::id(), &Read::Checks { prs });
    assert!(
        mixed.as_ref().is_err_and(|why| why.contains("eve/secret")),
        "{mixed:?}"
    );

    let mut other = Program::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .expect("another program");
    let refused = desk.own(other.id(), &trunk("ada/company"));
    drop(other.stdin.take());
    other.wait().expect("it ends");
    let why = refused.expect_err("a refusal");
    assert!(why.contains("the installed co alone"), "{why}");
}

/// Breaks: ask GitHub for a compare or for texts that the copy is asked for; or copy a repository of another account, a public one too.
#[test]
fn compares_and_texts_come_from_the_copy_of_a_repository_of_ours() {
    let desk = Desk::over(Open);
    let compared = |repo: &str| {
        let [base, head] =
            ["a", "b"].map(|one| one.repeat(40).parse().expect("a commit"));
        let repo = repo.parse().expect("a repository");
        desk.own(process::id(), &Read::Copied { repo, base, head })
    };
    let own = compared("ada/company").expect("an answer");
    let Told::Read(answer) = own else {
        panic!("{own:?}");
    };
    assert!(answer.get().contains(&"a".repeat(40)), "{answer}");
    let read = desk.own(process::id(), &trunk("eve/open"));
    assert!(matches!(read, Ok(Told::Read(_))), "{read:?}");
    let outside = compared("eve/open").expect_err("a refusal");
    assert!(outside.contains("not on the account eve"), "{outside}");

    let texts = |repo: &str| {
        let read = Read::CopiedTexts {
            repo: repo.parse().expect("a repository"),
            paths: vec!["a.rs".to_owned()],
            at: "c".repeat(40).parse().expect("a commit"),
        };
        desk.own(process::id(), &read)
    };
    let own = texts("ada/company").expect("an answer");
    assert!(
        matches!(&own, Told::Read(answer) if answer.get().contains(&"c".repeat(40))),
        "{own:?}"
    );
    let outside = texts("eve/open").expect_err("a refusal");
    assert!(outside.contains("not on the account eve"), "{outside}");
}

/// A look at a new version takes a warning for its fault. Breaks: warn of a read that the member may not make, by either
/// route, or of one with too many pages; or tell of one that gh did not answer as a word alone.
#[test]
fn a_refused_read_is_a_word_in_the_log_and_a_failed_one_a_warning() {
    let desk = Desk::new();
    let link = "https://github.com/eve/secret/pull/1";
    let endless = Desk::over(Endless);
    let all = ["api", "repos/ada/company/pulls", "--paginate"];
    let refused: [&dyn Fn() -> bool; 4] = [
        &|| endless.ask(process::id(), &all).is_err(),
        &|| {
            desk.ask(process::id(), &["repo", "list", "someone"])
                .is_err()
        },
        &|| desk.ask(process::id(), &["pr", "view", link]).is_err(),
        &|| desk.own(process::id(), &trunk("eve/secret")).is_err(),
    ];
    for ask in refused {
        let (refused, log) = Warnings::during(ask);
        assert!(refused && log.contains(" INFO "), "{log}");
        assert!(
            log.contains("is refused") && !log.contains(" WARN "),
            "{log}"
        );
    }

    let desk = Desk::over(NoGh);
    let failed: [&dyn Fn() -> bool; 2] =
        [&|| desk.ask(process::id(), &VIEW).is_err(), &|| {
            desk.own(process::id(), &trunk("eve/secret")).is_err()
        }];
    for ask in failed {
        let (failed, log) = Warnings::during(ask);
        assert!(
            failed && log.contains(" WARN ") && log.contains("failed"),
            "{log}"
        );
    }
}
