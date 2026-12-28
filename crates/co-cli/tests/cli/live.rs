//! What the daemon takes to serve: itself, and the page that stands beside its program.

use std::{
    fs::{
        self,
        File,
    },
    os::unix::fs::symlink,
    path::PathBuf,
    sync::Arc,
};

use co_cli::cmd::daemon::live::Live;
use co_core::{
    Repo,
    Sha,
    company::PROGRAM_REPOSITORY,
};
use co_fixtures::{
    github::Repo as _,
    tasks::commit_id,
};
use co_github::{
    FetchLogin,
    Mirrors,
    Source,
};
use co_watch::program::{
    Built,
    Program,
    Serving as _,
};
use co_web::WebPage;
use tempfile::TempDir;

const PAGE: &str = "acme/page";

/// A folder with the installed program, its settings, and the page's repository as GitHub serves it.
struct Installed {
    root: TempDir,
}

impl Installed {
    fn new() -> Installed {
        let installed = Installed {
            root: tempfile::tempdir().unwrap(),
        };
        File::create(installed.at("co-1")).unwrap();
        symlink("co-1", installed.at("co-current")).unwrap();
        fs::create_dir_all(installed.origin()).unwrap();
        installed.origin().init("main");
        installed
    }

    fn at(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn origin(&self) -> PathBuf {
        self.at("origin").join(format!("{PAGE}.git"))
    }

    fn copies(&self) -> Mirrors {
        Mirrors {
            folder: self.at("copies"),
            source: Source {
                address: format!("file://{}/", self.at("origin").display()),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: Default::default(),
            },
            forks: Arc::default(),
        }
    }

    /// Merges `text` into the page's main.
    fn merges(&self, text: &str) -> Sha {
        fs::write(self.origin().join("a.txt"), text).unwrap();
        commit_id(&self.origin().commit_all(text))
    }

    /// The settings name the page of `commit`.
    fn names(&self, commit: &Sha) {
        let text = format!("repository = \"{PAGE}\"\ncommit = \"{commit}\"\n");
        fs::write(self.at("web.toml"), text).unwrap();
    }

    /// The page of `commit` stands beside the program.
    fn lays(&self, commit: &Sha) {
        let link = WebPage::beside(&self.at("co-1"));
        let turned = self.at("turned");
        symlink(WebPage::folder(commit), &turned).unwrap();
        fs::rename(turned, link).unwrap();
    }

    fn live(&self, program: Option<Arc<dyn Program>>) -> Live {
        let (binary, settings) = (self.at("co-current"), self.at("web.toml"));
        Live::of(program, binary, settings, self.copies()).unwrap()
    }
}

/// Breaks: take the commit that the settings name for the one that serves; or go on with the page of the daemon's start.
#[test]
fn the_page_beside_the_program_tells_which_merges_serve() {
    let installed = Installed::new();
    let [older, newer] = ["one", "two"].map(|text| installed.merges(text));
    let live = installed.live(None);
    let page: Repo = PAGE.parse().unwrap();
    let holds = |commit: &Sha| live.now().programs[&page].holds(commit).unwrap();
    installed.names(&newer);
    installed.lays(&older);
    assert_eq!([&older, &newer].map(holds), [true, false], "not laid yet");
    installed.lays(&newer);
    assert_eq!([&older, &newer].map(holds), [true, true]);
    installed.lays(&older);
    assert_eq!([&older, &newer].map(holds), [true, false], "put back");
}

/// Breaks: name a page where none stands or no settings tell its repository; take settings that do not read for none.
#[test]
fn a_repository_is_told_of_once_its_commit_is_known() {
    let installed = Installed::new();
    let commit = installed.merges("one");
    let own: Repo = PROGRAM_REPOSITORY.parse().unwrap();
    let built = Built::at(own.clone(), commit.as_str(), installed.copies());
    let live = installed.live(Some(Arc::new(built)));
    let told = |live: &Live| -> Vec<String> {
        live.now().programs.keys().map(Repo::to_string).collect()
    };
    assert_eq!(told(&live), [own.to_string()], "no page stands there");
    installed.lays(&commit);
    assert_eq!(told(&live), [own.to_string()], "no settings name it");
    installed.names(&commit);
    let mut both = [own.to_string(), PAGE.to_owned()];
    both.sort();
    assert_eq!(told(&live), both);
    assert!(live.now().unread.is_none());
    assert_eq!(told(&installed.live(None)), [PAGE], "a development build");
    fs::write(installed.at("web.toml"), "repository = 1\n").unwrap();
    assert_eq!(
        told(&live),
        [own.to_string()],
        "it serves whatever the page does"
    );
    assert!(
        live.now().unread.is_some(),
        "the page's repository is not known"
    );
}
