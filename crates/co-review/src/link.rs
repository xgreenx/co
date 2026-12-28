//! `co pr link` and `tag`: a PR joins its task under its author, or carries an importance whose review groups join its
//! paths'.

use co_core::{
    Account,
    CompanyRoles,
    DEVELOPER,
    Designs,
    GateName,
    Group,
    MANAGER,
    PrLinked,
    PrRow,
    PrTagged,
    PrUntagged,
    PullRequestRef,
    PushCounts,
    Refusal,
    ScopePlaces,
    Sha,
    ShortSha as _,
    TEAM_LEAD,
    company::OWNER,
};
use co_github::PullRequest;
use co_store::{
    Plan,
    called::called,
    order::Subtask,
    roster::Roster,
    store::{
        ReadStore,
        Write,
    },
    task::{
        Task,
        TaskFile,
        Tasks,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    step::Seen,
};

/// A PR as `co pr link` reads it: GitHub's answer for it, the paths it changes at its head, its repo's default
/// branch, and the checkout the member links it from.
#[derive(Clone, Debug)]
pub struct Link {
    /// The PR as GitHub has it: its head branch and commit, its base and who opened it.
    pub pr: PullRequest,
    /// Every path it changes, which decides the review groups it needs.
    pub files: Vec<String>,
    /// Its repo's default branch, the one base where only the owner's account moves bases; none where
    /// `Company::base_rule` says the PR needs none.
    pub default: Option<String>,
    /// Where the member runs `co pr link`.
    pub from: LinkedFrom,
    /// The push whose verdicts count on it ([`Company::read_on_push`]).
    pub pushed: Option<PushCounts>,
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

/// What the checkout a PR is linked from stands on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkedFrom {
    /// Its branch; none when detached.
    pub branch: Option<String>,
    /// Its head commit; none before the first one.
    pub head: Option<Sha>,
}

impl LinkedFrom {
    /// Refused unless it is on `pr`'s own branch, whose member is the PR's author. A review's checkout is detached at
    /// the head: it links only a PR of an outside author, which makes nobody here its author.
    fn links(&self, pr: &PullRequest) -> Result<(), Refusal> {
        let detached_at_head =
            self.branch.is_none() && self.head.as_ref() == Some(&pr.head_sha);
        let outside = pr.outside();
        if self.branch.as_ref() == Some(&pr.head_branch) || (outside && detached_at_head)
        {
            return Ok(());
        }
        let on = match (&self.branch, &self.head) {
            (Some(branch), _) => branch.clone(),
            (None, Some(head)) => format!("no branch at {}", head.short_sha()),
            (None, None) => "no branch at an unknown commit".to_owned(),
        };
        let (pr, branch, head) =
            (&pr.reference, &pr.head_branch, pr.head_sha.short_sha());
        Err(Refusal::new(match outside {
            true => format!(
                "link {pr} from the checkout of its branch {branch}, or a detached checkout of its head {head}; this \
                 one is on {on}."
            ),
            false => {
                format!(
                    "only its author links {pr}, from the checkout of its branch {branch}; this one is on {on}."
                )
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
            let linking = self.linkable(write, &task, pr)?;
            if linking == Linking::Again {
                return Ok(Linked {
                    task,
                    routed: false,
                });
            }
            link.from.links(&link.pr)?;
            self.designs_alone(&task, link)?;
            self.unstacked(link)?;
            let writes_design = link.pr.draft && !task.design_seats(pr).is_empty();
            let outside = link.pr.outside();
            if !outside {
                let tags: Vec<Group> = task
                    .tagged
                    .get(pr)
                    .into_iter()
                    .flat_map(|tags| tags.values().flatten().cloned())
                    .collect();
                let groups =
                    self.config
                        .required(&pr.repo, &link.files, GateName::Merge, &tags);
                // Whoever writes a design is one of the roles that it calls.
                if linking != Linking::New && !writes_design {
                    self.seatless(&task, pr, &groups)?;
                }
                self.only_reviewer(write, pr, &groups, &self.session.id)?;
            }
            let author = if outside {
                link.pr.author.to_string()
            } else {
                String::new()
            };
            self.append(
                write,
                task_id,
                PrLinked {
                    url: pr.clone().into(),
                    author,
                }
                .into(),
                None,
            )?;
            if let Some(pushed) = &link.pushed {
                self.append(write, task_id, pushed.clone().into(), None)?;
            }
            let linked = self.advanced(write, task_id, &Seen::default())?;
            Ok(Linked {
                routed: task.route.is_none() && linked.route.is_some(),
                task: linked,
            })
        })
    }

    /// Links `pr`, a request that this session's program opened for `row`, with the program as its author: no member
    /// reviews it as their own, and its reviewers are called as for any other. Linked so already, nothing is written.
    pub fn link_own(
        &mut self,
        row: &Subtask,
        pr: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        let author = self.session.id.clone();
        store.write(|write| self.link_for(write, row, pr, author.clone()))
    }

    /// Links `pr` for `row` inside `write`: by `author`, who is no member, or with an empty one by this session's member.
    pub(crate) fn link_for(
        &mut self,
        write: &mut Write<'_>,
        row: &Subtask,
        pr: &PullRequestRef,
        author: String,
    ) -> Result<(), CompanyError> {
        let id = row.task.as_str();
        let task = write.load(id)?;
        match self.unlinked(write, &task, pr)? {
            Linking::New => {
                let plan = write.text(id, TaskFile::Plan)?;
                if !Plan::from(plan.as_str())
                    .unfinished()
                    .iter()
                    .any(|open| open.id() == row.row)
                {
                    return Err(Refusal::new(format!(
                        "{id} has no open row {}.",
                        row.row
                    ))
                    .into());
                }
                self.append(
                    write,
                    id,
                    PrLinked {
                        url: pr.clone().into(),
                        author,
                    }
                    .into(),
                    None,
                )?;
            }
            Linking::Again => {}
            Linking::Corrects(by) => {
                return Err(Refusal::new(format!(
                    "{pr} is already linked to {id} by {by}."
                ))
                .into());
            }
        }
        if !task.rows_of(pr).contains(&row.row) {
            let named = PrRow {
                url: pr.clone().into(),
                row: row.row.clone(),
                beside: Vec::new(),
            };
            self.append(write, id, named.into(), None)?;
        }
        Ok(())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Refused, from the store alone, where `link` would refuse `pr` whatever GitHub answers for it: this session's
    /// position links no PR, `task_id` is closed or holds no repo of `pr`, or an open task links `pr` already, but
    /// `task_id` by this session's member or in the place of one who linked it wrongly. `co pr link` asks before it
    /// reads the PR, and `link` asks again inside its write.
    pub fn may_link(
        &self,
        task_id: &str,
        pr: &PullRequestRef,
    ) -> Result<Linking, CompanyError> {
        let store = self.store.as_ref();
        let task = store.load(task_id)?;
        self.linkable(store, &task, pr)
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
    fn linkable(
        &self,
        tasks: &impl Tasks,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Result<Linking, CompanyError> {
        let linkers = self.config.approvals.gate(GateName::Ready).ok_or_else(|| {
            Refusal::new("approvals.toml names no ready gate, so no position links a PR.")
        })?;
        let linkers: Vec<&str> = linkers.owners.iter().map(String::as_str).collect();
        self.member(task, &linkers)?;
        self.unlinked(tasks, task, pr)
    }

    /// The same of `pr` alone, whoever this session is.
    fn unlinked(
        &self,
        tasks: &impl Tasks,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Result<Linking, CompanyError> {
        let task_id = &task.id;
        if !task.open() {
            return Err(Refusal::new(format!(
                "{task_id} is closed; link {pr} to an open task; the {} opens one.",
                called(MANAGER)
            ))
            .into());
        }
        let designs = self.config.routing.designs();
        let is_theirs = designs.is_some_and(|designs| designs.repository == pr.repo);
        if !is_theirs && !task.repos.iter().any(|repo| repo == pr.repo.as_str()) {
            return Err(Refusal::new(format!(
                "{} is not a repo of {task_id} ({}).",
                pr.repo,
                task.repos.join(", ")
            ))
            .into());
        }
        if task.holds(&pr.into()) {
            let member = task.member_id(&self.session.id);
            if task.prs.get(pr).map(String::as_str) == Some(member) {
                return Ok(Linking::Again);
            }
            return Ok(self.corrects(task, pr)?);
        }
        let listing = tasks.tasks()?;
        if let Some(owner) = listing.task_of(&pr.into()).filter(|owner| owner.open()) {
            return Err(
                Refusal::new(format!("{pr} is already linked to {}.", owner.id)).into(),
            );
        }
        Ok(Linking::New)
    }

    /// The link of `pr`, which `task` links already, by another member than its recorded author. Refused once the PR
    /// settled, on a PR of an outside author, to a member that reviews the PR, and after the recorded author's
    /// self-review, which says that the record is right.
    fn corrects(&self, task: &Task, pr: &PullRequestRef) -> Result<Linking, Refusal> {
        let already = |why: String| {
            Refusal::new(format!("{pr} is already linked to {}{why}.", task.id))
        };
        let Some(author) = task
            .self_reviewer(pr)
            .filter(|_| !task.settled.contains_key(pr))
        else {
            return Err(already(String::new()));
        };
        let name = task.names.get(author).map_or(author, String::as_str);
        if task.is_reviewer(pr, task.member_id(&self.session.id)) {
            return Err(already(format!(
                " by {name}, and you review it, so you are not its author"
            )));
        }
        if task.self_reviewed(pr) {
            return Err(already(format!(" by {name}, who gave its self-review")));
        }
        Ok(Linking::Corrects(author.to_owned()))
    }

    /// `task` with this session as the author of `pr`, in `write`, where the PR's recorded author left the
    /// staff and this session holds its name now; else `task` as it was. The PR stays for the rows it was for. The
    /// session's verdict lands in that write, so no reader counts it while the member that left is still the author.
    pub(crate) fn inherited(
        &mut self,
        write: &mut Write<'_>,
        task: Task,
        pr: &PullRequestRef,
    ) -> Result<Task, CompanyError> {
        let staff = self.store.as_ref().roster()?;
        let left = task.self_reviewer(pr).and_then(|author| staff.left(author));
        if left.and_then(|left| left.heir) != Some(self.session.id.as_str()) {
            return Ok(task);
        }
        let linked = PrLinked {
            url: pr.clone().into(),
            author: String::new(),
        };
        let now = self.append(write, &task.id, linked.into(), None)?;
        // A link by another author names no row.
        let Some((row, beside)) = task.work_in(pr).split_last() else {
            return Ok(now)
        };
        let named = PrRow {
            url: pr.clone().into(),
            row: row.clone(),
            beside: beside.to_vec(),
        };
        self.append(write, &task.id, named.into(), None)
    }

    /// Refused where `task` does not hold the repository of `link` and its request changes more than designs, which lie
    /// there for every task.
    fn designs_alone(&self, task: &Task, link: &Link) -> Result<(), Refusal> {
        let repo = &link.pr.reference.repo;
        let designs = self.config.routing.designs();
        if task.repos.iter().any(|one| one == repo.as_str())
            || designs.is_some_and(|designs| designs.hold(repo, &link.files))
        {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "{repo} is not a repo of {}, so it takes a request that changes designs alone.",
            task.id
        )))
    }

    /// Refused where this session's position is one whose review `groups` ask of `pr`. A developer's is not: each PR
    /// asks it of its author's peers.
    fn seatless(
        &self,
        task: &Task,
        pr: &PullRequestRef,
        groups: &[Group],
    ) -> Result<(), CompanyError> {
        let role = self.member(task, &[])?;
        if role != DEVELOPER
            && groups
                .iter()
                .any(|group| group.iter().any(|held| held == role))
        {
            return Err(Refusal::new(format!(
                "{pr} is already linked to {}, and needs {} review, your position: its author corrects the link.",
                task.id,
                called(role)
            ))
            .into());
        }
        Ok(())
    }
}

impl Company<'_> {
    /// Tags an open PR with an importance of routing.toml, for its task's team lead: that importance's review groups
    /// join the ones its paths name, refused where only the PR's author could give one. A tag it carries
    /// writes nothing.
    pub fn tag(
        &mut self,
        pr: &PullRequestRef,
        importance: &str,
    ) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = self.taggable(write, pr)?;
            let Some(groups) = self.config.routing.importance.get(importance) else {
                let known: Vec<&str> = self
                    .config
                    .routing
                    .importance
                    .keys()
                    .map(String::as_str)
                    .collect();
                return Err(Refusal::new(format!(
                    "no importance '{importance}'; tag one of {}.",
                    known.join(", ")
                ))
                .into());
            };
            if task
                .tags
                .get(pr)
                .is_some_and(|tags| tags.iter().any(|tag| tag == importance))
            {
                return Ok(task);
            }
            if !task.outside.contains_key(pr) {
                let author = task.prs.get(pr).map_or("", String::as_str);
                self.only_reviewer(write, pr, groups, author)?;
            }
            let tagged = PrTagged {
                url: pr.clone().into(),
                importance: importance.to_owned(),
                groups: groups.clone(),
                holds: ScopePlaces::default(),
            };
            self.append(write, &task.id, tagged.into(), None)
        })
    }

    /// Takes a tag back from an open PR, for its task's team lead: that importance's review groups leave it. One that is
    /// there for what the change holds goes only for a `reason`, and also for a member of a role it called who is not the
    /// PR's author.
    pub fn untag(
        &mut self,
        pr: &PullRequestRef,
        importance: &str,
        reason: Option<&str>,
    ) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = self.of_open_pr(write, pr)?;
            let called_for = task.called_by_content(pr, importance);
            let named = Designs::is_seat(importance);
            let lead = self.config.roles.holder(TEAM_LEAD);
            let mut roles = vec![if named { MANAGER } else { lead }];
            if task.self_reviewer(pr) != Some(task.member_id(&self.session.id)) {
                let groups = called_for.into_iter().flatten().flatten();
                roles.extend(groups.map(String::as_str));
            }
            self.member(&task, &roles)?;
            let reason = reason.map(|why| {
                let words: Vec<&str> = why.split_whitespace().collect();
                words.join(" ")
            });
            let reason = reason.filter(|why| !why.is_empty());
            if named && reason.is_none() {
                return Err(Refusal::new(format!(
                    "{pr} calls that role for its design: say why it needs none, with `--reason`."
                ))
                .into());
            }
            if called_for.is_some() && reason.is_none() {
                return Err(Refusal::new(format!(
                    "{pr} carries '{importance}' for what its change holds: say why it needs none, with `--reason`."
                ))
                .into());
            }
            let tags = task.tags.get(pr).map_or(&[][..], Vec::as_slice);
            if !tags.iter().any(|tag| tag == importance) {
                let tags = if tags.is_empty() {
                    "none".to_owned()
                } else {
                    tags.join(", ")
                };
                return Err(Refusal::new(format!(
                    "{pr} carries no tag '{importance}'; its tags: {tags}."
                ))
                .into());
            }
            let untagged = PrUntagged {
                url: pr.clone().into(),
                importance: importance.to_owned(),
                reason,
            };
            self.append(write, &task.id, untagged.into(), None)
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The open task an open PR belongs to, for its team lead.
    fn taggable(
        &self,
        write: &Write<'_>,
        pr: &PullRequestRef,
    ) -> Result<Task, CompanyError> {
        let task = self.of_open_pr(write, pr)?;
        self.member(&task, &[self.config.roles.holder(TEAM_LEAD)])?;
        Ok(task)
    }

    /// The open task an open PR belongs to.
    fn of_open_pr(
        &self,
        write: &Write<'_>,
        pr: &PullRequestRef,
    ) -> Result<Task, CompanyError> {
        let listing = write.tasks()?;
        let open = |owner: &&Task| {
            owner.open() && owner.prs.contains_key(pr) && !owner.settled.contains_key(pr)
        };
        let Some(owner) = listing.task_of(&pr.into()).filter(open) else {
            return Err(Refusal::new(format!(
                "{pr} is no open PR of an open task; link it first."
            ))
            .into());
        };
        Ok(write.load(&owner.id)?)
    }

    /// Refused where only the owner's account moves a base in the PR's repo and the repo's opener account opened it on
    /// another base than the default branch: nothing would ever retarget it. The owner and outside authors move their
    /// own.
    fn unstacked(&self, link: &Link) -> Result<(), Refusal> {
        let pr = &link.pr;
        let repo = pr.reference.repo.as_str();
        if let Some(default) = &link.default
            && pr.base != *default
            && self.base_rule(pr)
        {
            return Err(Refusal::new(format!(
                "{url} is based on {base}, and only {OWNER}'s account moves a base in {repo}, so nothing is stacked \
                 there: open it from {default}; while another PR lands before it, it stays a \
                 draft (gh pr ready --undo {url}).",
                url = pr.reference,
                base = pr.base,
            )));
        }
        Ok(())
    }

    /// Refused where a review group `pr` needs has staffed members and `author` is every one of them: the author's
    /// verdict is a self-review, so nobody would be left to give it. An outside author's PR has no self-review, so its
    /// linker's verdict counts and neither link nor tag asks.
    pub(crate) fn only_reviewer(
        &self,
        write: &Write<'_>,
        pr: &PullRequestRef,
        groups: &[Group],
        author: &str,
    ) -> Result<(), CompanyError> {
        let roster = Roster::of(write)?;
        for group in groups {
            let holds = |role: &str| {
                group
                    .iter()
                    .any(|position| position == CompanyRoles::position_of(role))
            };
            let holders: Vec<_> = roster
                .members()
                .iter()
                .filter(|member| holds(&member.role))
                .collect();
            if let Some(first) = holders.first()
                && holders.iter().all(|member| member.session == author)
            {
                let named = group.join(" or ");
                return Err(Refusal::new(format!(
                    "{pr} needs {named} review, and {} is the only {named}, who does not review its own: hire a \
                     second one, or let another member open the PR and link it, and review it yourself.",
                    first.name
                ))
                .into());
            }
        }
        Ok(())
    }
}
