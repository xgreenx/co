//! The page that the company's settings name, a commit of a repository of its own: fetched once GitHub says that it is
//! checked, read by the program that will serve it, and laid beside that program as a link to its folder.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner as _, Done, IfThere as _, Refusal, Replace as _, Repo, Sha, System};
use co_web::{Served, WebPage};
use serde::Deserialize;
use toml::de::Error as TomlError;

use super::beside::{Folder, Listed};
use super::pin::Source;
use super::{CURRENT, Job, Sources, Step, Stop, Tree, Update};

/// The settings that name the page.
pub(crate) const WEB: &str = "build/web.toml";
/// The page's folder in its repository.
const PAGE: &str = "page/";
/// The file of `bin` that holds the commit whose page did not answer: no update lays that page again.
const PUT_BACK: &str = ".co-page-put-back";
/// How long the page's server has to answer with its commit once it started again.
const ANSWERS: Duration = Duration::from_secs(60);
/// The repository that a page is fetched into, in the folder of builds.
const FETCHED: &str = "page.git";
/// The command by which a program reads the page in a folder.
const CHECK: [&str; 2] = ["settings", "web"];
/// How long the fetch may take.
const FETCH: Duration = Duration::from_secs(10 * 60);

/// [`WEB`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Web {
    repository: Repo,
    commit: Sha,
}

impl Source {
    /// The page that `web`, the text of [`WEB`], names.
    pub(crate) fn named(web: &str) -> Result<Source, TomlError> {
        let Web { repository, commit } = toml::from_str(web)?;
        Ok(Source {
            repo: repository,
            rev: commit,
        })
    }
}

/// Where an update asks the page's server which commit it serves.
pub trait Page {
    /// What the server that starts again says, for `within` at most: `PageSocket::serves`.
    fn serves(&self, commit: &Sha, within: Duration) -> Result<Served, Refusal>;
}

/// A page that an update laid beside its program, whose server has yet to answer with it.
pub(crate) struct Laid {
    commit: Sha,
    /// The link to it.
    link: PathBuf,
    /// The folder of the page before; none where none stood.
    before: Option<PathBuf>,
}

impl Update<'_> {
    /// The page that the settings of `commit` name; none without [`WEB`].
    pub(crate) fn page(&self, commit: &Sha) -> Result<Option<Source>, Stop> {
        if self.printed(&["ls-tree", commit.as_str(), "--", WEB])?.is_empty() {
            return Ok(None);
        }
        let named = self.printed(&["show", &format!("{commit}:{WEB}")])?;
        let page = Source::named(&String::from_utf8_lossy(&named)).map_err(|e| {
            Stop::new(
                None,
                Step::Page,
                format!("{WEB} does not read: {e}; {CURRENT} still serves"),
            )
        })?;
        Ok(Some(page))
    }

    /// Lays the page of `sources` beside its `binary` once `binary` read it, or takes away the one that no settings
    /// name any more; the page's server restarts for either. A program that has no command for a page gets none. A page
    /// that was put back stays away until the settings name another: the one before stands beside `binary` instead.
    /// Answers the page it laid anew.
    pub(crate) fn lay(&self, sources: &Sources, binary: &Path) -> Result<Option<Laid>, Stop> {
        let tree = &sources.tree;
        let link = WebPage::beside(binary);
        let unwritten = |e: io::Error| Stop::new(Some(tree), Step::Other, format!("{}: {e}", link.display()));
        let unfit = |why: String| Stop::new(Some(tree), Step::Page, format!("{why}; {CURRENT} still serves"));
        let bin = self.checkout.join("bin");
        let stands = fs::read_link(&link).if_there().map_err(unwritten)?;
        let page = match &sources.page {
            Some(page) if self.lists(binary, &CHECK).map_err(|e| unfit(e.to_string()))? => page,
            _ => {
                if stands.is_some() {
                    Update::mark(&bin, tree, &[Job::Page])?;
                    fs::remove_file(&link).map_err(unwritten)?;
                }
                return Ok(None);
            }
        };
        let before = match &stands {
            Some(_) => stands.clone(),
            None => {
                let current = fs::canonicalize(bin.join(CURRENT)).if_there().map_err(unwritten)?;
                let laid = current.map(|current| fs::read_link(WebPage::beside(&current)).if_there());
                laid.transpose().map_err(unwritten)?.flatten()
            }
        };
        let put_back = fs::read_to_string(bin.join(PUT_BACK)).if_there().map_err(unwritten)?;
        let away = put_back.as_deref() == Some(page.rev.as_str());
        let name = match &before {
            Some(before) if away => before.clone(),
            None if away => return Ok(None),
            _ => WebPage::folder(&page.rev).into(),
        };
        if stands.as_ref() == Some(&name) {
            return Ok(None);
        }
        let folder = bin.join(&name);
        let read = |folder: &Path| {
            let argv = CHECK.map(str::to_owned).into_iter();
            self.asked(binary, argv.chain([folder.display().to_string()]).collect())
                .map(drop)
                .map_err(|e| unfit(format!("{} {e} with the page {page}", tree.binary())))
        };
        // A folder of this name is whole: another program's update proved, fetched and renamed it.
        if away || fs::symlink_metadata(&folder).if_there().map_err(unwritten)?.is_some() {
            read(&folder)?;
        } else {
            page.prove(self.github).map_err(|e| unfit(e.to_string()))?;
            let staged = bin.join(format!(".{}", name.display()));
            self.fetch_page(page, tree)?.stage(&staged).map_err(unwritten)?;
            if let Err(stop) = read(&staged) {
                fs::remove_dir_all(&staged).map_err(unwritten)?;
                return Err(stop);
            }
            fs::rename(&staged, &folder).map_err(unwritten)?;
        }
        self.turn(tree, &link, &name)?;
        Ok((!away).then(|| Laid {
            commit: page.rev.clone(),
            link,
            before,
        }))
    }

    /// Turns `link` to the page's folder `name` in one step, and marks the page's server for a restart.
    fn turn(&self, tree: &Tree, link: &Path, name: &Path) -> Result<(), Stop> {
        let unwritten = |e: io::Error| Stop::new(Some(tree), Step::Other, format!("{}: {e}", link.display()));
        let bin = self.checkout.join("bin");
        let turned = WebPage::beside(&bin.join(tree.staged()));
        fs::remove_file(&turned).if_there().map_err(unwritten)?;
        symlink(name, &turned).map_err(unwritten)?;
        Update::mark(&bin, tree, &[Job::Page])?;
        fs::rename(&turned, link).map_err(unwritten)
    }

    /// Asks the page's server, which started again, for the commit of `laid`. Where it answers with another or not at
    /// all, the page before stands again, and the server is marked for another restart.
    pub(crate) fn answered(&self, tree: &Tree, laid: &Laid, err: &mut dyn Write) -> Result<(), Stop> {
        let Laid { commit, link, before } = laid;
        let said = match self.page.serves(commit, ANSWERS) {
            Ok(Served::Commit(serves)) if serves == *commit => return Ok(()),
            Ok(Served::Unnamed) => {
                writeln!(
                    err,
                    "co update: the page's server names no commit, so nobody knows that it serves {commit}"
                )
                .ok();
                return Ok(());
            }
            Ok(Served::Commit(serves)) => format!("it serves {serves}"),
            Ok(Served::Nobody) => "nobody answers".to_owned(),
            Err(e) => e.to_string(),
        };
        let unwritten = |e: io::Error| Stop::new(Some(tree), Step::Other, format!("{}: {e}", link.display()));
        let file = self.checkout.join("bin").join(PUT_BACK);
        file.replace_with(commit.as_str().as_bytes()).map_err(unwritten)?;
        let stands = match before {
            Some(before) => {
                self.turn(tree, link, before)?;
                format!("{} stands again", before.display())
            }
            None => {
                Update::mark(&self.checkout.join("bin"), tree, &[Job::Page])?;
                fs::remove_file(link).map_err(unwritten)?;
                "none stood before it".to_owned()
            }
        };
        let why = format!("the page's server did not answer with {commit}: {said}; {stands}");
        Err(Stop::new(Some(tree), Step::PutBack, why))
    }

    /// The files of `page`, out of its repository. They come from the commit's own objects and never from a checkout,
    /// so no filter and no hook of that repository runs.
    fn fetch_page(&self, page: &Source, tree: &Tree) -> Result<Folder, Stop> {
        let stopped = |why: String| {
            let why = format!("the page {page} was not fetched: {why}; {CURRENT} still serves");
            Stop::new(Some(tree), Step::Page, why)
        };
        let fetched = self.builds.join(FETCHED);
        let unwritten = |e: io::Error| Stop::new(Some(tree), Step::Other, format!("{}: {e}", fetched.display()));
        fs::remove_dir_all(&fetched).if_there().map_err(unwritten)?;
        fs::create_dir_all(&fetched).map_err(unwritten)?;
        let git = |args: &[&str]| {
            let argv = ["git"].iter().chain(args).map(|arg| (*arg).to_owned());
            let command = Command::new(argv, FETCH)
                .cwd(&fetched)
                .env(self.env.clone().real().own_git());
            let done = System::default().run(&command).and_then(Done::checked);
            done.map(|done| done.stdout).map_err(|e| stopped(e.to_string()))
        };
        git(&["init", "-q", "--bare"])?;
        // Checked, or git takes a tree whose entry is `..` or `.git`.
        let checked = ["-c", "fetch.fsckObjects=true", "fetch", "-q", "--depth=1", "--no-tags"];
        git(&[&checked[..], &[&page.url(), page.rev.as_str()]].concat())?;
        let listed = git(&["ls-tree", "-r", "-z", page.rev.as_str(), "--", PAGE])?;
        let listed = Listed::below(&listed, PAGE).map_err(|e| stopped(e.to_string()))?;
        let files = listed.0.into_iter().map(|(name, held)| {
            let content = git(&["cat-file", "blob", &held.id])?;
            Ok((name, (held, content)))
        });
        let files = Folder(files.collect::<Result<_, Stop>>()?);
        fs::remove_dir_all(&fetched).map_err(unwritten)?;
        Ok(files)
    }

    /// Removes each folder of a page in `bin` that no program's link leads to, and each that an ended update left
    /// half written.
    pub(crate) fn prune_pages(bin: &Path) -> io::Result<()> {
        let mut folders = Vec::new();
        let mut linked = HashSet::new();
        for entry in fs::read_dir(bin)? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.file_type()?.is_symlink() {
                linked.insert(fs::read_link(entry.path())?.into_os_string());
            } else if name.to_str().is_some_and(Update::names_page) {
                folders.push(name);
            }
        }
        folders
            .iter()
            .filter(|name| !linked.contains(*name))
            .try_for_each(|name| fs::remove_dir_all(bin.join(name)))
    }

    /// Whether the file `name` of `bin` is a page's folder, or the staging folder of one.
    fn names_page(name: &str) -> bool {
        WebPage::named(name.strip_prefix('.').unwrap_or(name).as_ref()).is_some()
    }
}
