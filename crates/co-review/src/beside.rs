//! The small free rows that fit in one pull request with another one.

use std::collections::BTreeMap;

use co_core::{
    Repo,
    Routing,
    StaffLimits,
};
use co_store::{
    Row,
    roster::Member,
    store::ReadStore,
    task::{
        Of,
        Task,
        Tasks as _,
    },
};

use crate::{
    allowance::{
        ABOUT,
        InWork,
    },
    at_rest::Moves,
    company::CompanyError,
    free::FreeRow,
    last_row::Board,
    untaken::OfferedRow,
};

/// How near the files of two rows are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Near {
    /// They share a file.
    File,
    /// They share a folder of a folder, as `crates/co-core` is.
    Folder,
    /// Neither.
    Apart,
}

/// The files of a row, without the repositories its cell names, which read as paths too.
pub(crate) struct Area(Vec<String>);

impl Area {
    /// That of `row`, of a task in `repos`.
    pub(crate) fn of(row: &Row, repos: &[Repo]) -> Area {
        let mut paths = row.paths();
        paths.retain(|path| !path.parse().is_ok_and(|repo| repos.contains(&repo)));
        Area(paths)
    }

    /// The folders of folders it has files in.
    fn folders(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().filter_map(|path| {
            let mut parts = path.split('/');
            let folder = (parts.next()?, parts.next()?);
            parts.next().map(|_| folder)
        })
    }

    /// How near `other` is.
    pub(crate) fn near(&self, other: &Area) -> Near {
        if self.0.iter().any(|path| other.0.contains(path)) {
            return Near::File;
        }
        match self
            .folders()
            .any(|folder| other.folders().any(|one| one == folder))
        {
            true => Near::Folder,
            false => Near::Apart,
        }
    }
}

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
    /// no reviewer beyond the usual and no open pull request, as many as the points hold. The nearest come first, then the
    /// order they have; where these leave points over, the set that leaves the fewest.
    pub(crate) fn beside(&self, mut free: Vec<Row>) -> Vec<Row> {
        let Group {
            task,
            first,
            routing,
            ..
        } = *self;
        let left = first
            .points
            .and_then(|_| self.left.checked_sub(InWork::weight(first)));
        let (Some(left), [repo]) = (left, &first.repos_in(&task.repos)[..]) else {
            return Vec::new();
        };
        let requested =
            |row: &Row| task.open_requests_of(row.id(), Of::Work).next().is_some();
        if requested(first) {
            return Vec::new();
        }
        let usual = routing.review_groups(repo.as_str(), &[]);
        let asks_no_more = |paths: &[String]| {
            let groups = routing.review_groups(repo.as_str(), paths);
            groups.iter().all(|group| usual.contains(group))
        };
        free.retain(|row| {
            let Area(paths) = Area::of(row, &task.repos);
            row.id() != first.id()
                && row.points.is_some()
                && !paths.is_empty()
                && row.repos_in(&task.repos) == [repo.clone()]
                && asks_no_more(&paths)
                && !requested(row)
        });
        let area = Area::of(first, &task.repos);
        free.sort_by_cached_key(|row| area.near(&Area::of(row, &task.repos)));
        Group::filling(free, left)
    }

    /// Those of `rows` that come to `left` points together: each in turn that still fits, or where that leaves more than
    /// a point over, the first set found that leaves the fewest.
    fn filling(rows: Vec<Row>, left: u32) -> Vec<Row> {
        let mut sum = 0;
        let mut in_turn = Vec::new();
        // The first set found of each sum.
        let mut sets: BTreeMap<u32, Vec<usize>> = BTreeMap::from([(0, Vec::new())]);
        for (at, row) in rows.iter().enumerate() {
            let points = InWork::weight(row);
            if sum + points <= left {
                sum += points;
                in_turn.push(at);
            }
            for (sum, set) in sets.clone() {
                if points > 0 && sum + points <= left {
                    sets.entry(sum + points)
                        .or_insert_with(|| [set, vec![at]].concat());
                }
            }
        }
        let fullest = sets
            .pop_last()
            .filter(|(most, _)| sum + ABOUT < left && *most > sum);
        let chosen = fullest.map_or(in_turn, |(_, set)| set);
        let rows = rows.into_iter().enumerate();
        rows.filter(|(at, _)| chosen.contains(at))
            .map(|(_, row)| row)
            .collect()
    }
}

/// The small rows that a take gives with a free one, for any member and any row by one read of the plans.
pub struct SmallRows<'c> {
    pub(crate) store: &'c ReadStore,
    pub(crate) routing: &'c Routing,
    pub(crate) limits: StaffLimits,
    pub(crate) board: Board<'c>,
}

impl SmallRows<'_> {
    /// The rows that a take of `first` gives `member` with it now. `told` are offers of this moment that the store does
    /// not hold yet.
    pub fn with(
        &self,
        member: &Member,
        first: &FreeRow,
        told: &[OfferedRow],
    ) -> Result<Vec<Row>, CompanyError> {
        let Some((task, _)) = self.board.planned(&first.task) else {
            return Ok(Vec::new());
        };
        let on_offer = self.board.on_offer(
            member,
            (&first.task, first.row.id()),
            self.store.now(),
            told,
        );
        let free = self
            .board
            .free(member, &self.limits, None, &Moves::default())
            .into_iter();
        // A command names a row by its id, which no other open row may share.
        let plan = self.store.plan(&first.task)?;
        let alone = |free: &FreeRow| plan.named(&[free.row.id()]).len() == 1;
        let free = free.filter(|free| {
            free.task == first.task && !on_offer.contains(&free.id()) && alone(free)
        });
        let group = Group {
            task,
            first: &first.row,
            left: self.board.now(member).in_work().left(),
            routing: self.routing,
        };
        Ok(group.beside(free.map(|free| free.row).collect()))
    }
}
