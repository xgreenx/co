//! A member's reads on the owner's login: which words are one, how gh gets them, and what the daemon gives.

use std::{
    sync::{
        Arc,
        Barrier,
        Mutex,
    },
    thread,
};

use co_command::reads::{
    AT_ONCE,
    Answered,
    Here,
    MOST,
    NoRead,
    Of,
    OwnersGh,
    Read,
    ReadError,
    Shown,
};
use co_core::{
    Clock,
    Command,
    CommandRunner,
    Done,
    Repo,
    RunError,
};
use co_fixtures::clock::Hands;
use jiff::{
    SignedDuration,
    Timestamp,
};

/// A folder of ada/company, on the branch `oven`.
struct Folder;

impl Here for Folder {
    fn repo(&self) -> Option<Repo> {
        "ada/company".parse().ok()
    }

    fn branch(&self) -> Option<String> {
        Some("oven".to_owned())
    }
}

fn words(line: &str) -> Vec<String> {
    line.split(' ').map(|word| word.replace('~', " ")).collect()
}

/// gh's words for `line`, in which `~` stands for a space.
fn read(line: &str) -> Result<Read, NoRead> {
    Read::of(&words(line), &Folder)
}

/// Break: hand gh the caller's own words, or leave out what the folder tells.
#[test]
fn gh_gets_words_put_together_anew() {
    for (asked, gets) in [
        (
            "pr view 9 -R o/r --json title -q .title",
            "pr view --repo=o/r --json=title --jq=.title -- 9",
        ),
        ("-R o/r pr view 9", "pr view --repo=o/r -- 9"),
        ("pr view", "pr view --repo=ada/company -- oven"),
        (
            "pr view https://github.com/o/r/pull/9/files",
            "pr view --repo=o/r -- 9",
        ),
        (
            "pr view -R a/b https://github.com/o/r/pull/9",
            "pr view --repo=o/r -- 9",
        ),
        (
            "pr checks 9 --required",
            "pr checks --repo=ada/company --required -- 9",
        ),
        (
            "pr list -L5 -s=all --search is:open~oven",
            "pr list --repo=ada/company --limit=5 --state=all --search=is:open oven",
        ),
        (
            "issue view 4 -c",
            "issue view --repo=ada/company --comments -- 4",
        ),
        ("release view", "release view --repo=ada/company"),
        (
            "release view pkg/v1.2.0-rc.1",
            "release view --repo=ada/company -- pkg/v1.2.0-rc.1",
        ),
        ("pr view #9", "pr view --repo=ada/company -- #9"),
        (
            "pr view feat/oven_2",
            "pr view --repo=ada/company -- feat/oven_2",
        ),
        (
            "release list -R https://github.com/o/r",
            "release list --repo=o/r",
        ),
        ("repo view", "repo view -- ada/company"),
        ("repo view O/R --json name", "repo view --json=name -- o/r"),
        ("repo list ada -L 9", "repo list --limit=9 -- ada"),
        (
            "api repos/{owner}/{repo}/pulls/9",
            "api --method=GET -- repos/ada/company/pulls/9",
        ),
        (
            "api -X GET /repos/o/r/pulls -f state=all",
            "api --method=GET --raw-field=state=all -- /repos/o/r/pulls",
        ),
        ("api rate_limit", "api --method=GET -- rate_limit"),
        (
            "api orgs/ada/repos?per_page=9 --paginate",
            "api --method=GET --paginate -- orgs/ada/repos?per_page=9",
        ),
        (
            "api repos/o/r/branches/a%2Fb",
            "api --method=GET -- repos/o/r/branches/a%2Fb",
        ),
    ] {
        let read = read(asked).unwrap_or_else(|why| panic!("{asked}: {why}"));
        let got = read.args().join(" ");
        assert_eq!(got, gets, "{asked}");
        // The daemon reads the same out of what is sent.
        let sent = serde_json::to_string(&read).expect("words");
        assert_eq!(
            serde_json::from_str::<Read>(&sent).expect("a read"),
            read,
            "{asked}"
        );
    }
}

/// Break: let one of them through; each writes, opens a file or a browser, goes on asking, reaches another host, or
/// shows what no repository and no account of the call is named for.
#[test]
fn no_other_call_is_a_read() {
    for asked in [
        "pr merge 9",
        "pr diff 9",
        "pr checkout 9",
        "repo clone o/r",
        "release download v1",
        "auth status",
        "auth token",
        "config get oauth_token",
        "gist list",
        "search prs oven",
        "status",
        "pr",
        "pr view 9 --web",
        "pr view 9 -w",
        "pr view 9 -cw",
        "pr checks 9 --watch",
        "pr checks 9 -i 5",
        "pr view 9 8",
        "pr view https://example.com/o/r/pull/9",
        "pr view -R example.com/o/r 9",
        "pr view -R o/r",
        "issue view",
        "release view https://github.com/o/r",
        "repo list",
        "repo view -R o/r",
        "repo view o/r/s",
        "api",
        "api graphql",
        "api graphql -f query=query{viewer{login}}",
        "api user/repos",
        "api repositories/1",
        "pr view https:/o/r/pull/9",
        "pr checks https:/o/r/pull/9",
        "issue view https:/o/r/issues/9",
        "issue view oven",
        "pr view o:oven",
        "pr view ../../p/q",
        "pr view -- -w",
        "release view ../../../../p/q/releases/latest",
        "release view v1/../../../../p/q",
        "release view %2e%2e/x",
        "release view v1?x=1",
        "release view v1#x",
        "release view v1//x",
        "repo view o/r --branch ../x",
        "repo view o/r -b x&y=%2e",
        "api users/ada/events",
        "api users/ada/events/orgs/x",
        "api users/ada/received_events",
        "api orgs/ada/repos/x",
        "pr list --limit many",
        "api repos/o/r/pulls --paginate --include",
        "api repos/o/r/pulls --paginate --template x",
        "api repos/o/r/pulls --paginate --slurp --jq .",
        "api repos/o/r/pulls --slurp",
        "pr list --limit 0",
        "pr list --limit 1001",
        "api search/code?q=a",
        "api https://api.github.com/repos/o/r",
        "api repos/o/r -X DELETE",
        "api repos/o/r -XPOST",
        "api repos/o/r -X get",
        "api repos/o/r/issues -f title=t",
        "api -X GET repos/o/r -F body=@/etc/passwd",
        "api repos/o/r --input /etc/passwd",
        "api repos/o/r --hostname example.com",
        "api repos/o/r --cache 1h",
        "api repos/o/r --verbose",
        "api repos/o/r -H Host:example.com",
        "api repos/o/r -H Authorization:x",
        "api repos/o/r/../../p/q",
        "api repos/o/r/%2e%2e/%2e%2e/p/q",
        "api repos/o/r/..%2f..%2fp/q",
        "api repos/../user",
        "api repos/o%2Fr/s",
        "api repos//r/s",
        "api repos/o/r/branches/{branch}",
        "api repos/o/r/branches/:branch",
        "api repos/{owner}/{repo}/pulls?head=ada:{branch}",
        "api repos/{owner}/{repo}/pulls?head=ada:branch&state=all",
        "api repos/o/r#x",
        "api repos/o/r/zipball",
        "api repos/o/r/tarball/main",
        "api repos/o/r/secret-scanning/alerts",
        "api repos/o/r/secret-scanning/alerts/1",
        "api repos/o/r/security-advisories",
        "api repos/o/r/security-advisories/GHSA-1",
        "api repos/o/r/dependabot/alerts",
        "api repos/o/r/dependabot/secrets",
        "api repos/o/r/code-scanning/alerts",
        "api repos/o/r/actions/variables",
        "api repos/o/r/actions/variables/X",
        "api repos/o/r/actions/secrets",
        "api repos/o/r/actions/jobs/1/logs",
        "api repos/o/r/actions/runs/1/logs",
        "api repos/o/r/actions/runs/1/attempts/1/logs",
        "api repos/o/r/actions/artifacts/1/zip",
        "api repos/o/r/environments/e/variables",
        "api repos/o/r/environments/e%2Fvariables",
        "api repos/o/r/environments/e/secrets",
        "api repos/o/r/hooks",
        "api repos/o/r/hooks/1",
        "api repos/o/r/invitations",
        "api repos/o/r/keys",
        "api repos/o/r/collaborators",
        "api repos/o/r/collaborators/ada/permission",
        "api repos/o/r/traffic/views",
        "api repos/o/r/codespaces/secrets",
        "api repos/o/r/issuesx",
        "api repos/o/r/pulls%2F9",
        "api repos/o/r/releases/assets/1 -H Accept:application/octet-stream",
    ] {
        assert!(
            read(asked).is_err(),
            "{asked}: {:?}",
            read(asked).map(|read| read.args())
        );
        // Nor does the daemon take the words by themselves.
        let sent = serde_json::to_string(&words(asked)).expect("words");
        assert!(serde_json::from_str::<Read>(&sent).is_err(), "{asked}");
    }
}

/// GitHub reads a list's filters as one search, and `repo:` or `OR` there shows what lies elsewhere. Break: look at
/// `--search` alone, or at `repo:` alone.
#[test]
fn a_filter_stays_in_its_repository() {
    for filter in [
        "repo:o/secret",
        "a~OR~is:pr",
        "(is:pr)",
        "org:o",
        "USER:o",
        "x~repo~:o/s",
    ] {
        for flag in ["--search", "--label", "--author", "-H", "--state"] {
            let asked = format!("pr list {flag} {filter}");
            assert!(matches!(read(&asked), Err(NoRead::Value { .. })), "{asked}");
        }
    }
    assert!(read("pr list --search is:open~label:repository~in:title").is_ok());
}

/// gh, in memory: it keeps what it was started with and answers as told.
#[derive(Clone)]
struct Gh {
    started: Arc<Mutex<Vec<String>>>,
    env: Arc<Mutex<Vec<String>>>,
    visibility: &'static str,
    out: Vec<u8>,
}

impl Gh {
    fn of(visibility: &'static str, out: &[u8]) -> Gh {
        Gh {
            started: Arc::default(),
            env: Arc::default(),
            visibility,
            out: out.to_owned(),
        }
    }

    fn started(&self) -> Vec<String> {
        self.started.lock().expect("the calls").clone()
    }
}

impl CommandRunner for Gh {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let line = command.argv().join(" ");
        let asks = line.contains(".visibility");
        self.started.lock().expect("the calls").push(line);
        let shown = format!("{command:?}");
        self.env.lock().expect("the environments").push(shown);
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(if asks { 0 } else { 8 }),
            signal: None,
            stdout: match asks {
                true => format!("{}\n", self.visibility).into_bytes(),
                false => self.out.clone(),
            },
            stderr: b"said\n".to_vec(),
        })
    }
}

/// A gh that fails with these words.
struct Fails(&'static str);

impl CommandRunner for Fails {
    fn run(&self, _: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(1),
            signal: None,
            stdout: Vec::new(),
            stderr: self.0.as_bytes().to_owned(),
        })
    }
}

fn noon() -> Timestamp {
    "2026-01-31T12:00:00Z".parse().expect("a time")
}

impl Gh {
    fn owners(&self, clock: impl Clock) -> OwnersGh<Gh, impl Clock> {
        OwnersGh::of(self.clone(), clock, "/bin/gh".into(), "/home/ada".into())
    }
}

/// The App is on ada's account alone.
fn on_ada(account: &str) -> bool {
    account == "ada"
}

#[test]
fn a_member_gets_what_gh_prints_and_its_exit_code() {
    let gh = Gh::of("private", b"open\n");
    let shown = gh
        .owners(Hands::at(noon()))
        .read(&read("pr view 9").expect("a read"), on_ada);
    let shown = shown.expect("an answer");
    let printed = Shown {
        out: "open\n".to_owned(),
        err: "said\n".to_owned(),
        code: 8,
    };
    assert_eq!(shown, printed);
    assert_eq!(gh.started(), ["/bin/gh pr view --repo=ada/company -- 9"]);
    let sent = serde_json::to_string(&Answered::Shown(shown.clone())).expect("an answer");
    assert_eq!(
        serde_json::from_str::<Answered>(&sent).expect("an answer"),
        Answered::Shown(shown)
    );
}

/// Break: answer for each repository the owner's login reads, or take a public one for public for good.
#[test]
fn outside_the_app_s_accounts_a_public_repository_alone_is_read() {
    let (closed, open) = (Gh::of("private", b""), Gh::of("public", b""));
    let elsewhere = read("pr view 9 -R o/r").expect("a read");
    let refused = closed.owners(Hands::at(noon())).read(&elsewhere, on_ada);
    assert!(matches!(refused, Err(ReadError::Private(_))), "{refused:?}");
    assert_eq!(closed.started().len(), 1, "the read itself did not run");
    let account = closed
        .owners(Hands::at(noon()))
        .read(&read("repo list o").expect("a read"), on_ada);
    assert!(matches!(account, Err(ReadError::Outside(_))), "{account:?}");

    let clock = Hands::at(noon());
    let reads = open.owners(clock.clone());
    for calls in [2, 3] {
        reads.read(&elsewhere, on_ada).expect("an answer");
        assert_eq!(open.started().len(), calls);
    }
    clock.pass(SignedDuration::from_hours(1));
    reads.read(&elsewhere, on_ada).expect("an answer");
    assert_eq!(open.started().len(), 5);
}

/// Break: take a look that GitHub did not answer for a private repository, for good.
#[test]
fn a_look_that_failed_says_so() {
    let elsewhere = read("pr view 9 -R o/r").expect("a read");
    for (said, private) in [
        ("gh: Not Found (HTTP 404)", true),
        ("gh: Bad Gateway (HTTP 502)", false),
    ] {
        let reads = OwnersGh::of(Fails(said), Hands::at(noon()), "gh".into(), "/".into());
        let refused = reads.read(&elsewhere, on_ada).expect_err("a refusal");
        assert_eq!(
            matches!(refused, ReadError::Private(_)),
            private,
            "{refused}"
        );
        assert_eq!(
            refused.to_string().contains("HTTP 502"),
            !private,
            "{refused}"
        );
    }
}

/// A gh that ends once all the others and the test have come as far, but for pull request 1.
struct Gate(Arc<Barrier>);

impl CommandRunner for Gate {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        if command.argv().last().is_some_and(|word| word == "9") {
            self.0.wait();
            self.0.wait();
        }
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(0),
            signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    }
}

/// GitHub's list of so many pages, one after the other, each as gh prints it with its heads.
#[derive(Clone)]
struct Pages {
    started: Arc<Mutex<Vec<String>>>,
    all: usize,
}

impl Pages {
    fn of(all: usize) -> Pages {
        Pages {
            started: Arc::default(),
            all,
        }
    }
}

impl CommandRunner for Pages {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let line = command.argv().join(" ");
        let mut started = self.started.lock().expect("the calls");
        started.push(line);
        let page = started.len();
        let link = |page: usize, rel: &str| {
            format!(
                "<https://api.github.com/repositories/1/pulls?per_page=100&page={page}>; rel=\"{rel}\""
            )
        };
        let mut links = vec![link(1, "prev")];
        links.extend((page < self.all).then(|| link(page + 1, "next")));
        let links = links.join(", ");
        let stdout = format!(
            "HTTP/2.0 200 OK\r\nLink: {links}\r\nX-Other: 1\r\n\r\n[{page},\"]\"]"
        );
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(0),
            signal: None,
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// gh by itself asks for pages until its time is up. Break: hand it `--paginate`, take a caller's size of a page, or
/// lose what the caller sent beside it.
#[test]
fn a_route_s_pages_are_asked_for_one_by_one() {
    let gh = Pages::of(3);
    let reads = OwnersGh::of(gh.clone(), Hands::at(noon()), "gh".into(), "/".into());
    let shown = |line: &str| {
        let shown = reads.read(&read(line).expect("a read"), on_ada);
        gh.started
            .lock()
            .expect("the calls")
            .drain(..)
            .for_each(drop);
        shown.expect("an answer").out
    };
    let asked = "api repos/ada/company/pulls?state=all&per_page=1 --paginate -X GET -f base=main -f per_page=2";
    reads
        .read(&read(asked).expect("a read"), on_ada)
        .expect("an answer");
    let first = "gh api --method=GET --raw-field=base=main --include -- repos/ada/company/pulls?state=all&per_page=100";
    let next = |page| {
        format!(
            "gh api --method=GET --include -- repos/ada/company/pulls?per_page=100&page={page}"
        )
    };
    let started: Vec<_> = gh.started.lock().expect("the calls").drain(..).collect();
    assert_eq!(started, [first.to_owned(), next(2), next(3)]);

    assert_eq!(
        shown("api repos/ada/company/pulls --paginate"),
        r#"[1,"]",2,"]",3,"]"]"#
    );
    assert_eq!(
        shown("api repos/ada/company/pulls --paginate --slurp"),
        r#"[[1,"]"],[2,"]"],[3,"]"]]"#
    );
    assert_eq!(
        shown("api repos/ada/company/pulls --paginate --jq ."),
        r#"[1,"]"][2,"]"][3,"]"]"#
    );
}

/// Break: go on for as long as GitHub names a next page, or give a part of the list as all.
#[test]
fn a_route_with_too_many_pages_ends_at_the_most() {
    let gh = Pages::of(usize::MAX);
    let reads = OwnersGh::of(gh.clone(), Hands::at(noon()), "gh".into(), "/".into());
    let all = read("api repos/ada/company/pulls --paginate").expect("a read");
    let more = reads.read(&all, on_ada);
    assert!(matches!(more, Err(ReadError::More)), "{more:?}");
    assert_eq!(gh.started.lock().expect("the calls").len(), MOST / 100);
    assert!(
        more.is_err_and(|more| more.denied()),
        "the read asks for too much"
    );
}

/// GitHub's pages, each of which takes a minute.
struct Slow(Pages, Hands);

impl CommandRunner for Slow {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.1.pass(SignedDuration::from_mins(1));
        self.0.run(command)
    }
}

/// Break: take GitHub's slowness for a read that asks for too much, and no log warns of it.
#[test]
fn pages_that_come_too_slowly_are_no_fault_of_the_read() {
    let clock = Hands::at(noon());
    let gh = Slow(Pages::of(3), clock.clone());
    let reads = OwnersGh::of(gh, clock, "gh".into(), "/".into());
    let all = read("api repos/ada/company/pulls --paginate").expect("a read");
    let late = reads.read(&all, on_ada).expect_err("more pages");
    assert!(matches!(late, ReadError::Slow(1)), "{late}");
    assert!(!late.denied());
}

/// Break: let reads hold every connection of the daemon, or keep the place of one that ended.
#[test]
fn reads_leave_the_daemon_places_for_all_else() {
    let gate = Arc::new(Barrier::new(AT_ONCE + 1));
    let reads = OwnersGh::of(
        Gate(gate.clone()),
        Hands::at(noon()),
        "gh".into(),
        "/".into(),
    );
    let (held, free) = (
        read("pr view 9").expect("a read"),
        read("pr view 1").expect("a read"),
    );
    thread::scope(|scope| {
        let running: Vec<_> = (0..AT_ONCE)
            .map(|_| scope.spawn(|| reads.read(&held, on_ada).is_ok()))
            .collect();
        gate.wait();
        let more = reads.read(&free, on_ada);
        gate.wait();
        assert!(matches!(more, Err(ReadError::AtOnce)), "{more:?}");
        for one in running {
            assert!(one.join().expect("a read"));
        }
    });
    assert!(reads.read(&free, on_ada).is_ok());
}

/// `--jq` prints the environment. Break: run gh with the daemon's own, or with a token there.
#[test]
fn gh_s_environment_is_the_same_for_all() {
    let gh = Gh::of("private", b"");
    let reads = gh.owners(Hands::at(noon()));
    reads
        .read(&read("pr view 9").expect("a read"), on_ada)
        .expect("an answer");
    let env = gh.env.lock().expect("the environments").join("\n");
    assert!(!env.contains("TOKEN") && !env.contains("CARGO"), "{env}");
}

#[test]
fn what_is_no_text_is_not_given() {
    let gh = Gh::of("private", &[0xff, 0xfe]);
    let given = gh
        .owners(Hands::at(noon()))
        .read(&read("pr view 9").expect("a read"), on_ada);
    assert!(matches!(given, Err(ReadError::NoText)), "{given:?}");
}

/// Break: leave out one of the parts of a repository that members read.
#[test]
fn a_repository_is_read_in_these_parts() {
    for part in [
        "pulls",
        "pulls/9/comments",
        "issues/9/timeline",
        "issues/comments",
        "commits/a/check-runs",
        "commits/a/status",
        "compare/a...b",
        "contents/src/a.rs",
        "git/ref/heads/a/b",
        "tags",
        "branches/a%2Fb",
        "branches/a/protection",
        "releases/latest",
        "releases/assets/1",
        "labels",
        "milestones",
        "readme",
        "actions/runs",
        "actions/runs/1",
        "actions/runs/1/jobs",
        "actions/runs/1/attempts/2/jobs",
        "actions/jobs/1",
        "actions/workflows/ci.yml/runs",
        "check-runs/1/annotations",
        "check-suites/1",
        "statuses/a",
        "rulesets/1",
        "rules/branches/main",
        "environments",
        "environments/e",
        "deployments/1/statuses",
        "activity?ref=refs/heads/a",
        "attestations/sha256:a",
        "immutable-releases",
    ] {
        let route = format!("api repos/o/r/{part}");
        assert!(read(&route).is_ok(), "{route}: {:?}", read(&route));
    }
}

#[test]
fn a_read_says_whose_data_it_shows() {
    let whose = |line: &str| read(line).expect("a read").whose().clone();
    assert_eq!(
        whose("api repos/O/R/pulls"),
        Of::Repo("o/r".parse().expect("a repository"))
    );
    assert_eq!(whose("api users/ADA"), Of::Account("ada".to_owned()));
    assert_eq!(whose("api rate_limit"), Of::Nobody);
}
