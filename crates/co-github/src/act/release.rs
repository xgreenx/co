//! The publication of a release's draft.

use co_core::{
    Repo,
    Sha,
    UrlPath,
};
use serde::Serialize;

use crate::{
    AskAgain,
    Gh,
    Publication,
    Release,
    act::{
        Act,
        ActError,
        Before,
        OnGitHub,
        Ready,
        Stood,
    },
    github::{
        error::GitHubError,
        gh::Sign,
    },
};

/// A draft to publish.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OnRelease<'a> {
    repo: &'a Repo,
    id: u64,
    head: &'a Sha,
    publication: Publication<'a>,
}

/// The body that publishes a release.
#[derive(Serialize)]
struct Published<'a> {
    #[serde(flatten)]
    publication: Publication<'a>,
    draft: bool,
    make_latest: &'static str,
}

impl<'a> OnRelease<'a> {
    /// `act`, where it publishes a release.
    pub(crate) fn of(act: &'a Act) -> Option<OnRelease<'a>> {
        let Act::PublishRelease {
            repo,
            release,
            tag,
            head,
            title,
            prerelease,
            text,
            files,
        } = act
        else {
            return None;
        };
        Some(OnRelease {
            repo,
            id: *release,
            head,
            publication: Publication {
                tag,
                head,
                title,
                prerelease: *prerelease,
                text,
                files,
            },
        })
    }

    /// Why `draft` can't be published as it was read.
    fn stops(self, github: &Gh, draft: &Release) -> Result<Vec<String>, GitHubError> {
        let tag = github.tag_stop(self.repo, self.publication.tag, self.head, draft)?;
        Ok(draft
            .changed(&self.publication)
            .into_iter()
            .chain(tag)
            .collect())
    }
}

impl OnGitHub for OnRelease<'_> {
    fn before(
        &self,
        github: &Gh,
        _: AskAgain,
        before: Before,
    ) -> Result<Before, ActError> {
        let draft = github.release(self.repo, self.id)?;
        if !draft.draft {
            return Err(ActError::Stands("The release is published already.".into()));
        }
        let stops = self.stops(github, &draft)?;
        match stops.is_empty() {
            true => Ok(before),
            false => Err(ActError::Stands(stops.join(" "))),
        }
    }

    /// GitHub names a release's author, never who published it.
    fn stood(
        &self,
        github: &Gh,
        _: &Before,
        _: Option<&str>,
    ) -> Result<Stood, GitHubError> {
        let release = github.release(self.repo, self.id)?;
        let stops = self.stops(github, &release)?;
        let why = (!stops.is_empty()).then(|| stops.join(" "));
        Ok(match (release.draft, why) {
            (true, why) => Stood::Waits(why),
            (false, None) => Stood::Done {
                link: format!(
                    "https://github.com/{}/releases/tag/{}",
                    self.repo,
                    UrlPath(self.publication.tag)
                ),
                by: None,
            },
            (false, Some(why)) => {
                Stood::Never(format!("It was published, but not as you read it. {why}"))
            }
        })
    }

    fn send(
        &self,
        github: &Gh,
        _: AskAgain,
        sign: Sign<'_>,
        _: Ready<'_>,
    ) -> Result<Option<String>, GitHubError> {
        let published = Published {
            publication: self.publication,
            draft: false,
            make_latest: if self.publication.prerelease {
                "false"
            } else {
                "true"
            },
        };
        let route = format!("repos/{}/releases/{}", self.repo, self.id);
        github
            .write("PATCH", &route, &published, sign)
            .map(|_| None)
    }
}
