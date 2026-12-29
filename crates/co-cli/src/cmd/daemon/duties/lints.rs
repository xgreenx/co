use std::sync::Arc;

use co_core::Refusal;
use co_watch::{
    callersindex::Reviewed,
    guests::READ,
    lints::Lints,
};

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        readies::TurnedBack,
        serves::Serves,
    },
    update::live::CompanyRequests,
};

impl Starting<'_> {
    /// Starts [`Lints`].
    pub(crate) fn lints(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            open_changes,
            room,
            staff,
            merges,
            merge_looks,
            turns,
            crowd,
            ..
        } = self.common;
        self.start(Lints {
            github: daemon.github(),
            linter: daemon.linter.clone(),
            reviewed: Arc::clone(open_changes) as Arc<dyn Reviewed>,
            here: daemon.here(),
            room: Arc::clone(room),
            staff: Arc::clone(staff),
            looks: daemon.head_looks.clone(),
            drafts: Arc::new(TurnedBack {
                co: CompanyRequests::own()?,
                main: daemon.main.clone(),
                acts: daemon.serves == Serves::Company,
                places: Arc::clone(crowd) as _,
            }),
            merges: merges.clone(),
            judged: Arc::new(merge_looks.clone()),
            turns: Arc::clone(turns),
            again: false,
            outside: READ,
        })
    }
}
