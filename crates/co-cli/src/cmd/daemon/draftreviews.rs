//! The duty that tells a reviewer that a request is ready whose review they began while it was a draft.

use std::{
    collections::BTreeSet,
    mem,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    CompanyRoles,
    PullRequestRef,
    Refusal,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_review::form::ReviewForm;
use co_store::action::Action;
use co_watch::{
    calls::CallBoard,
    duty::{
        Duty,
        Tell,
        To,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

/// How often the forms are looked at: that asks nobody anything.
const EVERY: Duration = Duration::from_secs(60);

/// Knows whether a request is a draft.
pub trait KnowsDrafts: Send + Sync {
    /// Whether `pr` is one; none where its reviewers are nobody's to call now, or that is not known yet.
    fn is_draft(&self, pr: &PullRequestRef) -> Option<bool>;
}

impl KnowsDrafts for CallBoard {
    fn is_draft(&self, pr: &PullRequestRef) -> Option<bool> {
        match self.drafted(pr) {
            Some(_) => Some(true),
            None => self.seats(pr).map(|_| false),
        }
    }
}

/// The duty.
pub struct DraftReviews {
    /// The members, and the tasks that link the requests.
    pub staff: Arc<KeptStaff>,
    /// Which requests are drafts.
    pub drafts: Arc<dyn KnowsDrafts>,
    /// The folder of the members' work folders, in which their forms lie.
    pub work: PathBuf,
}

/// The forms whose reviewers heard that the request is ready, each by its file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftReviewsTold(BTreeSet<PathBuf>);

impl DraftReviews {
    /// Whether `pr` is a design that the member of `session` wrote.
    fn is_own_design(&self, pr: &PullRequestRef, session: &str) -> Result<bool, Refusal> {
        self.staff.read(|index, _| {
            index
                .tasks()
                .any(|task| task.is_design(pr) && task.self_reviewer(pr) == Some(session))
        })
    }
}

impl Duty for DraftReviews {
    const NAME: &'static str = "draft-reviews";
    const EVERY: Duration = EVERY;
    type Told = DraftReviewsTold;
    type Error = Refusal;

    fn pass(
        &mut self,
        told: &mut DraftReviewsTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        let members: Vec<(String, String, String)> = self.staff.read(|_, roster| {
            let members = roster.members().iter();
            members
                .map(|member| {
                    let position = CompanyRoles::position_of(&member.role);
                    let name = member.name.clone();
                    (name, member.session.clone(), position.to_owned())
                })
                .collect()
        })?;
        let before = mem::take(&mut told.0);
        let mut tells = Vec::new();
        for (name, session, position) in members {
            let folder = self.work.join(name);
            let forms = match ReviewForm::of_drafts(&folder) {
                Ok(forms) => forms,
                Err(error) => {
                    tracing::warn!(%error, folder = %folder.display(), "draft-reviews: a member's forms do not read, and are passed over");
                    let heard = before.iter().filter(|path| path.starts_with(&folder));
                    told.0.extend(heard.cloned());
                    continue;
                }
            };
            for (path, form) in forms {
                let heard = before.contains(&path);
                match self.drafts.is_draft(&form.request) {
                    // The next time that it is ready is another one.
                    Some(true) => continue,
                    None if !heard => continue,
                    // The take of a design, a draft then, wrote its author a form too before this version.
                    Some(false)
                        if !heard && self.is_own_design(&form.request, &session)? =>
                    {
                        continue;
                    }
                    Some(false) if !heard => {
                        // The form is this member's own, whoever works on the request.
                        let role = form.position.as_ref().unwrap_or(&position);
                        let review =
                            Action::review(role.as_str(), form.request.clone().into());
                        let to = To::called(&session, review);
                        tells.push(Tell::act(to, form.is_ready(&path), Wake::Now));
                    }
                    None | Some(false) => {}
                }
                told.0.insert(path);
            }
        }
        Ok(tells)
    }
}

/// What a reviewer hears of a form of theirs.
trait Ready {
    /// That its request, a draft when the form at `path` was written, is ready.
    fn is_ready(&self, path: &Path) -> String;
}

impl Ready for ReviewForm {
    fn is_ready(&self, path: &Path) -> String {
        let pr = &self.request;
        let path = path.display();
        let begun = format!(
            "**{pr} is ready, and the review that you began while it was a draft lies in {path}.**"
        );
        match &self.position {
            // Whoever reviews for a position has no seat to take.
            Some(position) => format!(
                "{begun} `co verdict {pr} --for {position} --last` hands it in, and names what the form lacks."
            ),
            None => format!(
                "{begun} `co pr take {pr}` takes the review and brings the form to the newest commit. Then `co verdict {pr} --last` \
                 hands it in."
            ),
        }
    }
}
