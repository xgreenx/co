//! The judge of what the owner's page shows, over the sample's list.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    Config,
    Refusal,
};
use co_shown::{
    PageList,
    PageScreen,
    Screens,
};

/// The judge over the sample's `page.toml` and an empty store, until the list no longer reads.
pub(crate) struct Judge(Mutex<Option<Arc<PageScreen>>>);

impl Judge {
    pub(crate) fn sample() -> Judge {
        let build = Build::compiled();
        let approvals = Config::load(&build).expect("the sample loads").approvals;
        let list = PageList::of(&build).expect("the list reads");
        let screen = list.screen(&BTreeMap::new(), approvals).expect("a judge");
        Judge(Mutex::new(Some(Arc::new(screen))))
    }

    /// The list does not read from here on.
    pub(crate) fn loses_the_list(&self) {
        *self.0.lock().expect("an unpoisoned judge") = None;
    }
}

impl Screens for Judge {
    fn screen(&self) -> Result<Arc<PageScreen>, Refusal> {
        let screen = self.0.lock().expect("an unpoisoned judge").clone();
        screen.ok_or_else(|| Refusal::new("no list"))
    }
}
