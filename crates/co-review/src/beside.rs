//! The small free rows that fit in one pull request with another one.

use co_core::Routing;
use co_store::Row;
use co_store::roster::Member;
use co_store::store::ReadStore;
use co_store::task::{Task, Tasks as _};

use crate::allowance::InWork;
use crate::company::{Company, CompanyError};
use crate::free::FreeRow;

/// A row whose pull request has room for small ones.
pub(crate) struct Group<'a> {
    /// Its task.
    pub(crate) task: &'a Task,
    /// The row.
    pub(crate) first: &'a Row,
    /// The points that it and the others may have together.
    pub(crate) left: u32,
    /// Which reviews a change asks for.
    pub(crate) routing: &'a Routing,
}

impl Group<'_> {
    /// Those of `free`, rows of its task that its taker can take now, that go with it: of the same one repository, with
    /// no reviewer beyond the usual and no open pull request, as many as the points hold. Those that share a file with
    /// it come first, then the order they have.
    pub(crate) fn beside(&self, mut free: Vec<Row>) -> Vec<Row> {
        let Group {
            task, first, routing, ..
        } = *self;
        let left = first.points.and_then(|_| self.left.checked_sub(InWork::weight(first)));
        let (Some(mut left), [repo]) = (left, &first.repos_in(&task.repos)[..]) else {
            return Vec::new();
        };
        // A files cell may name the repository too, which reads as a path.
        let files_of = |row: &Row| {
            let mut paths = row.paths();
            paths.retain(|path| path != repo);
            paths
        };
        let requested = |row: &Row| {
            let mut open = task.unsettled();
            open.any(|request| task.rows_of(request).iter().any(|one| one == row.id()))
        };
        if requested(first) {
            return Vec::new();
        }
        let usual = routing.review_groups(repo, &[]).len();
        free.retain(|row| {
            let paths = files_of(row);
            row.id() != first.id()
                && row.points.is_some()
                && !paths.is_empty()
                && row.repos_in(&task.repos) == [repo.as_str()]
                && routing.review_groups(repo, &paths).len() == usual
                && !requested(row)
        });
        let files = files_of(first);
        free.sort_by_key(|row| !files_of(row).iter().any(|path| files.contains(path)));
        free.retain(|row| match left.checked_sub(InWork::weight(row)) {
            Some(rest) => {
                left = rest;
                true
            }
            None => false,
        });
        free
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The rows that a take of `first` gives `member` with it now.
    pub fn small_rows_with(&self, member: &Member, first: &FreeRow) -> Result<Vec<Row>, CompanyError> {
        let store = self.store.as_ref();
        let task = store.load(&first.task)?;
        let limits = self.build.limits()?;
        let roster = self.staff()?;
        let now = store.now();
        let board = self.board(&roster, now)?;
        let on_offer = board.on_offer(member, (&first.task, first.row.id()), now);
        let free = board.free(member, &limits, None).into_iter();
        let free = free.filter(|free| free.task == first.task && !on_offer.contains(&free.id()));
        let group = Group {
            task: &task,
            first: &first.row,
            left: board.in_work(member).left(),
            routing: &self.config.routing,
        };
        Ok(group.beside(free.map(|free| free.row).collect()))
    }
}
