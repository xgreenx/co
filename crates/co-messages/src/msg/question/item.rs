//! An item a manager adds to the owner's list: a question of its task where only the owner's word ends it.

use co_core::details::{Belongs, Draft, Hold};
use co_core::{Refusal, TaskId};
use co_store::roster::Session;
use co_store::task::{TaskFile, Tasks as _};
use co_store::{Plan, What};

use super::{QuestionError, Questioning};
use crate::answer::{self, Answer};
use crate::awaited::{Add, AddRoute, Edit, EditRoute, Item, Join, JoinRoute, NotListed, Others};
use crate::messages::questions::Open;
use crate::messages::record::{AwaitedJoined, Record};
use crate::question::{About, AskRoute, Asking, Placed, Whom};

impl About {
    /// Its row among `holds`, what an item holds up, first where it was not there.
    fn held_in(&self, holds: &mut Vec<Hold>) {
        if let Some(row) = &self.row {
            let own = Hold::Row {
                task: self.task.clone(),
                row: row.to_string(),
            };
            if !holds.contains(&own) {
                holds.insert(0, own);
            }
        }
    }
}

impl Add {
    /// The task it belongs to, and its row; none for an item of no task.
    fn about(&self) -> Option<About> {
        let Some(Belongs::Task(task)) = &self.details.task else {
            return None;
        };
        Some(About {
            task: task.clone(),
            row: self.row.clone(),
        })
    }

    /// It with the row it belongs to among what it holds up.
    fn holding(mut self, about: &About) -> Add {
        if about.row.is_some() {
            about.held_in(self.details.holds.get_or_insert_default());
        }
        self
    }

    /// It as a question of `about`, which each member and each other row of that task it holds up waits for. None for
    /// one its link or its button ends.
    fn question(&self, about: &About) -> Result<Option<Asking>, Refusal> {
        if self.link.is_some() || self.button.is_some() {
            return Ok(None);
        }
        let held = self.details.holds.iter().flatten();
        let mut needs = held
            .filter_map(|hold| Whom::held(hold, &about.task))
            .collect::<Result<Vec<_>, _>>()?;
        needs.retain(|whom| !matches!(whom, Whom::Row(row) if about.row.as_ref() == Some(row)));
        Ok(Some(Asking {
            about: about.clone(),
            what: self.what.clone(),
            why: self.details.why.clone().unwrap_or_default(),
            choices: self.details.choices.clone().unwrap_or_default(),
            recommend: Some(self.recommend.clone()),
            because: self.details.because.clone(),
            topic: None,
            kept_by: None,
            needs,
            told: Vec::new(),
            owner: Some(Box::new(Draft {
                choices: None,
                ..self.details.clone()
            })),
            unlike: self.unlike.clone(),
            blocks: false,
        }))
    }
}

impl Answer<AddRoute> for Questioning {
    /// Puts the item on the list for a manager: as a question of its task while that is open, else as an item alone.
    /// Refused for the whole of an open task that has open rows.
    fn answer(&self, by: &answer::Asking, add: Add) -> Result<Item, Refusal> {
        self.sending.managers_alone(by)?;
        let open = |about: &About| self.store.load(about.task.as_str()).is_ok_and(|task| task.open());
        let Some(about) = add.about().filter(open) else {
            return Answer::<AddRoute>::answer(&self.sending, by, add);
        };
        self.scene(&about.task)?.one_subtask(&about)?;
        let add = add.holding(&about);
        let Some(asking) = add.question(&about)? else {
            return Answer::<AddRoute>::answer(&self.sending, by, add);
        };
        // Names every detail it lacks at once.
        add.details.over(None, &add.recommend)?;
        let Placed { id, item, .. } = Answer::<AskRoute>::answer(self, by, asking)?;
        let listed = self
            .sending
            .room
            .read(|mailroom| Some(mailroom.item(mailroom.awaited_item(item?)?)));
        listed.ok_or_else(|| Refusal::new(format!("{id} is asked, and the owner's list does not show it yet")))
    }
}

impl Answer<EditRoute> for Questioning {
    /// Writes the item anew for a manager. One that goes to another task belongs to a row there, as a new one does.
    fn answer(&self, by: &answer::Asking, mut edit: Edit) -> Result<Item, Refusal> {
        self.sending.managers_alone(by)?;
        let item = self
            .sending
            .room
            .read(|mailroom| mailroom.awaited_item(edit.n).cloned());
        let stood = item.ok_or(NotListed(edit.n))?.details;
        let stays = edit.row.is_none()
            && edit.details.task == stood.as_ref().and_then(|stood| stood.task.clone()).map(Belongs::Task);
        if let Some(Belongs::Task(task)) = edit.details.task.clone().filter(|_| !stays) {
            let about = About {
                task,
                row: edit.row.clone(),
            };
            if self.store.load(about.task.as_str()).is_ok_and(|task| task.open()) {
                self.scene(&about.task)?.one_subtask(&about)?;
                if about.row.is_some() {
                    let held = || stood.map(|stood| stood.holds).unwrap_or_default();
                    about.held_in(edit.details.holds.get_or_insert_with(held));
                }
            }
        }
        Answer::<EditRoute>::answer(&self.sending, by, edit)
    }
}

impl Questioning {
    /// What goes on once `open` ends: its task, where it holds that, or a row of a plan that names it.
    pub(crate) fn awaits(&self, open: &Open) -> Result<Option<String>, Refusal> {
        let question = &open.question;
        if question.blocks {
            return Ok(Some(question.about.task.to_string()));
        }
        for task in self.store.index()?.tasks().filter(|task| task.open()) {
            let plan = Plan::from(self.store.text(&task.id, TaskFile::Plan)?.as_str());
            let names = |what: &What| matches!(what, What::Question { id, .. } if *id == question.id);
            let row = plan
                .open_rows()
                .into_iter()
                .find(|row| row.needs.iter().any(|need| names(&need.what)));
            if let Some(row) = row {
                return Ok(Some(format!("row {} of {}", row.id(), task.id)));
            }
        }
        Ok(None)
    }

    /// The line of the item `n`, whose answer each of `members` may hear: that of a task whose texts stay with its
    /// members goes to those alone.
    pub(crate) fn heard_by(&self, n: u32, members: &[String]) -> Result<String, Refusal> {
        let (what, task) = self.sending.room.read(|mailroom| {
            let item = mailroom.awaited_item(n).ok_or(NotListed(n))?;
            let task: Option<TaskId> = item.details.as_ref().and_then(|details| details.task.clone());
            Ok::<_, NotListed>((item.what.clone(), task))
        })?;
        let closed = self.build.closed_tasks()?;
        if let Some(task) = task.filter(|task| closed.named(task.as_str()).is_some()) {
            let directory = self.sending.staff.reach()?.directory;
            let kept = self.store.load(task.as_str())?;
            let hears = |member: &&String| {
                let session = Session {
                    id: (*member).clone(),
                    claude: None,
                };
                directory.shows(&kept, &session, &closed)
            };
            if let Some(member) = members.iter().find(|member| !hears(member)) {
                let member = directory.label(member).to_owned();
                return Err(QuestionError::Kept { item: n, task, member }.into());
            }
        }
        Ok(what)
    }
}

impl Answer<JoinRoute> for Questioning {
    /// Has the caller, and whom they name, hear the answer to an item on the list: any member may, but for an item of a task
    /// whose texts stay with its members.
    fn answer(&self, by: &answer::Asking, join: Join) -> Result<Item, Refusal> {
        let Join { n, others } = join;
        let mut members = vec![by.member.to_string()];
        if let Some(Others { task, whom }) = others {
            let scene = self.scene(&task)?;
            for whom in whom {
                match scene.members(&whom) {
                    named if named.is_empty() => return Err(QuestionError::Reaches(whom).into()),
                    named => members.extend(named),
                }
            }
        }
        self.heard_by(n, &members)?;
        let at = self.now();
        self.append(|mailroom| {
            let item = mailroom.awaited_item(n).ok_or(NotListed(n))?;
            Ok((
                vec![Record::AwaitedJoined(AwaitedJoined { n, at, members })],
                mailroom.item(item),
            ))
        })
    }
}
