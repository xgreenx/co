//! What `co` knows of a review before its reviewer read the change, gathered into its form.

use std::path::PathBuf;

use co_core::{
    ChangeName,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    VerdictAct,
};
use co_github::{
    FileDiff,
    GitHub,
};
use co_lints::{
    Kept,
    Linted,
};
use co_store::{
    store::Store,
    task::Tasks as _,
};

use super::{
    Known,
    Moved,
    ReviewForm,
    Theirs,
    ToAnswer,
    rounds::Rounds,
};
use crate::{
    answers::{
        AskedAt,
        NoCallers,
    },
    back::Approver,
    company::{
        Company,
        CompanyError,
    },
    lifts::Lifter,
    live::AtHead,
    verdict::Reviewer,
};

/// A pull request at its head, for which a form is written.
#[derive(Clone, Copy, Debug)]
pub struct FormAt<'r> {
    /// The request.
    pub pr: &'r PullRequestRef,
    /// Its head.
    pub head: &'r Sha,
    /// What the merge there needs, and the files that it changes.
    pub live: &'r AtHead,
    /// What the lints say of the change; none where nobody asked them.
    pub linted: Option<&'r Linted>,
    /// What the checks say that its repository keeps; none where nobody asked them.
    pub kept: Option<&'r Kept>,
    /// The position that the reviewer gives the review for; none for its own.
    pub on_behalf: Option<&'r str>,
}

impl Company<'_, Store> {
    /// The form of this session's review at `at` as `github` tells it: `to_answer` and
    /// the earlier findings to judge, each without a judgement, the checks that its approve has to say, and the files that
    /// `co` offers to come back for.
    pub fn review_form(
        &self,
        github: &impl GitHub,
        at: FormAt<'_>,
        to_answer: &ToAnswer,
        clone: Option<PathBuf>,
    ) -> Result<ReviewForm, CompanyError> {
        let FormAt {
            pr,
            head,
            live,
            linted,
            kept,
            on_behalf,
        } = at;
        let files = &live.files;
        let reviewer = self.reviewer(pr, on_behalf)?;
        let voice = reviewer.voice();
        let Reviewer {
            task, member, role, ..
        } = &reviewer;
        let name = ChangeName::from(pr.clone());
        let staff = self.staff()?;
        let known = staff.by_session(member).map(|own| own.name.as_str());
        let known = known.or_else(|| task.names.get(member).map(String::as_str));
        let plan = self.store.plan(&task.id)?;
        let wrote = voice.act == VerdictAct::Work;
        let lifter = Lifter {
            task,
            plan: &plan,
            pr: &name,
            voice,
            name: known.unwrap_or_default(),
            role,
            last: None,
            beside: self.beside(task, pr, (voice, member, wrote))?.is_some(),
        };
        let theirs: Vec<Theirs<'_>> = lifter
            .to_judge(head)
            .iter()
            .map(|one| Theirs {
                by: task.reviewer(one.member, one.verdict).to_owned(),
                left: task.left_by(pr, one),
            })
            .collect();
        let approver = Approver {
            config: self.config,
            task,
            pr: &name,
            repo: &pr.repo,
            voice,
            role,
            files,
            now: self.store.as_ref().now(),
        };
        let offer = approver.asked().then(|| approver.offer());
        let merge = &self.config.approvals.merge;
        let asked = AskedAt {
            task_id: &task.id,
            pr,
            sha: head,
            callers: &NoCallers,
            linted,
            kept,
        };
        let known = Known {
            to_answer,
            to_judge: &self.to_judge(github, asked, live, on_behalf)?,
            own: &task.prior(pr, voice, role),
            theirs: &theirs,
            back: offer
                .as_ref()
                .map(|offer| offer.globs())
                .unwrap_or_default(),
            checks: merge.asked_of(&pr.repo, role.as_str(), files),
        };
        let id = task.id.parse().map_err(Refusal::of)?;
        let form = known.form(id, (pr, head), on_behalf, clone);
        let mut form = form.map_err(Refusal::of)?;
        let is_first = !wrote && task.verdicts_of(pr, voice, role).is_empty();
        if is_first
            && !self.build.review_rounds(role.as_str())?.is_empty()
            && !self.skips_rounds(&pr.repo, files)?
        {
            form.rounds = Some(Rounds::begun(self.store.now()));
        }
        Ok(form)
    }

    /// Whether a review of a change of `files` in `repo` is asked no round: each file has an importance that the settings
    /// name for it. Where no file is listed it is asked them.
    fn skips_rounds(&self, repo: &Repo, files: &[String]) -> Result<bool, CompanyError> {
        let skipped = self.build.skipped_rounds()?;
        let routing = &self.config.routing;
        let is_skipped = |file: &String| routing.gives(repo.as_str(), file, &skipped);
        Ok(!files.is_empty() && files.iter().all(is_skipped))
    }
}

impl Moved {
    /// What `pr` changed from the head `old` to the head `new`, as `github` tells it. A head that does not go on from the old
    /// one may have changed each file.
    pub fn between(
        github: &impl GitHub,
        pr: &PullRequestRef,
        (old, new): (&Sha, &Sha),
    ) -> Moved {
        match github.whole_compare(&pr.repo, old, new) {
            Ok(compare) if compare.merge_base == old.as_str() => {
                let paths = compare.files.iter().flat_map(FileDiff::paths);
                Moved::Files(paths.map(str::to_owned).collect())
            }
            Ok(_) => Moved::Unknown,
            Err(error) => {
                tracing::warn!(%pr, %error, "co-review: what a push changed is not read, and its reviewer judges it all again");
                Moved::Unknown
            }
        }
    }
}
