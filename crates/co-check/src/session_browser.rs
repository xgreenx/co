//! The browser the end-to-end tests drive: its image and its Chrome are current, and base PRs still come.
//!
//! Dependabot opens a base PR in the image's repository on Monday and Thursday. Each stage has its time: 8 days to the
//! next base PR, 3 days from a base PR to its merge, a day from a merge or a push to the pods. A base PR closed for a
//! newer one counts too, since its Chrome waits since it came; one closed with no image built brings no Chrome.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::LazyLock;

use co_core::{CommandRunner, Repo, Sha};
use co_github::{GitHub, ListedPr, PrState};
use jiff::{SignedDuration, Timestamp};
use regex::Regex;

use crate::cluster::Namespace;
use crate::config::Place;
use crate::registry::{Image, ImageRepository};
use crate::report::{Report, Unread, Value};

const DEPLOYMENT: &str = "session-browser";
/// The workflow that builds the image and prints its Chrome's version, on a base PR and on main.
const BUILD: &str = ".github/workflows/session-browser.yml";
/// The file that pins the base image.
const BASE: &str = "session-browser/Dockerfile";
const DEPENDABOT: &str = "app/dependabot";

/// From one base PR to the next.
const ARRIVES: SignedDuration = SignedDuration::from_hours(8 * 24);
/// From a base PR to its merge.
const MERGES: SignedDuration = SignedDuration::from_hours(3 * 24);
/// From a merge or a push to the pods.
const ROLLS: SignedDuration = SignedDuration::from_hours(24);

const CURRENT: &str = "current";
const IN_TIME: &str = "in time";

/// The check, with what it reads through.
#[derive(Clone, Copy)]
pub struct SessionBrowser<'a> {
    /// Where it runs, and what builds it.
    pub place: &'a Place,
    /// The base PRs and the builds of the image.
    pub github: &'a dyn GitHub,
    /// What runs `kubectl` and `aws`.
    pub runner: &'a dyn CommandRunner,
}

impl SessionBrowser<'_> {
    /// The image, the base PRs and the Chrome as they stand at `now`.
    pub fn check(self, now: Timestamp) -> Report {
        let pods = Namespace {
            runner: self.runner,
            context: &self.place.context,
            name: &self.place.namespace,
        };
        let repository = ImageRepository {
            runner: self.runner,
            name: &self.place.images,
            profile: &self.place.profile,
            region: &self.place.region,
        };
        let seen = Seen {
            now,
            served: pods.served(DEPLOYMENT),
            images: repository.images(),
            base_prs: self.base_prs(),
            source: &self.place.repository,
            github: self.github,
        };
        Report(vec![
            Value {
                name: "image",
                expected: CURRENT,
                read: seen.image(),
            },
            Value {
                name: "base PR",
                expected: IN_TIME,
                read: seen.base_pr(),
            },
            Value {
                name: "Chrome",
                expected: CURRENT,
                read: seen.chrome(),
            },
        ])
    }

    /// Dependabot's PRs that move the base image, oldest first.
    fn base_prs(self) -> Result<Vec<ListedPr>, Unread> {
        let mut prs = self.github.newest_prs(&self.place.repository)?;
        prs.retain(|pr| pr.author.same(DEPENDABOT) && pr.files.iter().any(|path| path == BASE));
        prs.sort_by_key(|pr| pr.opened);
        Ok(prs)
    }
}

/// What the check read, each part standing alone: one that failed leaves unread only the values it decides.
struct Seen<'a> {
    now: Timestamp,
    /// The digest of the image the pods run.
    served: Result<String, Unread>,
    /// The repository's images, the newest push last.
    images: Result<Vec<Image>, Unread>,
    /// The base PRs, oldest first.
    base_prs: Result<Vec<ListedPr>, Unread>,
    /// The repository that builds the image.
    source: &'a Repo,
    github: &'a dyn GitHub,
}

impl Seen<'_> {
    fn image(&self) -> Result<String, Unread> {
        let served = self.served()?;
        for image in self.images()?.iter().rev() {
            if image.digest == served {
                return Ok(CURRENT.to_owned());
            }
            // A newer push gives an older one no more time.
            if self.now >= image.pushed + ROLLS {
                return Ok(format!("{served}; {} was pushed at {}", image.digest, image.pushed));
            }
        }
        Ok(format!("{served}, which ECR does not hold"))
    }

    fn base_pr(&self) -> Result<String, Unread> {
        Ok(match self.base_prs()?.last() {
            None => "none".to_owned(),
            Some(pr) if self.now < Timestamp::from(pr.opened) + ARRIVES => IN_TIME.to_owned(),
            Some(pr) => format!("{} at {}", pr.reference, pr.opened),
        })
    }

    fn chrome(&self) -> Result<String, Unread> {
        // Chrome only moves up, so the newest of the base PRs whose time passed holds the newest one due.
        for pr in self.base_prs()?.iter().rev().filter(|pr| self.due(pr)) {
            let Some(brought) = self.built(&pr.head_sha)? else {
                if pr.state == PrState::Closed {
                    continue;
                }
                return Err(Unread::new(format!("the build at {} prints no Chrome", pr.head_sha)));
            };
            let commit = self.served_commit()?;
            let served = self
                .built(&commit)?
                .ok_or_else(|| Unread::new(format!("the build at {commit} prints no Chrome")))?;
            return Ok(match brought <= served {
                true => CURRENT.to_owned(),
                false => format!("{served}; {} brought {brought}", pr.reference),
            });
        }
        Ok(CURRENT.to_owned())
    }

    /// Whether the pods are to run the PR's Chrome by now.
    fn due(&self, pr: &ListedPr) -> bool {
        let by = match pr.merged {
            Some(merged) => Timestamp::from(merged) + ROLLS,
            None => Timestamp::from(pr.opened) + MERGES,
        };
        self.now >= by
    }

    /// The commit the pods' image was built at: ECR tags each image with it.
    fn served_commit(&self) -> Result<Sha, Unread> {
        let served = self.served()?;
        let tags: Vec<&String> = self
            .images()?
            .iter()
            .filter(|image| image.digest == served)
            .flat_map(|image| &image.tags)
            .collect();
        match tags[..] {
            [tag] => tag
                .parse()
                .map_err(|e| Unread::new(format!("the tag {tag} of {served} in ECR: {e}"))),
            _ => Err(Unread::new(format!("{served} has {} tags in ECR", tags.len()))),
        }
    }

    /// The Chrome of the image built at `commit`, as its newest completed run prints it; none when it prints none.
    fn built(&self, commit: &Sha) -> Result<Option<Chrome>, Unread> {
        let run = self
            .github
            .head_runs(self.source, commit)?
            .into_iter()
            .filter(|run| run.path == BUILD && run.completed())
            .max_by_key(|run| run.id)
            .ok_or_else(|| Unread::new(format!("no completed run of {BUILD} at {commit}")))?;
        let mut found = BTreeSet::new();
        for job in self.github.run_jobs(self.source, run.id)? {
            // GitHub keeps no log of a skipped job, which has no steps.
            if self.github.job_steps(self.source, job.id)?.is_empty() {
                continue;
            }
            found.extend(Chrome::all(&self.github.job_log(self.source, job.id)?));
        }
        match Vec::from_iter(found)[..] {
            [] => Ok(None),
            [chrome] => Ok(Some(chrome)),
            ref several => Err(Unread::new(format!(
                "the build at {commit} prints {} Chrome versions",
                several.len()
            ))),
        }
    }

    fn served(&self) -> Result<&str, Unread> {
        self.served.as_deref().map_err(Unread::clone)
    }

    fn images(&self) -> Result<&[Image], Unread> {
        self.images.as_deref().map_err(Unread::clone)
    }

    fn base_prs(&self) -> Result<&[ListedPr], Unread> {
        self.base_prs.as_deref().map_err(Unread::clone)
    }
}

/// A Chrome's version, ordered number by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Chrome([u32; 4]);

impl Chrome {
    /// Each Chrome whose version `log` prints, as `Google Chrome 158.0.8127.36`.
    fn all(log: &str) -> impl Iterator<Item = Chrome> {
        static PRINTED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\bGoogle Chrome (\d+)\.(\d+)\.(\d+)\.(\d+)\b").expect("a valid pattern"));
        PRINTED.captures_iter(log).filter_map(|printed| {
            let (_, parts) = printed.extract::<4>();
            let mut version = [0; 4];
            for (number, part) in version.iter_mut().zip(parts) {
                *number = part.parse().ok()?;
            }
            Some(Chrome(version))
        })
    }
}

impl fmt::Display for Chrome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Chrome([major, minor, build, patch]) = self;
        write!(f, "{major}.{minor}.{build}.{patch}")
    }
}
