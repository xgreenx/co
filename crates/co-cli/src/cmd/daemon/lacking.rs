//! What a build of an index goes without on this machine, told beside why it gave none.

use co_watch::callersindex::Unmade;

/// Of one build.
#[derive(Debug, Default)]
pub(crate) struct Lacking {
    /// Each, with the reason.
    missing: Vec<String>,
    /// Whether another try may have one of them.
    may_come: bool,
}

impl Lacking {
    /// Adds folders of this machine that the build does not get. Once they are there, another try may succeed.
    pub(crate) fn lacks(&mut self, why: String) {
        self.missing.push(why);
        self.may_come = true;
    }

    /// Adds what a build never gets, however often it is tried.
    pub(crate) fn withheld(&mut self, why: &str) {
        self.missing.push(why.to_owned());
    }

    /// Why a build gave no index, with what it lacked where the commit gave none: a cause that may pass is told alone, since it
    /// names what stood in the way, such as a compiler that is not installed.
    pub(crate) fn told(&self, why: Unmade) -> Unmade {
        let lacked = |why: String| match self.missing.is_empty() {
            true => why,
            false => format!("{why}.\nIt was built without {}", self.missing.join("; ")),
        };
        match why {
            Unmade::ByCommit(why) if self.may_come => Unmade::ForNow(lacked(why)),
            Unmade::ByCommit(why) => Unmade::ByCommit(lacked(why)),
            why @ (Unmade::ForNow(_) | Unmade::Lost(_) | Unmade::Stopped) => why,
        }
    }
}
