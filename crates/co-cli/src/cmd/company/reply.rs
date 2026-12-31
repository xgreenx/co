//! `co pr reply`: what the author of a coworker's request is owed, as one comment that a team lead reads and sends.

use std::{
    fs,
    path::Path,
    process::ExitCode,
    sync::Arc,
};

use clap::Args;
use co_command::names::Names;
use co_core::{
    Build,
    Env,
    Home,
    IfThere as _,
    MANAGER,
    NamesChange as _,
    OwedEnd,
    OwedEnded,
    OwedItem,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
    daemon::{
        Route,
        ask,
    },
};
use co_github::GitHub;
use co_messages::{
    answer::Answer,
    envelope::Asking,
    queue::QueueCheck,
};
use co_review::{
    form::{
        Form,
        FormError,
    },
    reply::{
        ENTRY,
        ReplyForm,
        Sends,
        Withheld,
    },
};
use co_store::{
    roster::Roster,
    store::Store,
    task::{
        Tasks as _,
        owed::{
            About,
            Kept,
        },
    },
};
use co_watch::coworkers::{
    Reply,
    Replying,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::{
        ANSWER,
        Print as _,
    },
};

/// Write the draft of all that the coworker who opened a pull request is owed: our findings, and an answer to each of their words.
/// It lies in a file and is printed. Read it, change it there, then send it with `--send`: it goes out as one comment, once.
#[derive(Debug, Args)]
pub struct ReplyArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// Send the draft as it lies in its file.
    #[arg(long)]
    send: bool,
}

/// `coworkers.reply`: a filled-in draft for the coworker who opened a request, which a lead of its task or a manager sends.
pub struct ReplyRoute;

/// What a lead sends.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplyAsk {
    /// The comment, with what it tells.
    pub reply: Reply,
    /// Those of its items that nobody but the lead said may go out.
    pub let_out: Vec<OwedItem>,
    /// The ends that the lead gives without a word on the request.
    pub ends: Vec<OwedEnded>,
}

impl ReplyAsk {
    /// What the filled-in `form` comes to; refused naming each entry that lacks something.
    pub fn of(form: &ReplyForm) -> Result<ReplyAsk, Refusal> {
        let Sends {
            items,
            let_out,
            text,
            ends,
        } = form.sends()?;
        Ok(ReplyAsk {
            reply: Reply {
                url: form.request.clone(),
                head: form.head.clone(),
                items,
                text,
            },
            let_out,
            ends,
        })
    }
}

impl Route for ReplyRoute {
    const NAME: &'static str = "coworkers.reply";
    type Ask = ReplyAsk;
    /// The link of the comment; none where all of it ended without one.
    type Answer = Option<String>;
}

/// Takes what leads send.
pub struct Replies {
    /// Posts it.
    pub replying: Arc<Replying>,
    /// The settings.
    pub build: Build,
    /// Where the names that no stranger reads are looked up.
    pub home: Home,
    /// The environment of the daemon.
    pub env: Env,
}

impl Replies {
    /// Refused where a text of `ask` holds a credential, a name of ours or what stays with us of the reviews.
    fn may_go(&self, ask: &ReplyAsk) -> Result<(), Refusal> {
        let ReplyAsk {
            reply,
            let_out,
            ends,
        } = ask;
        let text = &reply.text;
        let set = self.replying.settings.now();
        let approvals = &set.config.approvals;
        if let Some(found) = approvals.split_secret(text) {
            return Err(Refusal::new(format!(
                "nothing is sent: the comment holds a credential ({found})"
            )));
        }
        // They go into the task's log, which is pushed.
        let mut ends = ends.iter().map(|one| one.end.words());
        if let Some(found) = ends.find_map(|words| approvals.split_secret(words)) {
            return Err(Refusal::new(format!(
                "nothing is sent: `posted`, `kept` or `needs_none` holds a credential ({found})"
            )));
        }
        let names = Names::of(&self.build, &self.home, self.env.clone())?;
        let finds = names.text_on(text, &reply.url.repo);
        if !finds.is_empty() {
            return Err(Refusal::new(format!(
                "nothing is sent: the comment names what is ours alone. Its lines:\n{finds}"
            )));
        }
        let store = &self.replying.store;
        let roster = store.reading().roster().map_err(Refusal::of)?;
        // A letter, a digit and a `-` go on with a name.
        let mut words = text.split(|c: char| !(c.is_alphanumeric() || c == '-'));
        // A sentence may begin with one.
        let is_ours = |word: &&str| {
            let mut names = roster.harnesses();
            names.any(|(name, _)| name.eq_ignore_ascii_case(word))
        };
        if let Some(name) = words.find(is_ours) {
            return Err(Refusal::new(format!(
                "nothing is sent: the comment names {name}, a member of ours"
            )));
        }
        let task = store.tasks().map_err(Refusal::of)?;
        let subject = (&reply.url).into();
        let Some(task) = task.task_of(&subject) else {
            return Err(Refusal::new(format!("no task links {}", reply.url)));
        };
        let closed = self.build.kept_back()?;
        let stays = task.withheld(&reply.url, &closed);
        // A lead lets out only what no reviewer and no decision closed.
        let is_unsaid = |item: &&OwedItem| {
            let one = stays.iter().find(|one| one.item == **item);
            let why = one.and_then(|one| one.kept(&reply.url.repo, &closed));
            matches!(why, Some(Kept::Unsaid))
        };
        let let_out: Vec<OwedItem> = let_out.iter().filter(is_unsaid).cloned().collect();
        let goes = task.owed(&reply.url, &[]).into_iter();
        let goes = goes.filter_map(|one| match one.about {
            About::Finding(tags)
            | About::StillOpen(tags, _)
            | About::TakenBack(tags, ..)
                if reply.items.contains(&one.item) =>
            {
                Some(tags)
            }
            _ => None,
        });
        let withheld = Withheld {
            stays: &stays,
            let_out: &let_out,
            goes: &goes.collect::<Vec<_>>(),
        };
        match withheld.told_in(text, &reply.items) {
            Some(line) => Err(Refusal::new(format!(
                "nothing is sent: line {line} of the comment tells a finding that stays with us"
            ))),
            None => Ok(()),
        }
    }
}

impl Answer<ReplyRoute> for Replies {
    fn answer(&self, asking: &Asking, ask: ReplyAsk) -> Result<Option<String>, Refusal> {
        let url = &ask.reply.url;
        let store = &self.replying.store;
        let listing = store.tasks().map_err(Refusal::of)?;
        let task = listing.task_of(&url.into());
        let Some(task) = task.filter(|task| task.is_coworkers(url)) else {
            return Err(Refusal::new(format!(
                "{url} is no request of a coworker that a task links: nothing is sent"
            )));
        };
        let session = asking.member.to_string();
        let roster = store.reading().roster().map_err(Refusal::of)?;
        let role = roster
            .by_session(&session)
            .map(|member| member.role.as_str());
        let in_task = task.members.get(&session).map(String::as_str);
        if role != Some(MANAGER) && !matches!(in_task, Some(TEAM_LEAD | MANAGER)) {
            return Err(Refusal::new(format!(
                "a team lead of {} or the manager sends what the author of {url} reads, and you are neither",
                task.id
            )));
        }
        self.may_go(&ask)?;
        let is_of_it = |one: &OwedEnded| {
            one.url == *url
                && match &one.end {
                    OwedEnd::Sent(link) => url.holds(link),
                    OwedEnd::Kept(_) | OwedEnd::NeedsNone(_) => true,
                }
        };
        if !ask.ends.iter().all(is_of_it) {
            return Err(Refusal::new(format!(
                "an end is of another request than {url}: nothing is sent"
            )));
        }
        let id = task.id.clone();
        // They stand whatever becomes of the comment.
        self.replying.ends(&id, ask.ends)?;
        match ask.reply.items.is_empty() {
            true => Ok(None),
            false => Ok(Some(self.replying.post(&id, ask.reply)?)),
        }
    }
}

impl ReplyArgs {
    /// The draft as it stands now, with what its lead changed at `path`, and how many entries are new to them.
    pub fn draft(
        &self,
        (place, store): (&crate::Company<'_>, &Store),
        github: &impl GitHub,
        path: &Path,
    ) -> Result<(ReplyForm, usize), Refusal> {
        let url = &self.url;
        let listing = store.tasks().map_err(Refusal::of)?;
        let task = listing.task_of(&url.subject());
        let Some(task) = task.filter(|task| task.is_coworkers(url)) else {
            return Err(Refusal::new(format!(
                "{url} is no request of a coworker that a task links: its author hears of its reviews in the company"
            )));
        };
        if let Some(begun) = task.reply_begun(url) {
            return Err(Refusal::new(format!(
                "a comment for the author of {url} was begun at {}, and it is not known yet whether it is there: `co` looks for it, \
                 and the draft comes after that",
                begun.at
            )));
        }
        let now = github.pull_request(Some(&url.to_string()), None, Path::new("."))?;
        let approvals = &place.config()?.approvals;
        let mut spoken = github.spoken(url)?;
        for one in &mut spoken {
            one.note = one
                .note
                .clone()
                .cleaned(|text| approvals.secret(text).is_some());
        }
        let closed = place.build().kept_back()?;
        let fresh = ReplyForm::of(task, (url, &now.head_sha), &spoken, &closed);
        match <ReplyForm as Form>::of(path, url) {
            Ok(old) => Ok(fresh.keeping(old)),
            Err(FormError::Absent(_)) => Ok((fresh, 0)),
            Err(broken) => Err(broken.into()),
        }
    }
}

impl Command for ReplyArgs {
    /// A coworker waits for it, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let roster = Roster::of(store.as_ref())?;
        let member = place.acting(store)?.standing(&roster)?.name.clone();
        let path = ReplyForm::path(&place.home()?.work().join(member), &self.url);
        let is_there = path.exists();
        let github = place.github()?.with_reserve();
        let (form, new) = self.draft((place, store), &github, &path)?;
        let url = &self.url;
        if form.is_empty() {
            if is_there {
                fs::remove_file(&path).map_err(Refusal::of)?;
            }
            ctx.out
                .print(format_args!("The author of {url} is owed nothing.\n"))?;
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(left) = form.all_left_out() {
            fs::remove_file(&path).if_there().map_err(Refusal::of)?;
            ctx.out.print(format_args!(
                "Nothing is sent: you took out each of the {left} that the author of {url} is owed, and all of it is owed still. \
                 The draft is gone, and `co pr reply {url}` writes it anew.\n"
            ))?;
            return Ok(ExitCode::SUCCESS);
        }
        form.write(&path)?;
        if !self.send || !is_there || new > 0 {
            let why = match (self.send, is_there) {
                (false, _) => String::new(),
                (true, false) => {
                    "Nothing is sent: you have not read the draft yet.\n".to_owned()
                }
                (true, true) => format!(
                    "Nothing is sent: {new} came or were answered since you read the draft, and stand in it now.\n"
                ),
            };
            let text = fs::read_to_string(&path).map_err(Refusal::of)?;
            ctx.out.print(format_args!(
                "{why}The draft for the author of {url}: {}\n{text}{ENTRY}\nThe comment names nobody of ours, and neither that something \
                 stays with us nor how many findings there were. Then `co pr reply {url} --send`.\n",
                path.display()
            ))?;
            return Ok(ExitCode::SUCCESS);
        }
        let sends = ReplyAsk::of(&form)?;
        let link = ask::<ReplyRoute>(place.daemon()?, &sends, ANSWER)?;
        // What the lead left out is owed still, and the next draft shows it anew.
        fs::remove_file(&path).map_err(Refusal::of)?;
        match link {
            Some(link) => ctx.out.print(format_args!("sent: {link}\n"))?,
            None => ctx
                .out
                .print(format_args!("noted, and nothing was sent\n"))?,
        }
        Ok(ExitCode::SUCCESS)
    }
}
