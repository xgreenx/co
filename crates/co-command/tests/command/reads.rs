//! A member's reads on the owner's login: which words are one, how gh gets them, and what the daemon gives.

use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use co_command::reads::{
    AT_ONCE, Answered, Here, MOST, NoRead, Of, Over, OwnersGh, Read, ReadError, ReadLimits, Shown,
};
use co_core::{Clock, Command, CommandRunner, Done, Repo, RunError};
use co_fixtures::clock::Hands;
use jiff::{SignedDuration, Timestamp};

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
        ("pr view https://github.com/o/r/pull/9/files", "pr view --repo=o/r -- 9"),
        (
            "pr view -R a/b https://github.com/o/r/pull/9",
            "pr view --repo=o/r -- 9",
        ),
        ("pr checks 9 --required", "pr checks --repo=ada/company --required -- 9"),
        (
            "pr list -L5 -s=all --search is:open~oven",
            "pr list --repo=ada/company --limit=5 --state=all --search=is:open oven",
        ),
        ("issue view 4 -c", "issue view --repo=ada/company --comments -- 4"),
        ("release view", "release view --repo=ada/company"),
        (
            "release view pkg/v1.2.0-rc.1",
            "release view --repo=ada/company -- pkg/v1.2.0-rc.1",
        ),
        ("pr view #9", "pr view --repo=ada/company -- #9"),
        ("pr view feat/oven_2", "pr view --repo=ada/company -- feat/oven_2"),
        ("release list -R https://github.com/o/r", "release list --repo=o/r"),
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
        assert_eq!(serde_json::from_str::<Read>(&sent).expect("a read"), read, "{asked}");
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
    /// What is left of the login's limits, and how often that was asked.
    left: Arc<Mutex<(u32, u32, usize)>>,
}

impl Gh {
    fn of(visibility: &'static str, out: &[u8]) -> Gh {
        Gh {
            started: Arc::default(),
            env: Arc::default(),
            visibility,
            out: out.to_owned(),
            left: Arc::new(Mutex::new((5000, 5000, 0))),
        }
    }

    fn started(&self) -> Vec<String> {
        self.started.lock().expect("the calls").clone()
    }
}

impl CommandRunner for Gh {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let line = command.argv().join(" ");
        if line.ends_with(" rate_limit") {
            let mut left = self.left.lock().expect("the limits");
            left.2 += 1;
            let (core, graphql, _) = *left;
            let reset = noon().as_second() + 600;
            return Ok(Done {
                program: "gh".to_owned(),
                code: Some(0),
                signal: None,
                stdout: format!(
                    r#"{{"core":{{"remaining":{core},"reset":{reset}}},"graphql":{{"remaining":{graphql},"reset":{reset}}},"search":{{}}}}"#
                )
                .into_bytes(),
                stderr: Vec::new(),
            });
        }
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

fn owners(gh: &Gh, clock: impl Clock) -> OwnersGh<Gh, impl Clock> {
    OwnersGh::of(gh.clone(), clock, "/bin/gh".into(), "/home/ada".into())
}

/// Limits that a read past them ends at.
const STOPS: ReadLimits = ReadLimits {
    an_hour: 50,
    left: 1000,
    stops: true,
};

/// The App is on ada's account alone.
fn on_ada(account: &str) -> bool {
    account == "ada"
}

#[test]
fn a_member_gets_what_gh_prints_and_its_exit_code() {
    let gh = Gh::of("private", b"open\n");
    let shown = owners(&gh, Hands::at(noon())).read("dev-1", &read("pr view 9").expect("a read"), STOPS, on_ada);
    let shown = shown.expect("an answer").shown;
    let printed = Shown {
        out: "open\n".to_owned(),
        err: "said\n".to_owned(),
        code: 8,
        told: None,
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
    let refused = owners(&closed, Hands::at(noon())).read("dev-1", &elsewhere, STOPS, on_ada);
    assert!(matches!(refused, Err(ReadError::Private(_))), "{refused:?}");
    assert_eq!(closed.started().len(), 1, "the read itself did not run");
    let account =
        owners(&closed, Hands::at(noon())).read("dev-1", &read("repo list o").expect("a read"), STOPS, on_ada);
    assert!(matches!(account, Err(ReadError::Outside(_))), "{account:?}");

    let clock = Hands::at(noon());
    let reads = owners(&open, clock.clone());
    for calls in [2, 3] {
        reads.read("dev-1", &elsewhere, STOPS, on_ada).expect("an answer");
        assert_eq!(open.started().len(), calls);
    }
    clock.pass(SignedDuration::from_hours(1));
    reads.read("dev-1", &elsewhere, STOPS, on_ada).expect("an answer");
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
        let refused = reads.read("dev-1", &elsewhere, STOPS, on_ada).expect_err("a refusal");
        assert_eq!(matches!(refused, ReadError::Private(_)), private, "{refused}");
        assert_eq!(refused.to_string().contains("HTTP 502"), !private, "{refused}");
    }
}

/// Break: count each member's reads in one.
#[test]
fn a_member_has_so_many_reads_in_an_hour() {
    let (gh, clock) = (Gh::of("private", b""), Hands::at(noon()));
    let reads = owners(&gh, clock.clone());
    let one = read("pr view 9").expect("a read");
    for _ in 0..STOPS.an_hour {
        reads.read("dev-1", &one, STOPS, on_ada).expect("an answer");
    }
    let spent = reads.read("dev-1", &one, STOPS, on_ada);
    let next = noon() + SignedDuration::from_hours(1);
    assert!(
        matches!(spent, Err(ReadError::Over(Over::Hour { until, .. })) if until == next),
        "{spent:?}"
    );
    reads.read("dev-2", &one, STOPS, on_ada).expect("another member's");
    clock.pass(SignedDuration::from_hours(1));
    reads.read("dev-1", &one, STOPS, on_ada).expect("an hour later");
}

/// Break: refuse a read where the settings only tell, or tell a lead at each one or of one member alone.
#[test]
fn past_a_limit_a_read_runs_and_a_lead_hears_of_the_member_once_an_hour() {
    let tells = ReadLimits { stops: false, ..STOPS };
    let one = read("pr view 9").expect("a read");
    let hour = SignedDuration::from_hours(1);
    for left in [5000, STOPS.left - 1] {
        let (gh, clock) = (Gh::of("private", b""), Hands::at(noon()));
        gh.left.lock().expect("the limits").0 = left;
        let reads = owners(&gh, clock.clone());
        let ran = |member| reads.read(member, &one, tells, on_ada).expect("an answer");
        if left == 5000 {
            for _ in 0..STOPS.an_hour {
                assert_eq!(ran("dev-1").shown.told, None);
                assert_eq!(ran("dev-2").lead, None);
            }
        }
        for member in ["dev-1", "dev-2"] {
            let (first, second) = (ran(member), ran(member));
            let over = first.lead.expect("a lead hears");
            assert_eq!(matches!(over, Over::Hour { .. }), left == 5000, "{over}");
            assert_eq!(first.shown.told, Some(over.to_string()));
            assert_eq!((second.shown.told, second.lead), (Some(over.to_string()), None));
        }
        clock.pass(hour);
        assert_eq!(ran("dev-1").shown.told, None, "its hour and the login's are new");
    }

    let (gh, clock) = (Gh::of("private", b""), Hands::at(noon()));
    let reads = owners(&gh, clock.clone());
    let none = ReadLimits { an_hour: 0, ..tells };
    let hears = || {
        reads
            .read("dev-1", &one, none, on_ada)
            .expect("an answer")
            .lead
            .is_some()
    };
    assert_eq!((hears(), hears()), (true, false));
    clock.pass(hour);
    assert_eq!((hears(), hears()), (true, false));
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

/// Break: count a list as one read, whatever it asks for.
#[test]
fn a_long_list_counts_its_pages() {
    let gh = Gh::of("private", b"");
    let reads = owners(&gh, Hands::at(noon()));
    let list = |limit: usize| read(&format!("pr list --limit {limit}")).expect("a read");
    for _ in 0..STOPS.an_hour / 10 {
        reads.read("dev-1", &list(MOST), STOPS, on_ada).expect("an answer");
    }
    assert!(matches!(
        reads.read("dev-1", &list(1), STOPS, on_ada),
        Err(ReadError::Over(Over::Hour { .. }))
    ));
    for _ in 0..STOPS.an_hour {
        reads.read("dev-2", &list(100), STOPS, on_ada).expect("an answer");
    }
    // gh takes the last of several.
    let twice = read(&format!("pr list --limit 1 --limit {MOST}")).expect("a read");
    for _ in 0..STOPS.an_hour / 10 {
        reads.read("dev-3", &twice, STOPS, on_ada).expect("an answer");
    }
    assert!(reads.read("dev-3", &twice, STOPS, on_ada).is_err());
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
        let mut stdout = "{}".to_owned();
        if !line.ends_with(" rate_limit") {
            started.push(line);
            let page = started.len();
            let link = |page: usize, rel: &str| {
                format!("<https://api.github.com/repositories/1/pulls?per_page=100&page={page}>; rel=\"{rel}\"")
            };
            let mut links = vec![link(1, "prev")];
            links.extend((page < self.all).then(|| link(page + 1, "next")));
            let links = links.join(", ");
            stdout = format!("HTTP/2.0 200 OK\r\nLink: {links}\r\nX-Other: 1\r\n\r\n[{page},\"]\"]");
        }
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
        let shown = reads.read("dev-1", &read(line).expect("a read"), STOPS, on_ada);
        gh.started.lock().expect("the calls").drain(..).for_each(drop);
        shown.expect("an answer").shown.out
    };
    let asked = "api repos/ada/company/pulls?state=all&per_page=1 --paginate -X GET -f base=main -f per_page=2";
    reads
        .read("dev-1", &read(asked).expect("a read"), STOPS, on_ada)
        .expect("an answer");
    let first = "gh api --method=GET --raw-field=base=main --include -- repos/ada/company/pulls?state=all&per_page=100";
    let next = |page| format!("gh api --method=GET --include -- repos/ada/company/pulls?per_page=100&page={page}");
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

/// Break: go on for as long as GitHub names a next page, count such a read as one, or give a part of the list as all.
#[test]
fn a_route_with_too_many_pages_ends_at_the_most_and_counts_each() {
    let gh = Pages::of(usize::MAX);
    let reads = OwnersGh::of(gh.clone(), Hands::at(noon()), "gh".into(), "/".into());
    let all = read("api repos/ada/company/pulls --paginate").expect("a read");
    let one = read("api repos/ada/company/pulls").expect("a read");
    let more = reads.read("dev-1", &all, STOPS, on_ada);
    assert!(matches!(more, Err(ReadError::More)), "{more:?}");
    let pages = MOST / 100;
    assert_eq!(gh.started.lock().expect("the calls").len(), pages);
    for _ in pages..STOPS.an_hour {
        reads.read("dev-1", &one, STOPS, on_ada).expect("an answer");
    }
    assert!(matches!(
        reads.read("dev-1", &one, STOPS, on_ada),
        Err(ReadError::Over(Over::Hour { .. }))
    ));
}

/// A gh whose look at the login's limit never ends in time.
#[derive(Clone, Default)]
struct NoLook(Arc<Mutex<Vec<String>>>);

impl CommandRunner for NoLook {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let line = command.argv().join(" ");
        let look = line.ends_with(" rate_limit");
        self.0.lock().expect("the calls").push(line);
        match look {
            true => Err(RunError::Timeout {
                program: "gh".to_owned(),
                deadline: command.deadline(),
            }),
            false => Ok(Done {
                program: "gh".to_owned(),
                code: Some(0),
                signal: None,
                stdout: Vec::new(),
                stderr: Vec::new(),
            }),
        }
    }
}

/// Break: refuse a read whose look failed, or look again at each.
#[test]
fn a_look_at_the_limit_that_fails_holds_nobody() {
    let (gh, one) = (NoLook::default(), read("pr view 9").expect("a read"));
    let reads = OwnersGh::of(gh.clone(), Hands::at(noon()), "gh".into(), "/".into());
    for _ in 0..3 {
        reads.read("dev-1", &one, STOPS, on_ada).expect("an answer");
    }
    let started = gh.0.lock().expect("the calls");
    let looks = started.iter().filter(|line| line.ends_with(" rate_limit")).count();
    assert_eq!((looks, started.len() - looks), (1, 3), "{started:?}");
}

/// Break: look at one of the two limits alone, ask for them at each read, or keep them for good.
#[test]
fn members_leave_the_login_what_merges_need() {
    let one = read("pr view 9").expect("a read");
    for (core, graphql) in [(STOPS.left - 1, 5000), (5000, STOPS.left - 1)] {
        let (gh, clock) = (Gh::of("private", b""), Hands::at(noon()));
        let reads = owners(&gh, clock.clone());
        for _ in 0..3 {
            reads.read("dev-1", &one, STOPS, on_ada).expect("an answer");
        }
        let left = |core, graphql| {
            let mut left = gh.left.lock().expect("the limits");
            (left.0, left.1) = (core, graphql);
            left.2
        };
        assert_eq!(left(core, graphql), 1, "it was asked once for the three");
        clock.pass(SignedDuration::from_mins(1));
        let refused = reads.read("dev-1", &one, STOPS, on_ada).expect_err("a refusal");
        assert!(matches!(refused, ReadError::Over(Over::Left { .. })), "{refused}");
        let own = reads.call("dev-1", STOPS).expect_err("a refusal");
        assert!(matches!(own, ReadError::Over(Over::Left { .. })), "{own}");
        let told = reads.call("dev-1", ReadLimits::default()).expect("it goes on");
        assert!(matches!(told, Some(Over::Left { .. })), "{told:?}");
        let rate = read("api rate_limit").expect("a read");
        assert!(
            reads.read("dev-1", &rate, STOPS, on_ada).is_ok(),
            "the limit itself is shown"
        );
        left(5000, 5000);
        clock.pass(SignedDuration::from_mins(1));
        reads.read("dev-1", &one, STOPS, on_ada).expect("an answer");
    }
}

/// Break: let a member hold every connection of the daemon, or count a read that ended.
#[test]
fn a_member_s_reads_run_a_few_at_once() {
    let gate = Arc::new(Barrier::new(AT_ONCE + 1));
    let reads = OwnersGh::of(Gate(gate.clone()), Hands::at(noon()), "gh".into(), "/".into());
    let (held, free) = (read("pr view 9").expect("a read"), read("pr view 1").expect("a read"));
    thread::scope(|scope| {
        let running: Vec<_> = (0..AT_ONCE)
            .map(|_| scope.spawn(|| reads.read("dev-1", &held, STOPS, on_ada).is_ok()))
            .collect();
        gate.wait();
        let more = reads.read("dev-1", &free, STOPS, on_ada);
        let another = reads.read("dev-2", &free, STOPS, on_ada);
        gate.wait();
        assert!(matches!(more, Err(ReadError::AtOnce)), "{more:?}");
        assert!(another.is_ok(), "{another:?}");
        for one in running {
            assert!(one.join().expect("a read"));
        }
    });
    assert!(reads.read("dev-1", &free, STOPS, on_ada).is_ok());
}

/// `--jq` prints the environment. Break: run gh with the daemon's own, or with a token there.
#[test]
fn gh_s_environment_is_the_same_for_all() {
    let gh = Gh::of("private", b"");
    let reads = owners(&gh, Hands::at(noon()));
    reads
        .read("dev-1", &read("pr view 9").expect("a read"), STOPS, on_ada)
        .expect("an answer");
    let env = gh.env.lock().expect("the environments").join("\n");
    assert!(!env.contains("TOKEN") && !env.contains("CARGO"), "{env}");
}

#[test]
fn what_is_no_text_is_not_given() {
    let gh = Gh::of("private", &[0xff, 0xfe]);
    let given = owners(&gh, Hands::at(noon())).read("dev-1", &read("pr view 9").expect("a read"), STOPS, on_ada);
    assert!(matches!(given, Err(ReadError::NoText)), "{given:?}");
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
