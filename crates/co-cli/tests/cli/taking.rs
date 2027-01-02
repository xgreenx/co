//! The daemon takes the settings that stand, as it runs.

use std::{
    collections::BTreeSet,
    fs,
    slice,
    sync::Arc,
};

use co_cli::cmd::{
    daemon::{
        parts::{
            Parts,
            PartsOf,
        },
        taking::Taking,
    },
    reading::AppReads,
    settings::{
        Read,
        Setting,
    },
    update::Took,
};
use co_core::{
    Build,
    NOTES_FILE,
    PullRequestRef,
    SET_FILES,
    daemon::Serves as _,
};
use co_fixtures::github::{
    Answer,
    Repo as _,
    ScriptedGh,
};
use co_github::GitHub as _;
use co_messages::messages::room::Room;
use co_store::settings::Settings;
use co_watch::{
    calls::CallNews,
    ownlogin::Refused,
    weekly::Every,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// A company's settings and the daemon's answer over them.
struct Company {
    folder: TempDir,
    taking: Taking,
}

impl Company {
    fn open() -> Outcome<Company> {
        Company::holding(&[])
    }

    /// One whose daemon starts with `files` too, each by its name with its text.
    fn holding(files: &[(&str, &str)]) -> Outcome<Company> {
        let folder = TempDir::new()?;
        for name in [
            "approvals.toml",
            "limits.toml",
            "roles.toml",
            "routing.toml",
        ] {
            fs::write(folder.path().join(name), Build::compiled().text(name)?)?;
        }
        for (name, text) in files {
            fs::write(folder.path().join(name), text)?;
        }
        let build = Build::at(folder.path());
        let taking = Taking {
            settings: Settings::of(&build)?,
            parts: Arc::new(Parts::of(PartsOf::Company {
                main: build.clone(),
                own: build.clone(),
            })),
            build,
            hearers: vec![Arc::new(CallNews::of(Arc::new(Room::opening())))],
        };
        Ok(Company { folder, taking })
    }

    /// Writes the settings file `name` anew and has the daemon take what stands.
    fn takes(&self, name: &str, text: &str) -> Outcome<Took> {
        fs::write(self.folder.path().join(name), text)?;
        Ok(self.taking.serve(())?)
    }
}

/// Breaks, each in turn: answer that nothing changed; or name each file of the set.
#[test]
fn the_daemon_names_the_files_it_took_and_nothing_the_second_time() -> Outcome {
    let company = Company::open()?;
    assert_eq!(
        company.takes("limits.toml", "")?,
        Took::These(vec!["limits.toml".to_owned()])
    );
    assert_eq!(company.takes("limits.toml", "")?, Took::Nothing);
    assert_eq!(company.taking.settings.now().limits.limits, []);
    Ok(())
}

/// Break: take the good file beside the one that does not read.
#[test]
fn a_file_that_does_not_read_is_refused_with_the_others() -> Outcome {
    let company = Company::open()?;
    let before = company.taking.settings.now();
    fs::write(company.folder.path().join("limits.toml"), "")?;
    let took = company.takes("routing.toml", "[half")?;
    assert!(
        matches!(&took, Took::Refused(why) if why.starts_with("routing.toml does not parse")),
        "{took:?}"
    );
    assert!(Arc::ptr_eq(&before, &company.taking.settings.now()));
    Ok(())
}

/// One workflow whose runs somebody hears of.
const RUNS: &str = "[[watch]]\nrepo = \"acme/site\"\nworkflows = [\"live.yml\"]\nevent = \"schedule\"\nto = \"team-lead\"\n";

/// Breaks: leave the rows of the start; name the file though its rows are the same; or leave out whose runs an order stops.
#[test]
fn the_daemon_takes_the_watched_runs_as_it_runs() -> Outcome {
    let company = Company::open()?;
    assert_eq!(
        company.takes("runs.toml", RUNS)?,
        Took::These(vec!["runs.toml".to_owned()])
    );
    assert_eq!(
        company.takes("runs.toml", &format!("# a comment\n{RUNS}"))?,
        Took::Nothing
    );
    assert_eq!(company.taking.parts.watched.now().runs.len(), 1);

    let stops = "[[stops]]\nrepo = \"acme/site\"\nworkflows = [\"ci.yml\"]\n";
    for (text, named) in [(format!("{RUNS}{stops}"), 1), (RUNS.to_owned(), 0)] {
        assert_eq!(
            company.takes("runs.toml", &text)?,
            Took::These(vec!["runs.toml".to_owned()])
        );
        assert_eq!(company.taking.parts.watched.now().stops.len(), named);
    }
    Ok(())
}

/// GitHub's answer for the checks of pull request 31 of acme/site, which goes into main.
const CHECKS: &str = include_str!("../../../co-github/tests/checks/cancelled-try.json");

/// The reader of GitHub that the daemon made as it started, by which its merges go. Break: name the jobs of the start.
#[test]
fn a_job_added_to_a_main_branch_tests_a_head_as_the_daemon_runs() -> Outcome {
    let company = Company::open()?;
    let main = |jobs: &str| {
        format!(
            "[[main]]\nrepo = \"acme/site\"\nworkflows = {{ {jobs} }}\nrepair = \"30m\"\n"
        )
    };
    company.takes("runs.toml", &main("\"ci.yml\" = \"whole\""))?;
    let script = ScriptedGh::new(&[
        Answer::ok(CHECKS),
        Answer::ok(NO_NOTES),
        Answer::ok(CHECKS),
        Answer::ok(NO_NOTES),
    ]);
    let build = company.taking.build.clone();
    let reads = AppReads {
        app: Arc::new(build.clone()),
        build,
        refused: Refused::default(),
    };
    let github =
        reads.github_as_it_runs(script.path(), company.taking.parts.watched.clone());
    let pr: PullRequestRef = "https://github.com/acme/site/pull/31".parse()?;
    let tests = || -> Outcome<Vec<String>> {
        Ok(github.checks(slice::from_ref(&pr))?.whole()?[&pr]
            .tests
            .clone())
    };
    assert_eq!(tests()?, ["whole"]);

    company.takes(
        "runs.toml",
        &main("\"ci.yml\" = \"whole\", \"new.yml\" = \"added\""),
    )?;
    assert_eq!(tests()?, ["whole", "added"]);
    Ok(())
}

/// GitHub's answer for the annotations of no check.
const NO_NOTES: &str = r#"{"data": {"nodes": []}}"#;

/// Break: take the limits beside it.
#[test]
fn watched_runs_that_do_not_read_are_refused_with_the_others() -> Outcome {
    let company = Company::open()?;
    let before = company.taking.settings.now();
    fs::write(company.folder.path().join("limits.toml"), "")?;
    let filtered =
        format!("{RUNS}branch = \"main\"\n").replace("schedule", "workflow_run");
    let took = company.takes("runs.toml", &filtered)?;
    assert!(
        matches!(&took, Took::Refused(why) if why.starts_with("runs.toml: ")),
        "{took:?}"
    );
    assert!(Arc::ptr_eq(&before, &company.taking.settings.now()));
    Ok(())
}

/// A part that the start left off for a file that did not read. Break: have it wait for a start.
#[test]
fn a_file_mended_after_the_start_is_taken() -> Outcome {
    let company = Company::holding(&[("runs.toml", "[half")])?;
    assert_eq!(company.taking.parts.watched.now().runs.len(), 0);
    assert_eq!(
        company.takes("runs.toml", RUNS)?,
        Took::These(vec!["runs.toml".to_owned()])
    );
    assert_eq!(company.taking.parts.watched.now().runs.len(), 1);
    assert_eq!(company.taking.parts.starts.now().failed(), None);
    Ok(())
}

/// Breaks: take a list of deployments that does not read for an empty one; or forget the last good one for a broken file.
#[test]
fn deployments_are_unknown_until_their_file_reads_once() -> Outcome {
    let company = Company::holding(&[("deploys.toml", "[half")])?;
    let deploys = || company.taking.parts.deploys.now();
    assert_eq!(*deploys(), None);

    company.takes("deploys.toml", "")?;
    assert_eq!(deploys().as_ref().as_ref().map(Vec::len), Some(0));

    let took = company.takes("deploys.toml", "[half")?;
    assert!(matches!(took, Took::Refused(_)), "{took:?}");
    assert_eq!(deploys().as_ref().as_ref().map(Vec::len), Some(0));
    Ok(())
}

/// A daemon over a copy of a store watches nothing. Break: have it take the rows, and a test's daemon asks GitHub.
#[test]
fn a_daemon_that_watches_nothing_takes_the_other_files() -> Outcome {
    let mut company = Company::open()?;
    company.taking.parts =
        Arc::new(Parts::of(PartsOf::Copy(company.taking.build.clone())));
    assert_eq!(company.takes("runs.toml", RUNS)?, Took::Nothing);
    assert_eq!(
        company.takes("limits.toml", "")?,
        Took::These(vec!["limits.toml".to_owned()])
    );
    Ok(())
}

/// The files with a part of their own, each read by the daemon where the App has a file.
const PARTS: [&str; 12] = [
    "alerts.toml",
    "budget.toml",
    "checks.toml",
    "deploys.toml",
    "issues.toml",
    "prices.toml",
    "reader.toml",
    "reviews.toml",
    "runs.toml",
    "second-look.toml",
    "times.toml",
    "watches.toml",
];

/// What a model of the company's costs.
const PRICE: &str = "[model.a-model]\npage = \"anthropic\"\ncard = { input = 1.0, write_5m = 1.25, write_1h = 2.0, read = 0.1, output = 5.0 }\n";

/// A watch of the company's.
const WATCH: &str =
    "[[watch]]\nname = \"site\"\nrun = \"site\"\nevery = \"1m\"\nto = \"manager\"\n";

/// The files that hold, among other things, what the process is built on.
const BUILT_ON: [&str; 5] = [
    "app.toml",
    "docker.toml",
    "page.toml",
    "roles.toml",
    "version.toml",
];

/// Break: name a file `AsItRuns` that the daemon does not take, and its change counts only from the next start, though
/// the update calls it taken.
#[test]
fn the_files_that_the_daemon_takes_as_it_runs_are_all_tried_here() {
    let taken = Setting::ALL
        .into_iter()
        .filter(|setting| setting.when_read() == Read::AsItRuns)
        .map(Setting::file);
    // The limits keep the closed tasks that it names.
    let tried = PARTS
        .into_iter()
        .chain(BUILT_ON)
        .chain(SET_FILES)
        .chain([NOTES_FILE]);
    assert_eq!(BTreeSet::from_iter(taken), BTreeSet::from_iter(tried));
}

/// Break: leave one of them out of what is taken, and its part goes by what the daemon read as it started.
#[test]
fn each_part_goes_by_its_file_as_the_daemon_runs() -> Outcome {
    let compiled = |name: &str| Build::compiled().text(name);
    for name in PARTS {
        let whole = match name {
            // The sample's say nothing.
            "budget.toml" => "accounts = \"budget.json\"\n".to_owned(),
            "times.toml" => "[waits]\nnext = \"5m\"\n".to_owned(),
            "checks.toml" => "[room]\nupdate_gb = 3\n".to_owned(),
            "prices.toml" => PRICE.to_owned(),
            "watches.toml" => WATCH.to_owned(),
            _ => compiled(name)?,
        };
        let (app, reader) = (compiled("app.toml")?, compiled("reader.toml")?);
        let mut files = vec![("app.toml", app.as_str())];
        if name != "reader.toml" {
            files.push(("reader.toml", &reader));
        }
        let company = Company::holding(&files)?;
        let took = Took::These(vec![name.to_owned()]);
        assert_eq!(company.takes(name, &whole)?, took, "{name}");
        assert_eq!(
            company.takes(name, &format!("# a comment\n{whole}"))?,
            Took::Nothing,
            "{name}"
        );
        fs::remove_file(company.folder.path().join(name))?;
        assert_eq!(company.taking.serve(())?, took, "{name} is gone");
    }
    Ok(())
}

/// Break: take one of them, and the daemon says that it goes by it and does not.
#[test]
fn what_the_process_is_built_on_needs_a_start() -> Outcome {
    let compiled = |name: &str| Build::compiled().text(name);
    let roles = compiled("roles.toml")?;
    let renamed = roles.replacen(
        "[role.developer]",
        "[role.developer]\ncalled = \"builder\"",
        1,
    );
    for (name, text) in [
        ("app.toml", compiled("app.toml")?),
        ("docker.toml", compiled("docker.toml")?),
        ("version.toml", "follow = true\n".to_owned()),
        ("roles.toml", renamed),
    ] {
        let company = Company::open()?;
        fs::write(company.folder.path().join("limits.toml"), "")?;
        let before = company.taking.settings.now();
        assert_eq!(company.takes(name, &text)?, Took::NeedsStart, "{name}");
        assert!(
            Arc::ptr_eq(&before, &company.taking.settings.now()),
            "{name}: the others wait for the start too"
        );
    }
    Ok(())
}

/// Breaks: leave out the file that keeps the builds quiet; or the owner's page, which counts as main has it.
#[test]
fn another_quiet_file_and_another_page_need_a_start() -> Outcome {
    const PAGE: &str = "unnamed = []\n";
    let site = "[site]\nhost = \"co.localhost:8444\"\nowner = \"ada\"\nasked = \"Host\"\nlogin = \"X-Page-Owner\"\noutside = \"X-Page-Outside\"\n";
    let mut company = Company::holding(&[("page.toml", PAGE)])?;
    let folder = company.folder.path().to_owned();
    let on_main = |page: &str| -> Outcome {
        fs::write(folder.join("page.toml"), page)?;
        folder.commit_all("the page");
        folder.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        Ok(())
    };
    folder.init("main");
    on_main(PAGE)?;
    let build = company.taking.build.clone();
    company.taking.parts = Arc::new(Parts::of(PartsOf::Company {
        main: build.clone(),
        own: build,
    }));

    let noted = format!("# a comment\n{PAGE}");
    assert_eq!(company.takes("page.toml", &noted)?, Took::Nothing);
    let quiet = format!("quiet = \"~/quiet\"\n{PAGE}");
    assert_eq!(company.takes("page.toml", &quiet)?, Took::NeedsStart);
    on_main(&format!("{PAGE}{site}"))?;
    assert_eq!(company.takes("page.toml", PAGE)?, Took::NeedsStart);
    Ok(())
}

/// Break: compare the whole file, and each new day of a weekly run starts the daemon anew.
#[test]
fn a_role_s_weekly_day_is_taken() -> Outcome {
    let company = Company::open()?;
    let roles = Build::compiled().text("roles.toml")?;
    let every = roles
        .lines()
        .find(|line| line.starts_with("every = "))
        .ok_or("a role with a weekly run")?;
    assert_eq!(
        company.takes(
            "roles.toml",
            &roles.replacen(every, "every = \"friday 01:02\"", 1)
        )?,
        Took::These(vec!["roles.toml".to_owned()])
    );
    let due: Vec<Every> = company
        .taking
        .parts
        .weekly
        .now()
        .values()
        .copied()
        .collect();
    assert!(due.contains(&"friday 01:02".parse()?), "{due:?}");
    Ok(())
}

/// Break: take it as any other approval, and the open store goes on with the writer of before.
#[test]
fn another_writer_of_the_store_needs_a_start() -> Outcome {
    let company = Company::open()?;
    let before = company.taking.settings.now();
    let mut approvals: toml::Table =
        toml::from_str(&Build::compiled().text("approvals.toml")?)?;
    let store =
        toml::Table::from_iter([("writer".to_owned(), toml::Value::from("/elsewhere"))]);
    approvals.insert("store".to_owned(), store.into());
    assert_eq!(
        company.takes("approvals.toml", &toml::to_string(&approvals)?)?,
        Took::NeedsStart
    );
    assert!(Arc::ptr_eq(&before, &company.taking.settings.now()));
    Ok(())
}
