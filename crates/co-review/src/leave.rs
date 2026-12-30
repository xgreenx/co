//! `co leave`: a member lets go of a row it took, with how far it came and what the row waits for since, so the member
//! who goes on with it reads where it stands; or it gives the row back as it is, with one sentence why.

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    iter,
    path::Path,
    slice,
    time::Duration,
};

use co_core::{
    At,
    ChangeName,
    Command,
    CommandRunner,
    Env,
    GitDir,
    Left,
    PrRowLeft,
    PushRef,
    QuestionId,
    Refusal,
    Repo,
    Stored,
    TaskId,
};
use co_github::NotFound;
use co_store::{
    LastPlanned,
    OwnerCell,
    Plan,
    Row,
    called::called,
    roster::Roster,
    store::Write,
    task::{
        HandedOver,
        Of,
        Task,
        TaskFile,
        Tasks as _,
    },
};

use crate::{
    at_work::Handing,
    company::{
        Company,
        CompanyError,
    },
    free::FreeRow,
};

/// How long git has for each question about the clone.
const GIT_DEADLINE: Duration = Duration::from_secs(30);

/// How far a member came with a row, in its own words, for the one who goes on with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HowFar {
    /// What is done, and where: the branch, the request, the files.
    pub done: String,
    /// What is left, the next step first.
    pub left: String,
    /// What was tried and failed.
    pub tried: String,
    /// What only the one who worked on it knows.
    pub known: String,
    /// What each answer it waits for changes.
    pub changes: String,
}

/// A let-go of a row: how far its member came, where the work stands, and what the row waits for since, as the cell
/// `after` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaving {
    summary: HowFar,
    branch: Option<PushRef>,
    waits: Vec<String>,
    back: Option<Back>,
}

/// A row given back as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Back {
    /// Why.
    why: String,
    /// The member who goes on with its open requests.
    goes_on: Option<String>,
}

impl Leaving {
    /// The row given back as it is, for the reason `why`; `goes_on` names the member who goes on with its open request.
    pub fn back(why: String, goes_on: Option<String>) -> Result<Leaving, Refusal> {
        if why.trim().is_empty() {
            return Err(Refusal::new(
                "say in one sentence why you give the row back: --back \"<why>\".",
            ));
        }
        Ok(Leaving {
            summary: HowFar::default(),
            branch: None,
            waits: Vec::new(),
            back: Some(Back { why, goes_on }),
        })
    }

    /// The let-go of `summary`, refused where a part of it is empty: the one who goes on reads nothing else.
    pub fn of(summary: HowFar) -> Result<Leaving, Refusal> {
        let HowFar {
            done,
            left,
            tried,
            known,
            changes,
        } = &summary;
        let parts = [
            ("--done", done, "what is done, and where"),
            ("--left", left, "what is left, the next step first"),
            ("--tried", tried, "what was tried and failed"),
            ("--known", known, "what only you know of it"),
            ("--changes", changes, "what each answer changes"),
        ];
        let empty: Vec<String> = parts
            .iter()
            .filter(|(_, said, _)| said.trim().is_empty())
            .map(|(flag, _, what)| format!("{flag} ({what})"))
            .collect();
        if !empty.is_empty() {
            return Err(Refusal::new(format!(
                "a row is let go with its summary, for the one who goes on with it; say {}.",
                empty.join(", ")
            )));
        }
        Ok(Leaving {
            summary,
            branch: None,
            waits: Vec::new(),
            back: None,
        })
    }

    /// What its member says in it, in their own words.
    fn said(&self) -> impl Iterator<Item = &str> {
        let HowFar {
            done,
            left,
            tried,
            known,
            changes,
        } = &self.summary;
        let why = self.back.as_ref().map(|back| &back.why);
        [done, left, tried, known, changes]
            .into_iter()
            .chain(why)
            .map(String::as_str)
    }

    /// It with the row waiting for the answer to `question`.
    pub fn waiting(mut self, question: &QuestionId) -> Leaving {
        self.waits.push(question.to_string());
        self
    }

    /// It with the branch of the clone at `folder`, refused while the clone holds a change or a commit no remote has,
    /// and for a folder in no clone or on no branch of `origin`: the one who goes on reads only what is pushed.
    pub fn from_clone(
        mut self,
        folder: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Leaving, Refusal> {
        let git = |args: &[&str]| {
            let command = Command::git(args, GIT_DEADLINE)
                .cwd(folder)
                .env(Env::current().real().for_repo());
            runner.run(&command)
        };
        if !git(&["rev-parse", "--is-inside-work-tree"])?.succeeded() {
            return Err(Refusal::new(format!(
                "{} is in no clone; name the clone of the work with --clone, or say --no-clone for work without one.",
                folder.display()
            )));
        }
        let text = |args: &[&str]| -> Result<String, Refusal> {
            Ok(String::from_utf8_lossy(&git(args)?.checked()?.stdout)
                .trim()
                .to_owned())
        };
        let changed = text(&["--no-optional-locks", "status", "--porcelain", "-z"])?;
        if let Some(line) = changed.split_terminator('\0').next() {
            return Err(Refusal::new(format!(
                "{} holds changes nobody else can read ({line}); commit and push them, then let the row go.",
                folder.display()
            )));
        }
        let unpushed =
            text(&["log", "--format=%h %s", "-1", "HEAD", "--not", "--remotes"])?;
        if !unpushed.is_empty() {
            return Err(Refusal::new(format!(
                "{} holds commits no remote has, the newest {unpushed}; push them, then let the row go.",
                folder.display()
            )));
        }
        // The branch as origin holds it, by the name it has there, and only while it is at this commit.
        let origin = text(&["remote", "get-url", "origin"]).unwrap_or_default();
        let pushed = match Repo::of_remote(&origin) {
            Some(repo) => {
                let main = GitDir::of(folder).and_then(|clone| clone.origin_main());
                let main =
                    main.ok_or_else(|| Refusal::of(NotFound::NoMain(repo.clone())))?;
                PushRef::pushed(repo, &main, |args| Ok::<_, Refusal>(text(args).ok()))?
            }
            None => None,
        };
        let Some(pushed) = pushed else {
            return Err(Refusal::new(format!(
                "{} stands on no branch of an origin GitHub holds; check out the pushed branch of the work.",
                folder.display()
            )));
        };
        self.branch = Some(pushed);
        Ok(self)
    }
}

impl Company<'_> {
    /// Refused where this session took no open row of the task that `named` gives, and where `leaving` holds a
    /// credential: asked before anything is written, so a let-go that cannot land asks no question.
    pub fn may_leave(
        &self,
        task_id: &TaskId,
        named: &str,
        leaving: &Leaving,
    ) -> Result<(), CompanyError> {
        self.clean_words(leaving)?;
        let words: Vec<&str> = named.split_whitespace().collect();
        let task = self.store.load(task_id.as_str())?;
        let plan = self.store.plan(&task.id)?;
        let name = self.name_in(&task)?;
        Company::taken(task_id, &plan, &words, &name)?;
        Ok(())
    }

    /// Refused where a text of `leaving` holds a credential.
    fn clean_words(&self, leaving: &Leaving) -> Result<(), Refusal> {
        leaving.said().try_for_each(|text| self.clean(text))
    }

    /// This session's name in `task`, refused where it holds no role there.
    fn name_in(&self, task: &Task) -> Result<String, CompanyError> {
        let staff = self.staff()?;
        let member = self.member_in(task, &staff, &[])?;
        let joined = task.member_of(&self.session).unwrap_or(member);
        Ok(task.names.get(joined).cloned().unwrap_or_default())
    }

    /// The row of `plan` that `words` name, with the owner cell its take by `name` replaced; refused where `name`
    /// took no such row.
    fn taken(
        task_id: &TaskId,
        plan: &Plan,
        words: &[&str],
        name: &str,
    ) -> Result<(Row, String), Refusal> {
        let row = Company::one_row(task_id, plan, words)?;
        match row.took(name).filter(|_| !name.is_empty()) {
            Some(was) => {
                let was = was.to_owned();
                Ok((row, was))
            }
            None => Err(Refusal::new(format!(
                "row {} of {task_id} is no row you took: its owner cell reads '{}'.",
                row.id(),
                row.owner
            ))),
        }
    }

    /// Lets go of the open row of the task's plan that `named` gives by the first words of its label, which this
    /// session's take wrote: its owner cell reads again what the take replaced, and the task records the let-go with
    /// its summary and what the row waits for, in one write. An open request that is for other rows too goes on without
    /// this one; one for this row alone stays its request, for whoever takes it next. Refused where the owner's stop
    /// holds the row and such a request would go on without it, and where a text of `leaving` holds a credential.
    pub fn leave(
        &mut self,
        task_id: &TaskId,
        named: &str,
        leaving: Leaving,
    ) -> Result<(Task, Row), CompanyError> {
        self.clean_words(&leaving)?;
        let store = self.store;
        store.write(|write| {
            // A stop is written under the same lock, so none comes between this read and the let-go.
            let roster = self.staff()?;
            let task = write.load(task_id.as_str())?;
            let name = self.name_in(&task)?;
            let Leaving {
                summary,
                branch,
                waits,
                back,
            } = leaving.clone();
            let mut left = Left {
                name,
                row: named.to_owned(),
                waits,
                branch,
                done: summary.done,
                left: summary.left,
                tried: summary.tried,
                known: summary.known,
                changes: summary.changes,
                because: None,
                back: None,
                handed_on: Stored::default(),
            };
            let words: Vec<&str> = left.row.split_whitespace().collect();
            let plan = write.plan(task_id.as_str())?;
            let (going, _) = Company::taken(task_id, &plan, &words, &left.name)?;
            if let Some(Back { why, goes_on }) = back {
                left.handed_on =
                    self.handed_on(&task, &roster, going.id(), goes_on)?.into();
                left.back = Some(why);
            }
            let shared = task
                .unsettled_links()
                .map(|(pr, _)| (pr, task.rows_of(pr, Of::Any)));
            let shared = shared.filter(|(_, rows)| {
                rows.len() > 1 && rows.iter().any(|one| one == going.id())
            });
            let shared: Vec<&ChangeName> = shared.map(|(pr, _)| pr).collect();
            let id = going.id().to_owned();
            for pr in &shared {
                roster.keeps_rows(&task, pr, iter::once(&id))?;
            }
            let (mut after, row) = self.let_go(write, task_id, left, None)?;
            for pr in shared {
                let left = PrRowLeft {
                    url: pr.clone().into(),
                    row: row.id().to_owned(),
                };
                after = self.append(write, task_id.as_str(), left.into(), None)?;
            }
            Ok((after, row))
        })
    }

    /// This session's open requests for `row` alone, each with `goes_on`; refused where they have nobody to go on with
    /// them, and where a member is named for none. One for other rows too stays with this session.
    fn handed_on(
        &self,
        task: &Task,
        roster: &Roster,
        row: &str,
        goes_on: Option<String>,
    ) -> Result<BTreeMap<ChangeName, String>, Refusal> {
        let me = task.member_of(&self.session).unwrap_or(&self.session.id);
        let mine = task.unsettled_links().filter(|(pr, by)| {
            *by == me && matches!(task.rows_of(*pr, Of::Any), [only] if only == row)
        });
        let mine: Vec<&ChangeName> = mine.map(|(pr, _)| pr).collect();
        match (mine.first(), goes_on) {
            (None, None) => Ok(BTreeMap::new()),
            (None, Some(name)) => Err(Refusal::new(format!(
                "no open request of yours is for row {row} alone, so {name} has none to go on with: leave out --request."
            ))),
            (Some(pr), None) => Err(Refusal::new(format!(
                "your request {pr} for row {row} is open: name who goes on with it, --request <member>."
            ))),
            (Some(_), Some(name)) => match roster.member(&name) {
                Some(member) if member.session == self.session.id => {
                    Err(Refusal::new("--request names another member than you."))
                }
                // Whoever took the row has the role it is for.
                Some(member)
                    if roster
                        .by_session(&self.session.id)
                        .is_some_and(|own| own.role != member.role) =>
                {
                    Err(Refusal::new(format!(
                        "{name} is a {}, and `co take` does not give them row {row}: name a member of your own role.",
                        called(&member.role)
                    )))
                }
                Some(member)
                    if mine.iter().any(|pr| {
                        task.is_reviewer(*pr, task.member_id(&member.session))
                    }) =>
                {
                    Err(Refusal::new(format!(
                        "{name} reviewed your request for row {row}, so it can't become its author: name another member."
                    )))
                }
                Some(_) => Ok(mine
                    .into_iter()
                    .map(|pr| (pr.clone(), name.clone()))
                    .collect()),
                None => Err(Refusal::new(format!("{name} is no member of the staff."))),
            },
        }
    }

    /// Gives back the row that the take of `left.name` at `taken` holds: its owner cell reads again what the take
    /// replaced, and the task records `left`, in one write; refused where that take no longer holds it. The command of a run
    /// may hold a credential: what is done then stands without it.
    pub fn take_back(
        &mut self,
        task_id: &TaskId,
        taken: Option<At>,
        mut left: Left,
    ) -> Result<(Task, Row), CompanyError> {
        if self.clean(&left.done).is_err() {
            left.done = "what `co` knows of it holds a credential".to_owned();
        }
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            if task.row_takes.get(&left.row).map(|take| take.at) != taken {
                let text = format!(
                    "row {} of {task_id} was taken again or let go since it was read.",
                    left.row
                );
                return Err(Refusal::new(text).into());
            }
            self.let_go(write, task_id, left.clone(), None)
        })
    }

    /// Gives the rows of the open request `change` of `task_id` to whoever is free, once its reviewers sent it back and its
    /// author has begun another piece: each is let go with the request and with `left`, what is still to do. It stays with
    /// its author where that is their only piece, where another member has a row in it, and where a row is theirs alone.
    pub fn hand_over(
        &mut self,
        task_id: &TaskId,
        change: &ChangeName,
        left: &str,
    ) -> Result<HandedOver, CompanyError> {
        let roster = self.staff()?;
        let Handing { known, moves } = self.handing_now()?;
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let ids: Vec<String> = task.rows_of(change, Of::Any).to_vec();
            if ids.is_empty() {
                return Ok(HandedOver::Stays);
            }
            if task.is_let_go(change) {
                return Ok(HandedOver::Before);
            }
            let author = task
                .self_reviewer(change)
                .and_then(|author| Some((roster.by_session(author)?, author)));
            let Some((member, author)) = author else {
                return Ok(HandedOver::Stays);
            };
            let name = task.names.get(author).unwrap_or(&member.name).clone();
            let plan = write.plan(task_id.as_str())?;
            let rows = plan.open_rows();
            let may_go = |id: &String| {
                let row = rows.iter().find(|row| row.id() == id);
                row.and_then(|row| Some((row, row.took(&name)?)))
                    .is_some_and(|(row, was)| {
                        Company::given_back(&roster, task_id, row, was, &name).is_ok()
                    })
            };
            let board = self.board_in(write, &roster, known.clone())?;
            let own = |one: &FreeRow| {
                one.task == task.id && ids.iter().any(|id| id == one.row.id())
            };
            let work = board.in_hand(member, &moves.of(member));
            if !work.has_begun(|one| !own(one)) || !ids.iter().all(may_go) {
                return Ok(HandedOver::Stays);
            }
            let let_go = |id: String| {
                let handed: BTreeMap<ChangeName, String> =
                    [(change.clone(), name.clone())].into();
                Left {
                    name: name.clone(),
                    row: id,
                    waits: Vec::new(),
                    branch: None,
                    done: String::new(),
                    left: left.to_owned(),
                    tried: String::new(),
                    known: String::new(),
                    changes: String::new(),
                    because: Some(
                        "is on the next piece while its reviewers ask for changes"
                            .to_owned(),
                    ),
                    back: None,
                    handed_on: handed.into(),
                }
            };
            let lefts: Vec<Left> = ids.into_iter().map(let_go).collect();
            let after = self.freed(write, task_id, &lefts, None)?;
            for left in lefts {
                self.logged(write, task_id, &after, left)?;
            }
            Ok(HandedOver::Now)
        })
    }

    /// The owner cell of `row` once the member `name`, whose take replaced the cell `was`, gave it back: one that was meant
    /// for that member is free for its role. Refused where the row is that member's alone.
    fn given_back(
        roster: &Roster,
        task_id: &TaskId,
        row: &Row,
        was: &str,
        name: &str,
    ) -> Result<String, Refusal> {
        let cell = OwnerCell::try_from(was).ok();
        Ok(match cell.filter(|cell| cell.begun_by(name)) {
            Some(OwnerCell::Wish(_)) => {
                let member = roster
                    .member(name)
                    .ok_or_else(|| Refusal::new(format!("{name} is no member.")))?;
                OwnerCell::Free(&member.role).to_string()
            }
            Some(_) => {
                return Err(Refusal::new(format!(
                    "row {} of {task_id} is yours alone, as its owner cell says: '{was}'. Ask a team lead to give it to \
                     somebody else.",
                    row.id()
                )));
            }
            None => was.to_owned(),
        })
    }

    /// Writes the let-go `left` of the open row that its `row` names by the first words of its label; of the row `done` too,
    /// which opens again in the same write.
    pub(crate) fn let_go(
        &mut self,
        write: &mut Write<'_>,
        task_id: &TaskId,
        left: Left,
        done: Option<&Row>,
    ) -> Result<(Task, Row), CompanyError> {
        let after = self.freed(write, task_id, slice::from_ref(&left), done)?;
        self.logged(write, task_id, &after, left)
    }

    /// The plan with the owner cells of the rows that `lefts` let go as they read before their takes. It is written once
    /// for all of them, since each write starts from the plan as it was last committed.
    fn freed(
        &mut self,
        write: &mut Write<'_>,
        task_id: &TaskId,
        lefts: &[Left],
        done: Option<&Row>,
    ) -> Result<Plan, CompanyError> {
        let last = LastPlanned::of(self.store, task_id.as_str())?;
        let roster = self.staff()?;
        let file = TaskFile::Plan;
        let restore = |text: &str| {
            let plan = Plan::from(text);
            let plan = match done {
                Some(done) => Plan::from(plan.with_state(done, "open").as_str()),
                None => plan,
            };
            let owner = |left: &Left| {
                let words: Vec<&str> = left.row.split_whitespace().collect();
                let (row, was) = Company::taken(task_id, &plan, &words, &left.name)?;
                let owner = match left.back.is_some() || !left.handed_on.is_empty() {
                    true => {
                        Company::given_back(&roster, task_id, &row, &was, &left.name)?
                    }
                    false => was,
                };
                Ok((row.line, owner))
            };
            let owners: Result<HashMap<String, String>, Refusal> =
                lefts.iter().map(owner).collect();
            let owners = owners?;
            match last.refusal(text) {
                Some(refusal) => Err(refusal),
                None => Ok(plan.with_owners(&owners)),
            }
        };
        let (_, after) = write.replace(
            task_id.as_str(),
            file,
            |text| restore(text).map_err(CompanyError::from),
            file.name(),
        )?;
        Ok(Plan::from(after.as_str()))
    }

    /// Writes `left` into the task's log under the whole id of its row, which `plan` holds.
    fn logged(
        &mut self,
        write: &mut Write<'_>,
        task_id: &TaskId,
        plan: &Plan,
        left: Left,
    ) -> Result<(Task, Row), CompanyError> {
        let words: Vec<&str> = left.row.split_whitespace().collect();
        let row = Company::one_row(task_id, plan, &words)?;
        let left = Left {
            row: row.id().to_owned(),
            ..left
        };
        Ok((
            self.append(write, task_id.as_str(), left.into(), None)?,
            row,
        ))
    }
}
