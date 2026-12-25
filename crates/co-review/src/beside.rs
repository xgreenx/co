//! The small free rows that fit in one pull request with a row on offer.

use co_core::{PathRule, Routing};
use co_store::Row;
use co_store::roster::Member;
use co_store::store::ReadStore;
use co_store::task::Tasks as _;

use crate::company::{Company, CompanyError};
use crate::free::FreeRow;

/// The most points that rows of one pull request have together, and the most rows.
const MOST: u8 = 5;

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The rows that `member` can take now beside the offered `first`: small ones of the same task and the same one
    /// repository that ask for no reviewer beyond the usual, with `first` at most [`MOST`] points and as many rows. Those
    /// that share a file with it come first, then the order of `co_store::task::Task::by_row_orbit`.
    pub fn small_rows_with(&self, member: &Member, first: &FreeRow) -> Result<Vec<Row>, CompanyError> {
        let Some(mut left) = first.row.points.and_then(|points| MOST.checked_sub(points.into())) else {
            return Ok(Vec::new());
        };
        let store = self.store.as_ref();
        let task = store.load(&first.task)?;
        let [repo] = &first.row.repos_in(&task.repos)[..] else {
            return Ok(Vec::new());
        };
        let limits = self.build.limits()?;
        let roster = self.staff()?;
        let mut free: Vec<Row> = self
            .board(&roster, store.now())?
            .free(member, &limits, None)
            .into_iter()
            .filter(|free| free.task == first.task && free.row.id() != first.row.id())
            .map(|free| free.row)
            .filter(|row| {
                let paths = row.paths();
                let known = !paths.is_empty() && row.repos_in(&task.repos) == [repo.as_str()];
                known && !self.config.routing.asks_more(repo, &paths)
            })
            .collect();
        let files = first.row.paths();
        free.sort_by_key(|row| !row.paths().iter().any(|path| files.contains(path)));
        let mut beside = Vec::new();
        for row in free {
            let rest = row.points.and_then(|points| left.checked_sub(points.into()));
            if let Some(rest) = rest.filter(|_| beside.len() + 1 < usize::from(MOST)) {
                left = rest;
                beside.push(row);
            }
        }
        Ok(beside)
    }
}

/// The reviews that a row's files ask for.
trait FurtherReview {
    /// Whether a change of `files` in `repo` asks for a reviewer that not every pull request needs. A folder or a glob
    /// among them counts as each file under it.
    fn asks_more(&self, repo: &str, files: &[String]) -> bool;
}

impl FurtherReview for Routing {
    fn asks_more(&self, repo: &str, files: &[String]) -> bool {
        let covers = |rule: &PathRule, file: &String| match file.split_once('*') {
            None if !file.ends_with('/') => rule.matches(repo, file),
            under => {
                let folder = under.map_or(file.as_str(), |(folder, _)| folder);
                let mut starts = rule.globs.globs.iter().filter_map(|glob| glob.split('*').next());
                (rule.repo == "*" || rule.repo == repo)
                    && starts.any(|start| start.starts_with(folder) || folder.starts_with(start))
            }
        };
        let hit = self
            .paths
            .iter()
            .filter(|rule| files.iter().any(|file| covers(rule, file)));
        let mut groups = hit.filter_map(|rule| self.importance.get(&rule.importance)).flatten();
        groups.any(|group| !self.always.contains(group))
    }
}
