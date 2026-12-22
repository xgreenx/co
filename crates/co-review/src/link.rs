//! `co pr link`, `hold`, `tag` and `untag`: a PR joins its task under its author, waits on another PR's merge, or
//! carries an importance whose review groups join its paths'.

use co_core::company::OWNER;
use co_core::{
    Account, DEVELOPER, GateName, Group, MANAGER, PrHeld, PrLinked, PrTagged, PrUntagged, PullRequestRef, Refusal,
    TEAM_LEAD,
};
use co_github::PullRequest;
use co_store::roster::{FOLDER, Roster};
use co_store::store::Write;
use co_store::task::{Listing, Task, Tasks};

use crate::company::{Company, CompanyError};
use crate::step::Seen;

/// A PR as `co pr link` reads it: GitHub's answer for it, the paths it changes at its head, its repo's default
/// branch, and the checkout the member links it from.
#[derive(Clone, Debug)]
pub struct Link {
    /// The PR as GitHub has it: its head branch and commit, its base and who opened it.
    pub pr: PullRequest,
    /// Every path it changes, which decides the review groups it needs.
    pub files: Vec<String>,
    /// Its repo's default branch, the one base where only the owner's account moves bases; empty where
    /// `Company::base_rule` says the PR needs none.
    pub default: String,
    /// The checkout the member runs `co pr link` in.
    pub checkout: Checkout,
}

/// A link's outcome: the task after the steps the link decided, and whether the link gave it co's own route.
#[derive(Clone, Debug)]
pub struct Linked {
    /// The task as the link left it.
    pub task: Task,
    /// The task had no route, and the link routed it with every triage answer no, which its manager never chose.
    pub routed: bool,
}

/// What a link of a PR to a task does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Linking {
    /// Links it.
    New,
    /// Makes this session's member its author on the task that links it already, in the place of this member.
    Corrects(String),
    /// Nothing: the task links it already, by this session's member.
    Again,
}

/// A local checkout: its branch, empty when detached, and its head commit, empty when unread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checkout {
    /// Its branch.
    pub branch: String,
    /// Its head commit.
    pub head: String,
}

impl Checkout {
    /// Refused unless it is on `pr`'s own branch, whose member is the PR's author. A review's checkout is detached at
    /// the head: it links only a PR of an outside author, which makes nobody here its author.
    fn links(&self, pr: &PullRequest) -> Result<(), Refusal> {
        let detached_at_head = self.branch.is_empty() && !pr.head_sha.is_empty() && self.head == pr.head_sha;
        let outside = pr.outside();
        if pr.head_branch == self.branch || (outside && detached_at_head) {
            return Ok(());
        }
        let short = |sha: &str| sha.get(..7).unwrap_or(sha).to_owned();
        let on = match (self.branch.as_str(), self.head.as_str()) {
            ("", "") => "no branch at an unknown commit".to_owned(),
            ("", head) => format!("no branch at {}", short(head)),
            (branch, _) => branch.to_owned(),
        };
        let (pr, branch, head) = (&pr.reference, &pr.head_branch, short(&pr.head_sha));
        Err(Refusal::new(match outside {
            true => format!(
                "link {pr} from the checkout of its branch {branch}, or a detached checkout of its head {head}; this \
                 one is on {on}."
            ),
            false => {
                format!("only its author links {pr}, from the checkout of its branch {branch}; this one is on {on}.")
            }
        }))
    }
}

impl Company<'_> {
    /// Links `link`'s PR to `task_id` with this session as its author, or records the login of someone outside the
    /// company who opened it, whose PR no member self-reviews. A PR an open task holds stays there, where its author
    /// takes the place of a member who linked it wrongly; one only closed tasks hold links again, so a PR reviewed
    /// once is reviewed again at a later head. Where only the owner's account moves a base, a PR the repo's opener
    /// account opened is based on the default branch; the owner and outside authors move their own. The task then takes
    /// each step the link decides, its `auto:` route among them where it had none.
    pub fn link(&mut self, task_id: &str, link: &Link) -> Result<Linked, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            let pr = &link.pr.reference;
            let url = pr.to_string();
            let linking = self.linkable(&task, &write.tasks()?, pr)?;
            if linking == Linking::Again {
                return Ok(Linked { task, routed: false });
            }
            link.checkout.links(&link.pr)?;
            self.unstacked(task_id, link)?;
            let outside = link.pr.outside();
            if !outside {
                let tags: Vec<Group> = task
                    .tagged
                    .get(&url)
                    .into_iter()
                    .flat_map(|tags| tags.values().flatten().cloned())
                    .collect();
                let groups = self.config.required(&pr.repo, &link.files, GateName::Merge, &tags);
                if linking != Linking::New {
                    self.seatless(&task, &url, &groups)?;
                }
                self.only_reviewer(write, &url, &groups, &self.session.id)?;
            }
            let author = if outside {
                link.pr.author.to_string()
            } else {
                String::new()
            };
            self.append(write, task_id, PrLinked { url, author }.into(), None)?;
            let linked = self.advanced(write, task_id, &Seen::default())?;
            Ok(Linked {
                routed: task.route.is_none() && linked.route.is_some(),
                task: linked,
            })
        })
    }

    /// Refused, from the store alone, where `link` would refuse `pr` whatever GitHub answers for it: this session's
    /// position links no PR, `task_id` is closed or holds no repo of `pr`, or an open task links `pr` already, but
    /// `task_id` by this session's member or in the place of one who linked it wrongly. `co pr link` asks before it
    /// reads the PR, and `link` asks again inside its write.
    pub fn may_link(&self, task_id: &str, pr: &PullRequestRef) -> Result<Linking, CompanyError> {
        let task = self.store.load(task_id)?;
        self.linkable(&task, &self.store.tasks()?, pr)
    }

    /// Whether `pr` needs its repo's default branch read for `link`: a PR the repo's opener account opened, in a repo
    /// where only the owner's account moves a base.
    pub fn base_rule(&self, pr: &PullRequest) -> bool {
        let (repo, table) = (&pr.reference.repo, &self.config.approvals.merge);
        let ours = match table.opener_of(repo) {
            Account::Owner => pr.author.is_owner(),
            Account::App => pr.author.is_app(),
        };
        ours && table.retargeter_of(repo) == Account::Owner
    }

    /// The store's refusals of `link`: this session's position links no PR, `task` is closed or holds no repo of `pr`,
    /// or an open task of `tasks` links `pr` already, but `task` by this session's member or as [`Self::corrects`]
    /// allows.
    fn linkable(&self, task: &Task, tasks: &Listing, pr: &PullRequestRef) -> Result<Linking, CompanyError> {
        let linkers = self
            .config
            .approvals
            .gate(GateName::Ready)
            .ok_or_else(|| Refusal::new("approvals.toml names no ready gate, so no position links a PR."))?;
        let linkers: Vec<&str> = linkers.owners.iter().map(String::as_str).collect();
        self.member(task, &linkers)?;
        let (task_id, url) = (&task.id, pr.to_string());
        if !task.open() {
            return Err(Refusal::new(format!(
                "{task_id} is closed; link {url} to an open task; the manager opens one."
            ))
            .into());
        }
        if !task.repos.iter().any(|repo| repo == pr.repo.as_str()) {
            return Err(Refusal::new(format!(
                "{} is not a repo of {task_id} ({}).",
                pr.repo,
                task.repos.join(", ")
            ))
            .into());
        }
        if let Some(owner) = tasks.task_of(&url).filter(|owner| owner.open()) {
            let member = task.member_id(&self.session.id);
            if owner.id == task.id && task.prs.get(&url).map(String::as_str) == Some(member) {
                return Ok(Linking::Again);
            }
            if owner.id == task.id {
                return Ok(self.corrects(task, &url)?);
            }
            return Err(Refusal::new(format!("{url} is already linked to {}.", owner.id)).into());
        }
        Ok(Linking::New)
    }

    /// The link of `url`, which `task` links already, by another member than its recorded author. Refused once the PR
    /// settled, on a PR of an outside author, to a member that reviews the PR, and after the recorded author's
    /// self-review, which says that the record is right.
    fn corrects(&self, task: &Task, url: &str) -> Result<Linking, Refusal> {
        let already = |why: String| Refusal::new(format!("{url} is already linked to {}{why}.", task.id));
        let Some(author) = task.self_reviewer(url).filter(|_| !task.settled.contains_key(url)) else {
            return Err(already(String::new()));
        };
        let name = task.names.get(author).map_or(author, String::as_str);
        if task.is_reviewer(url, task.member_id(&self.session.id)) {
            return Err(already(format!(
                " by {name}, and you review it, so you are not its author"
            )));
        }
        if task.self_reviewed(url) {
            return Err(already(format!(" by {name}, who gave its self-review")));
        }
        Ok(Linking::Corrects(author.to_owned()))
    }

    /// `task` with this session as the author of the PR at `url`, in `write`, where the PR's recorded author left the
    /// staff and this session holds its name now; else `task` as it was. The session's verdict lands in that write, so
    /// no reader counts it while the member that left is still the author.
    pub(crate) fn inherited(&mut self, write: &mut Write<'_>, task: Task, url: &str) -> Result<Task, CompanyError> {
        let staff = Roster::of(self.store)?;
        let left = task.self_reviewer(url).and_then(|author| staff.left(author));
        if left.and_then(|left| left.heir) != Some(self.session.id.as_str()) {
            return Ok(task);
        }
        let linked = PrLinked {
            url: url.to_owned(),
            author: String::new(),
        };
        self.append(write, &task.id, linked.into(), None)
    }

    /// Refused where this session's position is one whose review `groups` ask of `url`. A developer's is not: each PR
    /// asks it of its author's peers.
    fn seatless(&self, task: &Task, url: &str, groups: &[Group]) -> Result<(), CompanyError> {
        let role = self.member(task, &[])?;
        if role != DEVELOPER && groups.iter().any(|group| group.iter().any(|held| held == role)) {
            return Err(Refusal::new(format!(
                "{url} is already linked to {}, and needs {role} review, your position: its author corrects the link.",
                task.id
            ))
            .into());
        }
        Ok(())
    }

    /// Holds `pr`, an open PR of `task_id`, back from its merge until `until` settles, for the task's team lead or
    /// manager: a landing order across repos, or onto a base only the owner's account moves, that stacking cannot
    /// express. `until` is a PR an open task links, neither `pr` nor held itself; the hold ends once it settles or no
    /// open task links it, so every hold ends.
    pub fn hold(&mut self, task_id: &str, pr: &PullRequestRef, until: &PullRequestRef) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[TEAM_LEAD, MANAGER])?;
            let (url, first) = (pr.to_string(), until.to_string());
            if !task.prs.contains_key(&url) || task.settled.contains_key(&url) {
                return Err(Refusal::new(format!("{url} is no open PR of {task_id}.")).into());
            }
            if first == url {
                return Err(Refusal::new(format!("{url} waits on itself; name the PR that lands first.")).into());
            }
            let listing = write.tasks()?;
            let Some(owner) = listing.task_of(&first).filter(|owner| owner.open()) else {
                return Err(Refusal::new(format!(
                    "{first} is not linked to an open task, so nothing reads when it settles; link it first."
                ))
                .into());
            };
            if owner.settled.contains_key(&first) {
                return Err(Refusal::new(format!("{first} has already settled; merge {url}.")).into());
            }
            if let Some(then) = owner.holds.get(&first) {
                return Err(Refusal::new(format!(
                    "{first} is held until {then}; hold {url} until {then} instead."
                ))
                .into());
            }
            self.append(write, task_id, PrHeld { url, until: first }.into(), None)
        })
    }

    /// Tags an open PR with an importance of routing.toml, for its task's team lead: that importance's review groups
    /// join the ones its paths name, refused where only the PR's author could give one. A tag it carries
    /// writes nothing.
    pub fn tag(&mut self, pr: &PullRequestRef, importance: &str) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let (task, url) = self.taggable(write, pr)?;
            let Some(groups) = self.config.routing.importance.get(importance) else {
                let known: Vec<&str> = self.config.routing.importance.keys().map(String::as_str).collect();
                return Err(Refusal::new(format!(
                    "no importance '{importance}'; tag one of {}.",
                    known.join(", ")
                ))
                .into());
            };
            if task
                .tags
                .get(&url)
                .is_some_and(|tags| tags.iter().any(|tag| tag == importance))
            {
                return Ok(task);
            }
            if !task.outside.contains_key(&url) {
                let author = task.prs.get(&url).map_or("", String::as_str);
                self.only_reviewer(write, &url, groups, author)?;
            }
            let tagged = PrTagged {
                url,
                importance: importance.to_owned(),
                groups: groups.clone(),
            };
            self.append(write, &task.id, tagged.into(), None)
        })
    }

    /// Takes a tag back from an open PR, for its task's team lead: that importance's review groups leave it.
    pub fn untag(&mut self, pr: &PullRequestRef, importance: &str) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let (task, url) = self.taggable(write, pr)?;
            let tags = task.tags.get(&url).map_or(&[][..], Vec::as_slice);
            if !tags.iter().any(|tag| tag == importance) {
                let tags = if tags.is_empty() {
                    "none".to_owned()
                } else {
                    tags.join(", ")
                };
                return Err(Refusal::new(format!("{url} carries no tag '{importance}'; its tags: {tags}.")).into());
            }
            let untagged = PrUntagged {
                url,
                importance: importance.to_owned(),
            };
            self.append(write, &task.id, untagged.into(), None)
        })
    }

    /// The open task an open PR belongs to, for its team lead, and the PR's link.
    fn taggable(&self, write: &Write<'_>, pr: &PullRequestRef) -> Result<(Task, String), CompanyError> {
        let url = pr.to_string();
        let listing = write.tasks()?;
        let open = |owner: &&Task| owner.open() && owner.prs.contains_key(&url) && !owner.settled.contains_key(&url);
        let Some(owner) = listing.task_of(&url).filter(open) else {
            return Err(Refusal::new(format!("{url} is no open PR of an open task; link it first.")).into());
        };
        let task = write.load(&owner.id)?;
        self.member(&task, &[TEAM_LEAD])?;
        Ok((task, url))
    }

    /// Refused where only the owner's account moves a base in the PR's repo and the repo's opener account opened it on
    /// another base than the default branch: nothing would ever retarget it. The owner and outside authors move their
    /// own.
    fn unstacked(&self, task_id: &str, link: &Link) -> Result<(), Refusal> {
        let pr = &link.pr;
        let repo = pr.reference.repo.as_str();
        let stacked = !link.default.is_empty() && pr.base != link.default;
        if stacked && self.base_rule(pr) {
            return Err(Refusal::new(format!(
                "{url} is based on {base}, and only {OWNER}'s account moves a base in {repo}, so nothing is stacked \
                 there: open it from {default}; the team lead orders its merge after another PR with co pr hold \
                 {task_id} {url} --until <that PR>.",
                url = pr.reference,
                base = pr.base,
                default = link.default
            )));
        }
        Ok(())
    }

    /// Refused where a review group `url` needs has staffed members and `author` is every one of them: the author's
    /// verdict is a self-review, so nobody would be left to give it. An outside author's PR has no self-review, so its
    /// linker's verdict counts and neither link nor tag asks.
    fn only_reviewer(&self, write: &Write<'_>, url: &str, groups: &[Group], author: &str) -> Result<(), CompanyError> {
        let roster: Roster = write.read_log(FOLDER)?.parse()?;
        for group in groups {
            let holds = |role: &str| group.iter().any(|position| position == Roster::position_of(role));
            let holders: Vec<_> = roster.members().iter().filter(|member| holds(&member.role)).collect();
            if let Some(first) = holders.first()
                && holders.iter().all(|member| member.session == author)
            {
                let named = group.join(" or ");
                return Err(Refusal::new(format!(
                    "{url} needs {named} review, and {} is the only {named}: a developer opens the PR and links it; \
                     you review it.",
                    first.name
                ))
                .into());
            }
        }
        Ok(())
    }
}
