//! `page.roles`: how each role of the company is set up, its prompt whole.

mod commits;
mod parts;

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    At,
    Build,
    Effort,
    GitDir,
    IfThere as _,
    MemberName,
    PullRequestRef,
    Refusal,
    Repo,
    RoleSettings,
    company::main_ref,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::members::KeptStaff;
use co_roles::roles::{
    Checkout,
    Committed,
    Read,
    Role,
    TaskPin,
};
use co_shown::{
    Line,
    Screens,
};
use co_store::settings::Settings;
use serde::{
    Deserialize,
    Serialize,
};

pub use commits::Commits;
pub use parts::PromptPart;

use commits::RolesAt;

use crate::{
    link::PrLink,
    reader::Reader,
};

/// `page.roles`: each role's setup, in the order of the company's list.
pub struct RolesRoute;

impl Route for RolesRoute {
    const NAME: &'static str = "page.roles";
    type Ask = ();
    type Answer = Setups;
    const WRITES: bool = false;
}

/// How the roles are set up on `main`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setups {
    /// They.
    pub roles: Vec<RoleSetup>,
    /// How many roles are missing as `main` holds no prompt for them.
    pub unread: usize,
}

/// A role's setup. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleSetup {
    /// Its key.
    pub id: Line,
    /// Its title.
    pub title: Line,
    /// What it is for.
    pub description: Option<Line>,
    /// The model it runs on.
    pub model: Line,
    /// The effort its members' sessions run at.
    pub effort: Effort,
    /// The tools it may use.
    pub tools: Vec<Line>,
    /// The skills its prompt names, of those the account has.
    pub skills: Vec<Line>,
    /// The files it opens, and when: every role's first, then its own.
    pub opens: Vec<Opens>,
    /// Its prompt, one part for each heading.
    pub prompt: Vec<PromptPart>,
    /// The standing members that hold it.
    pub members: Vec<RoleHolder>,
    /// The reviews it gives.
    pub reviews: Vec<RoleReview>,
    /// The last change of its prompt.
    pub changed: Option<Changed>,
}

/// A file a role opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opens {
    /// When.
    pub when: Line,
    /// Which.
    pub what: Line,
}

/// A standing member that holds a role.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleHolder {
    /// Its name.
    pub name: MemberName,
    /// Whether it last read this very prompt; none where the checkout has no record of what it read.
    pub current: Option<bool>,
}

/// A review a role gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleReview {
    /// The importance that asks for it, or [`ALWAYS`].
    pub asked: Line,
    /// The roles any one of which gives it, this one among them.
    pub any_of: Vec<Line>,
    /// The paths that give a pull request that importance.
    pub paths: Vec<ReviewPaths>,
}

/// What asks for the reviews every pull request needs.
pub const ALWAYS: &str = "always";

/// Paths of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPaths {
    /// The repository, `*` for each.
    pub repo: Line,
    /// The paths, as globs.
    pub globs: Vec<Line>,
}

/// What last changed a prompt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    /// When.
    pub at: At,
    /// What the change does.
    pub subject: Option<Line>,
    /// The pull request it came with.
    pub pr: Option<PrLink>,
}

/// The daemon's answer to `page.roles`.
pub struct RoleSetups {
    /// The company's main checkout.
    pub main: PathBuf,
    /// Which roles review what.
    pub settings: Settings,
    /// The settings a wake reads each role's effort in.
    pub build: Build,
    /// The account's skills, one folder each.
    pub skills: PathBuf,
    /// The members and their roles.
    pub staff: Arc<KeptStaff>,
    /// The judge of what the page never shows.
    pub screens: Arc<dyn Screens>,
    /// What was read of git.
    pub commits: Commits,
}

impl Serves for RoleSetups {
    type Route = RolesRoute;
    type Error = Refusal;

    /// Each role as `main` sets it up. One whose title or reads together name what the list holds is missing.
    fn serve(&self, (): ()) -> Result<Setups, Refusal> {
        let source = self.source()?;
        let mut answer = Setups {
            roles: Vec::new(),
            unread: 0,
        };
        for role in source.main.catalog.roles.values() {
            match source.main.prompts.get(&file(&role.key)) {
                Some(prompt) => answer.roles.extend(self.setup(role, prompt, &source)),
                None => answer.unread += 1,
            }
        }
        Ok(answer)
    }
}

/// The file of the prompt of role `key`.
fn file(key: &str) -> String {
    format!("{key}.md")
}

/// What an answer is made of, all of one commit of `main`.
struct Source {
    reader: Reader,
    /// The company's repository: a bare `#7` in a prompt or a commit is a pull request of it.
    repos: Vec<Repo>,
    main: Arc<RolesAt>,
    /// The settings of each role, by its key.
    settings: BTreeMap<String, RoleSettings>,
    /// The names of the account's skills.
    skills: Vec<String>,
    /// Each standing member's name and role, in the order hired.
    holders: Vec<(String, String)>,
    pinned: Pinned,
}

/// The prompts that members were given, to tell which of them `main` still has.
#[derive(Default)]
struct Pinned {
    /// What `main` commits; none where it cannot be read as a pin.
    main: Option<Arc<Committed>>,
    /// What the pin of each member does, by its name.
    members: BTreeMap<String, Arc<Committed>>,
}

impl RoleSetups {
    fn source(&self) -> Result<Source, Refusal> {
        let git = GitDir::of(&self.main).ok_or_else(|| {
            Refusal::new(format!(
                "page.roles: {} is no checkout",
                self.main.display()
            ))
        })?;
        let commit = git.commit(main_ref()).ok_or_else(|| {
            Refusal::new(format!(
                "page.roles: {} has no {}",
                self.main.display(),
                main_ref()
            ))
        })?;
        let main = TaskPin::new(&self.main, &commit);
        let refused = |e| Refusal::new(format!("page.roles: {e}"));
        let holders = self.staff.read(|_, roster| {
            let holders = roster.members().iter();
            holders
                .map(|member| (member.name.clone(), member.role.clone()))
                .collect()
        })?;
        let pinned = self.pinned(&main).unwrap_or_else(|error| {
            tracing::warn!(%error, "co-page: the page cannot tell which prompt a member read");
            Pinned::default()
        });
        Ok(Source {
            reader: Reader::of(&self.staff, &*self.screens)?,
            repos: git.github_origin().into_iter().collect(),
            main: self.commits.roles(&main).map_err(refused)?,
            settings: self.build.role_settings()?,
            skills: self.skills(),
            holders,
            pinned,
        })
    }

    /// What `main` commits, and what the pin of each member the checkout keeps one for does.
    fn pinned(&self, main: &TaskPin) -> Result<Pinned, Refusal> {
        let kept = Checkout(self.main.clone()).kept()?;
        let pins = kept.keys().map(|commit| TaskPin::new(&self.main, commit));
        let pins: Vec<TaskPin> = [main.clone()].into_iter().chain(pins).collect();
        let read = self.commits.committed(&self.main, &pins)?;
        let mut members = BTreeMap::new();
        for (commit, names) in kept {
            // A pin this checkout no longer has says nothing of its members' prompts.
            let Some(committed) = read.get(&commit) else {
                continue
            };
            members.extend(names.into_iter().map(|name| (name, Arc::clone(committed))));
        }
        Ok(Pinned {
            main: read.get(&main.commit).cloned(),
            members,
        })
    }

    /// The names of the account's skills, sorted; none where it has no folder of them.
    fn skills(&self) -> Vec<String> {
        let folders = fs::read_dir(&self.skills)
            .if_there()
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "co-page: the page shows no skill");
                None
            });
        let names = folders
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|folder| folder.file_name().into_string().ok());
        let mut names: Vec<String> =
            names.filter(|name| !name.starts_with('.')).collect();
        names.sort_unstable();
        names
    }

    /// `role` with `prompt`, its prompt on `main`.
    fn setup(&self, role: &Role, prompt: &str, source: &Source) -> Option<RoleSetup> {
        let line = |text: &str| source.reader.line(text, &source.repos);
        let lines =
            |texts: &[String]| texts.iter().filter_map(|text| line(text)).collect();
        let named = source.skills.iter().filter(|skill| names(prompt, skill));
        let reads = source.main.catalog.common_read.iter().chain(&role.read);
        let setup = RoleSetup {
            id: line(&role.key)?,
            title: line(&role.title)?,
            description: line(&role.description),
            model: line(&role.model)?,
            effort: source
                .settings
                .get(&role.key)
                .copied()
                .unwrap_or_default()
                .effort,
            tools: lines(&role.tools),
            skills: named.filter_map(|skill| line(skill)).collect(),
            opens: reads.filter_map(|read| source.opens(read)).collect(),
            prompt: PromptPart::all(prompt, &source.reader.screen, &source.repos),
            members: source.holders(&role.key),
            reviews: self.reviews(&role.key, &source.reader, &source.repos),
            changed: source.changed(&file(&role.key)),
        };
        // Its parts were judged one by one; side by side they may name what none of them names.
        let names = |texts: Vec<&str>| source.reader.screen.names(texts, &source.repos);
        let parts = setup.prompt.iter().flat_map(PromptPart::texts);
        if !names(setup.texts().chain(parts).collect()) {
            return Some(setup);
        }
        let setup = RoleSetup {
            prompt: setup.prompt.into_iter().map(PromptPart::held).collect(),
            ..setup
        };
        let named = names(setup.texts().collect());
        (!named).then_some(setup)
    }

    /// The reviews role `key` gives.
    fn reviews(&self, key: &str, reader: &Reader, repos: &[Repo]) -> Vec<RoleReview> {
        let routing = &self.settings.now().config.routing;
        let always = routing.always.iter().map(|group| (ALWAYS, group));
        let importances = routing.importance.iter();
        let tagged = importances.flat_map(|(name, groups)| {
            groups.iter().map(move |group| (name.as_str(), group))
        });
        let given = always
            .chain(tagged)
            .filter(|(_, group)| group.iter().any(|role| role == key));
        let line = |text: &str| reader.line(text, repos);
        given
            .filter_map(|(asked, group)| {
                let rules = routing.paths.iter().filter(|rule| rule.importance == asked);
                let paths = rules.filter_map(|rule| {
                    let globs = rule.globs.globs.iter().map(String::as_str);
                    let texts = globs.clone().chain([rule.repo.as_str()]);
                    let named = reader.screen.names(texts, repos);
                    (!named).then_some(ReviewPaths {
                        repo: line(&rule.repo)?,
                        globs: globs.filter_map(line).collect(),
                    })
                });
                Some(RoleReview {
                    asked: line(asked)?,
                    any_of: group.iter().filter_map(|role| line(role)).collect(),
                    paths: paths.collect(),
                })
            })
            .collect()
    }
}

/// Whether `prompt` names `skill`: in quotes of code, or by its folder.
fn names(prompt: &str, skill: &str) -> bool {
    prompt.contains(&format!("`{skill}`")) || prompt.contains(&format!("skills/{skill}/"))
}

impl Source {
    /// `read` as the page shows it; none where it names what the page never shows.
    fn opens(&self, read: &Read) -> Option<Opens> {
        let texts = [read.when.as_str(), &read.what];
        if self.reader.screen.names(texts, &self.repos) {
            return None;
        }
        Some(Opens {
            when: self.reader.line(&read.when, &self.repos)?,
            what: self.reader.line(&read.what, &self.repos)?,
        })
    }

    /// The members that hold role `key`, and whether each last read the prompt `main` has.
    fn holders(&self, key: &str) -> Vec<RoleHolder> {
        let prompt =
            |committed: &Arc<Committed>| committed.prompts.get(&file(key)).cloned();
        let main = self.pinned.main.as_ref().and_then(prompt);
        let holding = self.holders.iter().filter(|(_, role)| role == key);
        holding
            .filter(|(name, _)| !self.reader.screen.names([name.as_str()], &self.repos))
            .filter_map(|(name, _)| {
                let read = self.pinned.members.get(name).map(prompt);
                Some(RoleHolder {
                    name: name.parse().ok()?,
                    current: main
                        .as_ref()
                        .zip(read)
                        .map(|(main, read)| read.as_ref() == Some(main)),
                })
            })
            .collect()
    }

    /// The last change of the prompt in `file`: its time alone where the rest names what the page never shows.
    fn changed(&self, file: &str) -> Option<Changed> {
        let change = self.main.changes.get(file)?;
        let repo = self.repos.first();
        let pr = repo
            .zip(change.number)
            .map(|(repo, number)| PullRequestRef {
                repo: repo.clone(),
                number,
            });
        let link = pr.as_ref().map(PullRequestRef::to_string);
        let texts = link.as_deref().into_iter().chain([change.subject.as_str()]);
        let shown = !self.reader.screen.names(texts, &self.repos);
        Some(Changed {
            at: change.at,
            subject: self
                .reader
                .line(&change.subject, &self.repos)
                .filter(|_| shown),
            pr: pr.filter(|_| shown).map(PrLink::from),
        })
    }
}

impl RoleSetup {
    /// What a reader sees of it, its prompt left out.
    fn texts(&self) -> impl Iterator<Item = &str> {
        let one = [&self.id, &self.title, &self.model]
            .into_iter()
            .chain(&self.description);
        let lists = self.tools.iter().chain(&self.skills);
        let opens = self.opens.iter().flat_map(|open| [&open.when, &open.what]);
        let reviews = self.reviews.iter().flat_map(|review| {
            let paths = review
                .paths
                .iter()
                .flat_map(|paths| paths.globs.iter().chain([&paths.repo]));
            review.any_of.iter().chain([&review.asked]).chain(paths)
        });
        let subject = self
            .changed
            .iter()
            .filter_map(|changed| changed.subject.as_ref());
        let lines = one.chain(lists).chain(opens).chain(reviews).chain(subject);
        let members = self.members.iter().map(|member| member.name.as_str());
        lines.map(Line::as_str).chain(members)
    }
}
