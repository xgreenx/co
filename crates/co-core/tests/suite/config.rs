//! The build tables, read from a small company's build folder in `fixtures/build`.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::slice;

use co_core::company::{OWNER_NAME_WORD, OWNER_WORD};
use co_core::{
    Account, AskedMethod, Build, ByHand, Changed, Config, Critical, GateName, Group, Groups, MergeTable, ProjectName,
    PushRef, Repo, RouteName, Ruling, System,
};
use tempfile::TempDir;

/// The small company's checkout: `build/` and `docs/`.
fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
}

/// Whether `table` leaves a change no row of it names to the company in `repo`.
fn company_merges(table: &MergeTable, repo: &Repo) -> bool {
    let plain = Changed {
        path: "src/lib.rs",
        previous: None,
        lines: Some(Vec::new()),
    };
    table.ruling(repo, &[plain], |_, _| false) == Ruling::Company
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
            for entry in fs::read_dir(checkout().join(folder)).expect("the fixture reads") {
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
fn a_plan_s_save_asks_about_waits_only_where_the_routing_table_says_so() {
    let company = Rewritten::new();
    let asks = || {
        Config::load(&company.build())
            .expect("the tables load")
            .routing
            .ask_waits
    };
    assert!(!asks());
    company.rewrite("routing.toml", "", "ask_waits = true\n");
    assert!(asks());
}

/// Break: read past a key nobody knows, and `reviews.toml` lists no role without a word.
#[test]
fn a_list_of_roles_under_another_key_is_refused() {
    let company = Rewritten::new();
    company.rewrite("approvals.toml", "\nroles = [", "\npositions = [");
    company.rewrite("reviews.toml", "\nroles = [", "\nseats = [");
    let approvals = Config::load(&company.build()).map(|_| ()).expect_err("no roles");
    let reviews = company.build().seats().expect_err("no roles");
    assert!(approvals.to_string().contains("missing field `roles`"), "{approvals}");
    assert!(reviews.to_string().contains("unknown field `seats`"), "{reviews}");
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

/// `issues.toml` names whom the site's bug reports are told to.
#[test]
fn the_issue_watch_reads() {
    let rows = Build::compiled().issue_watch().expect("issues.toml reads");
    let site: Repo = "acme/site".parse().expect("a repo");
    let row = rows.iter().find(|row| row.repo == site).expect("the site's row");
    assert_eq!((row.label.as_str(), row.to.as_str()), ("bug-report", "team-lead"));
}

/// Claude reads the servers as its `--mcp-config` writes them. A company without the table hands a wake none, and a
/// header, which a token could stand in, has no place in it. Break: name the helper `headers_helper` in the JSON too.
#[test]
fn the_wake_servers_read_as_claude_takes_them() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    assert!(build.wake_servers().expect("no wake.toml").is_empty());

    let servers = Build::compiled().wake_servers().expect("wake.toml reads");
    assert_eq!(
        servers.to_string(),
        r#"{"mcpServers":{"maps":{"type":"http","url":"http://127.0.0.1:7000/mcp","headersHelper":"${HOME}/acme/maps-headers.sh"}}}"#
    );

    let header = "[server.maps]\nurl = \"http://127.0.0.1:7000/mcp\"\nheaders = { Authorization = \"Bearer t\" }\n";
    fs::write(folder.path().join("wake.toml"), header).expect("a file");
    build.wake_servers().expect_err("a header in the file");
}

/// `recall.toml` lists a folder, whose Markdown files read by name, and a file; one that is not there takes only itself
/// from the search, and a company without the table has no guides. Break: read the folder's other files, or refuse.
#[test]
fn the_guides_read_a_folder_and_a_file() {
    let company = tempfile::tempdir().expect("a folder");
    let at = |path: &str| company.path().join(path);
    for folder in ["build", "docs"] {
        fs::create_dir(at(folder)).expect("a folder");
    }
    let build = Build::at(at("build"));
    assert_eq!(build.guides().expect("no recall.toml"), []);
    for (file, text) in [
        ("docs/shop.md", "# Shop\n"),
        ("docs/bikes.md", "# Bikes\n"),
        ("docs/price.csv", "1,2\n"),
        ("KEYS.md", "# Keys\n"),
        ("build/recall.toml", "guides = [\"docs\", \"GONE.md\", \"KEYS.md\"]\n"),
    ] {
        fs::write(at(file), text).expect("a file");
    }
    let guides = build.guides().expect("recall.toml reads");
    let files: Vec<(&str, &str)> = guides
        .iter()
        .map(|one| (one.file.as_str(), one.text.as_str()))
        .collect();
    assert_eq!(
        files,
        [
            ("docs/bikes.md", "# Bikes\n"),
            ("docs/shop.md", "# Shop\n"),
            ("KEYS.md", "# Keys\n")
        ]
    );
}

/// A folder has one name however `recall.toml` spells it. Break: join the spelling as it stands.
#[test]
fn a_guide_is_named_by_its_plain_path() {
    let company = tempfile::tempdir().expect("a folder");
    let at = |path: &str| company.path().join(path);
    for folder in ["build", "docs"] {
        fs::create_dir(at(folder)).expect("a folder");
    }
    fs::write(at("docs/keys.md"), "# Keys\n").expect("a file");
    for spelt in ["docs", "docs/", "./docs", "docs//keys.md", "./docs/./keys.md"] {
        fs::write(at("build/recall.toml"), format!("guides = [\"{spelt}\"]\n")).expect("a file");
        let guides = Build::at(at("build")).guides().expect("recall.toml reads");
        let files: Vec<&str> = guides.iter().map(|one| one.file.as_str()).collect();
        assert_eq!(files, ["docs/keys.md"], "{spelt}");
    }
}

/// `notes.toml` names the task whose plan takes the notes a program could take the place of.
#[test]
fn the_notes_task_reads() {
    let task = Build::compiled().notes_task().expect("notes.toml reads");
    assert_eq!(task.as_deref(), Some("T-0007"));
}

/// Break: match a glob against the repository's name as GitHub spells it, or give a repository its first project alone.
#[test]
fn a_repository_is_part_of_each_project_that_names_it() {
    let projects = build().projects().expect("projects.toml reads");
    let of = |repo: &str| -> Vec<String> {
        let repo = repo.parse().expect("a repository");
        projects.of_repo(&repo).map(ToString::to_string).collect()
    };
    assert_eq!(of("acme-labs/core-contracts"), ["core"]);
    assert_eq!(of("Acme-Labs/Indexer"), ["core", "site"]);
    assert_eq!(of("acme/infra"), Vec::<String>::new());
    assert!("acme.site".parse::<ProjectName>().is_ok());
    assert!("Core".parse::<ProjectName>().is_err());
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
    let [app, infra, site] = ["Acme/App", "acme/infra", "acme/site"].map(|repo| repo.parse().expect("a repo"));
    assert!(!company_merges(&approvals.merge, &infra));
    assert!(company_merges(&approvals.merge, &app));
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
    let [company, site]: [Repo; 2] = ["ada/company", "acme/site"].map(|repo| repo.parse().expect("a repo"));
    let run = "cargo test -p company";
    let paths = ["src/main.rs", "docs/roles/reviewer.md"];
    assert_eq!(sample.unnamed_runs(&company, &paths, "all pass"), [run]);
    assert!(
        sample
            .unnamed_runs(&company, &paths, "`cargo test -p company` passes")
            .is_empty()
    );
    assert!(sample.unnamed_runs(&company, &paths[..1], "all pass").is_empty());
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
        .replace("owners = [\"release-operator\"]", "owners = [\"developer\"]")
        .replace(r#""acme/site" = "squash""#, r#""acme/site" = "rebase""#);
    let lifted = routing.replace(r#""src/keys/**", "#, "");
    assert_ne!(lifted, routing);
    let taken = loaded.with_merge_gate(&elsewhere, &lifted).expect("a gate");
    let app = "acme/app".parse().expect("a repo");
    let needs = |config: &Config| config.required(&app, &["src/keys/one.rs".to_owned()], GateName::Merge, &[]);
    let auditor = vec!["security-auditor".to_owned()];
    assert!(needs(&loaded).contains(&auditor) && !needs(&taken).contains(&auditor));
    let taken = taken.approvals;
    let owners = |gate: GateName| taken.gate(gate).map(|gate| gate.owners.clone());
    assert_eq!(owners(GateName::Merge), Some(vec!["manager".to_owned()]));
    assert_eq!(owners(GateName::Release), Some(vec!["release-operator".to_owned()]));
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
        loaded.with_merge_gate(&approvals.replacen(row, &format!("{row}{field}"), 1), &routing)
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
    assert_eq!(ruled(&frozen), Ruling::Owner(Critical::UnknownKey("frozen".to_owned())));
    let refused = with("[[gate.merge.tested]]\n", "frozen = true\n").expect_err("a field no one knows");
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
            r#""nobody" is neither "company" nor"#,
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
        fs::write(folder.path().join("approvals.toml"), approvals.replace(row, wrong)).expect("an edit");
        let refused = Config::load(&build).expect_err(why).to_string();
        assert!(refused.contains(why), "{refused}");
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
            .replace("[escalation.topic]", "manager = \"owner\"\n\n[escalation.topic]");
        fs::write(folder.path().join(file.file_name()), text).expect("it writes");
    }

    let config = Config::load(&Build::at(folder.path())).expect("the tables load");

    let infra: Repo = "acme/infra".parse().expect("a repo");
    let merge = &config.approvals.merge;
    assert!(!company_merges(merge, &infra));
    assert_eq!(merge.opener_of(&infra), Account::Owner);
    assert_eq!(merge.retargeter_of(&infra), Account::Owner);
    let routing = &config.routing;
    assert_eq!(routing.escalate("manager", None).expect("a role"), OWNER_WORD);
    assert_eq!(
        routing.escalate("developer", Some("product")).expect("a topic"),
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
    assert!(routing.route(&BTreeSet::from(["no-such-question".to_owned()])).is_err());
}

/// A role escalates to the one its row names, and a role with no row to the owner.
#[test]
fn a_role_with_no_row_escalates_to_the_owner() {
    let routing = config().routing;
    assert_eq!(routing.escalate("developer", None).expect("a role"), "team-lead");
    assert_eq!(routing.escalate("no-such-role", None).expect("a role"), OWNER_WORD);
}

/// A pinned build keeps the text it read, whatever a merge writes or unlinks after, under a folder reached through a
/// symlink too: the temporary folder's `/var` is `/private/var` on macOS; a file git is writing refuses the pin.
/// Break: look a pinned file up by `fs::canonicalize`, and the unlinked one is not found.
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

    fs::write(link.join("build/reviews.toml"), "roles = []\n").expect("a merge writes one");
    for unlinked in ["app.toml", "../docs/org.md"] {
        fs::remove_file(link.join("build").join(unlinked)).expect("a merge unlinks one");
        assert!(pinned.text(unlinked).is_ok(), "{unlinked}");
        assert!(build.text(unlinked).is_err(), "{unlinked}");
    }

    assert_eq!(pinned.text("reviews.toml").expect("pinned"), read);
    assert!(build.pinned().is_err(), "a file is missing");
    fs::copy(checkout().join("docs/org.md"), link.join("docs/org.md")).expect("it is back");
    fs::write(link.join("build/app.toml"), "[half").expect("git writes one");
    assert!(build.pinned().is_err(), "a file does not parse");
}

/// A push to a branch no reviewed push lands on, or to a name git refuses, is refused; a PR's branch is not.
#[test]
fn a_push_is_judged_only_for_a_branch_git_accepts() {
    let push = |branch: &str| PushRef {
        repo: "o/r".parse().expect("a repo"),
        branch: branch.to_owned(),
    };
    let system = System::default();
    assert_eq!(push("t010-c-core").refusal(&system), Ok(()));
    for branch in ["main", "refs/heads/x", "a..b", "-x"] {
        assert!(push(branch).refusal(&system).is_err(), "{branch}");
    }
}

/// A standing member holds any role but the manager's.
#[test]
fn a_standing_member_holds_any_role_but_the_manager_s() {
    let roles = build().staff_roles().expect("roles.toml reads");
    assert_eq!(roles, BTreeSet::from(["auditor", "developer"].map(String::from)));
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
    assert_eq!(named.narrowest(), groups(&[&["architect"], &["code-owner"]]));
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
            want: &[&["developer"], &["security-auditor"], &["architect"], &["team-lead"]],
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
            want: &[&["developer"], &["security-auditor"], &["architect"], &["team-lead"]],
        },
        Case {
            repo: "acme/app",
            files: keys,
            gate: GateName::Merge,
            tags: &[&["architect", "team-lead"], &["architect"]],
            want: &[&["developer"], &["security-auditor"], &["architect"], &["team-lead"]],
        },
        Case {
            repo: "acme/app",
            files: readme,
            gate: GateName::Merge,
            tags: &[&["architect", "security-auditor"]],
            want: &[&["developer"], &["architect", "security-auditor"], &["team-lead"]],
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
            files: &["clusters/testnet/app.yaml"],
            gate: GateName::Push,
            tags: &[],
            want: &[&["developer"], &["security-auditor"], &["team-lead"], &["manager"]],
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
        assert_eq!(got, groups(want), "{repo} {files:?} {gate:?} tagged {tags:?}");
    }
}

/// A review path glob matches as written, a leading `!` a literal character. Break: read the review globs with `!` as
/// an exclusion, and the rule matches no path.
#[test]
fn a_review_glob_starting_with_a_bang_matches_as_written() {
    let needed = config().routing.review_groups("acme/app", &["!odd/file".to_owned()]);
    assert_eq!(needed, groups(&[&["developer"], &["architect"]]));
}

/// A credential of either kind the list names is found: one by its shape, one by the text its `mixed` group holds, which
/// counts only with a digit and a letter in it. Break: count a match whatever its group holds.
#[test]
fn a_note_s_credentials_are_found() {
    let approvals = Config::load(&Build::compiled())
        .expect("the company's build loads")
        .approvals;
    for text in [
        format!("npm_{}", "a1B2c3D4e5F6".repeat(3)),
        "made-up-token=kTBGzvAmwufUxbvJDCTba1B2".to_owned(),
    ] {
        assert!(approvals.note_secret(&text).is_some(), "{text}");
    }
    for text in ["npm_config_registry", "made-up-token=the-place-where-it-is-kept"] {
        assert_eq!(approvals.note_secret(text), None, "{text}");
    }
}

/// Without its list of credentials nothing loads: each note would pass.
#[test]
fn a_missing_or_empty_list_of_credentials_is_refused() {
    let text = fs::read_to_string(build().path().join("approvals.toml")).expect("the approvals");
    let (before, after) = text.split_once("[notes]\n").expect("the notes' table");
    let (_, rest) = after.split_once("]\n").expect("its list's end");
    let folder = TempDir::new().expect("a folder");
    for file in fs::read_dir(build().path()).expect("the build folder") {
        let file = file.expect("a file").path();
        if file.extension().is_some_and(|kind| kind == "toml") {
            fs::copy(&file, folder.path().join(file.file_name().expect("a name"))).expect("a copy");
        }
    }
    for list in ["", "[notes]\nrefuse = []\n", "[note]\nrefuse = ['a']\n"] {
        fs::write(folder.path().join("approvals.toml"), format!("{before}{list}{rest}")).expect("the approvals");
        let refused = Config::load(&Build::at(folder.path())).expect_err(list).to_string();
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
    let with = |table: &str| loaded.with_merge_gate(&format!("{approvals}\n{table}"), &routing);
    let table =
        "[gate.merge.self]\nrepos = [\"acme/app\"]\nby_hand = [\"gate\"]\nby_hand_paths = [\"**/Cargo.lock\"]\n";
    let (app, site): (Repo, Repo) = (
        "acme/app".parse().expect("a repo"),
        "acme/site".parse().expect("a repo"),
    );
    let by_hand = |config: &Config, repo: &Repo, files: &[(&str, Option<&str>)], tags: &[&str]| {
        let files: Vec<Changed<'_>> = files
            .iter()
            .map(|&(path, previous)| Changed {
                path,
                previous,
                lines: None,
            })
            .collect();
        config.approvals.merge.by_hand(repo, &files, tags.iter().copied())
    };
    let readme = [("README.md", None)];

    let config = with(table).expect("the table loads");
    assert_eq!(by_hand(&config, &app, &readme, &["design"]), None);
    assert_eq!(by_hand(&config, &app, &[], &[]), Some(ByHand::Unlisted));
    assert_eq!(by_hand(&config, &site, &readme, &[]), Some(ByHand::Repo(site)));
    assert_eq!(
        by_hand(&config, &app, &readme, &["gate"]),
        Some(ByHand::Tagged("gate".to_owned()))
    );
    let gate = Some(ByHand::Importance {
        path: "src/login.rs".to_owned(),
        importance: "gate".to_owned(),
    });
    assert_eq!(
        by_hand(&config, &app, &[("README.md", None), ("src/login.rs", None)], &[]),
        gate
    );
    assert_eq!(
        by_hand(&config, &app, &[("src/other.rs", Some("src/login.rs"))], &[]),
        gate
    );
    for lock in ["Cargo.lock", "web/Cargo.lock"] {
        assert_eq!(
            by_hand(&config, &app, &[(lock, None)], &[]),
            Some(ByHand::Path(lock.to_owned()))
        );
    }

    assert_eq!(by_hand(&loaded, &app, &readme, &[]), Some(ByHand::Repo(app)));
    for (wrong, why) in [
        (table.replace("by_hand = [\"gate\"]\n", ""), "missing field `by_hand`"),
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
