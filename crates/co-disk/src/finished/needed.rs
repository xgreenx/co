//! Who needs a member's folder besides its owner.

use std::{
    cell::LazyCell,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::IfThere as _;

use super::{
    Checkout,
    Finished,
    Judged,
};
use crate::{
    lent::Lent,
    look::Disk,
};

/// What the clones borrow from each other, read once it is asked for: that takes minutes.
pub(super) type Borrowed<'f> =
    LazyCell<Result<Lent, String>, Box<dyn FnOnce() -> Result<Lent, String> + 'f>>;

impl Checkout {
    /// Why a clone that borrows from it by `lent` needs its git folder; none where none does. Of a work tree none does.
    pub(super) fn lends(&self, lent: &Borrowed<'_>) -> io::Result<Option<String>> {
        if self.is_linked() {
            return Ok(None);
        }
        let lent = lent.as_ref().map_err(|why| io::Error::other(why.clone()))?;
        let is_lent = lent.to_others(&self.common.join("objects"), &self.top);
        Ok(is_lent.then(|| "another clone borrows its objects".to_owned()))
    }

    /// Which work tree stands on its git folder; none where none does. On a work tree none does.
    pub(super) fn serves(&self) -> io::Result<Option<String>> {
        if self.is_linked() {
            return Ok(None);
        }
        let Some(trees) = fs::read_dir(self.common.join("worktrees")).if_there()? else {
            return Ok(None);
        };
        for tree in trees {
            let at = fs::read_to_string(tree?.path().join("gitdir")).if_there()?;
            let at = at.map(|at| PathBuf::from(at.trim_end()));
            if let Some(at) = at.filter(|at| at.exists()) {
                let at = at.parent().unwrap_or(&at).display().to_string();
                return Ok(Some(format!("the work tree {at} stands on it")));
            }
        }
        Ok(None)
    }
}

impl Finished<'_> {
    /// What the clones below the members' folders borrow, read once it is asked for.
    pub(super) fn lent(&self) -> Borrowed<'_> {
        LazyCell::new(Box::new(|| {
            let clones = self.disk.rules.clones.iter();
            Lent::below(clones.map(|beside| self.disk.home.join(beside)))
                .map_err(|why| format!("we can't tell which clones borrow: {why}"))
        }))
    }

    /// That the folder at `path` goes for the reason `why`, unless a program uses it.
    pub(super) fn unless_used(&self, path: &Path, why: String) -> io::Result<Judged> {
        let used = Disk::used(&fs::canonicalize(path)?, &(self.users)());
        Ok(used.map_or(Judged::Ends(why), Judged::Stays))
    }
}
