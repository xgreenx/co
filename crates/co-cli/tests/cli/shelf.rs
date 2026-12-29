//! What the application in Slack is told that it may answer from.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_cli::cmd::slack::{
    merged::{
        Merged,
        SETTINGS,
    },
    shelf::{
        LACKING,
        PERIOD,
        Pages,
        ShelfSources,
        TellsShelf,
        ToldPages,
    },
};
use co_core::{
    At,
    Clock,
    Env,
    PrState,
    Refusal,
    Whole as _,
    daemon::Serves as _,
};
use co_fixtures::{
    github::{
        Answer,
        FakeGitHub,
        Repo as _,
        ScriptedGh,
        TRUNK,
    },
    tasks::AT,
};
use co_github::{
    Association,
    Conclusion,
    Counts,
    FetchLogin,
    GitHub,
    Headline,
    Login,
    Mirrors,
    Part,
    Source,
    WorkflowRun,
};
use co_reader::{
    Page,
    ReadVersion,
    SlackLevel,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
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

impl Company {
    /// GitHub tells of `runs` as those of `acme/site`'s workflow that deploys, the newest first.
    fn deploys(&self, runs: Vec<WorkflowRun>) {
        let asked = ["acme/site", "deploy.yml", "workflow_dispatch", TRUNK];
        let mut known = self.github.workflow_runs.lock().whole();
        known.insert(asked.map(str::to_owned), runs);
    }

    /// Whether a later deployment of the first source, a live one, has not succeeded.
    fn unsettled(&self) -> Result<bool, Box<dyn Error>> {
        match self.shelf.serve(())?.files.first().map(|of| &of.version) {
            Some(ReadVersion::Live { unsettled, .. }) => Ok(*unsettled),
            version => Err(format!("not live: {version:?}").into()),
        }
    }
}

/// A clock the test sets.
struct Hands(Mutex<Timestamp>);

impl Hands {
    fn on(&self, by: Duration) {
        *self.0.lock().whole() += by;
    }
}

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().whole()
    }
}

/// A company's checkout, and a GitHub of folders.
struct Company<G = FakeGitHub> {
    folder: TempDir,
    github: Arc<G>,
    shelf: TellsShelf<G>,
    tasks: Arc<Tasks>,
    clock: Arc<Hands>,
}

/// Writes the pages it is given last.
#[derive(Default)]
struct Tasks(Mutex<Vec<Page>>);

impl Pages for Tasks {
    fn pages(&self) -> Result<Vec<Page>, Refusal> {
        Ok(self.0.lock().whole().clone())
    }
}

impl Company {
    /// One whose settings open `repositories`, with the pull requests of both its own people and a stranger.
    fn that_opens(repositories: &[&str]) -> Result<Company, Box<dyn Error>> {
        let newest = |repository: &&str| {
            let headline = |number: u64,
                            author: &str,
                            association: Association|
             -> Result<Headline, Box<dyn Error>> {
                Ok(Headline {
                    pr: format!("https://github.com/{repository}/pull/{number}")
                        .parse()?,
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
        Company::over(repositories, github)
    }
}

impl<G: GitHub + Send + Sync> Company<G> {
    /// One whose settings open `repositories`, with the pull requests that `github` tells of.
    fn over(repositories: &[&str], github: G) -> Result<Company<G>, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let main = folder.path().join("company");
        fs::create_dir_all(&main)?;
        main.init("main");
        // A copy that nobody signs in for and one that somebody does come from two folders, as if each saw only its own.
        let copies = |host: &str| Mirrors {
            folder: folder.path().join("copies"),
            source: Source {
                address: format!("file://{}/", folder.path().join(host).display()),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: Default::default(),
            },
            forks: Arc::default(),
        };
        let github = Arc::new(github);
        let sources = ShelfSources {
            copies: copies("github"),
            signed: copies("private"),
            github: Arc::clone(&github),
            pages: vec![Arc::new(ToldPages {
                env: Env::current(),
                main: main.clone(),
            })],
        };
        let settings = Arc::new(Merged::of(Env::current(), main, SETTINGS));
        let tasks = Arc::new(Tasks::default());
        let clock = Arc::new(Hands(Mutex::new(AT.parse()?)));
        let company = Company {
            shelf: TellsShelf::of(
                settings,
                sources,
                Arc::clone(&tasks) as Arc<dyn Pages>,
                Arc::clone(&clock) as Arc<dyn Clock + Send + Sync>,
            ),
            folder,
            github,
            tasks,
            clock,
        };
        company.opens(repositories)?;
        Ok(company)
    }

    /// Merges settings that open the docs of `repositories` and tell of their pull requests.
    fn opens(&self, repositories: &[&str]) -> Result<(), Box<dyn Error>> {
        let source = |repository: &&str| {
            format!(
                "[[source]]\nrepository = \"{repository}\"\nat = \"main\"\n\
                 open = [{{ paths = [\"docs\"], level = \"company\", requests = true }}]\n"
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
        self.hosts_in("github", repository)
    }

    /// The same, in the folder `host`: `private` is what only a fetch that signs in sees.
    fn hosts_in(&self, host: &str, repository: &str) -> Result<String, Box<dyn Error>> {
        let at: PathBuf = self
            .folder
            .path()
            .join(host)
            .join(format!("{repository}.git"));
        fs::create_dir_all(&at)?;
        at.init(TRUNK);
        commits(&at, "docs/fees.md", "A fee is paid once.")?;
        Ok(at.head())
    }

    /// The commit of each source, the pull requests and the pages it tells of now.
    fn told(&self) -> Result<[Vec<String>; 3], Box<dyn Error>> {
        let shelf = self.shelf.serve(())?;
        let files = shelf.files.iter();
        Ok([
            files
                .map(|of| format!("{} {}", of.repository, of.commit))
                .collect(),
            shelf
                .requests
                .iter()
                .map(|one| one.link.to_string())
                .collect(),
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
    root.commit_paths(&[path], path);
    Ok(())
}

/// Break: drop the filter on who opened a pull request.
#[test]
fn the_shelf_holds_main_s_files_the_company_s_requests_and_the_pages_for_telling()
-> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/shop"])?;
    let commit = company.hosts("acme/shop")?;
    company.merges("told/fees.md", "Fees are late today.")?;
    let [files, requests, pages] = company.told()?;
    assert_eq!(files, [format!("acme/shop {commit}")]);
    assert_eq!(requests, ["https://github.com/acme/shop/pull/1"]);
    assert_eq!(pages, ["told/fees.md: Fees are late today."]);
    Ok(())
}

/// Break: start the threads that read the sources without the part they work for.
#[test]
fn the_calls_for_the_shelf_count_for_the_part_that_asks_for_it()
-> Result<(), Box<dyn Error>> {
    let script = ScriptedGh::new(&[Answer::failed("gh: Not Found (HTTP 404)")]);
    let counts = Counts::default();
    let company = Company::over(&["acme/shop"], script.gh().counted_in(counts.clone()))?;
    company.hosts("acme/shop")?;
    let part = Part::route("shelf");
    part.clone().does(|| company.told())?;
    let parts: Vec<Part> = counts.take().into_keys().map(|asked| asked.part).collect();
    assert_eq!(parts, [part]);
    Ok(())
}

/// Breaks, each in turn: tell of a source's pull requests though its files can't be read; gather at each ask what lacks a
/// source; or keep it as long as a whole one.
#[test]
fn a_source_that_can_not_be_read_stays_out_until_it_can() -> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/late", "acme/shop"])?;
    let shop = format!("acme/shop {}", company.hosts("acme/shop")?);
    let [files, requests, _] = company.told()?;
    assert_eq!(files, slice::from_ref(&shop));
    assert_eq!(requests, ["https://github.com/acme/shop/pull/1"]);

    let late = format!("acme/late {}", company.hosts("acme/late")?);
    assert_eq!(company.told()?[0], slice::from_ref(&shop));
    company.clock.on(LACKING);
    assert_eq!(company.told()?[0], [late, shop]);
    Ok(())
}

/// Breaks, each in turn: keep a shelf while the settings stand; or gather one at each ask.
#[test]
fn a_merge_in_a_source_is_told_once_the_shelf_is_old() -> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/shop"])?;
    let before = company.hosts("acme/shop")?;
    assert_eq!(company.told()?[0], [format!("acme/shop {before}")]);
    let shop = company.folder.path().join("github/acme/shop.git");
    commits(&shop, "docs/fees.md", "A fee is paid twice.")?;
    company.clock.on(LACKING);
    assert_eq!(company.told()?[0], [format!("acme/shop {before}")]);
    company.clock.on(PERIOD - LACKING);
    assert_eq!(company.told()?[0], [format!("acme/shop {}", shop.head())]);
    Ok(())
}

/// The end of a line that opens the docs of a source at its live version.
const LIVE: &str =
    r#"at = { live = { workflow = "deploy.yml", event = "workflow_dispatch" } }"#;

/// A line that opens the docs of `repository`, with `rest`.
fn docs_of(repository: &str, rest: &str) -> String {
    format!(
        "[[source]]\nrepository = \"{repository}\"\nopen = [{{ paths = [\"docs\"], level = \"company\" }}]\n{rest}\n"
    )
}

/// A run of the workflow that deploys, on `head`, which began `hour` hours after [`AT`].
fn deploy(
    head: &str,
    hour: i64,
    conclusion: Option<Conclusion>,
) -> Result<WorkflowRun, Box<dyn Error>> {
    let began = AT.parse::<Timestamp>()? + SignedDuration::from_hours(hour);
    Ok(WorkflowRun {
        id: hour.unsigned_abs(),
        workflow: "deploy.yml".to_owned(),
        head: head.parse()?,
        head_repo: "acme/site".to_owned(),
        url: String::new(),
        started: began.into(),
        changed: began.into(),
        conclusion,
        attempt: 1,
    })
}

/// Breaks, each in turn: read a live source from its main branch; take the run that began last, however it ended; or the
/// first that succeeded; or say nothing of a later one that failed.
#[test]
fn a_live_source_is_read_at_the_commit_that_was_deployed_last()
-> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/shop"])?;
    let shop = format!("acme/shop {}", company.hosts("acme/shop")?);
    let first = company.hosts("acme/site")?;
    let site = company.folder.path().join("github/acme/site.git");
    commits(&site, "docs/fees.md", "A fee is paid twice.")?;
    let live = site.head();
    commits(&site, "docs/fees.md", "A fee is paid never.")?;
    let merged = site.head();
    company.deploys(vec![
        deploy(&merged, 4, None)?,
        deploy(&merged, 3, Some(Conclusion::Failure))?,
        deploy(&live, 2, Some(Conclusion::Success))?,
        deploy(&first, 1, Some(Conclusion::Success))?,
    ]);
    let sources = [
        docs_of("acme/site", LIVE),
        docs_of("acme/shop", "at = \"main\""),
    ];
    company.merges(SETTINGS, &format!("{LIMITS}{}", sources.concat()))?;
    assert_eq!(company.told()?[0], [format!("acme/site {live}"), shop]);
    assert!(company.unsettled()?);

    // The one that is live runs again, and GitHub shows only that.
    company.deploys(vec![
        deploy(&merged, 5, None)?,
        deploy(&live, 2, Some(Conclusion::Success))?,
    ]);
    company.clock.on(PERIOD);
    assert!(company.unsettled()?);
    company.deploys(vec![
        deploy(&merged, 5, Some(Conclusion::Success))?,
        deploy(&live, 2, Some(Conclusion::Success))?,
    ]);
    company.clock.on(PERIOD);
    assert!(!company.unsettled()?);
    Ok(())
}

/// Breaks, each in turn: read main where no run succeeded; or a deployed commit that main never held.
#[test]
fn a_live_source_stays_out_while_its_live_commit_is_not_known()
-> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&["acme/shop"])?;
    let shop = format!("acme/shop {}", company.hosts("acme/shop")?);
    let live = company.hosts("acme/site")?;
    let sources = [
        docs_of("acme/site", LIVE),
        docs_of("acme/shop", "at = \"main\""),
    ];
    company.merges(SETTINGS, &format!("{LIMITS}{}", sources.concat()))?;
    for runs in [
        vec![],
        vec![deploy(&live, 1, Some(Conclusion::Failure))?],
        vec![deploy(&"b".repeat(40), 1, Some(Conclusion::Success))?],
    ] {
        company.deploys(runs);
        assert_eq!(company.told()?[0], slice::from_ref(&shop));
        let out = company.shelf.serve(())?.out;
        assert_eq!(out, [("acme/site".parse()?, SlackLevel::Company)]);
        company.clock.on(LACKING);
    }
    company.deploys(vec![deploy(&live, 1, Some(Conclusion::Success))?]);
    assert_eq!(company.told()?[0], [format!("acme/site {live}"), shop]);
    Ok(())
}

/// Breaks, each in turn: sign in for a repository that the settings do not call private; or for none.
#[test]
fn only_a_source_listed_as_private_is_fetched_with_a_sign_in()
-> Result<(), Box<dyn Error>> {
    let company = Company::that_opens(&[])?;
    let site = company.hosts_in("private", "acme/site")?;
    let opens = |rest: &str| {
        let source = docs_of("acme/site", &format!("at = \"main\"\n{rest}"));
        company.merges(SETTINGS, &format!("{LIMITS}{source}"))
    };
    opens("")?;
    assert_eq!(company.told()?[0], [""; 0]);
    opens("private = true")?;
    assert_eq!(company.told()?[0], [format!("acme/site {site}")]);
    Ok(())
}

/// Break: keep a shelf by its age alone.
#[test]
fn a_source_taken_out_of_the_settings_is_gone_with_the_merge()
-> Result<(), Box<dyn Error>> {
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
    let writes = |pages| *company.tasks.0.lock().whole() = pages;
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
