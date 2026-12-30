//! The form of a review: `co pr take` writes it, `co verdict <link>` hands it in.

use std::{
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
    IfThere as _,
    OfPath as _,
    PullRequestRef,
    Refusal,
    RoleKey,
    Scope,
    Sha,
    Subject,
    TaskId,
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
    answers::ToReview,
    form::{
        Approves,
        DraftWords,
        Filled,
        Form as _,
        FormAt,
        FormError,
        Moved,
        ReviewForm,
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
        Leaves,
        Said,
        VerdictReads,
    },
};
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::hook::{
        post::Conversation,
        seen::LOOKS,
    },
};

/// A form as it lies in its file.
pub struct Written {
    /// The file.
    pub path: PathBuf,
    /// Why a trace of the change may be missing in it; empty where none is.
    pub lacks: String,
    form: ReviewForm,
    /// Whether it was there before, of the same commit, and its reviewer has the change.
    pub again: bool,
    /// The number and the place of each of its findings whose file a push changed since it was written.
    moved: Vec<(usize, String)>,
}

impl Written {
    /// The commit that the review is of.
    pub fn head(&self) -> &Sha {
        &self.form.head
    }

    /// Writes into it that its reviewer is given `scope` of the change.
    pub fn gives(&mut self, scope: Scope) -> Result<(), Refusal> {
        self.form.gives(scope)?;
        Ok(self.form.write(&self.path)?)
    }

    /// The call that approves the request without an edit of the form; none where the form alone takes what is left.
    pub fn line(&self) -> Option<String> {
        self.form.line()
    }

    /// A line for each finding whose file a push changed since the form was written.
    pub fn look_again(&self) -> String {
        let look = |(number, place): &(usize, String)| {
            format!("look again at finding {number}, whose file changed: {place}\n")
        };
        self.moved.iter().map(look).collect()
    }
}

/// The forms of the member that this session is.
pub struct Forms<'p> {
    place: &'p crate::Company<'p>,
    store: &'p Store,
    /// The member's work folder.
    folder: PathBuf,
    /// The position that the review is given for; none for its own.
    on_behalf: Option<String>,
    /// The request that the member reviews apart from its own work on it, and the role: its self-review has a form too.
    apart: Option<(PullRequestRef, RoleKey)>,
}

impl<'p> Forms<'p> {
    /// Refused for a session that is no standing member: it has no folder to keep one in.
    pub fn of(
        place: &'p crate::Company<'p>,
        store: &'p Store,
        on_behalf: Option<String>,
    ) -> Result<Forms<'p>, Refusal> {
        let roster = Roster::of(store)?;
        let co = place.acting(store)?;
        let member = co.standing(&roster)?.name.clone();
        let apart = match on_behalf {
            Some(_) => None,
            None => co.review_apart()?,
        };
        Ok(Forms {
            place,
            store,
            folder: place.home()?.work().join(member),
            on_behalf,
            apart,
        })
    }

    /// Where the form of the review of `pr` lies.
    pub fn path(&self, pr: &PullRequestRef) -> PathBuf {
        let apart = self.apart.as_ref().filter(|(of, _)| of == pr);
        let position = self.on_behalf.as_deref();
        let position = position.or(apart.map(|(_, role)| role.as_str()));
        ReviewForm::path(&self.folder, pr, position)
    }

    /// Writes the `words` said of `pr`, a draft that `task` links, into a form of its review: its file. Refused where one lies
    /// there, since what it holds stands nowhere else.
    pub(crate) fn begin(
        &self,
        task: &TaskId,
        pr: &PullRequestRef,
        words: DraftWords,
    ) -> Result<PathBuf, Refusal> {
        let path = self.path(pr);
        if path.exists() {
            return Err(Refusal::new(format!(
                "your review lies in the form {}: write them there",
                path.display()
            )));
        }
        let form = words.form(task.clone(), pr, self.on_behalf.as_deref())?;
        form.write(&path)?;
        Ok(path)
    }

    /// Takes the form away that was begun while `pr` was a draft: a verdict stands in its place.
    pub(crate) fn end_draft(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        let path = self.path(pr);
        match ReviewForm::of(&path, pr) {
            Ok(form) if form.draft => {
                fs::remove_file(&path).of(&path).map_err(Refusal::of)
            }
            Ok(_) | Err(FormError::Absent(_)) => Ok(()),
            Err(broken) => Err(broken.into()),
        }
    }

    /// The folder in which the change of `pr` lies as its reviewer reads it.
    pub fn text(&self, pr: &PullRequestRef) -> PathBuf {
        ReviewForm::text(&self.path(pr))
    }

    /// The file that holds what `conversation` has read of `pr`: one for whoever runs it, its author or a peer.
    pub fn kept(
        &self,
        pr: &PullRequestRef,
        conversation: &Conversation,
    ) -> Result<PathBuf, Refusal> {
        let looks = self.place.home()?.cache(LOOKS).join(conversation.as_str());
        Ok(match ReviewForm::path(&self.folder, pr, None).file_name() {
            Some(name) => looks.join(name),
            None => looks,
        })
    }

    /// The form of the review of `read` at its head, made anew with what is filled in already and is still asked.
    pub fn written(
        &self,
        read: &PullRequest,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<Written, Refusal> {
        let pr = &read.reference;
        let path = self.path(pr);
        let old = match ReviewForm::of(&path, pr) {
            Ok(form) => Some(form),
            Err(FormError::Absent(_)) => None,
            Err(broken) => return Err(broken.into()),
        };
        let (fresh, mut asked) = self.fresh(read, (github, source))?;
        let again = old
            .as_ref()
            .is_some_and(|old| old.head == read.head_sha && old.is_given());
        let (form, moved) = match old {
            Some(old) => {
                let moved = (old.head != read.head_sha)
                    .then(|| Moved::between(github, pr, (&old.head, &read.head_sha)));
                let findings = moved.as_ref().map(|moved| old.moved(moved));
                asked.to_answer = self.place.acting(self.store)?.numbered_before(
                    asked.to_answer,
                    (&fresh.task, pr),
                    (&old.head, &read.head_sha),
                    self.on_behalf.as_deref(),
                )?;
                let form = fresh.keeping(old, &asked.to_answer, moved.as_ref())?;
                (form, findings.unwrap_or_default())
            }
            None => (fresh, Vec::new()),
        };
        form.write(&path)?;
        Ok(Written {
            path,
            lacks: asked.lacks,
            form,
            again,
            moved,
        })
    }

    /// A form of the review of `read` at its head in which nothing is filled in, and what it asks.
    fn fresh(
        &self,
        read: &PullRequest,
        (github, source): (&impl GitHub, &Source),
    ) -> Result<(ReviewForm, ToReview), Refusal> {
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
        let asked = asked.unwrap_or_default();
        let clone = Given::clone_here(&pr.repo);
        let mut form = co.review_form(github, at, &asked.to_answer, clone)?;
        form.draft = read.unready();
        Ok((form, asked))
    }
}

/// A form handed in: the verdict that it holds is recorded.
pub struct HandIn {
    path: PathBuf,
    form: ReviewForm,
    /// What the command adds to it.
    pub(crate) said: Said,
}

impl HandIn {
    /// The one of `forms` about `pr`.
    pub(crate) fn of(
        forms: &Forms<'_>,
        pr: &PullRequestRef,
        said: Said,
    ) -> Result<HandIn, Refusal> {
        let path = forms.path(pr);
        let form = ReviewForm::of(&path, pr)?;
        Ok(HandIn { path, form, said })
    }

    /// The same, with what `line` says written into its file first: a refusal, a draft and a push leave it there.
    pub(crate) fn approving(
        forms: &Forms<'_>,
        pr: &PullRequestRef,
        (line, said): (Approves, Said),
    ) -> Result<HandIn, Refusal> {
        let mut form = HandIn::of(forms, pr, said)?;
        form.form.approves(&line)?;
        form.form.write(&form.path)?;
        Ok(form)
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
        let (pr, head) = (self.form.request.clone(), self.form.head.clone());
        Judged::Form(Box::new(self)).on_github(ctx, &checked)?;
        ctx.tells_brief(&pr, &head);
        Ok(ExitCode::SUCCESS)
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
    ) -> Result<Leaves, Refusal> {
        let HandIn {
            path,
            mut form,
            said,
        } = self;
        let pr = &form.request;
        let link = pr.to_string();
        let now = reads
            .github
            .pull_request(Some(&link), None, Path::new("."))?;
        if now.unready()
            && let Some(refused) = place.acting(store)?.too_early(
                form.task.as_str(),
                pr,
                said.on_behalf.as_deref(),
            )?
        {
            form.draft = true;
            form.write(&path)?;
            return Err(Refusal::new(format!(
                "{refused} Your review stays in its form, {}: `co` tells you once the request is ready.",
                path.display()
            )));
        }
        if now.head_sha != form.head {
            let forms = Forms::of(place, store, said.on_behalf)?;
            let now_written = forms.written(&now, (reads.github, &reads.source))?;
            let gaps = now_written.form.filled().err();
            let gaps = gaps.map(|gaps| gaps.to_string()).unwrap_or_default();
            let again = now_written.look_again();
            // No part of the earlier commit is printed for one of this.
            Reading::remove(&forms.text(pr)).map_err(Refusal::of)?;
            return Err(Refusal::new(format!(
                "no verdict is recorded: {pr} went on from {} to {}. The form {} is brought there and keeps what still \
                 stands. `co pr take {pr}` prints the change as it is now; where it gives no more time, `co pr diff {pr} --since` prints \
                 what changed. Fill in what is empty, then `co verdict {pr} --last` again.\n{again}{gaps}",
                form.head,
                now.head_sha,
                now_written.path.display()
            )));
        }
        let Filled {
            findings,
            checks,
            critical,
            met,
        } = form.filled().map_err(|gaps| {
            let line = match form.decision() {
                Some(Decision::Changes) => None,
                Some(Decision::Approve) | None => form.line(),
            };
            let line = line.map(|line| {
                format!("\nTo approve, say what is left in one call instead:\n{line}")
            });
            let line = line.unwrap_or_default();
            Refusal::new(format!(
                "no verdict is recorded: fill in what {} lacks, then `co verdict {} --last` again.\n{gaps}{line}",
                path.display(),
                form.request
            ))
        })?;
        let decision = form.decision();
        // One that the line named stands in the form too.
        let mut checks = checks;
        for check in said.checks.0 {
            if !checks.contains(&check) {
                checks.push(check);
            }
        }
        let verdict = Given {
            id: form.task,
            subject: Subject::PullRequest(form.request),
            typed: Some(findings),
            said: Said {
                sha: Some(form.head),
                checks: Keys(checks),
                critical: said.critical.or(critical),
                clone: said.clone.or(form.clone),
                met: [met, said.met].concat(),
                ..said
            },
        };
        // What refuses it there speaks to who hands in a findings file.
        let anew = match decision {
            Some(Decision::Changes) => String::new(),
            Some(Decision::Approve) | None => format!(
                ", or say it anew with `co verdict {link} approve --last --sha {} --answers -`, a line each on standard input",
                now.head_sha
            ),
        };
        let mend = format!(
            "Your review stays in its form, {}, which stands for a findings file: mend the answer there and `co verdict {link} --last`{anew}.",
            path.display()
        );
        let leaves = verdict
            .write(place, store, reads, out)
            .map_err(|why| why.and(Refusal::new(mend)))?;
        // The verdict is recorded, and a form that stays would hand it in twice.
        fs::remove_file(&path).if_there().map_err(|e| {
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
        })?;
        Ok(leaves)
    }
}
