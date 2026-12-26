//! What serves now: this program, and the page beside it.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    IfThere as _,
    Refusal,
    Repo,
    Whole as _,
    company::PROGRAM_REPOSITORY,
};
use co_github::{
    Commit,
    Mirrors,
};
use co_watch::program::{
    Built,
    Program,
    Served,
    Serving,
};
use co_web::WebPage;

use crate::cmd::update::web::Web;

/// This program and the page that stands beside it, which an update may change, or put back, while the program runs. The
/// link beside the program says which commit serves: the settings may already name a page that is not laid yet, or one
/// that was put back.
pub struct Live {
    /// The repository of co's code.
    repo: Repo,
    /// This program; none where it knows no commit of its own.
    program: Option<Arc<dyn Program>>,
    /// The path that this program was started by, which may be a link that an update turns.
    binary: PathBuf,
    /// The settings that name the page's repository.
    settings: PathBuf,
    copies: Mirrors,
    /// The page of the last ask, which has read its history.
    page: Mutex<Option<(Commit, Arc<dyn Program>)>>,
}

impl Live {
    /// `program`, started as `binary`, and the page beside it, of the repository that the file `settings` names. No other
    /// thread fetches the page's repository into `copies`.
    pub fn of(
        program: Option<Arc<dyn Program>>,
        binary: PathBuf,
        settings: PathBuf,
        copies: Mirrors,
    ) -> Result<Live, Refusal> {
        Ok(Live {
            repo: PROGRAM_REPOSITORY.parse()?,
            program,
            binary,
            settings,
            copies,
            page: Mutex::default(),
        })
    }

    /// The commit of the page that serves; none where no page stands beside the program, or no settings name one.
    fn page(&self) -> Result<Option<Commit>, Refusal> {
        let unread = |path: &Path| {
            let path = path.display().to_string();
            move |error: io::Error| Refusal::new(format!("{path} does not read: {error}"))
        };
        let binary = fs::canonicalize(&self.binary).map_err(unread(&self.binary))?;
        let link = WebPage::beside(&binary);
        let laid = fs::read_link(&link).if_there().map_err(unread(&link))?;
        let Some(rev) = laid.and_then(|laid| WebPage::named(laid.file_name()?)) else {
            return Ok(None);
        };
        let settings = &self.settings;
        let text = fs::read_to_string(settings).if_there();
        let Some(text) = text.map_err(unread(settings))? else {
            return Ok(None);
        };
        let web: Web = text
            .parse()
            .map_err(|e| Refusal::new(format!("{}: {e}", settings.display())))?;
        let named = Commit::from(web);
        Ok(Some(Commit { rev, ..named }))
    }
}

impl Serving for Live {
    fn now(&self) -> Served {
        let mut served = Served::default();
        match self.page() {
            Ok(Some(page)) => {
                let mut last = self.page.lock().whole();
                let known = last.take().filter(|(commit, _)| *commit == page);
                let (page, program) = known.unwrap_or_else(|| {
                    let (repo, copies) = (page.repo.clone(), self.copies.clone());
                    let built = Built::at(repo, page.rev.as_str(), copies);
                    (page, Arc::new(built))
                });
                served
                    .programs
                    .insert(page.repo.clone(), Arc::clone(&program));
                *last = Some((page, program));
            }
            Ok(None) => {}
            // A page stands there, but not even its repository is known.
            Err(error) => served.unread = Some(error),
        }
        if let Some(program) = &self.program {
            served
                .programs
                .insert(self.repo.clone(), Arc::clone(program));
        }
        served
    }
}
