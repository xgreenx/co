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
        Form as _,
        FormAt,
        FormError,
        Moved,
        ReviewForm,
        ToAnswer,
    },
    live::{
        Live,
        Reads,
    },
    reading::Reading,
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

    /// The folder in which the change of `pr` lies as its reviewer reads it.
    pub fn text(&self, pr: &PullRequestRef) -> PathBuf {
        ReviewForm::text(&self.path(pr))
    }

    /// The form of the review of `pr` at its head, with what is filled in already: one of an earlier head is brought to it.
    pub fn written(
        &self,
        pr: &PullRequestRef,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<PathBuf, Refusal> {
        let path = self.path(pr);
        let read = github.pull_request(Some(&pr.to_string()), None, Path::new("."))?;
        let old = match ReviewForm::read(&path) {
            Ok(form) if form.head == read.head_sha => return Ok(path),
            Ok(form) => Some(form),
            Err(FormError::Absent(_)) => None,
            Err(broken) => return Err(broken.into()),
        };
        let (fresh, to_answer) = self.fresh(&read, (github, source))?;
        let form = match old {
            Some(old) => {
                let moved = Moved::between(github, pr, (&old.head, &read.head_sha));
                fresh.keeping(old, &to_answer, &moved)?
            }
            None => fresh,
        };
        form.write(&path)?;
        Ok(path)
    }

    /// A form of the review of `read` at its head in which nothing is filled in, and what it asks.
    fn fresh(
        &self,
        read: &PullRequest,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<(ReviewForm, ToAnswer), Refusal> {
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
        let Some(live) = live.as_ref().and_then(|live| live.at(&read.head_sha)) else {
            return Err(Refusal::new(format!(
                "the files that {pr} changes at {} do not read",
                read.head_sha
            )));
        };
        let linted = live
            .base_sha
            .clone()
            .and_then(|base| self.place.lints_say(pr, base, read.head_sha.clone()));
        let at = FormAt {
            pr,
            head: &read.head_sha,
            live,
            linted: linted.as_ref(),
            on_behalf,
        };
        let to_answer = asked.map(|asked| asked.to_answer).unwrap_or_default();
        let clone = env::current_dir().ok();
        let form = co.review_form(github, at, &to_answer, clone)?;
        Ok((form, to_answer))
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
    pub(crate) fn of(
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
        Judged::Form(Box::new(self)).on_github(ctx, &checked)
    }
}

impl HandIn {
    /// Records the verdict and takes the form away. Refused naming every gap of the form.
    pub(crate) fn record(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let HandIn { path, form, said } = self;
        let pr = &form.request;
        let link = pr.to_string();
        let now = reads
            .github
            .pull_request(Some(&link), None, Path::new("."))?;
        if now.head_sha != form.head {
            let forms = Forms::of(place, store, said.on_behalf)?;
            let path = forms.written(pr, (reads.github, &reads.source))?;
            let gaps = ReviewForm::read(&path)?.filled().err();
            let gaps = gaps.map(|gaps| gaps.to_string()).unwrap_or_default();
            return Err(Refusal::new(format!(
                "no verdict is recorded: {pr} went on from {} to {}. The form {} is brought there and keeps what still \
                 stands. Read what changed, `co pr diff {pr} --since`, fill in what is empty, then `co verdict {pr}` \
                 again.\n{gaps}",
                form.head,
                now.head_sha,
                path.display()
            )));
        }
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
        })?;
        let text = ReviewForm::text(&path);
        Reading::remove(&text).map_err(|e| {
            Refusal::new(format!(
                "the verdict is recorded, and the text of the change in {} stays: {e}",
                text.display()
            ))
        })
    }
}
