//! `co change open`: a branch becomes a change of a task, by its number in the store, and its review groups are named at
//! its head.

use co_core::{
    ChangeId,
    ChangeName,
    ChangeOpened,
    ChangeShown,
    GateName,
    Message,
    NamesChange,
    Refusal,
    Repo,
    Sha,
    TaskId,
};
use co_store::{
    roster::Left,
    store::ReadStore,
    task::{
        Listing,
        Task,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    step::Seen,
    verdict::Writer,
};

/// A branch as its author's checkout holds it.
#[derive(Clone, Debug)]
pub struct Branch {
    /// Its repository.
    pub repo: Repo,
    /// Its name.
    pub name: String,
    /// The default branch of the repository.
    pub main: String,
    /// The commit that it left the main branch at.
    pub base: Sha,
    /// Its newest commit.
    pub head: Sha,
    /// Every path that it changes from the one to the other, which decides the review groups it needs.
    pub files: Vec<String>,
}

impl Branch {
    /// Why no change stands on the default branch, called `name`.
    fn is_the_main(name: &str) -> Refusal {
        Refusal::new(format!(
            "branch {name} is where changes go, and is none itself: put the work on a branch of its own."
        ))
    }

    /// It as the change `number`.
    fn opened(&self, number: ChangeId) -> ChangeOpened {
        ChangeOpened {
            change: number,
            repo: self.repo.clone(),
            branch: self.name.clone(),
            base: self.base.clone(),
            head: self.head.clone(),
        }
    }
}

/// A branch that stands in the store as a change.
#[derive(Clone, Debug)]
pub struct Opened {
    /// The change's number.
    pub change: ChangeId,
    /// The commit it stood at before; none for a new one.
    pub before: Option<Sha>,
    /// The task after it.
    pub task: Task,
    /// The task had no route, and the change routed it with every triage answer no, which its manager never chose.
    pub routed: bool,
}

/// The changes that `member` opens and links in `task`: what the command asks before it writes one, and the daemon before it
/// takes the line.
pub(crate) struct Opener<'t> {
    /// Every task.
    pub(crate) tasks: &'t Listing,
    /// The task that holds them.
    pub(crate) task: &'t Task,
    /// Its session.
    pub(crate) member: &'t str,
    /// What the roster has of the author of the change where that one left the staff.
    pub(crate) left: &'t dyn Fn(&str) -> Option<Left<'t>>,
}

impl Opener<'_> {
    /// The number of the next change.
    fn next(&self) -> ChangeId {
        let numbers = self.tasks.iter().flat_map(|task| task.changes.keys());
        numbers.max().map_or(ChangeId::after(0), |last| last.next())
    }

    /// Refused for the default branch that the settings name for its repository, for the store's own, for a branch that is a
    /// change of another task or member, and for any number but its own, which for a new change is the next one.
    pub(crate) fn may_open(&self, opened: &ChangeOpened) -> Result<(), Refusal> {
        let branch = &opened.branch;
        if opened.repo.settled_branch() == Some(branch) {
            return Err(Branch::is_the_main(branch));
        }
        ReadStore::is_not_on(&opened.repo, branch)?;
        let number = match self.tasks.opened_on(&opened.repo, branch) {
            Some((holder, standing)) => {
                let name = ChangeName::from(standing.change);
                if holder.id != self.task.id {
                    return Err(Refusal::new(format!(
                        "branch {branch} is {name} of {}, an open task.",
                        holder.id
                    )));
                }
                if let Some(author) = self.another(&name) {
                    return Err(Refusal::new(format!(
                        "branch {branch} is {name}, which {author} opened: its author alone opens it again. Your own branch needs another name: `git branch -m <name>`."
                    )));
                }
                standing.change
            }
            None => self.next(),
        };
        if opened.change != number {
            return Err(Refusal::new(format!(
                "branch {branch} is {number}, and not {}.",
                opened.change
            )));
        }
        Ok(())
    }

    /// Refused where the change is none of this member's open ones, where a pull request shows it already, and for a pull
    /// request of another repository or task.
    pub(crate) fn may_show(&self, shown: &ChangeShown) -> Result<(), Refusal> {
        let (task, url) = (self.task, &shown.url);
        let name = ChangeName::from(shown.change);
        let open = task
            .changes
            .get(&shown.change)
            .filter(|_| !task.settled.contains_key(&name));
        let Some(opened) = open else {
            return Err(Refusal::new(format!(
                "{name} is no open change of {}.",
                task.id
            )));
        };
        if let Some(link) = task.link_of(&name.subject()) {
            return Err(Refusal::new(format!(
                "{link} shows {name}: a change has one pull request."
            )));
        }
        if let Some(author) = self.another(&name) {
            return Err(Refusal::new(format!(
                "{author} opened {name}: its author alone links its pull request."
            )));
        }
        if url.repo != opened.repo {
            return Err(Refusal::new(format!(
                "{url} is not in {}, the repository of {name}.",
                opened.repo
            )));
        }
        let holder = self.tasks.task_of(&url.subject());
        if let Some(holder) =
            holder.filter(|holder| holder.open() && holder.id != task.id)
        {
            return Err(Refusal::new(format!(
                "{url} is already linked to {}.",
                holder.id
            )));
        }
        Ok(())
    }

    /// The author of `change` by name, where that is neither this member nor one who left it its name.
    fn another(&self, change: &ChangeName) -> Option<String> {
        let author = self.task.prs.get(change)?;
        let heir = || (self.left)(author).and_then(|left| left.heir);
        if author == self.member || heir() == Some(self.member) {
            return None;
        }
        let name = self.task.names.get(author);
        Some(name.unwrap_or(author).clone())
    }
}

impl Company<'_> {
    /// Opens `branch` as a change of `task_id` by this session's member, with `text`, what the change says of itself, as the
    /// first entry of its thread. An open change of the same branch keeps its number, and stands at the new head from then
    /// on; that of another member or task is refused. Refused too for whoever may link no request, for the main branch, for an empty change
    /// and where a review group it needs has its author alone.
    pub fn open_change(
        &mut self,
        task_id: &TaskId,
        branch: &Branch,
        text: &str,
    ) -> Result<Opened, CompanyError> {
        let id = task_id.as_str();
        let store = self.store;
        store.write(|write| {
            let mut task = write.load(id)?;
            self.links_changes(&task)?;
            let named = format!("branch {}", branch.name);
            self.takes(&task, &branch.repo, &named)?;
            self.designs_alone(&task, &branch.repo, &branch.files)?;
            if branch.name == branch.main {
                return Err(Branch::is_the_main(&branch.name).into());
            }
            if branch.files.is_empty() {
                return Err(Refusal::new(format!(
                    "{named} changes no file from {}: commit the work first.",
                    branch.base
                ))
                .into());
            }
            if text.trim().is_empty() {
                return Err(Refusal::new("the change's text is empty.").into());
            }
            self.clean(text)?;
            let listing = write.tasks()?;
            let standing = listing.opened_on(&branch.repo, &branch.name);
            let staff = store.roster()?;
            let opener = Opener {
                tasks: &listing,
                task: &task,
                member: task.member_id(&self.session.id),
                left: &|session| staff.left(session),
            };
            let before = standing.map(|(_, opened)| opened.clone());
            let change = before
                .as_ref()
                .map_or_else(|| opener.next(), |opened| opened.change);
            let opened = branch.opened(change);
            opener.may_open(&opened)?;
            let name = ChangeName::from(change);
            task = self.inherited(write, task, &name)?;
            let groups =
                self.config
                    .required(&branch.repo, &branch.files, GateName::Merge, &[]);
            self.only_reviewer(write, &name, &groups, &self.session.id)?;
            let Writer { role, name: by, .. } = self.pr_writer(&*write, id, None, "")?;
            if before.as_ref() != Some(&opened) {
                self.append(write, id, opened.into(), None)?;
            }
            let said = Message {
                subject: name.subject().into(),
                sha: branch.head.clone(),
                role,
                required: groups.into(),
                name: by,
            };
            self.append(write, id, said.into(), Some(text))?;
            let after = self.advanced(write, id, &Seen::default())?;
            Ok(Opened {
                change,
                before: before.map(|opened| opened.head),
                routed: task.route.is_none() && after.route.is_some(),
                task: after,
            })
        })
    }
}
