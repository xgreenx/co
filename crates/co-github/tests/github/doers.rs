//! A merge and an approval, each started once by its doer and then read from GitHub.

use co_fixtures::github::{
    APP_LOGIN,
    BOT_LOGIN,
};
use std::{
    collections::BTreeSet,
    fs::{
        self,
        File,
        Permissions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        ErrorKind,
    },
    num::NonZeroU32,
    os::unix::fs::{
        PermissionsExt,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Approvals,
    At,
    Build,
    Config,
    Doer,
    ProgramSetup,
    PullRequestRef,
    Repo,
    SearchFolder,
    Sha,
};
use co_fixtures::{
    Program,
    clock::StoppedAt,
    github::{
        Answer,
        OWNER_LOGIN,
        ScriptedGh,
    },
    settings::without,
};
use co_github::{
    Act,
    ActError,
    Acting,
    Answers,
    AppSignIn,
    AskAgain,
    Before,
    Ci,
    Doers,
    Gh,
    GitHub as _,
    GitHubError,
    HeldBack,
    MergeMethod,
    Programs,
    Seen,
    TellsChecks,
    WaitsOn,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::sha;

mod releases;
mod runs;

const PR: &str = "https://github.com/acme/site/pull/12";
const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const OTHER: &str = "6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d";
const START: &str = "2026-12-03T08:00:00Z";
/// Ten minutes and a second after [`START`].
const LATE: &str = "2026-12-03T08:10:01Z";

/// The App, with a token or why it has none.
struct App(Result<&'static str, ErrorKind>);

impl AppSignIn for App {
    type Error = io::Error;

    fn token(&self, _: &Repo) -> io::Result<String> {
        self.0.map(str::to_owned).map_err(io::Error::from)
    }

    fn unanswered(error: &io::Error) -> bool {
        error.kind() == ErrorKind::TimedOut
    }
}

/// A company with the programs' folder and the locks, and a `gh`.
struct Company {
    home: TempDir,
    approvals: Approvals,
    gh: Gh,
    app: App,
    setup: ProgramSetup,
    now: &'static str,
    waits: Duration,
}

impl Company {
    fn new(gh: Gh) -> Company {
        let home = TempDir::new().expect("a home");
        let acts = home.path().join("acts");
        fs::create_dir(&acts).expect("the programs' folder");
        fs::set_permissions(acts, Permissions::from_mode(0o755))
            .expect("its permissions");
        Company {
            home,
            approvals: Config::load(&Build::compiled())
                .expect("the build's files")
                .approvals,
            gh,
            app: App(Ok("made-up")),
            setup: ProgramSetup::default(),
            now: START,
            waits: Duration::ZERO,
        }
    }

    /// Its program `deploy`, a shell script that runs `text`.
    fn program(&self, text: &str) -> PathBuf {
        let file = self.home.path().join("acts/deploy");
        file.script(&format!("#!/bin/sh\n{text}\n"))
            .expect("the program");
        file
    }

    fn doers(&self) -> Doers<'_, App, StoppedAt> {
        Doers {
            github: &self.gh,
            app: App(self.app.0),
            programs: Programs {
                folder: self.home.path().join("acts"),
                home: self.home.path().to_owned(),
                setup: self.setup.clone(),
                approvals: self.approvals.clone(),
            },
            locks: self.home.path().join("locks"),
            again: AskAgain {
                times: 1,
                apart: Duration::ZERO,
            },
            waits: self.waits,
            clock: StoppedAt(self.now.parse().expect("a time")),
        }
    }
}

fn doer(text: &str) -> Doer {
    text.parse().expect("a doer")
}

fn merge() -> Act {
    Act::Merge {
        pr: PR.parse().expect("a pull request"),
        head: sha(HEAD),
        base: "main".into(),
        how: MergeMethod::Squash,
        approves: false,
    }
}

fn approve() -> Act {
    Act::Approve {
        pr: PR.parse().expect("a pull request"),
        head: sha(HEAD),
    }
}

/// What stood before a start at [`START`] by `by`.
fn before(by: &str) -> Before {
    Before {
        at: START.parse::<Timestamp>().map(At::from).expect("a time"),
        by: Some(by.into()),
        program: false,
        newest: Some(40),
        approvals: Vec::new(),
        base: Some("main".into()),
        draft: false,
        pressed: false,
    }
}

/// [`before`] by the owner, on a draft.
fn before_a_draft() -> Before {
    Before {
        draft: true,
        ..before(OWNER_LOGIN)
    }
}

/// The pull request at `head` into `base`, open or merged by `by`.
fn pull(head: &str, base: &str, by: Option<&str>) -> Answer {
    let (state, merged) = if by.is_some() {
        ("closed", true)
    } else {
        ("open", false)
    };
    let by = by.map_or("null".into(), |by| {
        format!(r#"{{"login":"{by}","type":"User"}}"#)
    });
    Answer::ok(format!(
        r#"{{"state":"{state}","merged":{merged},"merged_by":{by},"head":{{"sha":"{head}"}},"base":{{"ref":"{base}"}},
            "mergeable_state":"clean","draft":false,"node_id":"PR_12"}}"#
    ))
}

fn open() -> Answer {
    pull(HEAD, "main", None)
}

/// The commit `sha`, as a branch or a tag ends at it.
fn commit(sha: &str) -> Answer {
    Answer::ok(format!(r#"{{"sha":"{sha}"}}"#))
}

/// [`open`], where GitHub calls its merge `state`.
fn mergeable(state: &str) -> Answer {
    let Answer { stdout, .. } = open();
    Answer::ok(stdout.replace(r#""clean""#, &format!("{state:?}")))
}

/// [`open`], as a draft.
fn draft() -> Answer {
    let Answer { stdout, .. } = mergeable("draft");
    Answer::ok(stdout.replace(r#""draft":false"#, r#""draft":true"#))
}

/// The checks at `head`, one of which, `ci`, stands at `state`, or none; the base branch requires `required`.
fn checks(head: &str, state: Option<&str>, required: &[&str]) -> Answer {
    let rollup = state.map_or("null".into(), |state| {
        format!(
            r#"{{"state":"{state}","contexts":{{"nodes":[
                {{"__typename":"StatusContext","context":"ci","state":"{state}"}}]}}}}"#
        )
    });
    let required: Vec<String> = required
        .iter()
        .map(|name| format!(r#"{{"context":"{name}"}}"#))
        .collect();
    Answer::ok(format!(
        r#"{{"data":{{"p0":{{"pullRequest":{{"url":"{PR}","headRefName":"new","baseRefName":"main","title":"A deal","changedFiles":3,"additions":10,"deletions":2,
            "baseRef":{{"rules":{{"nodes":[{{"parameters":{{"requiredStatusChecks":[{}]}}}}]}}}},
            "isCrossRepository":false,"author":null,"isDraft":false,
            "head":{{"nodes":[{{"commit":{{"oid":"{head}","statusCheckRollup":{rollup}}}}}]}}}}}}}}}}"#,
        required.join(",")
    ))
}

/// Keeps that the checks passed.
struct KeptPassed(ScriptedGh);

impl TellsChecks for KeptPassed {
    fn checks(&self, prs: &[PullRequestRef]) -> Option<Result<Answers<Ci>, GitHubError>> {
        Some(self.0.gh().checks(prs))
    }
}

/// [`checks`] where the one that the base branch requires passed.
fn passed() -> Answer {
    checks(HEAD, Some("SUCCESS"), &["ci"])
}

/// The pull request's reviews: one approval, GitHub's number `id`, at `head` by `by`.
fn approved(id: u64, head: &str, by: &str) -> Answer {
    signed(id, head, by, "")
}

/// The same with the text `body`.
fn signed(id: u64, head: &str, by: &str, body: &str) -> Answer {
    Answer::ok(format!("[{}]", review(id, head, by, body)))
}

/// One approval in GitHub's list of them.
fn review(id: u64, head: &str, by: &str, body: &str) -> String {
    format!(
        r#"{{"id":{id},"user":{{"login":"{by}","type":"User"}},"commit_id":"{head}","state":"APPROVED","body":"{body}",
            "submitted_at":"2026-12-03T08:00:05Z","author_association":"MEMBER"}}"#
    )
}

/// The text of an approval that the company gave of `head`.
fn by_company(head: &str) -> String {
    format!("Approved at {head} by the company agent.")
}

/// Break: merge whatever the pull request ends at, without `sha`.
#[test]
fn the_owners_account_merges_at_the_head_that_was_named() {
    let merged = pull(HEAD, "main", Some(OWNER_LOGIN));
    let script =
        ScriptedGh::new(&[open(), open(), passed(), open(), Answer::ok("{}"), merged]);
    let company = Company::new(script.gh());
    let (doers, owner) = (company.doers(), doer("owner"));
    let before = doers.before(&merge(), &owner, false).expect("it can start");
    assert_eq!(
        (before.by.as_deref(), before.base.as_deref()),
        (Some(OWNER_LOGIN), Some("main"))
    );
    let done = Seen::Done {
        link: Some(PR.into()),
        by: Some(OWNER_LOGIN.to_owned()),
    };
    assert_eq!(doers.start(&merge(), &owner, &before), done);
    let call = [
        "api",
        "-X",
        "PUT",
        "repos/acme/site/pulls/12/merge",
        "--input",
        "-",
    ];
    assert_eq!(script.calls()[4], call);
    assert_eq!(
        script.body(5),
        format!(r#"{{"sha":"{HEAD}","merge_method":"squash"}}"#)
    );
}

/// [`open`], opened by the account `login` of this `kind`, GitHub's number 7.
fn opened(login: &str, kind: &str) -> Answer {
    let Answer { stdout, .. } = open();
    let user =
        format!(r#""user":{{"login":"{login}","type":"{kind}","id":7}},"node_id""#);
    Answer::ok(stdout.replace(r#""node_id""#, &user))
}

/// What GitHub would write below the title of a squash into `base`.
fn squash_text(body: &str, base: &str) -> Answer {
    let body = body.replace('\n', "\\n");
    Answer::ok(format!(
        r#"{{"data":{{"node":{{"baseRefName":"{base}","viewerMergeBodyText":"{body}"}}}}}}"#
    ))
}

/// Breaks, each in turn: write no text; add the line where it stands; sign for a person; leave out the empty line after
/// a sentence, or put one between two lines of the end.
#[test]
fn a_squash_of_a_request_that_the_app_opened_is_signed_off_by_it() {
    let app = format!(
        "Signed-off-by: {name} <7+{name}@users.noreply.github.com>",
        name = BOT_LOGIN
    );
    let person = "Signed-off-by: Ann <ann@example.com>";
    let merges = |how: MergeMethod, login: &str, kind: &str, body: Option<&str>| {
        let act = Act::Merge {
            pr: PR.parse().expect("a pull request"),
            head: sha(HEAD),
            base: "main".into(),
            how,
            approves: false,
        };
        let mut answers = vec![open(), passed(), opened(login, kind)];
        answers.extend(body.map(|body| squash_text(body, "main")));
        answers.extend([Answer::ok("{}"), pull(HEAD, "main", Some(OWNER_LOGIN))]);
        let script = ScriptedGh::new(&answers);
        let company = Company::new(script.gh());
        let seen = company
            .doers()
            .start(&act, &doer("owner"), &before(OWNER_LOGIN));
        assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
        script.body(answers.len() - 1)
    };
    let body = |how: &str, text: Option<String>| {
        let text = text
            .map(|text| format!(r#","commit_message":"{}""#, text.replace('\n', "\\n")));
        format!(
            r#"{{"sha":"{HEAD}","merge_method":"{how}"{}}}"#,
            text.unwrap_or_default()
        )
    };
    for (written, signed) in [
        ("", Some(app.clone())),
        ("Why.", Some(format!("Why.\n\n{app}"))),
        (person, Some(format!("{person}\n{app}"))),
        (&format!("Why.\n\n{app}"), None),
        (&format!("* one\n\n{app}\n\n* two\n\n{person}"), None),
    ] {
        let sent = merges(MergeMethod::Squash, BOT_LOGIN, "Bot", Some(written));
        assert_eq!(sent, body("squash", signed), "{written:?}");
    }
    let own_words = [
        (MergeMethod::Squash, "ann", "User", "squash"),
        (MergeMethod::Squash, "helper[bot]", "Bot", "squash"),
        (MergeMethod::Rebase, BOT_LOGIN, "Bot", "rebase"),
        (MergeMethod::Merge, BOT_LOGIN, "Bot", "merge"),
    ];
    for (how, login, kind, name) in own_words {
        assert_eq!(merges(how, login, kind, None), body(name, None), "{login}");
    }
}

/// GitHub gave this answer for a merged request; only its names and words were changed. Breaks, each in turn: read the
/// branch or the text from another field.
#[test]
fn the_text_and_the_branch_of_a_squash_read_as_github_gives_them() {
    for (base, goes) in [("main", true), ("next", false)] {
        let squash = include_str!("fixtures/squash.json");
        let squash = squash.replace(r#""main""#, &format!(r#""{base}""#));
        let script = ScriptedGh::new(&[
            open(),
            passed(),
            opened(BOT_LOGIN, "Bot"),
            Answer::ok(squash),
            Answer::ok("{}"),
            pull(HEAD, "main", Some(OWNER_LOGIN)),
        ]);
        let company = Company::new(script.gh());
        let seen = company
            .doers()
            .start(&merge(), &doer("owner"), &before(OWNER_LOGIN));
        assert_eq!(matches!(seen, Seen::Done { .. }), goes, "{base}: {seen:?}");
        assert_eq!(script.writes(), usize::from(goes), "{base}");
        if goes {
            let sent = script.body(5);
            let end = format!(
                r"Co-authored-by: Ann <ann@example.com>\nSigned-off-by: {BOT_LOGIN} <7+{BOT_LOGIN}@users.noreply.github.com>"
            );
            assert!(
                sent.contains(r"* fix: close the gate\n\nIt stood open."),
                "{sent}"
            );
            assert!(sent.contains(&end), "{sent}");
        }
    }
}

/// Break: merge with GitHub's own text where it can't be read, and the main branch turns red.
#[test]
fn a_squash_whose_text_cant_be_read_isnt_sent() {
    let failed = Answer::failed("gh: Bad gateway (HTTP 502)");
    let script =
        ScriptedGh::new(&[open(), passed(), opened(BOT_LOGIN, "Bot"), failed, open()]);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&merge(), &doer("owner"), &before(OWNER_LOGIN));
    assert!(!matches!(seen, Seen::Done { .. }), "{seen:?}");
    assert_eq!(script.writes(), 0);
}

/// GitHub calls each of these mergeable, as it does for an account that the rule doesn't bind. Breaks, each in turn: ask
/// GitHub's word alone, and it merges past the check; hold the owner's press to it too; or refuse where nothing is
/// required; or believe what is kept of the checks, which GitHub may have moved since.
#[test]
fn a_merge_that_nobody_pressed_needs_each_required_check() {
    let (act, owner) = (merge(), doer("owner"));
    let ci = &["ci"][..];
    for (why, answer, goes) in [
        ("passed", passed(), true),
        (
            "nothing is required",
            checks(HEAD, Some("FAILURE"), &[]),
            true,
        ),
        ("no check at all", checks(HEAD, None, &[]), true),
        ("failed", checks(HEAD, Some("FAILURE"), ci), false),
        ("runs", checks(HEAD, Some("PENDING"), ci), false),
        ("none ran", checks(HEAD, None, ci), false),
        (
            "another one is missing",
            checks(HEAD, Some("SUCCESS"), &["ci", "docs"]),
            false,
        ),
        ("another commit", checks(OTHER, Some("SUCCESS"), ci), false),
        (
            "no answer",
            Answer::failed("gh: Bad gateway (HTTP 502)"),
            false,
        ),
    ] {
        let merged = pull(HEAD, "main", Some(OWNER_LOGIN));
        let script = ScriptedGh::new(&[open(), answer, open(), Answer::ok("{}"), merged]);
        let kept = Arc::new(KeptPassed(ScriptedGh::new(&[passed()])));
        let company = Company::new(script.gh().checked_by(kept));
        let seen = company.doers().start(&act, &owner, &before(OWNER_LOGIN));
        assert_eq!(matches!(seen, Seen::Done { .. }), goes, "{why}: {seen:?}");
        assert_eq!(script.writes(), usize::from(goes), "{why}");
    }
    let pressed = Before {
        pressed: true,
        ..before(OWNER_LOGIN)
    };
    let merged = pull(HEAD, "main", Some(OWNER_LOGIN));
    let script = ScriptedGh::new(&[open(), open(), Answer::ok("{}"), merged]);
    let company = Company::new(script.gh());
    let seen = company.doers().start(&act, &owner, &pressed);
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
}

/// Break: run `gh` without the App's token, and a member's approval is the owner's.
#[test]
fn the_app_approves_on_its_own_sign_in() {
    let folder = TempDir::new().expect("a folder");
    let gh = folder.path().join("gh");
    let Answer { stdout: pull, .. } = open();
    gh.stand_in(&format!(
        "#!/bin/sh\ncase \"$*\" in\n*-X*) printf %s \"$GH_TOKEN\" > '{}/token'; echo '{{}}' ;;\n*reviews*) echo '[]' \
         ;;\n*) echo '{pull}' ;;\nesac\n",
        folder.path().display()
    ))
    .expect("a gh");
    let company = Company::new(Gh::new(gh));
    let (doers, app) = (company.doers(), doer("app"));
    let before = doers.before(&approve(), &app, false).expect("it can start");
    assert_eq!(before.by.as_deref(), Some(APP_LOGIN));
    let seen = doers.start(&approve(), &app, &before);
    assert!(
        matches!(seen, Seen::Unknown { until: Some(_), .. }),
        "{seen:?}"
    );
    let token = fs::read_to_string(folder.path().join("token")).expect("the write ran");
    assert_eq!(token, "made-up");
}

/// Breaks: post a comment that is there; take one from before the start, or somebody else's with the same words, for it; or post anew after
/// a stop.
#[test]
fn a_comment_is_found_again_and_posted_once() {
    let says = |id: u32, by: &str| {
        format!(
            r#"{{"html_url":"{PR}#issuecomment-{id}","user":{{"login":"{by}","type":"Bot"}},"created_at":"2026-12-03T08:00:05Z",
                "updated_at":"2026-12-03T08:00:05Z","author_association":"NONE","body":"Two findings.\r\n\r\nOne is small."}}"#
        )
    };
    let there = |all: &[String]| Answer::ok(format!("[{}]", all.join(",")));
    let act = Act::Comment {
        pr: PR.parse().expect("a pull request"),
        head: sha(HEAD),
        text: "Two findings.\n\nOne is small.\n".to_owned(),
    };
    let old = [says(40, BOT_LOGIN), says(41, "ada")];
    let [first, second] = &old;
    let after = [first.clone(), second.clone(), says(42, BOT_LOGIN)];
    let first = there(&old[..1]);
    let script = ScriptedGh::new(&[
        first,
        there(&old),
        Answer::ok("{}"),
        there(&after),
        there(&after),
        there(&after),
    ]);
    let company = Company::new(script.gh());
    let (doers, app) = (company.doers(), doer("app"));
    let before = doers.before(&act, &app, false).expect("it can start");
    assert_eq!(before.newest, Some(40));
    let done = Seen::Done {
        link: Some(format!("{PR}#issuecomment-42")),
        by: Some(BOT_LOGIN.to_owned()),
    };
    assert_eq!(doers.start(&act, &app, &before), done);
    assert_eq!(doers.seen(&act, &before, None), done);
    assert_eq!(doers.start(&act, &app, &before), done);
    assert_eq!(script.writes(), 1);
}

/// GitHub's call merges over a rule that doesn't bind the account; its button doesn't. Break: leave the rules to the
/// call.
#[test]
fn a_merge_that_a_rule_holds_back_doesnt_start() {
    for state in ["blocked", "behind", "dirty", "unknown", "a new word"] {
        let script = ScriptedGh::new(&[mergeable(state)]);
        let company = Company::new(script.gh());
        let refused = company.doers().before(&merge(), &doer("owner"), false);
        assert!(
            matches!(refused, Err(ActError::Stands(_))),
            "{state}: {refused:?}"
        );
        let seen = company
            .doers()
            .start(&merge(), &doer("owner"), &before(OWNER_LOGIN));
        assert!(matches!(seen, Seen::NotDone { .. }), "{state}: {seen:?}");
        assert_eq!(script.writes(), 0);
    }
    let script = ScriptedGh::new(&[mergeable("blocked"), Answer::ok("[]")]);
    let company = Company::new(script.gh());
    let approval = company.doers().before(&approve(), &doer("owner"), false);
    assert!(
        approval.is_ok(),
        "an approval may be what the rule asks for: {approval:?}"
    );
}

/// GitHub judges the rule. Breaks, each in turn: stop at it, and the owner's press does nothing; let the App or a merge
/// that nobody pressed pass it; let a conflict pass.
#[test]
fn the_owners_press_asks_github_past_a_rule() {
    let (act, owner) = (merge(), doer("owner"));
    for state in ["blocked", "behind"] {
        let held = || mergeable(state);
        let merged = pull(HEAD, "main", Some(OWNER_LOGIN));
        let script = ScriptedGh::new(&[held(), held(), held(), Answer::ok("{}"), merged]);
        let company = Company::new(script.gh());
        let before = company
            .doers()
            .before(&act, &owner, true)
            .expect("it can start");
        let seen = company.doers().start(&act, &owner, &before);
        assert!(matches!(seen, Seen::Done { .. }), "{state}: {seen:?}");
        assert_eq!(script.writes(), 1);

        let script = ScriptedGh::new(&[held()]);
        let company = Company::new(script.gh());
        for (doer, pressed) in [("app", true), ("owner", false)] {
            let refused =
                company
                    .doers()
                    .before(&act, &doer.parse().expect("a doer"), pressed);
            assert!(
                matches!(refused, Err(ActError::Stands(_))),
                "{state}, {doer}: {refused:?}"
            );
        }
    }
}

/// A conflict, a rule that binds the owner's account too, and a GitHub that hasn't worked it out all pass. Breaks, each in
/// turn: end the press there, and the owner has to press again; let the merge that nobody pressed wait too; go on waiting
/// once it merges, for another commit or a closed request.
#[test]
fn the_owners_press_waits_for_what_can_pass() {
    let (act, owner) = (merge(), doer("owner"));
    for (state, for_what) in [
        ("dirty", WaitsOn::Conflict),
        ("unknown", WaitsOn::Github),
        ("blocked", WaitsOn::Rule),
        ("behind", WaitsOn::Rule),
    ] {
        let held = || mergeable(state);
        let refusal = Answer::failed("gh: Repository rule violations found (HTTP 405)");
        let answers = match for_what {
            WaitsOn::Rule => vec![held(), held(), held(), refusal, held(), held()],
            WaitsOn::Conflict | WaitsOn::Github => vec![held()],
        };
        let script = ScriptedGh::new(&answers);
        let company = Company::new(script.gh());
        let before = company
            .doers()
            .before(&act, &owner, true)
            .expect("the press is taken");
        let seen = company.doers().start(&act, &owner, &before);
        assert!(
            matches!(&seen, Seen::Waits { on, .. } if *on == for_what),
            "{state}: {seen:?}"
        );
        assert_eq!(
            script.writes(),
            usize::from(for_what == WaitsOn::Rule),
            "{state}"
        );
        let told =
            matches!(&seen, Seen::Waits { why, .. } if why.contains("rule violations"));
        assert_eq!(told, for_what == WaitsOn::Rule, "{state}: {seen:?}");

        let script = ScriptedGh::new(&[held()]);
        let company = Company::new(script.gh());
        let nobodys = company.doers().before(&act, &owner, false);
        assert!(
            matches!(nobodys, Err(ActError::Stands(_))),
            "{state}: {nobodys:?}"
        );
    }
    let pressed = Before {
        pressed: true,
        ..before(OWNER_LOGIN)
    };
    let other = pull(&"b".repeat(40), "main", None);
    let merged = pull(HEAD, "main", Some(OWNER_LOGIN));
    for (why, answer) in [
        ("it merges", open()),
        ("another commit", other),
        ("it merged", merged),
    ] {
        let script = ScriptedGh::new(&[answer]);
        let company = Company::new(script.gh());
        assert_eq!(company.doers().waits(&act, &pressed), None, "{why}");
    }
    let script = ScriptedGh::new(&[Answer::failed("gh: Bad gateway (HTTP 502)")]);
    let company = Company::new(script.gh());
    let silent = company.doers().waits(&act, &pressed);
    assert!(
        matches!(
            silent,
            Some(HeldBack {
                on: WaitsOn::Github,
                ..
            })
        ),
        "{silent:?}"
    );
}

/// Break: let the merge alone wait, and a press that approves first ends while GitHub gives no answer.
#[test]
fn the_owners_press_starts_while_github_gives_no_answer() {
    let owner = doer("owner");
    for act in [merge(), approve()] {
        let gone = || Answer::failed("gh: Bad gateway (HTTP 502)");
        let script = ScriptedGh::new(&[gone(), gone(), gone()]);
        let company = Company::new(script.gh());
        let before = company
            .doers()
            .before(&act, &owner, true)
            .expect("the press is taken");
        let seen = company.doers().start(&act, &owner, &before);
        assert!(
            matches!(
                seen,
                Seen::Waits {
                    on: WaitsOn::Github,
                    ..
                }
            ),
            "{act:?}: {seen:?}"
        );
        assert_eq!(script.writes(), 0);

        let script = ScriptedGh::new(&[gone()]);
        let company = Company::new(script.gh());
        assert!(
            company.doers().before(&act, &owner, false).is_err(),
            "{act:?}"
        );
    }
}

/// Break: wait at each no of GitHub's while a rule isn't met, and the card names the rule for seven days where the account
/// may not merge at all.
#[test]
fn the_owners_press_ends_at_a_no_that_nothing_clears() {
    for status in [401, 403, 422] {
        let held = || mergeable("blocked");
        let refusal = Answer::failed(format!("gh: Not for this account (HTTP {status})"));
        let script = ScriptedGh::new(&[held(), held(), held(), refusal, held()]);
        let company = Company::new(script.gh());
        let before = company
            .doers()
            .before(&merge(), &doer("owner"), true)
            .expect("the press is taken");
        let seen = company.doers().start(&merge(), &doer("owner"), &before);
        assert!(
            matches!(&seen, Seen::NotDone { why } if why.contains("Not for this account")),
            "{status}: {seen:?}"
        );
    }
}

/// Break: take a used-up rate limit, which comes as a 403, for a no, and the owner has to press again.
#[test]
fn the_owners_press_waits_for_the_end_of_a_rate_limit() {
    for state in ["clean", "blocked"] {
        let held = || mergeable(state);
        let limited = Answer::failed("gh: API rate limit exceeded for user (HTTP 403)");
        let script = ScriptedGh::new(&[held(), held(), held(), limited, held()]);
        let company = Company::new(script.gh());
        let before = company
            .doers()
            .before(&merge(), &doer("owner"), true)
            .expect("the press is taken");
        let seen = company.doers().start(&merge(), &doer("owner"), &before);
        assert!(
            matches!(&seen, Seen::Waits { on: WaitsOn::Github, why } if why.contains("rate limit")),
            "{state}: {seen:?}"
        );
    }
}

/// Break: refuse a draft, and the owner's press on one does nothing; or merge it as it stands, which GitHub refuses.
#[test]
fn a_draft_is_marked_ready_and_then_merged() {
    let merged = pull(HEAD, "main", Some(OWNER_LOGIN));
    let ok = || Answer::ok("{}");
    let script = ScriptedGh::new(&[
        draft(),
        draft(),
        passed(),
        draft(),
        ok(),
        open(),
        ok(),
        merged,
    ]);
    let company = Company::new(script.gh());
    let (doers, owner) = (company.doers(), doer("owner"));
    let before = doers.before(&merge(), &owner, false).expect("it can start");
    let seen = doers.start(&merge(), &owner, &before);
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
    assert_eq!(script.calls()[4][..4], ["api", "-X", "POST", "graphql"]);
    let body = script.body(5);
    assert!(
        body.contains("markPullRequestReadyForReview")
            && body.contains(r#""id":"PR_12""#),
        "{body}"
    );
    assert_eq!(script.writes(), 2);
}

/// GitHub tells what holds a draft back only once it is ready. Break: merge without a second look, and the account passes
/// a rule that doesn't bind it.
#[test]
fn a_draft_that_a_rule_holds_back_is_marked_ready_and_not_merged() {
    let script = ScriptedGh::new(&[
        draft(),
        passed(),
        draft(),
        Answer::ok("{}"),
        mergeable("blocked"),
    ]);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&merge(), &doer("owner"), &before_a_draft());
    let Seen::NotDone { why } = seen else {
        panic!("{seen:?}")
    };
    assert!(
        why.contains("marked ready") && why.contains("GitHub's rules hold it back"),
        "{why}"
    );
    assert_eq!(script.writes(), 1);
}

/// Its author holds it back that way, before the start's own look or right after it. Break: mark ready whatever is a
/// draft at the start, and it merges.
#[test]
fn a_pull_request_made_a_draft_since_the_look_stays_one() {
    for answers in [&[open(), draft()][..], &[open(), open(), passed(), draft()]] {
        let script = ScriptedGh::new(answers);
        let company = Company::new(script.gh());
        let (doers, owner) = (company.doers(), doer("owner"));
        let before = doers.before(&merge(), &owner, false).expect("it can start");
        let seen = doers.start(&merge(), &owner, &before);
        assert!(
            matches!(&seen, Seen::NotDone { why } if why.contains("made a draft since")),
            "{seen:?}"
        );
        assert_eq!(script.writes(), 0);
    }
}

/// Break: hand a program a draft, which nobody marked ready for it.
#[test]
fn a_program_is_handed_no_draft() {
    let script = ScriptedGh::new(&[draft()]);
    let company = Company::new(script.gh());
    company.program("exit 0");
    let refused = company
        .doers()
        .before(&merge(), &doer("program:deploy"), false);
    assert!(
        matches!(&refused, Err(ActError::Stands(why)) if why.contains("draft")),
        "{refused:?}"
    );
}

/// Right after an approval GitHub works the merge out anew. Break: ask once.
#[test]
fn a_merge_github_works_out_is_asked_for_again() {
    let script = ScriptedGh::new(&[mergeable("unknown"), mergeable("unstable")]);
    let company = Company::new(script.gh());
    let found = company.doers().before(&merge(), &doer("owner"), false);
    assert!(found.is_ok(), "{found:?}");
}

/// Breaks: find out at the start alone, once the press is stored; or take an answer that never came for a wrong set-up.
#[test]
fn an_app_that_cant_sign_in_is_said_before_the_start() {
    let script = ScriptedGh::new(&[open()]);
    let mut company = Company::new(script.gh());
    company.app = App(Err(ErrorKind::NotFound));
    let refused = company.doers().before(&approve(), &doer("app"), false);
    assert!(matches!(refused, Err(ActError::SignIn(_))), "{refused:?}");
    company.app = App(Err(ErrorKind::TimedOut));
    let refused = company.doers().before(&approve(), &doer("app"), false);
    assert!(
        matches!(refused, Err(ActError::Unanswered(_))),
        "{refused:?}"
    );
}

/// A program gets the act and an environment that names no key. Break: hand it this process's environment, believe its
/// answer, or say "not done" while GitHub may still be late to show it.
#[test]
fn a_program_that_answers_and_did_nothing_is_never_done() {
    let script = ScriptedGh::new(&[open(), passed(), open()]);
    let mut company = Company::new(script.gh());
    company.program(
        "cat > \"$HOME/input\"; env > \"$HOME/env\"\n\
         echo '{\"v\":1,\"link\":\"https://github.com/acme/site/actions/runs/3\"}'",
    );
    let seen = company.doers().start(
        &merge(),
        &doer("program:deploy as bot-of-acme"),
        &before("bot-of-acme"),
    );
    let Seen::Unknown {
        why,
        until: Some(_),
    } = seen
    else {
        panic!("{seen:?}")
    };
    assert!(
        why.contains("https://github.com/acme/site/actions/runs/3"),
        "{why}"
    );
    let read = |name: &str| {
        fs::read_to_string(company.home.path().join(name)).expect("the program ran")
    };
    let act = serde_json::to_string(&merge()).expect("the act");
    assert_eq!(read("input"), format!(r#"{{"v":1,"act":{act}}}"#));
    for line in read("env").lines() {
        let name = line.split('=').next().unwrap_or_default();
        // The shell adds the last four of its own.
        let known = ["PATH", "HOME", "LANG", "PWD", "OLDPWD", "SHLVL", "_"];
        assert!(known.contains(&name), "{line}");
    }
    company.now = LATE;
    let seen = company.doers().seen(&merge(), &before("bot-of-acme"), None);
    assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
}

/// Break: tell a link of another place.
#[test]
fn a_link_out_of_the_acts_repository_is_dropped() {
    for link in [
        "https://github.com/acme/other/pull/1",
        "https://github.com/acme/site/../other/pull/1",
    ] {
        let script = ScriptedGh::new(&[open(), passed(), open()]);
        let company = Company::new(script.gh());
        company.program(&format!("echo '{{\"v\":1,\"link\":\"{link}\"}}'"));
        let seen =
            company
                .doers()
                .start(&merge(), &doer("program:deploy"), &before("ada"));
        let Seen::Unknown {
            why,
            until: Some(_),
        } = seen
        else {
            panic!("{seen:?}")
        };
        assert!(!why.contains("http"), "{why}");
    }
}

/// Break: take the program's failure for the act's.
#[test]
fn a_program_that_fails_after_it_merged_reads_as_done() {
    let script = ScriptedGh::new(&[open(), passed(), pull(HEAD, "main", Some("ada"))]);
    let company = Company::new(script.gh());
    company.program("exit 1");
    let seen = company
        .doers()
        .start(&merge(), &doer("program:deploy"), &before("ada"));
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
}

/// What a failed program started may still arrive. Break: say "not done" at once, and a second press merges twice; or
/// tell the credential in its error.
#[test]
fn after_a_failed_program_nobody_knows_for_ten_minutes() {
    let script = ScriptedGh::new(&[open(), passed(), open()]);
    let mut company = Company::new(script.gh());
    company.program(&format!(
        "echo 'the key ghp_{} is refused' >&2; exit 1",
        "a1".repeat(20)
    ));
    let seen = company
        .doers()
        .start(&merge(), &doer("program:deploy"), &before("ada"));
    let Seen::Unknown {
        why,
        until: Some(_),
    } = seen
    else {
        panic!("{seen:?}")
    };
    assert!(!why.contains("ghp_"), "{why}");
    let seen = company.doers().seen(&merge(), &before("ada"), None);
    assert!(
        matches!(seen, Seen::Unknown { until: Some(_), .. }),
        "{seen:?}"
    );
    company.now = LATE;
    let seen = company.doers().seen(&merge(), &before("ada"), None);
    assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
    assert_eq!(script.writes(), 0);
}

/// Break: wait ten minutes for what GitHub refused.
#[test]
fn what_github_refuses_is_not_done() {
    let refused = Answer::failed("gh: Pull Request is not mergeable (HTTP 405)");
    let script = ScriptedGh::new(&[open(), passed(), open(), refused, open()]);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&merge(), &doer("owner"), &before(OWNER_LOGIN));
    let Seen::NotDone { why } = seen else {
        panic!("{seen:?}")
    };
    assert!(why.contains("not mergeable"), "{why}");
}

/// Breaks, each in turn: leave the commit out, and GitHub takes the approval for the newest one; send a merge as well.
#[test]
fn an_approval_is_sent_for_the_commit_that_was_read_and_merges_nothing() {
    let answers = [
        open(),
        Answer::ok("[]"),
        Answer::ok("{}"),
        open(),
        approved(41, HEAD, OWNER_LOGIN),
    ];
    let script = ScriptedGh::new(&answers);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&approve(), &doer("owner"), &before(OWNER_LOGIN));
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
    assert_eq!(script.writes(), 1);
    let sent = script.calls()[2].join(" ");
    assert!(sent.contains("repos/acme/site/pulls/12/reviews"), "{sent}");
    // The owner pressed nothing for it, and nothing there reads it as his own word.
    let body = by_company(HEAD);
    let sent = format!(r#"{{"commit_id":"{HEAD}","event":"APPROVE","body":"{body}"}}"#);
    assert_eq!(script.body(3), sent);
}

/// Break: sign an approval that the owner pressed as an agent's.
#[test]
fn an_approval_the_owner_pressed_is_his_own() {
    let answers = [
        open(),
        Answer::ok("[]"),
        Answer::ok("{}"),
        open(),
        approved(41, HEAD, OWNER_LOGIN),
    ];
    let script = ScriptedGh::new(&answers);
    let company = Company::new(script.gh());
    let pressed = Before {
        pressed: true,
        ..before(OWNER_LOGIN)
    };
    let seen = company.doers().start(&approve(), &doer("owner"), &pressed);
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
    assert_eq!(
        script.body(3),
        format!(r#"{{"commit_id":"{HEAD}","event":"APPROVE"}}"#)
    );
}

/// Break: dismiss the first approval of the owner's account, or one of another commit.
#[test]
fn only_the_approval_that_the_company_gave_is_taken_back() {
    // The owner pressed Approve himself meanwhile.
    let both = format!(
        "[{},{}]",
        review(41, HEAD, OWNER_LOGIN, ""),
        review(42, HEAD, OWNER_LOGIN, &by_company(HEAD))
    );
    let script = ScriptedGh::new(&[Answer::ok(both), Answer::ok("{}")]);
    let company = Company::new(script.gh());
    company
        .doers()
        .withdraw(&approve())
        .expect("it is taken back");
    let call = "api -X PUT repos/acme/site/pulls/12/reviews/42/dismissals --input -";
    assert_eq!(script.calls()[1].join(" "), call);
    for other in [
        approved(41, HEAD, OWNER_LOGIN),
        signed(41, HEAD, "bea", &by_company(HEAD)),
        signed(41, OTHER, OWNER_LOGIN, &by_company(OTHER)),
    ] {
        let script = ScriptedGh::new(&[other]);
        let company = Company::new(script.gh());
        let taken = company.doers().withdraw(&approve());
        taken.expect("none of it stands");
        assert_eq!(script.writes(), 0);
    }
}

/// Breaks: dismiss a person's approval, the owner's, or one of the App's that was not named; stop at the first; leave one of
/// an earlier commit; dismiss any at a head that has moved on; or from the owner's account.
#[test]
fn the_named_approvals_of_the_app_are_retracted_whatever_their_commit() {
    let pr = PR.parse().expect("a pull request");
    let all = |by: &str| {
        let reviews = [
            review(40, HEAD, "bea", ""),
            review(41, OTHER, by, ""),
            review(42, HEAD, by, ""),
            review(43, HEAD, by, ""),
        ];
        Answer::ok(format!("[{}]", reviews.join(",")))
    };
    let named = BTreeSet::from([40, 41, 42]);
    let done = || Answer::ok("{}");
    let script = ScriptedGh::new(&[all(BOT_LOGIN), open(), done(), done()]);
    let company = Company::new(script.gh());
    let retracted = company.doers().retract(&pr, &sha(HEAD), &named);
    assert!(retracted.expect("they are taken back"));
    let calls = script.calls();
    let calls: Vec<String> = calls[2..].iter().map(|call| call.join(" ")).collect();
    let call = |id: u64| {
        format!("api -X PUT repos/acme/site/pulls/12/reviews/{id}/dismissals --input -")
    };
    assert_eq!(calls, [call(41), call(42)]);
    assert_eq!(script.tokens()[2..], ["made-up", "made-up"]);
    assert_eq!(
        script.body(3),
        r#"{"message":"This pull request is under review again.","event":"DISMISS"}"#
    );
    for (reviews, pull, stands) in [
        (all(OWNER_LOGIN), open(), true),
        (all(BOT_LOGIN), pull(OTHER, "main", None), false),
        (all(BOT_LOGIN), pull(HEAD, "main", Some("bea")), false),
    ] {
        let script = ScriptedGh::new(&[reviews, pull]);
        let company = Company::new(script.gh());
        let retracted = company.doers().retract(&pr, &sha(HEAD), &named);
        assert_eq!(retracted.expect("none is dismissed"), stands);
        assert_eq!(script.writes(), 0);
    }
}

/// Breaks: take a limit or no answer for a no, and what would pass later is given up; or take a no for either, and it is
/// asked again for ever.
#[test]
fn a_no_of_github_is_told_from_what_passes() {
    let pr = PR.parse().expect("a pull request");
    for (says, refused) in [
        (
            "gh: Resource not accessible by integration (HTTP 403)",
            true,
        ),
        ("gh: Unprocessable Entity (HTTP 422)", true),
        ("gh: API rate limit exceeded (HTTP 403)", false),
        ("gh: Bad Gateway (HTTP 502)", false),
    ] {
        let kept = approved(42, HEAD, BOT_LOGIN);
        let script = ScriptedGh::new(&[kept, open(), Answer::failed(says)]);
        let company = Company::new(script.gh());
        let retracted = company
            .doers()
            .retract(&pr, &sha(HEAD), &BTreeSet::from([42]));
        assert_eq!(retracted.expect_err(says).refused(), refused, "{says}");

        let script = ScriptedGh::new(&[open(), Answer::ok("[]"), Answer::failed(says)]);
        let company = Company::new(script.gh());
        let given = company.doers().approve(&pr, &sha(HEAD));
        assert_eq!(given.expect_err(says).refused(), refused, "{says}");
    }
}

/// Breaks: approve while another act on the page runs, and take that for GitHub's no; approve a head that is not the newest;
/// or approve from the owner's account.
#[test]
fn the_app_approves_once_the_page_is_free_and_at_the_newest_commit() {
    let pr: PullRequestRef = PR.parse().expect("a pull request");
    let script = ScriptedGh::new(&[open(), Answer::ok("[]"), Answer::ok("{}")]);
    let company = Company::new(script.gh());
    let locks = company.doers().locks;
    fs::create_dir_all(&locks).expect("the folder of the locks");
    let page = locks.join("https---github-com-acme-site-pull-12");
    let lock = File::create(page).expect("a lock");
    lock.lock().expect("another act holds it");
    let held = company.doers().approve(&pr, &sha(HEAD));
    assert!(!held.expect_err("another act runs").refused());
    assert_eq!(script.writes(), 0);
    lock.unlock().expect("it is free");

    company
        .doers()
        .approve(&pr, &sha(HEAD))
        .expect("it is approved");
    let call = "api -X POST repos/acme/site/pulls/12/reviews --input -";
    assert_eq!(script.calls()[2].join(" "), call);
    assert_eq!(script.tokens()[2], "made-up");
    assert_eq!(
        script.body(3),
        format!(r#"{{"commit_id":"{HEAD}","event":"APPROVE"}}"#)
    );

    let script = ScriptedGh::new(&[pull(OTHER, "main", None), Answer::ok("[]")]);
    let company = Company::new(script.gh());
    let moved = company.doers().approve(&pr, &sha(HEAD));
    assert!(!moved.expect_err("it moved on").refused());
    assert_eq!(script.writes(), 0);
}

/// Break: tell an approval that GitHub keeps as taken back.
#[test]
fn an_approval_github_keeps_is_told() {
    let refused = Answer::failed("gh: Not Found (HTTP 404)");
    let script =
        ScriptedGh::new(&[signed(41, HEAD, OWNER_LOGIN, &by_company(HEAD)), refused]);
    let company = Company::new(script.gh());
    assert!(company.doers().withdraw(&approve()).is_err());
}

/// Breaks, each in turn: ask GitHub where no lock's file stands; take the lock no notice of; look at no state of the
/// pull request; take back whatever the owner's account approved, or at the newest commit alone.
#[test]
fn an_approval_that_a_dead_run_left_is_taken_back() {
    let pr = PR.parse().expect("a pull request");
    let left = |head: &str| signed(41, head, OWNER_LOGIN, &by_company(head));

    let script = ScriptedGh::new(&[Answer::failed("asked")]);
    let company = Company::new(script.gh());
    assert_eq!(
        company
            .doers()
            .take_back_left(&pr)
            .expect("nobody approved it"),
        []
    );

    // The branch moved on since: GitHub shows the approval at the commit it was given for.
    for head in [HEAD, OTHER] {
        let script = ScriptedGh::new(&[left(head), left(head), open(), Answer::ok("{}")]);
        let company = Company::new(script.gh());
        drop(company.doers().reserve(&pr).expect("it is free"));
        let taken = company
            .doers()
            .take_back_left(&pr)
            .expect("it is taken back");
        assert_eq!(taken, [head.parse::<Sha>().expect("a commit")]);
        let call = "api -X PUT repos/acme/site/pulls/12/reviews/41/dismissals --input -";
        assert_eq!(script.calls()[3].join(" "), call);
        assert_eq!(script.writes(), 1);
    }

    let untouched = |answers: &[Answer], held: bool| {
        let script = ScriptedGh::new(answers);
        let company = Company::new(script.gh());
        let doers = company.doers();
        let lock = doers.reserve(&pr).expect("it is free");
        let lock = held.then_some(lock);
        assert_eq!(doers.take_back_left(&pr).expect("nothing is left"), []);
        assert_eq!(script.writes(), 0);
        drop(lock);
    };
    let ours = left(HEAD);
    untouched(&[ours.clone(), ours.clone(), open()], true);
    untouched(
        &[ours.clone(), ours, pull(HEAD, "main", Some("ada"))],
        false,
    );
    for other in [
        approved(41, HEAD, OWNER_LOGIN),
        signed(41, HEAD, "bea", &by_company(HEAD)),
        signed(
            41,
            HEAD,
            OWNER_LOGIN,
            &format!("{} And I.", by_company(HEAD)),
        ),
    ] {
        untouched(&[other.clone(), other, open()], false);
    }

    let script = ScriptedGh::new(&[
        left(HEAD),
        left(HEAD),
        open(),
        Answer::failed("gh: Bad Gateway (HTTP 502)"),
    ]);
    let company = Company::new(script.gh());
    drop(company.doers().reserve(&pr).expect("it is free"));
    assert!(company.doers().take_back_left(&pr).is_err());
}

/// Break: name the lock by the page, and the approval's own start finds it held.
#[test]
fn one_run_reserves_a_pull_request_and_still_starts_its_acts() {
    let script = ScriptedGh::new(&[Answer::ok("{}")]);
    let company = Company::new(script.gh());
    let doers = company.doers();
    let pr = PR.parse().expect("a pull request");
    let held = doers.reserve(&pr).expect("it is free");
    assert!(doers.reserve(&pr).is_err());
    let seen = doers.start(&approve(), &doer("owner"), &before(OWNER_LOGIN));
    assert!(
        !matches!(&seen, Seen::NotDone { why } if why.contains("runs")),
        "{seen:?}"
    );
    drop(held);
    assert!(doers.reserve(&pr).is_ok());
}

/// Break: leave out the comparison with the login, with the newest review before the start, or with the commit.
#[test]
fn another_approval_is_not_the_one_that_was_started() {
    let ours = approved(41, HEAD, "ada");
    for (reviews, done) in [
        (ours, true),
        (approved(41, HEAD, "bea"), false),
        (approved(40, HEAD, "ada"), false),
        (approved(41, OTHER, "ada"), false),
    ] {
        let script = ScriptedGh::new(&[open(), reviews.clone()]);
        let company = Company::new(script.gh());
        let seen = company.doers().seen(&approve(), &before("ada"), None);
        assert_eq!(
            matches!(seen, Seen::Done { .. }),
            done,
            "{reviews:?}: {seen:?}"
        );
    }
}

/// Break: call every merge done, whoever made it, at whatever commit and into whatever branch.
#[test]
fn a_merge_other_than_the_one_started_is_not_done() {
    for (head, base, by) in [
        (OTHER, "main", "ada"),
        (HEAD, "release", "ada"),
        (HEAD, "main", "bea"),
        (OTHER, "main", OWNER_LOGIN),
    ] {
        let script = ScriptedGh::new(&[pull(head, base, Some(by))]);
        let company = Company::new(script.gh());
        let seen = company.doers().seen(&merge(), &before("ada"), None);
        assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
    }
}

/// Break: take the owner's press of a merge that a program or the App was to do for somebody else's.
#[test]
fn a_merge_that_another_account_of_the_company_made_is_done() {
    let script = ScriptedGh::new(&[pull(HEAD, "main", Some(OWNER_LOGIN))]);
    let company = Company::new(script.gh());
    let seen = company.doers().seen(&merge(), &before(APP_LOGIN), None);
    let done = Seen::Done {
        link: Some(PR.into()),
        by: Some(OWNER_LOGIN.to_owned()),
    };
    assert_eq!(seen, done);
}

/// Break: compare GitHub's branch with the one read a moment ago instead of the act's, and a pull request turned to
/// another branch after the owner read it merges there.
#[test]
fn a_merge_into_another_branch_than_the_one_read_never_starts() {
    let script = ScriptedGh::new(&[pull(HEAD, "release", None)]);
    let refused =
        Company::new(script.gh())
            .doers()
            .before(&merge(), &doer("owner"), false);
    assert!(matches!(refused, Err(ActError::Stands(_))), "{refused:?}");
    assert_eq!(script.writes(), 0);

    let script = ScriptedGh::new(&[pull(HEAD, "release", None)]);
    let before = Before {
        base: Some("release".into()),
        ..before(OWNER_LOGIN)
    };
    let seen = Company::new(script.gh())
        .doers()
        .start(&merge(), &doer("owner"), &before);
    assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
    assert_eq!(script.writes(), 0);
}

/// Break: start on what stood there at the press, not on what stands there now.
#[test]
fn nothing_starts_once_the_base_or_the_head_has_changed() {
    for changed in [pull(HEAD, "release", None), pull(OTHER, "main", None)] {
        let script = ScriptedGh::new(&[changed]);
        let company = Company::new(script.gh());
        let seen = company
            .doers()
            .start(&merge(), &doer("owner"), &before(OWNER_LOGIN));
        assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
        assert_eq!(script.writes(), 0);
    }
}

/// Somebody turns the pull request to another branch while its merge starts. Breaks, each in turn: compare the branch at
/// the first look alone; or not where the text of the squash is read last.
#[test]
fn a_merge_turned_to_another_branch_at_its_last_read_is_not_sent() {
    let turned = || pull(HEAD, "release", None);
    let by_app = || opened(BOT_LOGIN, "Bot");
    let text = || squash_text("Why.", "release");
    for (pressed, answers) in [
        (false, vec![open(), passed(), turned(), turned()]),
        (true, vec![open(), turned(), turned(), turned()]),
        (false, vec![open(), passed(), by_app(), text(), turned()]),
    ] {
        let script = ScriptedGh::new(&answers);
        let company = Company::new(script.gh());
        let before = Before {
            pressed,
            ..before(OWNER_LOGIN)
        };
        let seen = company.doers().start(&merge(), &doer("owner"), &before);
        assert_eq!(script.writes(), 0, "{seen:?}");
        let Seen::NotDone { why } = seen else {
            panic!("{seen:?}")
        };
        assert_eq!(
            why,
            "it now merges into release, and you were asked about main"
        );
    }
}

/// Break: start without the lock, and a member's merge and the button's run at once.
#[test]
fn a_page_has_one_start_at_a_time() {
    let holds = |company: &Company| {
        let locks = company.home.path().join("locks");
        fs::create_dir(&locks).expect("the locks' folder");
        let held = File::create(locks.join("https---github-com-acme-site-pull-12"))
            .expect("a lock");
        held.lock().expect("it is held");
        held
    };
    let before = before(OWNER_LOGIN);
    // A merge that gives up leaves a thread that takes the lock for a moment once it is free: nothing else starts there.
    let script = ScriptedGh::new(&[]);
    let company = Company::new(script.gh());
    let held = holds(&company);
    let seen = company.doers().start(&merge(), &doer("owner"), &before);
    // Another read may tell of a merge that still runs.
    assert!(
        matches!(seen, Seen::Unknown { until: Some(_), .. }),
        "{seen:?}"
    );
    assert!(script.calls().is_empty());
    drop(held);

    let merged = pull(HEAD, "main", Some(OWNER_LOGIN));
    let script = ScriptedGh::new(&[open(), passed(), open(), Answer::ok("{}"), merged]);
    let company = Company::new(script.gh());
    let held = holds(&company);
    let approves = company.doers().start(&approve(), &doer("owner"), &before);
    assert!(matches!(approves, Seen::NotDone { .. }), "{approves:?}");
    assert!(script.calls().is_empty());
    // A child that another test starts now holds a copy of the file for a moment: closing ours alone frees nothing.
    held.unlock().expect("it is free");
    let seen = company.doers().start(&merge(), &doer("owner"), &before);
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
}

/// Another process holds the lock for a second, as a member's press does. Breaks: give up at once, and the daemon takes a merge
/// for one that nobody started; go by GitHub's first answer, which may not show the merge yet; start it anew on what was
/// judged before the wait; or tell a press that failed as done.
#[test]
fn a_merge_that_meets_another_press_of_it_reads_what_came_of_that() {
    let merged = || pull(HEAD, "main", Some(OWNER_LOGIN));
    for (stands, is_merged) in [
        (vec![merged()], true),
        (vec![open(), merged()], true),
        (vec![mergeable("unknown"), merged()], true),
        (vec![open()], false),
    ] {
        let script = ScriptedGh::new(&stands);
        let company = Company {
            waits: Duration::from_secs(60),
            ..Company::new(script.gh())
        };
        let locks = company.home.path().join("locks");
        fs::create_dir(&locks).expect("the locks' folder");
        let holds = "$| = 1; open my $lock, '>', $ARGV[0] or die; flock $lock, 2 or die; print \"held\\n\"; sleep 1";
        let mut other = Command::new("perl")
            .args(["-e", holds])
            .arg(locks.join("https---github-com-acme-site-pull-12"))
            .stdout(Stdio::piped())
            .spawn()
            .expect("another press");
        let mut told = String::new();
        BufReader::new(other.stdout.take().expect("its output"))
            .read_line(&mut told)
            .expect("its line");
        assert_eq!(told, "held\n");
        let seen = company
            .doers()
            .start(&merge(), &doer("owner"), &before(OWNER_LOGIN));
        assert!(other.wait().expect("its end").success());
        match is_merged {
            true => assert!(matches!(seen, Seen::Done { .. }), "{seen:?}"),
            false => assert!(
                matches!(&seen, Seen::NotDone { why } if why.contains("did not merge it")),
                "{seen:?}"
            ),
        }
        assert_eq!(script.writes(), 0);
    }
}

/// Any child holds a copy of the lock's file for a moment as it is started; here one holds it for good. Break: close the
/// lock's file without an unlock, and the second start is refused though none runs.
#[test]
fn a_page_is_free_once_its_start_ended_whoever_holds_a_copy_of_its_lock() {
    let script = ScriptedGh::new(&[open(), passed(), open(), open(), passed(), open()]);
    let company = Company::new(script.gh());
    // In a process group of its own it outlives the program.
    company.program(
        "perl -e 'if (fork) { wait; exit } setpgrp; if ($holder = fork) { print $holder; exit } exec \"sleep\", \"600\"' \
         > \"$HOME/holder\" 2> /dev/null; exit 1",
    );
    let start = || {
        company
            .doers()
            .start(&merge(), &doer("program:deploy"), &before("ada"))
    };
    let first = start();
    let holder =
        fs::read_to_string(company.home.path().join("holder")).expect("the program ran");
    let second = start();
    let ended = Command::new("kill")
        .arg(holder.trim())
        .status()
        .expect("kill runs");
    let last =
        fs::read_to_string(company.home.path().join("holder")).expect("the program ran");
    if last != holder {
        Command::new("kill")
            .arg(last.trim())
            .status()
            .expect("kill runs");
    }
    assert!(ended.success(), "nothing held a copy");
    for seen in [first, second] {
        assert!(
            matches!(seen, Seen::Unknown { until: Some(_), .. }),
            "{seen:?}"
        );
    }
}

/// Breaks: leave the folders of `co` beside the company's; take one that others write, or one that is none; refuse all for
/// one that is not there or for a usual one, or search where the program runs with none left; or give each program the time of `co`.
#[test]
fn a_program_runs_with_the_folders_and_the_time_that_the_company_gives() {
    let mut company = Company::new(ScriptedGh::new(&[open()]).gh());
    let tools = company
        .home
        .path()
        .canonicalize()
        .expect("a home")
        .join("tools");
    fs::create_dir(&tools).expect("a folder");
    tools
        .join("shows")
        .script("#!/bin/sh\necho \"$PATH\" > \"$HOME/path\"\n")
        .expect("a tool");
    let (more, linked) = (tools.join("more"), tools.join("linked"));
    fs::create_dir(&more).expect("a folder");
    fs::set_permissions(&more, Permissions::from_mode(0o755)).expect("its permissions");
    symlink(&more, &linked).expect("a link");
    let mode = |mode: u32| {
        fs::set_permissions(&tools, Permissions::from_mode(mode))
            .expect("its permissions")
    };
    let path = |folder: &Path| {
        let folder = SearchFolder::try_from(folder.to_owned()).expect("a whole path");
        let more = SearchFolder::try_from(linked.clone()).expect("a whole path");
        Some(vec![folder, more])
    };
    let start = |company: &mut Company| {
        let script = ScriptedGh::new(&[open(), passed(), open()]);
        company.gh = script.gh();
        company
            .doers()
            .start(&merge(), &doer("program:deploy"), &before("ada"))
    };
    let shown = company.home.path().join("path");
    company.program("shows; echo '{\"v\":1}'");

    company.setup.path = path(&tools);
    mode(0o775);
    let seen = start(&mut company);
    assert!(
        format!("{seen:?}").contains("written by other accounts"),
        "{seen:?}"
    );
    company.setup.path = path(&tools.join("shows"));
    mode(0o755);
    let seen = start(&mut company);
    assert!(format!("{seen:?}").contains("it is no folder"), "{seen:?}");
    assert!(!shown.exists());

    company.setup.path = path(&tools.join("gone"));
    company
        .setup
        .path
        .as_mut()
        .expect("two folders")
        .truncate(1);
    let seen = start(&mut company);
    assert!(
        format!("{seen:?}").contains("none of its folders is there"),
        "{seen:?}"
    );
    let parted = tools.join("a:b");
    fs::create_dir(&parted).expect("a folder");
    fs::set_permissions(&parted, Permissions::from_mode(0o755)).expect("its permissions");
    symlink(&parted, tools.join("parted")).expect("a link");
    company.setup.path = path(&tools.join("parted"));
    let seen = start(&mut company);
    assert!(
        format!("{seen:?}").contains("`path` of `[program]`"),
        "{seen:?}"
    );
    assert!(!shown.exists());
    company.setup.path = path(&tools);
    let gone = SearchFolder::try_from(tools.join("gone")).expect("a whole path");
    let usual =
        SearchFolder::try_from(PathBuf::from("/opt/homebrew/bin")).expect("a whole path");
    company
        .setup
        .path
        .as_mut()
        .expect("two folders")
        .extend([gone, usual]);
    let seen = start(&mut company);
    let shown = fs::read_to_string(shown).unwrap_or_else(|e| panic!("{e}: {seen:?}"));
    assert_eq!(
        shown,
        format!("{}:{}:/opt/homebrew/bin\n", tools.display(), more.display())
    );

    company.setup.path = None;
    company.program("sleep 60");
    company.setup.seconds = NonZeroU32::new(1);
    let began = Instant::now();
    start(&mut company);
    assert!(
        began.elapsed() < Duration::from_secs(30),
        "{:?}",
        began.elapsed()
    );
}

/// Break: follow a link, or run what another account can write.
#[test]
fn a_program_is_a_plain_file_of_our_own() {
    let script = ScriptedGh::new(&[open()]);
    let company = Company::new(script.gh());
    let ready = || {
        company
            .doers()
            .before(&merge(), &doer("program:deploy"), false)
    };
    let refused = || matches!(ready(), Err(ActError::Program { .. }));
    assert!(refused(), "there is none");
    let file = company.program("exit 0");
    let before = ready().expect("a program of our own");
    assert_eq!(before.by, None);
    let mode = |mode: u32| {
        fs::set_permissions(&file, Permissions::from_mode(mode)).expect("its permissions")
    };
    for open in [0o775, 0o757, 0o644] {
        mode(open);
        assert!(refused(), "{open:o}");
    }
    mode(0o755);
    let elsewhere = company.home.path().join("elsewhere");
    fs::rename(&file, &elsewhere).expect("it moves");
    symlink(&elsewhere, &file).expect("a link");
    assert!(refused(), "a link");
}

/// Break: do the merge and leave its approval out.
#[test]
fn an_act_of_two_steps_has_no_single_start() {
    let script = ScriptedGh::new(&[open()]);
    let company = Company::new(script.gh());
    let act = Act::Merge {
        pr: PR.parse().expect("a pull request"),
        head: sha(HEAD),
        base: "main".into(),
        how: MergeMethod::Squash,
        approves: true,
    };
    let refused = company.doers().before(&act, &doer("owner"), false);
    assert!(matches!(refused, Err(ActError::NoStart)), "{refused:?}");
}

/// An act on the owner's account is refused before it is stored, in one line that names the missing setting. Break: start
/// it for nobody, and no rule for the owner's account holds it.
#[test]
fn without_the_owner_s_login_nothing_is_done_from_their_account() {
    without(
        "login = \"ada\"\n",
        "doers::the_child_without_the_owner_s_login",
    );
}

/// The child that the case above runs with settings without the owner's login.
#[test]
#[ignore = "the child that a company without the owner's login runs"]
fn the_child_without_the_owner_s_login() {
    let script = ScriptedGh::new(&[]);
    let company = Company::new(script.gh());
    let refused = company
        .doers()
        .before(&merge(), &doer("owner"), true)
        .expect_err("no account");
    assert!(
        refused
            .to_string()
            .contains("under `[owner]` in build/company.toml"),
        "{refused}"
    );
}
