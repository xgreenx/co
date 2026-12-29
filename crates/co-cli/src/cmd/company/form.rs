//! The form of a review: `co pr take` writes it, `co verdict <link>` hands it in.

use std::{
    env,
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use co_core::{
    Decision,
    PullRequestRef,
    Refusal,
    Subject,
};
use co_github::{
    GitHub,
    PullRequest,
    Source,
};
use co_messages::queue::{
    QueueCheck,
    Stop,
};
use co_review::{
    form::{
        Filled,
        FormAt,
        FormError,
        ReviewForm,
    },
    live::{
        Live,
        Reads,
    },
};
use co_store::{
    roster::Roster,
    store::Store,
};

use super::{
    Keys,
    verdict::{
        Asking,
        Given,
        Judged,
        Said,
        VerdictReads,
    },
};
use crate::{
    Checked,
    Command,
    Context,
    about::About,
};

/// The forms of the member that this session is.
pub struct Forms<'p> {
    place: &'p crate::Company<'p>,
    store: &'p Store,
    /// The member's work folder.
    folder: PathBuf,
    /// The position that the review is given for; none for its own.
    on_behalf: Option<String>,
}

impl<'p> Forms<'p> {
    /// Refused for a session that is no standing member: it has no folder to keep one in.
    pub fn of(
        place: &'p crate::Company<'p>,
        store: &'p Store,
        on_behalf: Option<String>,
    ) -> Result<Forms<'p>, Refusal> {
        let roster = Roster::of(store)?;
        let member = place.acting(store)?.standing(&roster)?.name.clone();
        Ok(Forms {
            place,
            store,
            folder: place.home()?.work().join(member),
            on_behalf,
        })
    }

    /// Where the form of the review of `pr` lies.
    fn path(&self, pr: &PullRequestRef) -> PathBuf {
        ReviewForm::path(&self.folder, pr, self.on_behalf.as_deref())
    }

    /// The form of the review of `pr` at its head: the one that lies there where it is of that head, with what is filled in
    /// already, else a new one.
    pub fn written(
        &self,
        pr: &PullRequestRef,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<PathBuf, Refusal> {
        let path = self.path(pr);
        let read = github.pull_request(Some(&pr.to_string()), None, Path::new("."))?;
        match ReviewForm::read(&path) {
            Ok(form) if form.head == read.head_sha => {}
            Ok(_) | Err(FormError::Absent(_)) => {
                self.fresh(&read, (github, source))?.write(&path)?;
            }
            Err(broken) => return Err(broken.into()),
        }
        Ok(path)
    }

    /// A form of the review of `read` at its head in which nothing is filled in.
    fn fresh(
        &self,
        read: &PullRequest,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<ReviewForm, Refusal> {
        let pr = &read.reference;
        let mut co = self.place.acting(self.store)?;
        let on_behalf = self.on_behalf.as_deref();
        let task = co.reviewer(pr, on_behalf)?.task.id;
        let asking = Asking {
            place: self.place,
            co: &co,
            github,
            source,
            read,
            on_behalf,
        };
        let asked = asking.asked(&task.parse().map_err(Refusal::of)?)?;
        let reads = Reads {
            github,
            config: self.place.config()?,
            approvals: &co.stored_reviews(github),
        };
        let live = Live::read(&reads, pr, Some(&read.head_sha));
        let files = live.as_ref().and_then(|live| live.at(&read.head_sha));
        let Some(files) = files.map(|at| at.files.as_slice()) else {
            return Err(Refusal::new(format!(
                "the files that {pr} changes at {} do not read",
                read.head_sha
            )));
        };
        let at = FormAt {
            pr,
            head: &read.head_sha,
            files,
        };
        let to_answer = asked.map(|asked| asked.to_answer).unwrap_or_default();
        Ok(co.review_form(at, &to_answer, on_behalf, env::current_dir().ok())?)
    }
}

/// A form handed in: the verdict that it holds is recorded.
pub struct HandIn {
    path: PathBuf,
    form: ReviewForm,
    /// What the command adds to it.
    said: Said,
}

impl HandIn {
    /// The one of `forms` about `pr`.
    pub(super) fn of(
        forms: &Forms<'_>,
        pr: &PullRequestRef,
        said: Said,
    ) -> Result<HandIn, Refusal> {
        let path = forms.path(pr);
        let form = ReviewForm::read(&path)?;
        Ok(HandIn { path, form, said })
    }
}

impl Command for HandIn {
    /// A `changes` stops the work it judges, and an approve steps forward.
    fn queue(&self) -> QueueCheck {
        match self.form.decision() {
            Some(Decision::Changes) => QueueCheck::Stop(Stop::Changes),
            Some(Decision::Approve) | None => QueueCheck::Forward,
        }
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.form.request]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        Judged::Form(self).on_github(ctx, &checked)
    }
}

impl HandIn {
    /// Records the verdict and takes the form away. Refused naming every gap of the form.
    pub(super) fn record(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let HandIn { path, form, said } = self;
        let Filled {
            findings,
            checks,
            critical,
            met,
        } = form.filled().map_err(|gaps| {
            Refusal::new(format!(
                "no verdict is recorded: fill in what {} lacks, then `co verdict {}` again.\n{gaps}",
                path.display(),
                form.request
            ))
        })?;
        let verdict = Given {
            id: form.task,
            subject: Subject::PullRequest(form.request),
            typed: Some(findings),
            said: Said {
                sha: Some(form.head),
                checks: Keys([checks, said.checks.0].concat()),
                critical: said.critical.or(critical),
                clone: said.clone.or(form.clone),
                met: [met, said.met].concat(),
                ..said
            },
        };
        verdict.write(place, store, reads, out)?;
        // The verdict is recorded, and a form that stays would hand it in twice.
        fs::remove_file(&path).map_err(|e| {
            Refusal::new(format!(
                "the verdict is recorded, and its form {} stays: {e}",
                path.display()
            ))
        })
    }
}
