//! The daemon takes the settings that stand, as it runs.

use std::fs;
use std::sync::Arc;

use co_cli::cmd::daemon::taking::Taking;
use co_cli::cmd::update::Took;
use co_core::Build;
use co_core::daemon::Serves as _;
use co_messages::messages::room::Room;
use co_store::settings::Settings;
use co_watch::calls::CallNews;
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
        for name in ["approvals.toml", "limits.toml", "roles.toml", "routing.toml"] {
            fs::write(folder.path().join(name), Build::compiled().text(name)?)?;
        }
        let build = Build::at(folder.path());
        let taking = Taking {
            settings: Settings::of(&build)?,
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

/// Break: take it as any other approval, and the open store goes on with the writer of before.
#[test]
fn another_writer_of_the_store_needs_a_start() -> Outcome {
    let company = Company::open()?;
    let before = company.taking.settings.now();
    let mut approvals: toml::Table = toml::from_str(&Build::compiled().text("approvals.toml")?)?;
    let store = toml::Table::from_iter([("writer".to_owned(), toml::Value::from("/elsewhere"))]);
    approvals.insert("store".to_owned(), store.into());
    assert_eq!(
        company.takes("approvals.toml", &toml::to_string(&approvals)?)?,
        Took::NeedsStart
    );
    assert!(Arc::ptr_eq(&before, &company.taking.settings.now()));
    Ok(())
}
