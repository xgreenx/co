//! What brings the versions of `co` by itself does in the company: it starts `co version next`, and offers the request
//! of a version in the daemon's own name.

use std::{
    io,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Env,
    Refusal,
    Repo,
    company::{
        MAIN,
        REPOSITORY,
    },
};
use co_github::{
    Gh,
    GitHub as _,
};
use co_messages::{
    envelope::MergeAsk,
    messages::record::ByItself,
    msg::notices::WatcherSends,
};
use co_review::company::CompanyError;
use co_store::{
    order::Subtask,
    settings::SettingsSet,
};
use co_watch::{
    followmain::MainNews,
    offers::OfferNews,
    train::{
        Drives,
        Opened,
        Train,
    },
};

use super::{
    Daemon,
    common::Common,
    pressing::LiveLooks,
    serves::Serves,
};
use crate::cmd::update::{
    BUILDS,
    live::CompanyRequests,
    own::Beside,
    pin::{
        LOCKED,
        PIN,
    },
    version::{
        Trials,
        Way,
    },
};

/// What the duty over the versions does, by the daemon's own means.
pub struct LiveDrives {
    /// The row of a task that each request is for.
    pub row: Subtask,
    /// The company, whose tasks link the request.
    pub looks: LiveLooks,
    /// Where the commit is read that a request was tried on.
    pub github: Arc<Gh>,
    /// What sends its merge line.
    pub sends: WatcherSends,
    /// The main checkout.
    pub main: PathBuf,
    /// The log of the last call.
    pub log: PathBuf,
    /// What has the main checkout follow main, which each call holds back.
    pub follow: Arc<MainNews>,
    /// The company's repository, whose main branch names the version.
    pub company: Repo,
    /// What has the lines judged again that merge by themselves.
    pub merges: OfferNews,
}

impl Drives for LiveDrives {
    fn start(&self) -> io::Result<()> {
        let beside = Beside {
            main: &self.main,
            log: &self.log,
        };
        let call = beside.start(&["version", "next", "--by-itself"])?;
        Arc::clone(&self.follow).after(call)
    }

    fn offer(&self, opened: &Opened) -> Result<(), Refusal> {
        let Opened {
            pr,
            head,
            passed,
            laid,
        } = opened;
        let set = self.looks.settings();
        self.looks.company(&set).link_own(&self.row, pr)?;
        let reviews = self.reviews(&set, opened)?;
        let trial: String = passed
            .iter()
            .map(|command| format!("\n- `{command}`"))
            .collect();
        let merges = opened.merges();
        let text = format!(
            "**The next version of co waits to merge:** {pr}\nWhat: every member works with the newest version of \
             co.\n{reviews}{merges}\nIts trial passed:\n- its program on a store of its own{trial}"
        );
        let files: Vec<&str> = [PIN, LOCKED]
            .into_iter()
            .chain(laid.iter().map(String::as_str))
            .collect();
        let tested_on = self.github.merge_base(&pr.repo, &MAIN, head.as_str());
        let unnamed = set
            .config
            .approvals
            .merge
            .unnamed_runs(&pr.repo, &files, &text);
        let line = MergeAsk {
            pr: pr.clone(),
            sha: head.to_string(),
            tested_on: tested_on.map_err(Refusal::of)?.to_string(),
            unnamed: Some(unnamed),
            // The pin is all that such a request changes, or it does not merge by itself.
            by_itself: laid.is_empty().then(|| ByItself { after: Vec::new() }),
        };
        self.sends.merge_line(&line, &text).map_err(Refusal::of)?;
        let env = Env::current();
        CompanyRequests {
            main: &self.main,
            env: &env,
        }
        .ready(pr)
    }

    fn looked(&self) {
        self.merges.base_moved(&self.company);
    }
}

impl LiveDrives {
    /// Which reviews `opened` needs, a line for who reads of it; empty where the settings ask for all of them anyway. It needs
    /// none once the store holds that its version was tried, and every one where a fact for that fails. Where a fact was not
    /// read, that is the error.
    fn reviews(&self, set: &SettingsSet, opened: &Opened) -> Result<String, Refusal> {
        let Opened { pr, head, laid, .. } = opened;
        let table = &set.config.approvals.merge;
        if !table.takes_tried_versions(&pr.repo) || !laid.is_empty() {
            return Ok(String::new());
        }
        let needs = |why: Refusal| format!("It needs its reviews: {why}\n");
        let env = Env::current();
        let tried = match self.looks.proofs(&env).version(pr, head) {
            Ok(tried) => tried,
            Err(why) => return Ok(needs(why)),
        };
        let mut company = self.looks.company(set);
        match company.takes_version(&*self.github, pr, &tried) {
            Ok(()) if tried.moves.back => {
                Ok("It needs no review: this version has served before.\n".to_owned())
            }
            Ok(()) => {
                Ok("It needs no review: each change in it had its own.\n".to_owned())
            }
            Err(CompanyError::Refused(why)) => Ok(needs(why)),
            Err(error) => Err(error.into()),
        }
    }
}

impl Daemon {
    /// The duty that brings the versions, which what the routes heard rings; none over a copy of the store, nor where `version.toml`
    /// leaves them to the members.
    pub(crate) fn train(
        &self,
        common: &Common<'_>,
        sends: WatcherSends,
    ) -> Result<Option<Train<LiveDrives>>, Refusal> {
        if self.serves != Serves::Company {
            return Ok(None);
        }
        let Some(next) = Trials::of(&self.build)?.next else {
            return Ok(None);
        };
        let builds = self.home.work().join(BUILDS);
        let github = self.github();
        let drives = LiveDrives {
            row: next.row,
            looks: self.looks(&common.room, &github, Arc::clone(&common.staff) as _),
            github,
            sends,
            main: self.main.clone(),
            log: Way::log(&builds),
            follow: Arc::clone(&common.main),
            company: REPOSITORY.parse()?,
            merges: common.merges.clone(),
        };
        let last_call = Way::last_call(&builds);
        let files = (last_call.clone(), Way::built_file(&builds));
        let unlaid = |e| Refusal::new(format!("{}: {e}", last_call.display()));
        Train::of(drives, files, common.train_heard.clone())
            .map(Some)
            .map_err(unlaid)
    }
}
