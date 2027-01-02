//! Who needs a member's folder besides its owner.

use std::{
    cell::LazyCell,
    collections::BTreeSet,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use super::{
    Checkout,
    Finished,
    Holds,
    Judged,
};
use crate::{
    lent::{
        Lent,
        Note,
    },
    look::Disk,
};

/// What the clones borrow from each other, read once it is asked for: that takes minutes.
pub(crate) type Borrowed<'f> =
    LazyCell<Result<Lent, String>, Box<dyn FnOnce() -> Result<Lent, String> + 'f>>;

impl Checkout {
    /// Which work tree stands on its git folder; none where none does. On a work tree none does.
    pub(crate) fn serves(&self) -> io::Result<Option<Holds>> {
        if self.is_linked() {
            return Ok(None);
        }
        for note in Note::all(&self.common)? {
            if let Some(tree) = note.tree()? {
                return Ok(Some(Holds::by(Note::stands(&tree), &tree)));
            }
        }
        Ok(None)
    }
}

impl Finished<'_> {
    /// What the repositories borrow that stand beside the members' folders or in them, read once it is asked for: a folder
    /// beside them, which the settings do not name, may borrow too. The home is never read whole: the system closes folders
    /// in it.
    pub(crate) fn lent(&self) -> Borrowed<'_> {
        LazyCell::new(Box::new(|| {
            let home = self.disk.home;
            let mut tops = BTreeSet::new();
            for clones in &self.disk.rules.clones {
                let around = clones.parent().map(|around| home.join(around));
                let around = around.filter(|around| around != home);
                // The walk enters no link, so a folder that is one is a start of its own. A path with a slash at its end
                // tells of no link: the system follows it.
                let clones: PathBuf = home.join(clones).components().collect();
                if around.is_none() || clones.is_symlink() {
                    tops.insert(clones);
                }
                tops.extend(around);
            }
            Lent::below(tops.into_iter())
                .map_err(|why| format!("we can't tell which clones borrow: {why}"))
        }))
    }

    /// Why somebody outside the folder `top`, a path without links, needs what is in it, by what is `borrowed`; none where nobody
    /// does.
    pub(crate) fn lends(
        top: &Path,
        borrowed: &Borrowed<'_>,
    ) -> io::Result<Option<Holds>> {
        let lent = borrowed.as_ref();
        lent.map_err(|why| io::Error::other(why.clone()))?
            .needs(top)
    }

    /// Whether `row` names the folder `name` of `owner`, by whatever path leads to it.
    pub(crate) fn is_named(row: &str, (owner, name): (&str, &str)) -> bool {
        let folder = format!("{owner}/{name}");
        let goes_on = |next: char| next.is_alphanumeric() || matches!(next, '-' | '_');
        row.match_indices(&folder).any(|(at, _)| {
            let before = row[..at].chars().next_back();
            let after = row[at + folder.len()..].chars().next();
            !before.is_some_and(|before| goes_on(before) || before == '.')
                && !after.is_some_and(goes_on)
        })
    }

    /// That the folder at `path` goes for the reason `why`, unless a program uses it.
    pub(crate) fn unless_used(&self, path: &Path, why: String) -> io::Result<Judged> {
        let used = Disk::used(&fs::canonicalize(path)?, &(self.users)());
        Ok(used.map_or(Judged::Ends(why), Judged::Stays))
    }
}
