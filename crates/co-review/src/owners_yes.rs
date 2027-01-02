//! `co yes`: the owner approves a commit of a change, in a company where one member works. It stands for every review the
//! change needs there, and for the owner's own decision where the merge table asks for that; the next commit needs its own.

use co_core::{
    ChangeName,
    Decision,
    NamesChange as _,
    Refusal,
    Sha,
    ShortSha as _,
    Verdict,
    company::{
        OWNER,
        OWNER_WORD,
    },
    daemon::Route,
};
use co_store::{
    roster::{
        Roster,
        Session,
    },
    store::ReadStore,
    task::Tasks as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::company::{
    Company,
    CompanyError,
};

/// `change.yes`: the owner approves a commit of a change.
pub struct YesRoute;

impl Route for YesRoute {
    const NAME: &'static str = "change.yes";
    type Ask = OwnersYes;
    type Answer = ();
}

/// What the owner says yes to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnersYes {
    /// The change, or its pull request.
    pub change: ChangeName,
    /// The commit it stands at.
    pub sha: Sha,
}

impl OwnersYes {
    /// Records it. Refused while several members work, who review each other's changes, for a change of no open task, and
    /// for another commit than the last one its author opened.
    pub fn record(&self, company: Company<'_>) -> Result<(), CompanyError> {
        let OwnersYes { change, sha } = self;
        let company = &mut Company {
            session: Session::owner(),
            ..company
        };
        company.store.write(|write| {
            let roster = Roster::of(write)?;
            if !roster.is_of_one() {
                let names: Vec<&str> =
                    roster.members().iter().map(|one| one.name.as_str()).collect();
                return Err(Refusal::new(match names.as_slice() {
                    [] => "nobody is on the staff, so no change waits for a yes.".to_owned(),
                    names => format!(
                        "{} are on the staff, and one reviews what another changes: `co verdict`. `co staff fire <name>` \
                         takes off who is gone.",
                        names.join(", ")
                    ),
                })
                .into());
            }
            let subject = change.subject();
            let listing = write.tasks()?;
            let Some(task) = listing.task_of(&subject).filter(|task| task.open()) else {
                return Err(Refusal::new(format!("no open task holds {change}.")).into());
            };
            if let Some(settled) = task.settled.get(change) {
                let state = &settled.body.state;
                return Err(Refusal::new(format!("{change} is {state}.")).into());
            }
            let thread = task.thread(&subject);
            let head = task.head_of(&subject, &thread);
            if head != Some(sha) {
                let stands = head.map_or("no commit".to_owned(), |at| at.short_sha().to_string());
                return Err(Refusal::new(format!(
                    "{change} stands at {stands}, not at {}: read what is new there first.",
                    sha.short_sha()
                ))
                .into());
            }
            let yes = Verdict {
                subject: subject.clone().into(),
                sha: Some(sha.clone()),
                role: OWNER_WORD.into(),
                decision: Decision::Approve,
                checks: Vec::new(),
                note: String::new(),
                required: task.required_at(&subject, &thread, head).into(),
                name: OWNER.to_string(),
                base_sha: None,
                findings: Vec::new(),
                read: None,
                since_base: None,
                since: None,
                since_bytes: 0,
                // Nobody else is there to decide a round.
                unled: true,
                beside: None,
                lifts: Default::default(),
                judged: Vec::new(),
                answered: Vec::new(),
                back: Vec::new(),
                act: None,
                taken: None,
                rounds: Vec::new(),
                from_summary: false,
            };
            let task = task.id.clone();
            company.append(write, &task, yes.into(), Some("Yes."))?;
            Ok(())
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// How the owner approves `change` at `sha`, for whoever reads that the approve is missing; empty where another
    /// member can give it.
    pub fn asks_a_yes(
        &self,
        change: &ChangeName,
        sha: &Sha,
    ) -> Result<String, CompanyError> {
        let one = self.store.as_ref().roster()?.is_of_one();
        Ok(match one {
            true => format!(
                " One member works here, so {OWNER} approves it, in a terminal of their own: co yes {change} --sha {sha}"
            ),
            false => String::new(),
        })
    }
}
