//! The daemon takes the settings that stand, as it runs.

use std::{
    fs,
    slice,
    sync::Arc,
};

use co_cli::cmd::{
    daemon::taking::Taking,
    reading::AppReads,
    update::Took,
};
use co_core::{
    Build,
    PullRequestRef,
    daemon::Serves as _,
};
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::GitHub as _;
use co_messages::messages::room::Room;
use co_store::settings::Settings;
use co_watch::{
    calls::CallNews,
    ownlogin::Refused,
    watched::{
        LiveRows,
        RowsRead,
        WatchedRows,
    },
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
        let folder = TempDir::new()?;
        for name in [
            "approvals.toml",
            "limits.toml",
            "roles.toml",
            "routing.toml",
        ] {
            fs::write(folder.path().join(name), Build::compiled().text(name)?)?;
        }
        let build = Build::at(folder.path());
        let taking = Taking {
            settings: Settings::of(&build)?,
            watched: LiveRows::from(WatchedRows::of(&build)?),
            build,
            calls: CallNews::of(Arc::new(Room::opening())),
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
    assert_eq!(company.taking.watched.now().runs.len(), 1);

    let stops = "[[stops]]\nrepo = \"acme/site\"\nworkflows = [\"ci.yml\"]\n";
    for (text, named) in [(format!("{RUNS}{stops}"), 1), (RUNS.to_owned(), 0)] {
        assert_eq!(
            company.takes("runs.toml", &text)?,
            Took::These(vec!["runs.toml".to_owned()])
        );
        assert_eq!(company.taking.watched.now().stops.len(), named);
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
            "[[main]]\nrepo = \"acme/site\"\nbranch = \"main\"\nworkflows = {{ {jobs} }}\nrepair = \"30m\"\n"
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
    let github = reads.github_as_it_runs(script.path(), company.taking.watched.clone());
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

/// What the start left off is told until the next one. Break: take the mended file as any other.
#[test]
fn a_part_that_the_start_left_off_needs_a_start() -> Outcome {
    let mut company = Company::open()?;
    company.taking.watched = LiveRows::from(RowsRead {
        mains: Some(Vec::new()),
        ..RowsRead::default()
    });
    assert_eq!(company.takes("runs.toml", RUNS)?, Took::NeedsStart);
    Ok(())
}

/// A daemon over a copy of a store watches nothing. Break: have it need a start for what it never read, and it takes no
/// setting as it runs.
#[test]
fn a_daemon_that_watches_nothing_takes_the_other_files() -> Outcome {
    let mut company = Company::open()?;
    company.taking.watched = LiveRows::default();
    assert_eq!(company.takes("runs.toml", RUNS)?, Took::Nothing);
    assert_eq!(
        company.takes("limits.toml", "")?,
        Took::These(vec!["limits.toml".to_owned()])
    );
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
