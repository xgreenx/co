//! An item a manager adds to the owner's list: a question of its task where only the owner's word ends it.

use co_core::company::OWNER;
use co_core::details::{Belongs, Draft};
use co_core::{Refusal, TaskId};
use co_store::roster::Session;
use co_store::task::{TaskFile, Tasks as _};
use co_store::{Plan, What};

use super::{Given, QuestionError, Questioning, Scene};
use crate::answer::{self, Answer};
use crate::awaited::{Add, AddRoute, Item, Join, JoinRoute, NotListed, Others};
use crate::messages::questions::{How, Open};
use crate::messages::record::{AwaitedJoined, Record};
use crate::question::{About, Answered, AskRoute, Asking, Placed, Whom};

impl Add {
    /// It as a question of its task, which each member and each row of that task it holds up waits for. None for an item
    /// of no task, and for one its link or its button ends.
    fn question(&self) -> Result<Option<Asking>, Refusal> {
        let (Some(Belongs::Task(task)), None, None) = (&self.details.task, &self.link, &self.button) else {
            return Ok(None);
        };
        let held = self.details.holds.iter().flatten();
        let needs = held
            .filter_map(|hold| Whom::held(hold, task))
            .collect::<Result<_, _>>()?;
        Ok(Some(Asking {
            about: About {
                task: task.clone(),
                row: None,
            },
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
    fn answer(&self, by: &answer::Asking, add: Add) -> Result<Item, Refusal> {
        self.sending.managers_alone(by)?;
        let asking = add.question()?.filter(|asking| {
            self.store
                .load(asking.about.task.as_str())
                .is_ok_and(|task| task.open())
        });
        let Some(asking) = asking else {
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

impl Questioning {
    /// Ends `open` with the item `item` of the owner's list, whose answer goes to its asker and who needs it. Refused
    /// while its task or a row waits for it: that would go on before the owner answered.
    pub(super) fn same(&self, by: &answer::Asking, scene: &Scene, open: &Open, item: u32) -> Result<Answered, Refusal> {
        let id = open.question.id;
        if let Some(waits) = self.awaits(open)? {
            return Err(QuestionError::Awaited { id, waits, item }.into());
        }
        let needing = self.needing(open);
        let mut hearing: Vec<String> = needing.iter().flat_map(|whom| scene.members(whom)).collect();
        hearing.push(scene.directory().heir(&open.question.asker).to_owned());
        let what = self.heard_by(item, &hearing)?;
        let words = format!("item {item} of {OWNER}'s list asks it already, and its answer goes to you too: {what}");
        let given = Given {
            said: words.clone(),
            struck: &[],
            listed: None,
            joins: Some(item),
            how: How::Answered {
                words,
                struck: Vec::new(),
            },
        };
        self.settle(by.into(), scene, open, given)
    }

    /// What goes on once `open` ends: its task, where it holds that, or a row of a plan that names it.
    fn awaits(&self, open: &Open) -> Result<Option<String>, Refusal> {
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
    fn heard_by(&self, n: u32, members: &[String]) -> Result<String, Refusal> {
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
