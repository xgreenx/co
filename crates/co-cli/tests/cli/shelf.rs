//! What the application in Slack is told that it may answer from.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::slice;
use std::sync::{Arc, Mutex, PoisonError};

use co_cli::cmd::slack::merged::{Merged, SETTINGS};
use co_cli::cmd::slack::shelf::{Pages, ShelfSources, TellsShelf, ToldPages};
use co_core::daemon::Serves as _;
use co_core::{At, Env, PrState, Refusal, SlackLevel};
use co_fixtures::github::{FakeGitHub, Repo as _};
use co_fixtures::tasks::{AT, Stopped};
use co_github::{Association, Headline, Login, Mirrors, Source};
use co_reader::Page;
use tempfile::TempDir;

/// The settings but for their sources.
pub(crate) const LIMITS: &str = r#"
[default]
company = "read"
outside = "none"
channels = "read"

[[workspace]]
id = "T0EXAMPLE"

[limits]
person_an_hour = 2
day = 5
kept_for_writers = 2
tasks_a_day = 20
task_characters = 4000
at_once = 1
dollars_an_answer = 0.05
answer_within = "3m"

[answers]
model = "a-model"
"#;

/// A company's checkout, and a GitHub of folders.
struct Company {
    folder: TempDir,
    shelf: TellsShelf<FakeGitHub>,
    tasks: Arc<Tasks>,
}

/// Writes the pages it is given last.
#[derive(Default)]
struct Tasks(Mutex<Vec<Page>>);

impl Pages for Tasks {
    fn pages(&self) -> Result<Vec<Page>, Refusal> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }
}

impl Company {
    /// One whose settings open `repositories`, with the pull requests of both its own people and a stranger.
    fn that_opens(repositories: &[&str]) -> Result<Company, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let main = folder.path().join("company");
        fs::create_dir_all(&main)?;
        main.init("main");
        let newest = |repository: &&str| {
            let headline = |number: u64, author: &str, association: Association| -> Result<Headline, Box<dyn Error>> {
                Ok(Headline {
                    pr: format!("https://github.com/{repository}/pull/{number}").parse()?,
                    title: format!("Change {number}"),
                    state: PrState::Merged,
                    since: AT.parse::<At>()?,
                    author: Login::from(author),
                    association,
                })
            };
            let headlines = vec![
                headline(1, "ada", Association::Member)?,
                headline(2, "stranger", Association::Contributor)?,
            ];
            Ok(((*repository).to_owned(), headlines))
        };
        let github = FakeGitHub {
            newest_in: repositories
                .iter()
                .map(newest)
                .collect::<Result<BTreeMap<_, _>, Box<dyn Error>>>()?,
            ..FakeGitHub::default()
        };
        let sources = ShelfSources {
            copies: Mirrors {
                folder: folder.path().join("copies"),
                source: Source {
                    address: format!("file://{}/", folder.path().join("github").display()),
                    protocol: "file",
                    helper: None,
                },
            },
            github: Arc::new(github),
            pages: vec![Arc::new(ToldPages {
                env: Env::current(),
                main: main.clone(),
            })],
        };
        let settings = Arc::new(Merged::of(Env::current(), main, SETTINGS));
        let tasks = Arc::new(Tasks::default());
        let company = Company {
            shelf: TellsShelf::of(
                settings,
                sources,
                Arc::clone(&tasks) as Arc<dyn Pages>,
                Arc::new(Stopped),
            ),
            folder,
            tasks,
        };
        company.opens(repositories)?;
        Ok(company)
    }

    /// Merges settings that open the docs of `repositories` and tell of their pull requests.
    fn opens(&self, repositories: &[&str]) -> Result<(), Box<dyn Error>> {
        let source = |repository: &&str| {
            format!(
                "[[source]]\nrepository = \"{repository}\"\npaths = [\"docs\"]\nat = \"main\"\nlevel = \"company\"\n\
                 requests = true\n"
            )
        };
        let sources: String = repositories.iter().map(source).collect();
        self.merges(SETTINGS, &format!("{LIMITS}{sources}"))
    }

    /// Merges `text` as the company's file `path`.
    fn merges(&self, path: &str, text: &str) -> Result<(), Box<dyn Error>> {
        let main = self.folder.path().join("company");
        commits(&main, path, text)?;
        main.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        Ok(())
    }

    /// GitHub has `repository`, with one commit; its id.
    fn hosts(&self, repository: &str) -> Result<String, Box<dyn Error>> {
        let at: PathBuf = self.folder.path().join("github").join(format!("{repository}.git"));
        fs::create_dir_all(&at)?;
        at.init("main");
        commits(&at, "docs/fees.md", "A fee is paid once.")?;
        Ok(at.run(&["rev-parse", "HEAD"]))
    }

    /// The commit of each source, the pull requests and the pages it tells of now.
    fn told(&self) -> Result<[Vec<String>; 3], Box<dyn Error>> {
        let shelf = self.shelf.serve(())?;
        let files = shelf.files.iter();
        Ok([
            files
                .map(|of| format!("{} {}", of.source.repository, of.commit))
                .collect(),
            shelf.requests.iter().map(|one| one.link.to_string()).collect(),
            shelf
                .pages
                .iter()
                .map(|page| format!("{}: {}", page.name, page.text))
                .collect(),
        ])
    }
}

pub(crate) fn commits(root: &Path, path: &str, text: &str) -> Result<(), Box<dyn Error>> {
    let file = root.join(path);
    fs::create_dir_all(file.parent().ok_or("a file in a folder")?)?;
    fs::write(file, text)?;
    root.run(&["add", path]);
    root.run(&["commit", "-q", "-m", path]);
    Ok(())
}

/// Break: drop the filter on who opened a pull request.
#[test]
fn the_shelf_holds_main_s_files_the_company_s_requests_and_the_pages_for_telling() -> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/shop"])?;
    let commit = company.hosts("acme/shop")?;
    company.merges("told/fees.md", "Fees are late today.")?;
    let [files, requests, pages] = company.told()?;
    assert_eq!(files, [format!("acme/shop {commit}")]);
    assert_eq!(requests, ["https://github.com/acme/shop/pull/1"]);
    assert_eq!(pages, ["told/fees.md: Fees are late today."]);
    Ok(())
}

/// Break: tell of a source's pull requests though its files can't be read, or keep a shelf that lacks a source.
#[test]
fn a_source_that_can_not_be_read_stays_out_until_it_can() -> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/late", "acme/shop"])?;
    let shop = format!("acme/shop {}", company.hosts("acme/shop")?);
    let [files, requests, _] = company.told()?;
    assert_eq!(files, slice::from_ref(&shop));
    assert_eq!(requests, ["https://github.com/acme/shop/pull/1"]);

    let late = format!("acme/late {}", company.hosts("acme/late")?);
    assert_eq!(company.told()?[0], [late, shop]);
    Ok(())
}

/// Break: keep a shelf by its age alone.
#[test]
fn a_source_taken_out_of_the_settings_is_gone_with_the_merge() -> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/shop"])?;
    company.hosts("acme/shop")?;
    assert_eq!(company.told()?[0].len(), 1);
    company.opens(&[])?;
    let [files, requests, _] = company.told()?;
    assert_eq!((files, requests), (vec![], vec![]));
    Ok(())
}

/// Break: gather the tasks with the rest of the shelf, and one kept back is told of for minutes.
#[test]
fn a_task_kept_back_is_gone_at_the_next_ask() -> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&[])?;
    let writes = |pages| *company.tasks.0.lock().unwrap_or_else(PoisonError::into_inner) = pages;
    writes(vec![Page {
        name: "tasks/T-0007".to_owned(),
        text: "step: execution".to_owned(),
        level: SlackLevel::Work,
    }]);
    let [_, _, pages] = company.told()?;
    assert_eq!(pages, ["tasks/T-0007: step: execution"]);
    writes(Vec::new());
    let [_, _, pages] = company.told()?;
    assert_eq!(pages, [""; 0]);
    Ok(())
}
