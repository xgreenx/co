//! The files that `co code` reads: those of a folder as they stand, or those of a commit.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_callers::MOST_TEXT;
use co_core::{
    IfThere as _,
    Refusal,
    Sha,
};
use co_run::LentRepo;

/// Whose files are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tree {
    /// The clone's folder.
    Folder,
    /// A commit of it.
    Commit(Sha),
}

/// A line that holds a text.
pub(crate) struct Hit {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) text: String,
}

impl Hit {
    /// One of the lines that `git grep -z -n` prints, below the commit `at`.
    fn read<'t>(told: &'t str, at: Option<&Sha>) -> Option<(Hit, &'t str)> {
        let (file, rest) = told.split_once('\0')?;
        let (line, rest) = rest.split_once([':', '\0'])?;
        let (text, rest) = rest.split_once('\n').unwrap_or((rest, ""));
        let file = match at {
            Some(at) => file.strip_prefix(at.as_str())?.strip_prefix(':')?,
            None => file,
        };
        let hit = Hit {
            file: file.to_owned(),
            line: line.parse().ok()?,
            text: text.to_owned(),
        };
        Some((hit, rest))
    }
}

/// The files of a tree, each read once.
pub(crate) struct Source<'t> {
    tree: &'t Tree,
    /// The top folder of the clone.
    top: &'t Path,
    lent: LentRepo<'t>,
    /// How the names of files with code end. In a folder a file that git does not track is read only where it is one: any
    /// other may hold a secret that stands there by itself.
    languages: BTreeSet<&'t str>,
    read: BTreeMap<String, Option<String>>,
}

impl<'t> Source<'t> {
    /// Those of `tree` in the clone at `top`, by way of `lent`, which borrows from it.
    pub(crate) fn of(
        (tree, top): (&'t Tree, &'t Path),
        lent: LentRepo<'t>,
        languages: BTreeSet<&'t str>,
    ) -> Source<'t> {
        Source {
            tree,
            top,
            lent: lent
                .over(top)
                .at_most("the lines that hold these words", MOST_TEXT),
            languages,
            read: BTreeMap::new(),
        }
    }

    /// The text of each of `files` that is there.
    pub(crate) fn texts(
        &mut self,
        files: BTreeSet<&str>,
    ) -> Result<BTreeMap<String, String>, Refusal> {
        let new = files.iter().copied();
        let new: Vec<&str> = new.filter(|file| !self.read.contains_key(*file)).collect();
        let texts = match self.tree {
            _ if new.is_empty() => Vec::new(),
            Tree::Folder => self.in_folder(&new)?,
            Tree::Commit(at) => {
                let asked: Vec<(&Sha, &str)> =
                    new.iter().map(|file| (at, *file)).collect();
                self.lent.texts(&asked).map_err(Refusal::of)?
            }
        };
        let new: Vec<String> = new.into_iter().map(str::to_owned).collect();
        self.read.extend(new.into_iter().zip(texts));
        let there = files.into_iter().filter_map(|file| {
            Some((file.to_owned(), self.read.get(file)?.as_ref()?.clone()))
        });
        Ok(there.collect())
    }

    /// The text of `file`; none where it is not there.
    pub(crate) fn text(&mut self, file: &str) -> Result<Option<String>, Refusal> {
        Ok(self.texts(BTreeSet::from([file]))?.remove(file))
    }

    /// A link that leads out of the folder is no file of it, and neither is one to a file that may not be read by its own name.
    fn in_folder(&self, files: &[&str]) -> Result<Vec<Option<String>>, Refusal> {
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error| Refusal::new(format!("{path}: {error}"))
        };
        let top = self.top.canonicalize().map_err(failed(self.top))?;
        let text = |file: &&str| {
            let path = top.join(file);
            let real = path.canonicalize().if_there().map_err(failed(&path))?;
            let real = real.filter(|real| real.starts_with(&top) && real.is_file());
            if let Some(real) = real.as_ref().filter(|real| **real != path) {
                let own = real.strip_prefix(&top).ok().and_then(Path::to_str);
                if !own.map_or(Ok(false), |own| self.may_read(own))? {
                    return Ok(None);
                }
            }
            let text = real.map(|real| fs::read(&real).map_err(failed(&real)));
            let text = text.transpose()?;
            Ok(text.map(|text| String::from_utf8_lossy(&text).into_owned()))
        };
        files.iter().map(text).collect()
    }

    /// The file that `path` names, as somebody types it in the folder `from`, else at the top; none where there is none.
    pub(crate) fn file(
        &mut self,
        path: &str,
        from: &Path,
    ) -> Result<Option<String>, Refusal> {
        let below = from.strip_prefix(self.top).unwrap_or(Path::new(""));
        for start in [below, Path::new("")] {
            let Some(file) = Source::plain(&start.join(path)) else {
                continue;
            };
            if self.may_read(&file)? && self.text(&file)?.is_some() {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    fn may_read(&self, file: &str) -> Result<bool, Refusal> {
        let end = Path::new(file).extension().and_then(|end| end.to_str());
        if *self.tree != Tree::Folder
            || end.is_some_and(|end| self.languages.contains(end))
        {
            return Ok(true);
        }
        let literal = format!(":(literal){file}");
        let listed = self.lent.git(&["ls-files", "--cached", "--", &literal]);
        let listed = listed
            .map_err(Refusal::of)?
            .checked()
            .map_err(Refusal::of)?;
        Ok(!listed.stdout.is_empty())
    }

    /// The lines that hold one of `words` as it is written, by file and line.
    pub(crate) fn search(&self, words: &[&str]) -> Result<Vec<Hit>, Refusal> {
        let ends = self.languages.iter();
        let code: Vec<String> = ends.map(|end| format!("*.{end}")).collect();
        let others: Vec<String> =
            code.iter().map(|end| format!(":(exclude){end}")).collect();
        let mut hits = match self.tree {
            Tree::Commit(at) => self.grep(words, &[at.as_str()], &[], Some(at))?,
            Tree::Folder => self.grep(words, &[], &others, None)?,
        };
        if *self.tree == Tree::Folder && !code.is_empty() {
            hits.extend(self.grep(words, &["--untracked"], &code, None)?);
        }
        hits.sort_by(|one, other| (&one.file, one.line).cmp(&(&other.file, other.line)));
        Ok(hits)
    }

    fn grep(
        &self,
        words: &[&str],
        of: &[&str],
        paths: &[String],
        at: Option<&Sha>,
    ) -> Result<Vec<Hit>, Refusal> {
        let mut asked = vec!["grep", "-z", "-n", "-I", "-F", "--no-color"];
        asked.extend(words.iter().flat_map(|word| ["-e", word]));
        asked.extend(of);
        asked.push("--");
        asked.extend(paths.iter().map(String::as_str));
        let done = self.lent.git(&asked).map_err(Refusal::of)?;
        // It exits 1 where no line holds any of them.
        if done.code == Some(1) && done.stderr.is_empty() {
            return Ok(Vec::new());
        }
        let done = done.checked().map_err(Refusal::of)?;
        let told = String::from_utf8_lossy(&done.stdout);
        let mut rest = &*told;
        let mut hits = Vec::new();
        while let Some((hit, behind)) = Hit::read(rest, at) {
            hits.push(hit);
            rest = behind;
        }
        Ok(hits)
    }

    /// `path` without `.` and `..`; none where it leads out of the folder that it begins in, or is that.
    fn plain(path: &Path) -> Option<String> {
        let mut plain = PathBuf::new();
        for part in path.components() {
            match part {
                Component::Normal(part) => plain.push(part),
                Component::CurDir => {}
                Component::ParentDir if plain.pop() => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return None;
                }
            }
        }
        let plain = plain.to_str()?;
        (!plain.is_empty()).then(|| plain.to_owned())
    }
}
