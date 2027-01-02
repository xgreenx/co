//! The build tables, read from a small company's build folder in `fixtures/build`.

use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    slice,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Account,
    AskedMethod,
    At,
    Build,
    ByHand,
    Changed,
    Compaction,
    Config,
    ConfigError,
    CredentialShapes,
    Critical,
    GateName,
    Group,
    Groups,
    MergeTable,
    PushRef,
    Repo,
    RouteName,
    Ruling,
    SettingsReader,
    System,
    WATCHER,
    Waiting,
    company::{
        OWNER_NAME_WORD,
        OWNER_WORD,
    },
};
use jiff::SignedDuration;
use regex::Regex;
use serde::Deserialize;
use tempfile::TempDir;
use toml::Table;

/// The small company's checkout: `build/` and `docs/`.
fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

/// Whose a plain change is to merge.
trait CompanyMerges {
    /// Whether the table leaves a change no row of it names to the company in `repo`.
    fn company_merges(&self, repo: &Repo) -> bool;
}

impl CompanyMerges for MergeTable {
    fn company_merges(&self, repo: &Repo) -> bool {
        let plain = Changed {
            path: "src/lib.rs",
            previous: None,
            lines: Some(Vec::new()),
        };
        self.ruling(repo, &[plain], |_, _| false) == Ruling::Company
    }
}

fn build() -> Build {
    Build::at(checkout().join("build"))
}

fn config() -> Config {
    Config::load(&build()).expect("the fixture build loads")
}

/// The fixture's build folder in a folder of its own, for a test that rewrites a file.
struct Rewritten(TempDir);

impl Rewritten {
    fn new() -> Rewritten {
        let dir = TempDir::new().expect("a folder");
        for folder in ["build", "docs"] {
            fs::create_dir(dir.path().join(folder)).expect("the folder is made");
            for entry in fs::read_dir(checkout().join(folder)).expect("the fixture reads")
            {
                let from = entry.expect("an entry").path();
                let name = from.file_name().expect("a name");
                fs::copy(&from, dir.path().join(folder).join(name)).expect("it copies");
            }
        }
        Rewritten(dir)
    }

    fn build(&self) -> Build {
        Build::at(self.0.path().join("build"))
    }

    /// `file` with the first `from` as `to`.
    fn rewrite(&self, file: &str, from: &str, to: &str) {
        let path = self.0.path().join("build").join(file);
        let text = fs::read_to_string(&path).expect("the file reads");
        assert!(text.contains(from), "{file} holds no {from:?}");
        fs::write(&path, text.replacen(from, to, 1)).expect("it is written");
    }
}

/// Break: default to on, or need the line.
#[test]
fn a_plan_s_write_asks_only_what_the_routing_table_says() {
    let company = Rewritten::new();
    let asks = || {
        let routing = Config::load(&company.build())
            .expect("the tables load")
            .routing;
        (routing.asks_split, routing.asks_steps, routing.asks_word)
    };
    assert_eq!(asks(), (false, false, false));
    company.rewrite("routing.toml", "", "asks_split = true\n");
    assert_eq!(asks(), (true, false, false));
    company.rewrite("routing.toml", "", "asks_steps = true\n");
    assert_eq!(asks(), (true, true, false));
    company.rewrite("routing.toml", "", "asks_word = true\n");
    assert_eq!(asks(), (true, true, true));
}

/// Breaks: ask all where the file says nothing, or take a line that lets nobody hear.
#[test]
fn one_member_hears_of_a_piece_at_a_time_until_the_routing_table_says_how_many() {
    let company = Rewritten::new();
    let at_once =
        || Config::load(&company.build()).map(|it| it.routing.calls_at_once.get());
    assert_eq!(at_once().expect("the tables load"), 1);
    company.rewrite("routing.toml", "", "calls_at_once = 3\n");
    assert_eq!(at_once().expect("the tables load"), 3);
    company.rewrite("routing.toml", "calls_at_once = 3", "calls_at_once = 0");
    assert!(at_once().is_err(), "nobody would hear of anything");
}

/// Break: take a missing line for every member, read `all` as the name of one, or a role as nobody.
#[test]
fn a_rule_for_members_is_on_for_nobody_until_the_routing_table_says_for_whom() {
    for key in ["next_piece", "news"] {
        let company = Rewritten::new();
        let serves = |name: &str, role: &str| {
            let routing = Config::load(&company.build())
                .expect("the tables load")
                .routing;
            let rule = match key {
                "next_piece" => routing.next_piece,
                _ => routing.news,
            };
            rule.serves(name, role)
        };
        assert!(!serves("dev-1", "developer"), "{key}");
        company.rewrite("routing.toml", "", &format!("{key} = [\"dev-1\"]\n"));
        assert!(
            serves("dev-1", "developer") && !serves("dev-2", "developer"),
            "{key}"
        );
        company.rewrite("routing.toml", "[\"dev-1\"]", "[\"architect\"]");
        assert!(
            serves("arch-1", "architect") && !serves("dev-1", "developer"),
            "{key}"
        );
        company.rewrite("routing.toml", "[\"architect\"]", "\"all\"");
        assert!(serves("dev-2", "developer"), "{key}");
    }
}

/// Breaks: open the rows where the table names no moment, or a second before the one it names.
#[test]
fn a_named_row_is_open_to_its_role_from_the_moment_the_routing_table_says() {
    let company = Rewritten::new();
    let frees = |now: &str| {
        let config = Config::load(&company.build()).expect("the tables load");
        let now: At = now.parse().expect("a moment");
        config.routing.frees_named_rows(now.into())
    };
    assert!(!frees("2026-12-26T06:00:00+00:00"));
    let from = "named_rows_free = \"2026-12-26T06:00:00+00:00\"\n";
    company.rewrite("routing.toml", "", from);
    assert!(!frees("2026-12-26T05:59:59+00:00") && frees("2026-12-26T06:00:00+00:00"));
}

/// Break: leave the key out of the file's fields, and a table with it is refused.
#[test]
fn a_member_may_hold_five_points_until_the_routing_table_says_otherwise() {
    let company = Rewritten::new();
    let allowance = || {
        Config::load(&company.build())
            .expect("the tables load")
            .routing
            .allowance
    };
    assert_eq!(allowance(), 5);
    company.rewrite("routing.toml", "", "allowance = 8\n");
    assert_eq!(allowance(), 8);
}

/// Break: read past a key nobody knows, and `reviews.toml` lists no role without a word.
#[test]
fn a_list_of_roles_under_another_key_is_refused() {
    let company = Rewritten::new();
    company.rewrite("approvals.toml", "\nroles = [", "\npositions = [");
    company.rewrite("reviews.toml", "\nroles = [", "\nseats = [");
    let approvals = Config::load(&company.build())
        .map(|_| ())
        .expect_err("no roles");
    let reviews = company.build().seats().expect_err("no roles");
    assert!(
        approvals.to_string().contains("missing field `roles`"),
        "{approvals}"
    );
    assert!(
        reviews.to_string().contains("unknown field `seats`"),
        "{reviews}"
    );
}

/// `reviews.toml` lists the roles that review, developer first.
#[test]
fn the_seats_read_in_their_order() {
    let seats = build().seats().expect("reviews.toml reads");
    assert_eq!(seats, ["developer", "architect", "security-auditor"]);
}

/// `reviews.toml` names the standing task that reviews what requests the owner's review.
#[test]
fn the_review_task_reads() {
    let task = build().review_task().expect("reviews.toml reads");
    assert_eq!(task.as_deref(), Some("T-0004"));
}

/// Breaks: make tasks where the settings name nobody; or cover a repository of another account.
#[test]
fn whose_requests_make_a_task_reads() {
    let company = Rewritten::new();
    let theirs = || company.build().theirs().expect("reviews.toml reads");
    assert_eq!(theirs(), None);
    company.rewrite(
        "reviews.toml",
        "task = \"T-0004\"\n",
        "[theirs]\norganisations = [\"acme\"]\nsince = \"2026-12-17T08:00:00+00:00\"\n",
    );
    let theirs = theirs().expect("they are named");
    let covers = |repo: &str| theirs.covers(&repo.parse().expect("a repository"));
    assert_eq!([covers("acme/site"), covers("bcme/site")], [true, false]);
}

/// Breaks: read no task for what is left for later; or name one where the settings name none.
#[test]
fn the_task_for_what_is_left_for_later_reads() {
    let company = Rewritten::new();
    let later = || company.build().later_task().expect("reviews.toml reads");
    assert_eq!(later(), None);
    company.rewrite(
        "reviews.toml",
        "\nroles = [",
        "\nlater = \"T-0009\"\nroles = [",
    );
    let named = later().map(|task| task.as_str().to_owned());
    assert_eq!(named.as_deref(), Some("T-0009"));
}

/// Breaks: ask a role the rounds of all where it has its own; or ask another role those.
#[test]
fn a_role_with_rounds_of_its_own_is_asked_those_alone() {
    let company = Rewritten::new();
    let asked = |role: &str| {
        let rounds = company.build().review_rounds(role);
        let rounds = rounds.expect("reviews.toml reads").into_iter();
        rounds.map(|round| round.text).collect::<Vec<_>>()
    };
    assert_eq!(asked("developer"), [""; 0]);
    let more = "\nroles = [\"developer\", \"security-auditor\"]\n[[round]]\ntext = \"Again.\"\n\
                [[round]]\ntext = \"Who gains?\"\nroles = [\"security-auditor\"]\n";
    let path = company.0.path().join("build/reviews.toml");
    fs::write(&path, more).expect("it is written");
    assert_eq!(asked("developer"), ["Again."]);
    assert_eq!(asked("security-auditor"), ["Who gains?"]);
}

/// `notes.toml` names the task whose plan takes the notes a program could take the place of.
#[test]
fn the_notes_task_reads() {
    let task = Build::compiled().notes_task().expect("notes.toml reads");
    assert_eq!(task.as_deref(), Some("T-0007"));
}

/// Every gate loads, and a repo with no row of its own merges as the `*` row says.
#[test]
fn every_gate_loads() {
    let approvals = config().approvals;
    for name in ["ready", "merge", "release", "push"] {
        let gate: GateName = name.parse().expect("a gate");
        assert!(approvals.gate(gate).is_some(), "{name}");
    }
    assert!("deploy".parse::<GateName>().is_err());
    let [app, infra, site] =
        ["Acme/App", "acme/infra", "acme/site"].map(|repo| repo.parse().expect("a repo"));
    assert!(!approvals.merge.company_merges(&infra));
    assert!(approvals.merge.company_merges(&app));
    assert_eq!(approvals.merge.method_of(&site), AskedMethod::Squash);
    assert_eq!(approvals.merge.method_of(&app), AskedMethod::Rebase);
}

/// A change of a repository's named paths asks for that row's run, once the text does not name it; the paths of other
/// repositories ask for none, and a table with no such row asks for nothing. Break: match a row by its paths alone.
#[test]
fn a_change_of_named_paths_asks_for_its_run() {
    let sample = Config::load(&Build::compiled())
        .expect("the sample loads")
        .approvals
        .merge;
    let [company, site]: [Repo; 2] =
        ["ada/company", "acme/site"].map(|repo| repo.parse().expect("a repo"));
    let run = "cargo test -p company";
    let paths = ["src/main.rs", "docs/roles/reviewer.md"];
    assert_eq!(sample.unnamed_runs(&company, &paths, "all pass"), [run]);
    assert!(
        sample
            .unnamed_runs(&company, &paths, "`cargo test -p company` passes")
            .is_empty()
    );
    assert!(
        sample
            .unnamed_runs(&company, &paths[..1], "all pass")
            .is_empty()
    );
    assert!(sample.unnamed_runs(&site, &paths, "all pass").is_empty());
    let small = config().approvals.merge;
    assert!(!small.asks_runs(&company));
    assert!(sample.asks_runs(&company));
}

/// The merge gate of another commit's approvals.toml takes the place of the loaded one, owners, needed verdicts and
/// table alike, and every other gate stays; what a path needs is that commit's too. Breaks, each in turn: leave the
/// loaded owners in `with_merge_gate`; or leave the loaded routing there.
#[test]
fn the_merge_gate_of_another_commit_takes_the_loaded_ones_place() {
    let loaded = config();
    let text = |file: &str| build().text(file).expect("the file reads");
    let (approvals, routing) = (text("approvals.toml"), text("routing.toml"));
    let merge = "[gate.merge]\nowners = [\"team-lead\"]";
    assert!(approvals.contains(merge));
    let elsewhere = approvals
        .replace(merge, "[gate.merge]\nowners = [\"manager\"]")
        .replace(
            "owners = [\"release-operator\"]",
            "owners = [\"developer\"]",
        )
        .replace(r#""acme/site" = "squash""#, r#""acme/site" = "rebase""#);
    let lifted = routing.replace(r#""src/keys/**", "#, "");
    assert_ne!(lifted, routing);
    let taken = loaded.with_merge_gate(&elsewhere, &lifted).expect("a gate");
    let app = "acme/app".parse().expect("a repo");
    let needs = |config: &Config| {
        config.required(&app, &["src/keys/one.rs".to_owned()], GateName::Merge, &[])
    };
    let auditor = vec!["security-auditor".to_owned()];
    assert!(needs(&loaded).contains(&auditor) && !needs(&taken).contains(&auditor));
    let taken = taken.approvals;
    let owners = |gate: GateName| taken.gate(gate).map(|gate| gate.owners.clone());
    assert_eq!(owners(GateName::Merge), Some(vec!["manager".to_owned()]));
    assert_eq!(
        owners(GateName::Release),
        Some(vec!["release-operator".to_owned()])
    );
    let site = "acme/site".parse().expect("a repo");
    assert_eq!(taken.merge.method_of(&site), AskedMethod::Rebase);
}

/// A merge gate with a key this program does not know leaves every change to the owner, by that key's name, and one
/// whose tested row holds such a field is refused. Break: drop `deny_unknown_fields` from `TestedRow`.
#[test]
fn a_merge_gate_with_an_unknown_field_merges_nothing() {
    let sample = Build::compiled();
    let loaded = Config::load(&sample).expect("the sample loads");
    let text = |file: &str| sample.text(file).expect("the file reads");
    let (approvals, routing) = (text("approvals.toml"), text("routing.toml"));
    let with = |row: &str, field: &str| {
        assert!(approvals.contains(row), "{row}");
        loaded.with_merge_gate(
            &approvals.replacen(row, &format!("{row}{field}"), 1),
            &routing,
        )
    };
    let frozen = with("[gate.merge]\n", "frozen = true\n").expect("a gate");
    let repo = "ada/company".parse().expect("a repo");
    let file = Changed {
        path: "README.md",
        previous: None,
        lines: Some(vec!["a line"]),
    };
    let ruled = |config: &Config| {
        config
            .approvals
            .merge
            .ruling(&repo, slice::from_ref(&file), |_, _| true)
    };
    assert_eq!(ruled(&loaded), Ruling::Company);
    assert_eq!(
        ruled(&frozen),
        Ruling::Owner(Critical::UnknownKey("frozen".to_owned()))
    );
    let refused = with("[[gate.merge.tested]]\n", "frozen = true\n")
        .expect_err("a field no one knows");
    assert!(refused.to_string().contains("frozen"), "{refused}");
    assert!(with("[gate.merge]\nowners = [", "\"nobody\", ").is_err());
}

/// A merge table that leaves a repo without an answer, names an answer or a repo there is none of, or holds a pattern
/// that matches more than it says, is refused. Break: anchor a pattern before it is read alone, or take an empty
/// one.
#[test]
fn a_merge_table_with_no_answer_for_a_repo_is_refused() {
    let folder = TempDir::new().expect("a folder");
    for file in fs::read_dir(build().path()).expect("the fixture's build") {
        let file = file.expect("a file");
        fs::copy(file.path(), folder.path().join(file.file_name())).expect("it copies");
    }
    let build = Build::at(folder.path());
    let approvals = build.text("approvals.toml").expect("the approvals");
    assert!(Config::load(&build).is_ok());
    for (row, wrong, why) in [
        (r#""*" = "company", "#, "", r#"no "*" row"#),
        (
            r#""acme/infra" = "owner""#,
            r#""acme/infra" = "nobody""#,
            r#""nobody" is neither "company", "manager" nor"#,
        ),
        (
            r#""acme/infra" = "owner""#,
            r#""infra" = "owner""#,
            r#"not a repo: "infra""#,
        ),
        (
            "[gate.release]",
            "[[gate.merge.tested]]\nrepo = \"acme/app\"\nglobs = [\"src/**\"]\nrun = \" \"\n\n[gate.release]",
            "a tested row of acme/app names no run",
        ),
        (
            "[gate.release]",
            "[[gate.merge.tested]]\nrepo = \"acme/app\"\nrun = \"make test\"\n\n[gate.release]",
            "a tested row of acme/app names no globs",
        ),
        (
            "[gate.release]",
            "[[gate.merge.tested]]\nrepo = \"*\"\nfolder = \"api\"\nrun = \"make test\"\n\n[gate.release]",
            "asks for every test, so it names no folder, no globs and no run",
        ),
        (
            "[gate.release]",
            "[[gate.merge.tested]]\nrepo = \"*\"\nglobs = [\"src/**\"]\nrun = \"make test\"\n\n[gate.release]",
            "asks for every test, so it names no folder, no globs and no run",
        ),
        (
            "[gate.release]",
            "[[gate.merge.marked]]\nrepos = [\"acme/app\"]\nglobs = [\"docs/**\"]\nline = \"\"\n\n[gate.release]",
            "an empty pattern matches every line",
        ),
        (
            "[gate.release]",
            "[[gate.merge.asked]]\nrepos = [\"acme/app\"]\nglobs = [\"docs/**\"]\nrole = \"reviewer\"\ncheck = \"read\"\n\
             lines = \"a)|(?:.*\"\n\n[gate.release]",
            "unopened group",
        ),
    ] {
        fs::write(
            folder.path().join("approvals.toml"),
            approvals.replace(row, wrong),
        )
        .expect("an edit");
        let refused = Config::load(&build).expect_err(why).to_string();
        assert!(refused.contains(why), "{refused}");
    }
}

/// Breaks: let a branch stand on another where commits land anew, or where its author can't move its base.
#[test]
fn a_branch_stands_on_another_where_its_commits_stay_and_its_author_moves_it() {
    let repo: Repo = "acme/site".parse().expect("a repo");
    for (method, retargeter, stacks) in [
        ("squash", "app", true),
        ("merge", "app", true),
        ("rebase", "app", false),
        ("squash", "owner", false),
    ] {
        let text = format!(
            "opener = {{ \"*\" = \"app\" }}\nmerger = {{ \"*\" = \"company\" }}\nmethod = {{ \"*\" = \"{method}\" }}\nretargeter = {{ \
             \"*\" = \"{retargeter}\" }}\n"
        );
        let table: MergeTable = toml::from_str(&text).expect("a table");
        assert_eq!(table.stacks(&repo), stacks, "{method}, {retargeter}");
    }
}

/// The merge and the escalation tables name the owner as `owner`; the owner's own name is refused there.
#[test]
fn tables_that_name_the_owner_read_as_owner() {
    let folder = tempfile::tempdir().expect("a folder");
    for file in fs::read_dir(build().path()).expect("the fixture's build") {
        let file = file.expect("a file");
        let text = fs::read_to_string(file.path()).expect("it reads");
        let text = text
            .replace(
                r#"retargeter = { "*" = "app""#,
                r#"retargeter = { "*" = "app", "acme/infra" = "owner""#,
            )
            .replace(
                r#"opener = { "*" = "app""#,
                r#"opener = { "*" = "app", "acme/infra" = "owner""#,
            )
            .replace(
                "[escalation.topic]",
                "manager = \"owner\"\n\n[escalation.topic]",
            );
        fs::write(folder.path().join(file.file_name()), text).expect("it writes");
    }

    let config = Config::load(&Build::at(folder.path())).expect("the tables load");

    let infra: Repo = "acme/infra".parse().expect("a repo");
    let merge = &config.approvals.merge;
    assert!(!merge.company_merges(&infra));
    assert_eq!(merge.opener_of(&infra), Account::Owner);
    assert_eq!(merge.retargeter_of(&infra), Account::Owner);
    let routing = &config.routing;
    assert_eq!(
        routing.escalate("manager", None).expect("a role"),
        OWNER_WORD
    );
    assert_eq!(
        routing
            .escalate("developer", Some("product"))
            .expect("a topic"),
        OWNER_WORD
    );

    for table in ["approvals.toml", "routing.toml"] {
        let path = folder.path().join(table);
        let text = fs::read_to_string(&path).expect("it reads");
        let named = text.replace(r#"= "owner""#, &format!("= {OWNER_NAME_WORD:?}"));
        fs::write(&path, named).expect("it writes");
        assert!(Config::load(&Build::at(folder.path())).is_err(), "{table}");
        fs::write(&path, text).expect("it writes");
    }
}

/// A route answers every question, in the table's order; an unknown answer is refused.
#[test]
fn a_route_answers_every_question_in_order() {
    let routing = config().routing;
    let route = routing.route(&BTreeSet::new()).expect("no yes is a route");
    assert_eq!(route.name, RouteName::Direct);
    assert_eq!(
        route.answers.keys().collect::<Vec<_>>(),
        ["unknown", "interface", "security"]
    );
    assert!(
        routing
            .route(&BTreeSet::from(["no-such-question".to_owned()]))
            .is_err()
    );
}

/// A role escalates to the one its row names, and a role with no row to the owner.
#[test]
fn a_role_with_no_row_escalates_to_the_owner() {
    let routing = config().routing;
    assert_eq!(
        routing.escalate("developer", None).expect("a role"),
        "team-lead"
    );
    assert_eq!(
        routing.escalate("no-such-role", None).expect("a role"),
        OWNER_WORD
    );
}

/// A pinned build keeps the text it read, whatever a merge writes or unlinks after, under a folder reached through a
/// symlink too: the temporary folder's `/var` is `/private/var` on macOS; a file git is writing refuses the pin.
/// Break: look a pinned file up by `fs::canonicalize`, and the unlinked one is not found; or need `reviews.toml`, and a
/// company without it starts no launcher.
#[test]
fn a_pinned_build_reads_its_own_text() {
    let dir = TempDir::new().expect("a folder");
    let real = dir.path().join("real");
    for folder in ["build", "docs"] {
        fs::create_dir_all(real.join(folder)).expect("the folder is made");
        for entry in fs::read_dir(checkout().join(folder)).expect("the fixture reads") {
            let from = entry.expect("an entry").path();
            let name = from.file_name().expect("a name");
            fs::copy(&from, real.join(folder).join(name)).expect("it copies");
        }
    }
    let link = dir.path().join("link");
    symlink(&real, &link).expect("the link is made");
    let build = Build::at(link.join("build"));
    let read = build.text("reviews.toml").expect("live");
    let pinned = build.pinned().expect("the launcher files read");

    fs::write(link.join("build/reviews.toml"), "roles = []\n")
        .expect("a merge writes one");
    for unlinked in ["app.toml", "../docs/org.md"] {
        fs::remove_file(link.join("build").join(unlinked)).expect("a merge unlinks one");
        assert!(pinned.text(unlinked).is_ok(), "{unlinked}");
        assert!(build.text(unlinked).is_err(), "{unlinked}");
    }

    assert_eq!(pinned.text("reviews.toml").expect("pinned"), read);
    assert!(build.pinned().is_err(), "a file is missing");
    fs::copy(checkout().join("docs/org.md"), link.join("docs/org.md"))
        .expect("it is back");
    fs::write(link.join("build/app.toml"), "[half").expect("git writes one");
    assert!(build.pinned().is_err(), "a file does not parse");
    fs::copy(
        checkout().join("build/app.toml"),
        link.join("build/app.toml"),
    )
    .expect("it is back");
    fs::remove_file(link.join("build/reviews.toml")).expect("a company without one");
    let pinned = build.pinned().expect("no other file is missing");
    assert_eq!(pinned.seats().expect("no seats"), Vec::<String>::new());
}

/// A push to a full name or to one that git refuses is refused; a PR's branch is not.
#[test]
fn a_push_is_judged_only_for_a_branch_git_accepts() {
    let push = |branch: &str| PushRef {
        repo: "o/r".parse().expect("a repo"),
        branch: branch.to_owned(),
    };
    let system = System::default();
    assert_eq!(push("t010-c-core").refusal(&system), Ok(()));
    for branch in ["refs/heads/x", "a..b", "-x"] {
        assert!(push(branch).refusal(&system).is_err(), "{branch}");
    }
}

/// A standing member holds any role but the manager's.
#[test]
fn a_standing_member_holds_any_role_but_the_manager_s() {
    let roles = build().staff_roles().expect("roles.toml reads");
    assert_eq!(
        roles,
        BTreeSet::from(
            [
                "architect",
                "auditor",
                "code-owner",
                "developer",
                "release-operator",
                "security-auditor",
                "team-lead"
            ]
            .map(String::from)
        )
    );
}

/// A review or an agreement no role of the company gives is refused with the place that asks for it, and so is a company
/// without a manager; a review one of several roles gives stands, and so does a pin that requires none. Breaks, each in
/// turn, in `Config::seated`: leave out `always`, the importances, the questions, the gates or the pins; ask the roles
/// for a pin's empty group; take a role on a company brief for one that reviews; ask each role of a group; and in
/// `Build::roles`, ask for no manager.
#[test]
fn what_no_role_of_the_company_can_give_is_refused_when_the_tables_load() {
    let refused = |file: &str, from: &str, to: &str| {
        let company = Rewritten::new();
        // A table refuses a position approvals.toml does not list before the roles are asked.
        company.rewrite(
            "approvals.toml",
            "roles = [",
            "roles = [\"auditor\", \"baker\", \"cook\",",
        );
        company.rewrite(file, from, to);
        Config::load(&company.build())
            .err()
            .map(|why| why.to_string())
    };
    let always = "always = [[\"developer\"]]";
    for (file, from, to, place) in [
        (
            "routing.toml",
            always,
            "always = [[\"cook\"]]",
            "review.always of routing.toml asks for cook,",
        ),
        (
            "routing.toml",
            always,
            "always = [[\"auditor\"]]",
            "review.always of routing.toml asks for auditor,",
        ),
        (
            "routing.toml",
            "design = [[\"architect\"]]",
            "design = [[\"cook\", \"baker\"]]",
            "review.importance design of routing.toml, for docs/design.md, !odd/** in acme/app asks for cook or baker,",
        ),
        (
            "routing.toml",
            "agree = \"architect\"",
            "agree = \"cook\"",
            "triage question interface of routing.toml asks for cook,",
        ),
        (
            "approvals.toml",
            "\"acme/site\" = [[\"code-owner\"]]",
            "\"acme/site\" = [[\"cook\"]]",
            "gate.merge of approvals.toml, for acme/site asks for cook,",
        ),
    ] {
        let why = refused(file, from, to).unwrap_or_else(|| panic!("{to} loads"));
        assert!(why.starts_with(place), "{why}");
        assert!(why.contains("which no role of roles.toml gives"), "{why}");
    }
    assert_eq!(
        refused(
            "routing.toml",
            always,
            "always = [[\"cook\", \"developer\"]]"
        ),
        None
    );
    let pin = |requires: &str| {
        let line = format!(
            "[[gate.merge.pins]]\nrepo = \"acme/site\"\npath = \"web.toml\"\nkey = \"commit\"\nof = \"acme/app\"\n\
             requires = {requires}\n\n[gate.release]"
        );
        refused("approvals.toml", "[gate.release]", &line)
    };
    assert_eq!(pin("[]"), None);
    let why = pin("[\"cook\"]").expect("a pin no role reviews loads");
    assert!(
        why.starts_with("gate.merge.pins of approvals.toml, for web.toml asks for cook,"),
        "{why}"
    );
    let why = refused("roles.toml", "[role.manager]", "[role.boss]").expect("no manager");
    assert!(why.starts_with("roles.toml has no role.manager"), "{why}");
}

/// A role's conversations are compacted at its own size, everybody else's at that of `[common]`; a size of its own needs
/// that one, since every session starts with it, and co begins the compactions at a smaller one. One under Claude Code's
/// own least is refused. Breaks: take a role's own as the window; or wait for co where Claude Code compacts.
#[test]
fn a_role_s_conversations_are_compacted_at_its_own_size() {
    let read = |common: &str, own: &str| {
        let folder = Rewritten::new();
        let card = "card = \"developer\"\n";
        let manager = "[role.manager]\n";
        folder.rewrite(
            "roles.toml",
            manager,
            &format!("[common]\n{common}{manager}"),
        );
        folder.rewrite("roles.toml", card, &format!("{card}{own}"));
        ["developer", "manager"].map(|role| folder.build().compaction(Some(role)))
    };
    let at = |at| {
        Some(Compaction {
            window: 400_000,
            at,
            review: at,
        })
    };
    let [developer, manager] = read("compact_at = 400000\n", "compact_at = 600000\n");
    assert_eq!(developer.expect("roles.toml reads"), at(600_000));
    assert_eq!(manager.expect("roles.toml reads"), at(400_000));
    let [lower, others] = read("compact_at = 400000\n", "compact_at = 300000\n");
    let lower = lower.expect("roles.toml reads").expect("a size");
    assert!(!lower.is_due(300_000) && lower.is_due(300_001));
    assert!(
        !lower.waits(300_001, 300_001),
        "what Claude Code begins goes on"
    );
    assert!(!lower.is_near(359_999) && lower.is_near(360_000));
    let others = others.expect("roles.toml reads").expect("a size");
    assert!(
        others.is_due(400_001),
        "its session started with a larger window"
    );
    let all = "compact_at = 400000\nreview_compact_at = 600000\n";
    let [higher, others] = read(all, "compact_at = 700000\n");
    let higher = higher.expect("roles.toml reads").expect("a size");
    assert_eq!(higher.of_review().at, 700_000);
    let work = others.expect("roles.toml reads").expect("a size");
    let review = work.of_review();
    assert_eq!((work.at, review.at), (400_000, 600_000));
    assert!(!work.waits(380_000, 380_000) && review.waits(599_999, 650_000));
    assert!(!review.waits(600_000, 600_000), "it has its size");
    assert!(review.waits(0, 300_000), "it was laid whole");
    assert!(
        !review.waits(299_999, 299_999),
        "a model with less context compacts it"
    );
    assert!(!work.goes_by_use(199_999) && work.goes_by_use(200_000));
    assert!(!review.goes_by_use(200_000), "nothing is later");
    let [developer, _] = read("", "");
    assert_eq!(developer.expect("roles.toml reads"), None);
    for (common, own, why) in [
        (
            "review_compact_at = 600000\n",
            "",
            "`review_compact_at` of `[common]` is 600000: it needs a `compact_at` there",
        ),
        (
            "compact_at = 400000\nreview_compact_at = 399999\n",
            "",
            "`review_compact_at` of `[common]` is 399999",
        ),
        (
            "compact_at = 99999\n",
            "",
            "of `[common]` is 99999: Claude Code takes 100000 tokens or more",
        ),
        (
            "",
            "compact_at = 600000\n",
            "of role developer needs one in `[common]`",
        ),
        (
            "compact_at = 400000\n",
            "compact_at = 99999\n",
            "of role developer is 99999: 100000 tokens or more",
        ),
    ] {
        let [refused, _] = read(common, own);
        let said = refused
            .expect_err("a size that no session keeps")
            .to_string();
        assert!(said.contains(why), "{said}");
    }
}

/// A role goes by its key and by what the company calls it. Break: leave the key out of `key`, and a store's older words
/// name nobody.
#[test]
fn a_role_goes_by_its_key_and_by_what_it_is_called() {
    let folder = Rewritten::new();
    let calls = |called: &str| {
        let card = "card = \"developer\"\n";
        folder.rewrite("roles.toml", card, &format!("{card}called = {called:?}\n"));
        let names = folder.build().role_names();
        folder.rewrite("roles.toml", &format!("called = {called:?}\n"), "");
        names
    };
    let names = calls("captain").expect("roles.toml reads");
    assert_eq!(
        ["captain", "developer"].map(|name| names.key(name)),
        [Some("developer"); 2]
    );
    assert_eq!(names.key("cook"), None);
    assert_eq!(
        ["developer", "auditor"].map(|key| names.called(key)),
        ["captain", "auditor"]
    );
    assert_eq!(
        calls("developer").expect("its own key").called("developer"),
        "developer"
    );

    for (called, why) in [
        ("The Captain", "write lowercase letters, digits and dashes"),
        ("", "write lowercase letters, digits and dashes"),
        ("auditor", "which names role.auditor too"),
        ("reviewer", "a name co keeps for itself"),
        (OWNER_WORD, "a name co keeps for itself"),
        (WATCHER, "a name co keeps for itself"),
    ] {
        let refused = calls(called).expect_err(called).to_string();
        assert!(
            refused.contains("role.developer") && refused.contains(why),
            "{refused}"
        );
    }
    folder.rewrite(
        "roles.toml",
        "card = \"project-manager\"",
        "called = \"captain\"",
    );
    let refused = calls("captain").expect_err("two captains").to_string();
    assert!(refused.contains("too: give it another"), "{refused}");
}

/// Only a role that names `every` has a weekly run, with its text as written; the rest are not listed.
#[test]
fn only_a_role_that_names_every_is_scheduled() {
    let schedules = build().schedules().expect("roles.toml reads");
    assert_eq!(
        schedules.into_iter().collect::<Vec<_>>(),
        vec![("auditor".to_owned(), "Monday 09:30".to_owned())]
    );
}

/// A role whose prompt is a company brief is briefed; one on the owner's card, or no role at all, is not.
#[test]
fn a_role_on_a_company_brief_is_briefed() {
    let build = build();
    let briefed = |role| build.briefed(role).expect("roles.toml reads");
    assert_eq!(
        (briefed("auditor"), briefed("developer"), briefed("janitor")),
        (true, false, false)
    );
}

fn groups(groups: &[&[&str]]) -> Vec<Group> {
    groups
        .iter()
        .map(|g| g.iter().map(|r| (*r).to_owned()).collect())
        .collect()
}

/// A group a narrower one implies drops, and a repeated one stays once: requiring `architect` covers `architect or
/// team-lead`.
#[test]
fn a_group_a_narrower_one_implies_drops() {
    let named = groups(&[
        &["architect", "team-lead"],
        &["architect"],
        &["code-owner"],
        &["architect"],
    ]);
    assert_eq!(
        named.narrowest(),
        groups(&[&["architect"], &["code-owner"]])
    );
}

/// One `required` case: a PR or push in `repo` changing `files` at `gate`, with the groups its tags recorded.
struct Case {
    repo: &'static str,
    files: &'static [&'static str],
    gate: GateName,
    tags: &'static [&'static [&'static str]],
    want: &'static [&'static [&'static str]],
}

/// A PR or a push needs the groups of the paths it changes, then the groups its tags recorded, then the gate's own in
/// the repo, each implied one dropped. Breaks: leave the tags out, and the `architect or security-auditor` case loses
/// its group; leave the gate's groups out, and the push and release cases lose `manager`; skip `narrowest`, and the
/// tagged `team-lead or architect` case keeps its group.
#[test]
fn a_change_needs_its_paths_groups_then_its_tags_then_the_gate_s() {
    let config = config();
    let (keys, readme): (&[&str], &[&str]) = (&["src/keys/seed.rs"], &["README.md"]);
    let cases = [
        Case {
            repo: "acme/app",
            files: keys,
            gate: GateName::Merge,
            tags: &[],
            want: &[
                &["developer"],
                &["security-auditor"],
                &["architect"],
                &["team-lead"],
            ],
        },
        Case {
            repo: "acme/app",
            files: readme,
            gate: GateName::Merge,
            tags: &[],
            want: &[&["developer"], &["team-lead"]],
        },
        Case {
            repo: "acme/app",
            files: &[],
            gate: GateName::Merge,
            tags: &[],
            want: &[&["developer"], &["team-lead"]],
        },
        Case {
            repo: "acme/app",
            files: &["src/keys/seed.rs", "docs/design.md", "README.md"],
            gate: GateName::Merge,
            tags: &[],
            want: &[
                &["developer"],
                &["security-auditor"],
                &["architect"],
                &["team-lead"],
            ],
        },
        Case {
            repo: "acme/app",
            files: keys,
            gate: GateName::Merge,
            tags: &[&["architect", "team-lead"], &["architect"]],
            want: &[
                &["developer"],
                &["security-auditor"],
                &["architect"],
                &["team-lead"],
            ],
        },
        Case {
            repo: "acme/app",
            files: readme,
            gate: GateName::Merge,
            tags: &[&["architect", "security-auditor"]],
            want: &[
                &["developer"],
                &["architect", "security-auditor"],
                &["team-lead"],
            ],
        },
        Case {
            repo: "acme/app",
            files: readme,
            gate: GateName::Merge,
            tags: &[&["team-lead", "architect"]],
            want: &[&["developer"], &["team-lead"]],
        },
        Case {
            repo: "acme/infra",
            files: &["clusters/staging/app.yaml"],
            gate: GateName::Push,
            tags: &[],
            want: &[
                &["developer"],
                &["security-auditor"],
                &["team-lead"],
                &["manager"],
            ],
        },
        Case {
            repo: "acme/app",
            files: keys,
            gate: GateName::Release,
            tags: &[],
            want: &[
                &["developer"],
                &["security-auditor"],
                &["architect"],
                &["release-operator"],
                &["manager"],
            ],
        },
        Case {
            repo: "acme/app",
            files: keys,
            gate: GateName::Ready,
            tags: &[],
            want: &[&["developer"], &["security-auditor"], &["architect"]],
        },
        Case {
            repo: "acme/site",
            files: readme,
            gate: GateName::Merge,
            tags: &[],
            want: &[&["developer"], &["code-owner"]],
        },
        Case {
            repo: "someone/else",
            files: &[".github/workflows/ci.yml"],
            gate: GateName::Merge,
            tags: &[],
            want: &[&["developer"], &["security-auditor"], &["team-lead"]],
        },
    ];
    for Case {
        repo,
        files,
        gate,
        tags,
        want,
    } in cases
    {
        let repo: Repo = repo.parse().expect("a repo");
        let files: Vec<String> = files.iter().map(|f| (*f).to_owned()).collect();
        let got = config.required(&repo, &files, gate, &groups(tags));
        assert_eq!(
            got,
            groups(want),
            "{repo} {files:?} {gate:?} tagged {tags:?}"
        );
    }
}

/// A change of texts alone needs no review that every other change needs, and still those of its other paths, its tags and
/// the gate. Breaks: let one text among others do, take a list that is cut short, which names no file, for texts alone,
/// read the rule for another repository, or leave it out of what a change needs whatever it changes.
#[test]
fn a_change_of_texts_alone_needs_none_of_what_every_change_needs() {
    let company = Rewritten::new();
    company.rewrite(
        "routing.toml",
        "[[review.path]]",
        "[[review.texts]]\nrepo = \"Acme/App\"\nglobs = [\"docs/**\", \"build/*.toml\"]\n\n[[review.path]]",
    );
    let config = Config::load(&company.build()).expect("it loads");
    let read = |repo: &str, files: &[&str], tags: &[&[&str]]| {
        let repo: Repo = repo.parse().expect("a repo");
        let files: Vec<String> = files.iter().map(|&file| file.to_owned()).collect();
        let tags = groups(tags);
        let every =
            config.whatever_it_changes(&repo, &files, &tags.iter().collect::<Vec<_>>());
        (
            config.required(&repo, &files, GateName::Merge, &tags),
            every.into_iter().cloned().collect::<Vec<_>>(),
        )
    };
    let lead: &[&[&str]] = &[&["team-lead"]];
    let both: &[&[&str]] = &[&["developer"], &["team-lead"]];
    let texts = ["docs/menu.md", "build/oven.toml"];
    assert_eq!(read("acme/app", &texts, &[]), (groups(lead), groups(lead)));
    for (repo, files) in [
        ("acme/app", &["docs/menu.md", "src/oven.rs"][..]),
        ("acme/app", &[]),
        ("acme/other", &texts),
    ] {
        assert_eq!(
            read(repo, files, &[]),
            (groups(both), groups(both)),
            "{repo} {files:?}"
        );
    }
    let designed = groups(&[&["architect"], &["team-lead"]]);
    let design = ["docs/menu.md", "docs/design.md"];
    assert_eq!(read("acme/app", &design, &[]).0, designed, "by a path");
    assert_eq!(
        read("acme/app", &texts, &[&["architect"]]).0,
        designed,
        "by a tag"
    );
}

/// Where the gate asks for no review, a change of texts alone would merge unread. Breaks: load such a rule, or let one for
/// every repository pass where the gate asks for none in one of them.
#[test]
fn texts_that_nobody_would_read_are_refused_when_the_tables_load() {
    let gate = r#"requires = { "*" = [["team-lead"]], "acme/site" = [["code-owner"]] }"#;
    let every = r#"requires = { "*" = [["team-lead"]] }"#;
    let none_there = r#"requires = { "*" = [["team-lead"]], "acme/app" = [] }"#;
    let load = |requires: &str, repo: &str| {
        let company = Rewritten::new();
        company.rewrite("approvals.toml", gate, requires);
        let rule = format!(
            "[[review.texts]]\nrepo = \"{repo}\"\nglobs = [\"docs/**\"]\n\n[[review.path]]"
        );
        company.rewrite("routing.toml", "[[review.path]]", &rule);
        let refused = Config::load(&company.build()).err();
        refused.map(|why| why.to_string())
    };
    for repo in ["acme/app", "*"] {
        assert_eq!(load(every, repo), None, "{repo}");
        let why = format!(
            "review.texts of routing.toml, for docs/** in {repo}: gate.merge of approvals.toml asks for no review there, \
             so nobody would read such a change"
        );
        assert_eq!(load(none_there, repo), Some(why));
    }
    assert_eq!(load(none_there, "acme/other"), None);
}

/// A review path glob matches as written, a leading `!` a literal character. Break: read the review globs with `!` as
/// an exclusion, and the rule matches no path.
#[test]
fn a_review_glob_starting_with_a_bang_matches_as_written() {
    let needed = config()
        .routing
        .review_groups("acme/app", &["!odd/file".to_owned()]);
    assert_eq!(needed, groups(&[&["developer"], &["architect"]]));
}

/// A credential of either kind the list names is found: one by its shape, one by the text its `mixed` group holds, which
/// counts only with a digit and a letter in it, and hides none that begins inside it. Breaks: count a match whatever its
/// group holds; or go on behind one that does not count.
#[test]
fn a_note_s_credentials_are_found() {
    let approvals = Config::load(&Build::compiled())
        .expect("the company's build loads")
        .approvals;
    for text in [
        format!("npm_{}", "a1B2c3D4e5F6".repeat(3)),
        "made-up-token=kTBGzvAmwufUxbvJDCTba1B2".to_owned(),
        "made-up-token=a-word-made-up-token=kTBGzvAmwufUxbvJDCTba1B2".to_owned(),
        "made-up-token=the-place-of-the-made-up-token=kTBGzvAmwufUxbvJDCTba1B2"
            .to_owned(),
    ] {
        assert!(approvals.note_secret(&text).is_some(), "{text}");
        assert!(approvals.note_shape(&text).is_some(), "{text}");
    }
    for text in [
        "npm_config_registry",
        "made-up-token=the-place-where-it-is-kept",
    ] {
        assert_eq!(approvals.note_secret(text), None, "{text}");
        assert_eq!(approvals.note_shape(text), None, "{text}");
    }
}

/// Each credential of a text is found, also by a shape that begins with its `mixed` group, and a long text without one is
/// read through in no time. Breaks: go on from where the word that does not count begins, which never ends, or from its
/// second place, which reads the rest anew at each; go on behind it; or stop at the first credential.
#[test]
fn a_search_finds_each_credential_and_ends() {
    let shape = Regex::new("(?P<mixed>[a-z0-9]{2,})").expect("a pattern");
    let found = CredentialShapes::each(&shape, "é word a1 more b2 é");
    let found: Vec<&str> = found.map(|found| found.as_str()).collect();
    assert_eq!(found, ["a1", "b2"]);

    let shape = Regex::new(r"\bsk-(?P<mixed>[0-9A-Za-z_-]{32,})").expect("a pattern");
    let began = Instant::now();
    let long = "sk-".repeat(22_000);
    assert_eq!(CredentialShapes::each(&shape, &long).count(), 0);
    let ends = format!("{long}é sk-{}", "a1".repeat(16));
    assert_eq!(CredentialShapes::each(&shape, &ends).count(), 1);
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "{:?}",
        began.elapsed()
    );
}

/// Without its list of credentials nothing loads: each note would pass.
#[test]
fn a_missing_or_empty_list_of_credentials_is_refused() {
    let text =
        fs::read_to_string(build().path().join("approvals.toml")).expect("the approvals");
    let (before, after) = text.split_once("[notes]\n").expect("the notes' table");
    let (_, rest) = after.split_once("]\n").expect("its list's end");
    let folder = TempDir::new().expect("a folder");
    for file in fs::read_dir(build().path()).expect("the build folder") {
        let file = file.expect("a file").path();
        if file.extension().is_some_and(|kind| kind == "toml") {
            fs::copy(&file, folder.path().join(file.file_name().expect("a name")))
                .expect("a copy");
        }
    }
    for list in ["", "[notes]\nrefuse = []\n", "[note]\nrefuse = ['a']\n"] {
        fs::write(
            folder.path().join("approvals.toml"),
            format!("{before}{list}{rest}"),
        )
        .expect("the approvals");
        let refused = Config::load(&Build::at(folder.path()))
            .expect_err(list)
            .to_string();
        assert!(refused.contains("notes"), "{refused}");
    }
}

/// Break: leave out the tags, the old name of a renamed file or the paths, and a change a person merges goes in by itself.
#[test]
fn a_change_merges_by_itself_only_where_the_table_leaves_it_to_nobody() {
    let sample = build();
    let loaded = Config::load(&sample).expect("the fixture loads");
    let text = |file: &str| sample.text(file).expect("the file reads");
    let (approvals, routing) = (text("approvals.toml"), text("routing.toml"));
    let with =
        |table: &str| loaded.with_merge_gate(&format!("{approvals}\n{table}"), &routing);
    let table = "[gate.merge.self]\nrepos = [\"acme/app\"]\nby_hand = [\"gate\"]\nby_hand_paths = [\"**/Cargo.lock\"]\n";
    let (app, site): (Repo, Repo) = (
        "acme/app".parse().expect("a repo"),
        "acme/site".parse().expect("a repo"),
    );
    let by_hand =
        |config: &Config, repo: &Repo, files: &[(&str, Option<&str>)], tags: &[&str]| {
            let files: Vec<Changed<'_>> = files
                .iter()
                .map(|&(path, previous)| Changed {
                    path,
                    previous,
                    lines: None,
                })
                .collect();
            config
                .approvals
                .merge
                .by_hand(repo, &files, tags.iter().copied())
        };
    let readme = [("README.md", None)];

    let config = with(table).expect("the table loads");
    assert_eq!(
        config.approvals.merge.wait_by_itself(),
        SignedDuration::ZERO
    );
    let waits = with(&format!("{table}wait = \"5m\"\n")).expect("the table loads");
    assert_eq!(
        waits.approvals.merge.wait_by_itself(),
        SignedDuration::from_mins(5)
    );
    assert!(!config.approvals.merge.takes_settings_check());
    let settings =
        with(&format!("{table}settings_check = true\n")).expect("the table loads");
    assert!(settings.approvals.merge.takes_settings_check());
    assert_eq!(by_hand(&config, &app, &readme, &["design"]), None);
    assert_eq!(by_hand(&config, &app, &[], &[]), Some(ByHand::Unlisted));
    assert_eq!(
        by_hand(&config, &site, &readme, &[]),
        Some(ByHand::Repo(site))
    );
    assert_eq!(
        by_hand(&config, &app, &readme, &["gate"]),
        Some(ByHand::Tagged("gate".to_owned()))
    );
    let gate = Some(ByHand::Importance {
        path: "src/login.rs".to_owned(),
        importance: "gate".to_owned(),
    });
    assert_eq!(
        by_hand(
            &config,
            &app,
            &[("README.md", None), ("src/login.rs", None)],
            &[]
        ),
        gate
    );
    assert_eq!(
        by_hand(
            &config,
            &app,
            &[("src/other.rs", Some("src/login.rs"))],
            &[]
        ),
        gate
    );
    for lock in ["Cargo.lock", "web/Cargo.lock"] {
        assert_eq!(
            by_hand(&config, &app, &[(lock, None)], &[]),
            Some(ByHand::Path(lock.to_owned()))
        );
        // Whoever merges the one file may not merge the other.
        let both = [("src/login.rs", None), (lock, None)];
        for tags in [&[][..], &["gate"]] {
            assert_eq!(
                by_hand(&config, &app, &both, tags),
                Some(ByHand::Path(lock.to_owned()))
            );
        }
    }

    assert_eq!(
        by_hand(&loaded, &app, &readme, &[]),
        Some(ByHand::Repo(app))
    );
    for (wrong, why) in [
        (
            table.replace("by_hand = [\"gate\"]\n", ""),
            "missing field `by_hand`",
        ),
        (
            table.replace("by_hand_paths = [\"**/Cargo.lock\"]\n", ""),
            "missing field `by_hand_paths`",
        ),
        (table.replace("\"gate\"", "\"gates\""), "gates"),
        (format!("{table}by_hands = []\n"), "unknown field"),
    ] {
        let refused = with(&wrong).expect_err(why).to_string();
        assert!(refused.contains(why), "{refused}");
    }
}

/// Breaks: take any path rule for one that gives the importance asked for, or a rule of another repository.
#[test]
fn a_file_has_the_importances_that_the_path_rules_give_it() {
    let routing = config().routing;
    let gives = |repo: &str, file: &str, importance: &str| {
        routing.gives(repo, file, &[importance.to_owned()])
    };
    assert!(gives("Acme/App", "src/keys/seed.rs", "gate"));
    assert!(!gives("acme/app", "src/keys/seed.rs", "design"));
    assert!(!gives("acme/site", "src/keys/seed.rs", "gate"));
}

/// Break: pass over the path rules in `Config::check`, or name one importance for each of its rules.
#[test]
fn a_path_rule_names_an_importance_there_is() {
    let sample = build();
    let loaded = Config::load(&sample).expect("the fixture loads");
    let text = |file: &str| sample.text(file).expect("the file reads");
    let routing = text("routing.toml")
        .replace("importance = \"security\"", "importance = \"secure\"");
    assert_eq!(routing.matches("\"secure\"").count(), 2);
    let refused = loaded.with_merge_gate(&text("approvals.toml"), &routing);
    let why = refused.expect_err("no such importance").to_string();
    assert!(
        why.starts_with("no importance of a path rule \"secure\"; known: "),
        "{why}"
    );
}

/// Break: pass over the scope rules in `Config::check`.
#[test]
fn a_scope_rule_names_an_importance_there_is() {
    let sample = build();
    let loaded = Config::load(&sample).expect("the fixture loads");
    let text = |file: &str| sample.text(file).expect("the file reads");
    let ruled = |importance: &str| {
        let row = format!(
            "\n[[review.scope]]\nscope = \"stored-shape\"\nrepo = \"*\"\nimportance = \"{importance}\"\n"
        );
        loaded.clone().with_merge_gate(
            &text("approvals.toml"),
            &format!("{}{row}", text("routing.toml")),
        )
    };
    let refused = ruled("desing").expect_err("no such importance").to_string();
    assert!(
        refused.starts_with("no importance of a scope rule \"desing\"; known: "),
        "{refused}"
    );
    ruled("design").expect("an importance there is");
}

/// A list whose entries hold a key that a later version brings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hints {
    hint: Vec<Hint>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hint {
    says: String,
}

/// The one switch that a version knows.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Switches {
    on: bool,
}

/// The reader of the version built from the commit of `time`.
fn version(time: &str) -> SettingsReader {
    SettingsReader {
        built_from: Some(time.parse().expect("a time")),
    }
}

/// The checks that are passed over.
trait PassedKeys {
    /// The keys of the checks that were left out.
    fn passed_keys(&self) -> Vec<&str>;
}

impl PassedKeys for Waiting {
    fn passed_keys(&self) -> Vec<&str> {
        self.passed.iter().map(|waits| waits.key.as_str()).collect()
    }
}

const HINTS: &str = r#"
[[hint]]
says = "a"
once = true

[[hint]]
says = "b"

[newer]
"hint.once" = 2026-02-01T12:00:00Z
"#;

/// Breaks: refuse the table, and the older version reads nothing; leave the key out for every version, and a slip is
/// never found; or leave out a key that no line names.
#[test]
fn an_older_version_leaves_out_a_key_that_names_a_later_one() {
    let read =
        |reader: SettingsReader, text: &str| reader.read::<Hints>("triggers.toml", text);
    let (hints, waiting) =
        read(version("2026-01-31T12:00:00Z"), HINTS).expect("the older version reads it");
    assert_eq!(waiting.passed_keys(), ["hint.once"]);
    assert_eq!(
        hints
            .hint
            .iter()
            .map(|hint| &*hint.says)
            .collect::<String>(),
        "ab"
    );

    let development = SettingsReader { built_from: None };
    for new in [version("2026-02-01T12:00:00Z"), development] {
        let why = read(new, HINTS)
            .expect_err("a key that it should know")
            .to_string();
        assert!(why.contains("unknown field `once`"), "{why}");
    }

    let unnamed = HINTS.replace("says = \"b\"", "says = \"b\"\ntwice = true");
    let why = read(version("2026-01-31T12:00:00Z"), &unnamed)
        .expect_err("a key without a line");
    assert!(why.to_string().contains("unknown field `twice`"), "{why}");
}

/// Breaks: go by the time alone, and a switch that is on reads as off; or take a type that reads past every key for one
/// that knows this one.
#[test]
fn a_key_that_the_version_knows_is_never_left_out() {
    let old = version("2026-01-31T12:00:00Z");
    let on = "on = true\nnext = true\n[newer]\non = 2026-02-01T12:00:00Z\nnext = 2026-02-01T12:00:00Z\n";
    let why = old
        .read::<Switches>("shell.toml", on)
        .expect_err("a known switch");
    assert!(
        why.to_string().contains("\"on\" is known to this version"),
        "{why}"
    );

    let (_, waiting) = old
        .read::<Table>("shell.toml", on)
        .expect("a type that knows no key");
    assert_eq!(waiting.passed_keys(), ["on", "next"]);
}

/// Break: pass such a line over, and a slip in it is never found.
#[test]
fn a_line_that_names_no_key_or_no_version_is_refused() {
    for (from, to, says) in [
        ("hint.once", "hint.onec", "names no key"),
        ("hint.once", "hints.once", "names no key"),
        (
            "2026-02-01T12:00:00Z",
            "2926-02-01T12:00:00Z",
            "still to come",
        ),
        ("2026-02-01T12:00:00Z", "2026-02-01", "no time of a commit"),
    ] {
        let text = HINTS.replace(from, to);
        for reader in [
            version("2026-01-31T12:00:00Z"),
            SettingsReader { built_from: None },
        ] {
            let why = reader
                .read::<Hints>("triggers.toml", &text)
                .expect_err(to)
                .to_string();
            assert!(why.contains(says), "{why}");
        }
    }
}

/// Breaks: let a file that closes something leave out any key, or a file that nobody listed.
#[test]
fn a_file_that_guards_something_leaves_out_no_key_but_a_switch_at_its_top() {
    let old = version("2026-01-31T12:00:00Z");
    let switch = "on = true\nnext = true\n[newer]\nnext = 2026-02-01T12:00:00Z\n";
    for name in ["routing.toml", "shell.toml"] {
        let (read, waiting) = old.read::<Switches>(name, switch).expect("a switch");
        assert!(read.on);
        assert_eq!(waiting.passed_keys(), ["next"], "{name}");
        for other in [
            switch.replace("next = true", "next = 3"),
            "on = true\n[rule]\nnext = true\n[newer]\n\"rule.next\" = 2026-02-01T12:00:00Z\n".to_owned(),
        ] {
            let why = old.read::<Switches>(name, &other).expect_err(name);
            assert!(why.to_string().contains("no switch at the top"), "{why}");
        }
    }
    for name in [
        "acts.toml",
        "app.toml",
        "approvals.toml",
        "aws.toml",
        "consents.toml",
        "disk.toml",
        "harness.toml",
        "lanes.toml",
        "limits.toml",
        "page.toml",
        "sizes.toml",
        "slack.toml",
        "wake.toml",
        "web.toml",
        "one-that-nobody-listed.toml",
    ] {
        let why = old.read::<Switches>(name, switch).expect_err(name);
        assert!(matches!(why, ConfigError::Newer { .. }), "{why}");
    }
}
