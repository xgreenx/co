//! A review that its reviewer began while the request was a draft: it lies in its form until the request is ready.

use std::{
    collections::BTreeSet,
    fs,
    io::{
        self,
        BufReader,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Decision,
    Home,
    IfThere as _,
    PullRequestRef,
    Sha,
    TaskId,
};
use co_sys::PlainFile as _;
use serde::Deserialize;

use super::{
    Entries,
    FormError,
    ReviewForm,
};

/// What a reviewer said of a draft on the command line. Versions that kept it beside the forms wrote it with these names.
#[derive(Clone, Debug, Deserialize)]
pub struct DraftWords {
    /// The commit it judged.
    pub sha: Sha,
    /// What it decided; none where its findings hold that.
    pub decision: Option<Decision>,
    /// Its note.
    pub note: String,
    /// Its message for the thread.
    pub text: Option<String>,
    /// Its typed fields, as the file held them.
    pub findings: Option<String>,
}

impl DraftWords {
    /// Whether it says anything that is not written in a moment.
    pub fn speaks(&self) -> bool {
        !self.note.is_empty() || self.text.is_some() || self.findings.is_some()
    }

    /// The form that holds them, of the review of `request`, which `task` links, for `position` where it is given for one.
    pub fn form(
        self,
        task: TaskId,
        request: &PullRequestRef,
        position: Option<&str>,
    ) -> Result<ReviewForm, FormError> {
        let review = match &self.findings {
            Some(findings) => serde_json::from_str(findings),
            None => Entries::of(self.decision),
        };
        let said = [Some(self.note), self.text].into_iter().flatten();
        let said: Vec<String> = said
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .collect();
        Ok(ReviewForm {
            request: request.clone(),
            task,
            head: self.sha,
            position: position.map(str::to_owned),
            draft: true,
            words: (!said.is_empty()).then(|| said.join("\n\n")),
            clone: None,
            checks: Vec::new(),
            critical: None,
            met: Vec::new(),
            met_after: None,
            rounds: None,
            remembered: false,
            gave: None,
            unread: BTreeSet::new(),
            is_coworkers: false,
            coworker: Vec::new(),
            review: review.map_err(FormError::Unwritten)?,
        })
    }
}

impl ReviewForm {
    /// The forms of drafts in the work folder `folder` of a member, each with its file. What is no regular file, as a pipe or a
    /// link, or reads as no form of a review is passed over: the form of a request lies there too.
    pub fn of_drafts(folder: &Path) -> io::Result<Vec<(PathBuf, ReviewForm)>> {
        let Some(files) = fs::read_dir(folder.join(Home::FORMS)).if_there()? else {
            return Ok(Vec::new());
        };
        let mut forms = Vec::new();
        for file in files {
            let path = file?.path();
            if path.extension().is_some_and(|kind| kind == "json")
                && let Ok(Some(file)) = path.open_plain()
                && let Ok(form) =
                    serde_json::from_reader::<_, ReviewForm>(BufReader::new(file))
                && form.draft
            {
                forms.push((path, form));
            }
        }
        Ok(forms)
    }
}
