//! Whether the pods of a deployment run the newest image, and an image that keeps up with its base: Dependabot moves the
//! base, a workflow builds the image and prints the version of the program that the base brings.

use std::{
    cmp::Reverse,
    fmt,
    sync::LazyLock,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Conclusion,
    Env,
    PrState,
    Repo,
    RunError,
    Sha,
    pattern,
};
use co_github::{
    GitHub,
    GitHubError,
    Opened,
    RunStatus,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use regex::Regex;
use serde::{
    Deserialize,
    de::DeserializeOwned,
};

/// How long all reads have together.
const READS: Duration = Duration::from_secs(100);
/// How many characters of a program's own words are told: the last ones, which say why.
const WORDS: usize = 300;
/// How a moment is told.
const MINUTE: &str = "%Y-%m-%d %H:%MZ";
/// What stays out of what is told: an endpoint with its key, an account's number.
static PRIVATE: LazyLock<Regex> = pattern!(r"\w+://\S+|\b\d{12}\b");

/// The deployment, where its image comes from, and how long each step may take.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeployedImage {
    /// What it is called in the message.
    called: String,
    pods: Pods,
    ecr: Ecr,
    build: Build,
    within: Within,
}

/// The deployment whose pods run the image.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pods {
    /// The context of `kubectl`.
    context: String,
    namespace: String,
    deployment: String,
}

/// The registry at AWS that holds the images, each tagged with the commit it was built of.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ecr {
    repository: String,
    /// The profile of `aws`.
    profile: String,
    region: String,
}

/// How the image is built.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Build {
    repo: Repo,
    /// The path of the workflow that builds it and prints the version.
    workflow: String,
    /// The file that names the base.
    base: String,
    /// The program whose version is printed as `<program> 1.2.3`.
    program: Printed,
}

/// How long each step may take.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Within {
    /// From one pull request that moves the base to the next.
    next_base: SignedDuration,
    /// From such a pull request to its merge.
    merge: SignedDuration,
    /// From a merge or a push of an image to the pods.
    roll: SignedDuration,
}

/// A program, and how its version is found in a log.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "String")]
struct Printed {
    program: String,
    /// Made of `program` alone.
    version: Regex,
}

impl PartialEq for Printed {
    fn eq(&self, other: &Printed) -> bool {
        self.program == other.program
    }
}

impl TryFrom<String> for Printed {
    type Error = regex::Error;

    fn try_from(program: String) -> Result<Printed, regex::Error> {
        let version = Regex::new(&format!(
            r"\b{} (\d{{1,9}}(?:\.\d{{1,9}})+)\b",
            regex::escape(&program)
        ))?;
        Ok(Printed { program, version })
    }
}

/// A version, compared number by number.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version(Vec<u32>);

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let numbers: Vec<String> = self.0.iter().map(u32::to_string).collect();
        f.write_str(&numbers.join("."))
    }
}

impl Printed {
    /// Each version that `log` prints.
    fn versions<'l>(&'l self, log: &'l str) -> impl Iterator<Item = Version> + 'l {
        let found = self.version.captures_iter(log);
        found.filter_map(|found| {
            let numbers = found[1].split('.').map(str::parse);
            numbers.collect::<Result<_, _>>().ok().map(Version)
        })
    }
}

/// Why a value does not read.
#[derive(Clone, Debug, thiserror::Error)]
enum Unread {
    /// A program did not run, or failed, in its own words.
    #[error("{0}")]
    Said(String),
    /// A program's answer has another shape.
    #[error("{program} gave an answer of another shape, at line {line}, column {column}")]
    Shape {
        program: &'static str,
        line: usize,
        column: usize,
    },
    /// The reads before took all the time.
    #[error("no time was left for it")]
    Late,
    /// Dependabot opened more than a read lists, and none of those says it.
    #[error("none of Dependabot's newest {0} says it, and older ones are not read")]
    Among(usize),
    #[error("{0} has no pod")]
    NoPod(String),
    #[error("the pods run {0} images")]
    Images(usize),
    #[error("{digest} has {tags} tags in the registry")]
    Tags { digest: String, tags: usize },
    #[error("no completed run of {workflow} at {commit}")]
    NoRun { workflow: String, commit: String },
    #[error("the build at {commit} prints no {program}")]
    NoVersion { commit: String, program: String },
    #[error("the build at {commit} prints {versions} versions of {program}")]
    Versions {
        commit: String,
        versions: usize,
        program: String,
    },
}

impl Unread {
    /// The end of `words` without what is private in them.
    fn said(words: &str) -> Unread {
        let told = PRIVATE.replace_all(words, "<removed>");
        let skipped = told.chars().count().saturating_sub(WORDS);
        Unread::Said(told.chars().skip(skipped).collect())
    }
}

impl From<RunError> for Unread {
    fn from(error: RunError) -> Unread {
        Unread::said(&error.to_string())
    }
}

impl From<GitHubError> for Unread {
    fn from(error: GitHubError) -> Unread {
        Unread::said(&error.to_string())
    }
}

/// What `kubectl` lists.
#[derive(Deserialize)]
struct Objects {
    items: Vec<Object>,
}

#[derive(Deserialize)]
struct Object {
    metadata: Metadata,
    #[serde(default)]
    status: PodStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    name: String,
    creation_timestamp: Option<Timestamp>,
    #[serde(default)]
    owner_references: Vec<Owner>,
}

#[derive(Deserialize)]
struct Owner {
    kind: String,
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PodStatus {
    #[serde(default)]
    container_statuses: Vec<Container>,
}

#[derive(Deserialize)]
struct Container {
    #[serde(rename = "imageID")]
    image: String,
}

/// What `aws ecr describe-images` lists.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pushed {
    image_details: Vec<Image>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Image {
    image_digest: String,
    image_tags: Vec<String>,
    image_pushed_at: Timestamp,
}

/// The pull requests that move the base, the newest first, and whether the list they stand in was cut.
struct Bases {
    newest: Vec<Opened>,
    cut: bool,
}

impl Bases {
    /// `found`, which holds where no pull request says otherwise; one behind a cut may.
    fn or_unread(&self, found: Option<String>) -> Result<Option<String>, Unread> {
        if self.cut {
            Err(Unread::Among(Opened::MOST))
        } else {
            Ok(found)
        }
    }
}

/// One look at a deployment.
struct Look<'l> {
    of: &'l DeployedImage,
    runner: &'l dyn CommandRunner,
    env: &'l Env,
    github: &'l dyn GitHub,
    now: Timestamp,
    began: Instant,
}

impl Look<'_> {
    /// The time that is left.
    fn left(&self) -> Result<Duration, Unread> {
        let left = READS.saturating_sub(self.began.elapsed());
        if left.is_zero() {
            Err(Unread::Late)
        } else {
            Ok(left)
        }
    }

    /// The JSON that `program` prints.
    fn answer<T: DeserializeOwned>(
        &self,
        program: &'static str,
        words: &[&str],
    ) -> Result<T, Unread> {
        let argv = [program]
            .into_iter()
            .chain(words.iter().copied())
            .map(str::to_owned);
        let command = Command::new(argv, self.left()?).env(self.env.clone());
        let done = self.runner.run(&command)?.checked()?;
        serde_json::from_slice(&done.stdout).map_err(|error| Unread::Shape {
            program,
            line: error.line(),
            column: error.column(),
        })
    }

    /// The objects of a `kind` that the `owner` called `name` owns.
    fn owned(&self, kind: &str, owner: &str, name: &str) -> Result<Vec<Object>, Unread> {
        let Pods {
            context, namespace, ..
        } = &self.of.pods;
        let words = [
            "--context",
            context,
            "-n",
            namespace,
            "get",
            kind,
            "-o",
            "json",
        ];
        let Objects { mut items } = self.answer("kubectl", &words)?;
        items.retain(|item| {
            let mut owners = item.metadata.owner_references.iter();
            owners.any(|by| by.kind == owner && by.name == name)
        });
        Ok(items)
    }

    /// The digest of the one image that the pods of the newest ReplicaSet run.
    fn served(&self) -> Result<String, Unread> {
        let deployment = &self.of.pods.deployment;
        let sets = self.owned("replicasets", "Deployment", deployment)?;
        let newest = sets
            .iter()
            .max_by_key(|set| set.metadata.creation_timestamp);
        let pods = match newest {
            Some(set) => self.owned("pods", "ReplicaSet", &set.metadata.name)?,
            None => Vec::new(),
        };
        if pods.is_empty() {
            return Err(Unread::NoPod(deployment.clone()));
        }
        let containers = pods.iter().flat_map(|pod| &pod.status.container_statuses);
        let mut digests: Vec<&str> = containers
            .map(|container| {
                container
                    .image
                    .rsplit('@')
                    .next()
                    .unwrap_or(&container.image)
            })
            .collect();
        digests.sort_unstable();
        digests.dedup();
        match digests[..] {
            [digest] => Ok(digest.to_owned()),
            _ => Err(Unread::Images(digests.len())),
        }
    }

    /// The tagged images, the newest push first. `BatchGetImage` would count as a pull, which keeps an image.
    fn images(&self) -> Result<Vec<Image>, Unread> {
        let Ecr {
            repository,
            profile,
            region,
        } = &self.of.ecr;
        let words = [
            "ecr",
            "describe-images",
            "--profile",
            profile,
            "--region",
            region,
        ];
        let which = [
            "--repository-name",
            repository,
            "--filter",
            "tagStatus=TAGGED",
        ];
        let words = [&words[..], &which, &["--output", "json"]].concat();
        let Pushed { mut image_details } = self.answer("aws", &words)?;
        image_details.sort_by_key(|image| Reverse(image.image_pushed_at));
        Ok(image_details)
    }

    /// Dependabot's pull requests that move the base.
    fn bases(&self) -> Result<Bases, Unread> {
        self.left()?;
        let Build { repo, base, .. } = &self.of.build;
        let mut opened = self.github.opened_by(repo, "app/dependabot")?;
        let cut = opened.len() >= Opened::MOST;
        opened.retain(|pr| pr.paths.contains(base));
        opened.sort_by_key(|pr| Reverse(pr.opened));
        Ok(Bases {
            newest: opened,
            cut,
        })
    }

    /// The version that the newest completed build at `commit` prints; none where it prints none.
    fn built(&self, commit: &Sha) -> Result<Option<Version>, Unread> {
        let Build {
            repo,
            workflow,
            program,
            ..
        } = &self.of.build;
        self.left()?;
        let runs = self.github.head_runs(repo, commit)?;
        let ended = runs
            .iter()
            .filter(|run| run.path == *workflow && run.status == RunStatus::Completed);
        let Some(run) = ended.max_by_key(|run| run.id) else {
            let (workflow, commit) = (workflow.clone(), commit.to_string());
            return Err(Unread::NoRun { workflow, commit });
        };
        let mut found = Vec::new();
        for job in self.github.job_attempts(repo, run.id)? {
            // GitHub keeps no log of a skipped job.
            if job.attempt == run.attempt && job.conclusion != Some(Conclusion::Skipped) {
                self.left()?;
                found.extend(program.versions(&self.github.job_log(repo, job.id)?));
            }
        }
        found.sort_unstable();
        found.dedup();
        match found.len() {
            0 | 1 => Ok(found.pop()),
            versions => Err(Unread::Versions {
                commit: commit.to_string(),
                versions,
                program: program.program.clone(),
            }),
        }
    }

    /// The same where a build without a version is one that does not read.
    fn printed(&self, commit: &Sha) -> Result<Version, Unread> {
        self.built(commit)?.ok_or_else(|| Unread::NoVersion {
            commit: commit.to_string(),
            program: self.of.build.program.program.clone(),
        })
    }

    /// What is wrong with the image that the pods run.
    fn image(&self, served: &str, images: &[Image]) -> Option<String> {
        for image in images {
            if image.image_digest == served {
                return None;
            }
            // A newer push gives an older one no more time.
            if self.now >= image.image_pushed_at + self.of.within.roll {
                let (digest, pushed) =
                    (&image.image_digest, image.image_pushed_at.strftime(MINUTE));
                return Some(format!(
                    "the pods run {served}; {digest} was pushed at {pushed}"
                ));
            }
        }
        Some(format!(
            "the pods run {served}, which the registry does not hold"
        ))
    }

    /// What is wrong with the pull requests that move the base.
    fn base(&self, bases: &Bases) -> Result<Option<String>, Unread> {
        let Some(last) = bases.newest.first() else {
            return bases.or_unread(Some("Dependabot opened none".to_owned()));
        };
        let late = self.now >= last.opened + self.of.within.next_base;
        Ok(late.then(|| {
            let opened = last.opened.strftime(MINUTE);
            format!("Dependabot opened the last, {}, at {opened}", last.pr)
        }))
    }

    /// Whether the pods are to run by now what `base` brings.
    fn due(&self, base: &Opened) -> bool {
        let Within { merge, roll, .. } = self.of.within;
        self.now
            >= base
                .merged
                .map_or(base.opened + merge, |merged| merged + roll)
    }

    /// What is wrong with the version that the pods run.
    fn version(
        &self,
        served: &Result<String, Unread>,
        images: &Result<Vec<Image>, Unread>,
        bases: &Bases,
    ) -> Result<Option<String>, Unread> {
        // A version only moves up, so the newest of the due ones holds the newest that is due.
        for base in bases.newest.iter().filter(|base| self.due(base)) {
            // One closed with no image built brings no version; a newer one that took its place does.
            let brought = match self.built(&base.head)? {
                None if base.state == PrState::Closed => continue,
                None => self.printed(&base.head)?,
                Some(brought) => brought,
            };
            let (served, images) =
                (served.clone()?, images.as_ref().map_err(Clone::clone)?);
            let tags: Vec<&String> = images
                .iter()
                .filter(|image| image.image_digest == served)
                .flat_map(|image| &image.image_tags)
                .collect();
            let commit = match tags[..] {
                [commit] => commit
                    .parse::<Sha>()
                    .map_err(|error| Unread::said(&error.to_string()))?,
                _ => {
                    let (digest, tags) = (served, tags.len());
                    return Err(Unread::Tags { digest, tags });
                }
            };
            let runs = self.printed(&commit)?;
            let behind = brought > runs;
            return Ok(behind
                .then(|| format!("the pods run {runs}; {} brought {brought}", base.pr)));
        }
        bases.or_unread(None)
    }
}

impl DeployedImage {
    /// A line for each value that is not as it is to be, or does not read; empty where each is. A value that does not
    /// read leaves the others told.
    pub(crate) fn wrong(
        &self,
        runner: &dyn CommandRunner,
        env: &Env,
        github: &dyn GitHub,
        now: Timestamp,
    ) -> String {
        let look = Look {
            of: self,
            runner,
            env,
            github,
            now,
            began: Instant::now(),
        };
        let (served, images, bases) = (look.served(), look.images(), look.bases());
        let image = match (&served, &images) {
            (Ok(served), Ok(images)) => Ok(look.image(served, images)),
            (Err(error), _) | (_, Err(error)) => Err(error.clone()),
        };
        let base = bases
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|bases| look.base(bases));
        let version = bases.and_then(|bases| look.version(&served, &images, &bases));
        let program = &self.build.program.program;
        let values = [
            ("image", image),
            ("base", base),
            (program.as_str(), version),
        ];
        let lines: Vec<String> = values
            .into_iter()
            .filter_map(|(name, value)| match value {
                Ok(wrong) => wrong.map(|wrong| format!("- {name}: {wrong}")),
                Err(error) => Some(format!("- {name}: does not read: {error}")),
            })
            .collect();
        match lines.is_empty() {
            true => String::new(),
            false => format!("{}:\n{}", self.called, lines.join("\n")),
        }
    }
}
