//! The duty that tells a reviewer that a request is ready whose review they began while it was a draft.

use std::{
    collections::BTreeSet,
    fs,
    io,
    mem,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    IfThere as _,
    OfPath as _,
    PullRequestRef,
    Refusal,
    TaskId,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_review::form::{
    DraftWords,
    Form as _,
    ReviewForm,
};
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
/// The folder in the daemon's own in which versions before this one kept what was said of a draft.
const KEPT_BESIDE: &str = "draft-words";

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
    /// The daemon's own folder.
    pub state: PathBuf,
}

/// The forms whose reviewers heard that the request is ready, each by its file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftReviewsTold(BTreeSet<PathBuf>);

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
        self.take_in()?;
        let members: Vec<(String, String)> = self.staff.read(|_, roster| {
            let members = roster.members().iter();
            members
                .map(|member| (member.name.clone(), member.session.clone()))
                .collect()
        })?;
        let before = mem::take(&mut told.0);
        let mut tells = Vec::new();
        for (name, session) in members {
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
                    Some(false) if !heard => {
                        let to = To::piece(&session, [form.request.clone()]);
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
                "{begun} `co verdict {pr} --for {position}` hands it in, and names what the form lacks."
            ),
            None => format!(
                "{begun} `co pr take {pr}` takes the review and brings the form to the newest commit. Then `co verdict {pr}` \
                 hands it in."
            ),
        }
    }
}

impl DraftReviews {
    /// Puts what earlier versions kept beside the forms into forms of its own and takes its folder away. What was said of a
    /// request that merged or closed goes with it, and a form that lies there already stays as it is.
    fn take_in(&self) -> Result<(), Refusal> {
        let kept = self.state.join(KEPT_BESIDE);
        let Some(reviewers) = kept.listed().map_err(Refusal::of)? else {
            return Ok(());
        };
        let (members, open) = self.staff.read(|index, roster| {
            let member = |folder: &PathBuf| {
                let session = folder.file_name()?.to_str()?;
                let member = roster.by_session(session)?;
                Some((folder.clone(), member.name.clone()))
            };
            let members: Vec<_> = reviewers.iter().filter_map(member).collect();
            let open = index.open().flat_map(|task| {
                let links = task.unsettled_pr_links();
                links.map(|(pr, _)| (task.id.clone(), pr.clone()))
            });
            (members, open.collect::<Vec<_>>())
        })?;
        for (folder, member) in members {
            for file in folder.listed().map_err(Refusal::of)?.unwrap_or_default() {
                let name = file.file_stem().unwrap_or_default().to_string_lossy();
                let of = open.iter().find_map(|(task, pr)| {
                    let position = KeptName::of(pr).position(&name)?;
                    Some((task, pr, position))
                });
                let Some((task, pr, position)) = of else {
                    continue;
                };
                let position = Some(position).filter(|position| !position.is_empty());
                let path = ReviewForm::path(&self.work.join(&member), pr, position);
                if path.exists() {
                    continue;
                }
                let text = fs::read(&file).of(&file).map_err(Refusal::of)?;
                let task: TaskId = task.parse().map_err(Refusal::of)?;
                let form = serde_json::from_slice::<DraftWords>(&text)
                    .map_err(Refusal::of)
                    .and_then(|words| Ok(words.form(task, pr, position)?));
                match form {
                    Ok(form) => form.write(&path)?,
                    Err(error) => {
                        tracing::warn!(%error, %pr, %member, "draft-reviews: what was said of a draft does not read, and is let go");
                    }
                }
            }
        }
        fs::remove_dir_all(&kept).of(&kept).map_err(Refusal::of)
    }
}

/// The name of a file in which an earlier version kept what was said of a request.
struct KeptName(String);

impl KeptName {
    fn of(pr: &PullRequestRef) -> KeptName {
        KeptName(format!(
            "{}-{}",
            pr.repo.as_str().replace('/', "-"),
            pr.number
        ))
    }

    /// The position that `name` begins with, where it is a name of this request; empty where the review was the member's own.
    fn position<'n>(&self, name: &'n str) -> Option<&'n str> {
        let position = name.strip_suffix(&self.0)?;
        match position.is_empty() {
            true => Some(position),
            false => position.strip_suffix('-'),
        }
    }
}

/// A folder whose files are listed.
trait Listed {
    /// What lies in it; none where there is no such folder.
    fn listed(&self) -> io::Result<Option<Vec<PathBuf>>>;
}

impl Listed for Path {
    fn listed(&self) -> io::Result<Option<Vec<PathBuf>>> {
        let Some(files) = fs::read_dir(self).if_there()? else {
            return Ok(None);
        };
        let paths = files.map(|file| Ok(file?.path()));
        paths.collect::<io::Result<_>>().map(Some)
    }
}
