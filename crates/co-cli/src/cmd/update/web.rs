//! The page that the company's settings name, a commit of a repository of its own: fetched once GitHub says that it is
//! checked, read by the program that will serve it, and laid beside that program as a link to its folder.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::time::Duration;

use co_core::{Command, CommandRunner as _, Done, IfThere as _, Repo, Sha, System};
use co_web::WebPage;
use serde::Deserialize;

use super::beside::{Folder, Listed};
use super::pin::Source;
use super::{CURRENT, Job, Sources, Step, Stop, Tree, Update};

/// The settings that name the page.
pub(crate) const WEB: &str = "build/web.toml";
/// The page's folder in its repository.
const PAGE: &str = "page/";
/// What the name of a page's folder in `bin` begins with, before its commit.
const NAMED: &str = "web-";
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

impl Update<'_> {
    /// The page that the settings of `commit` name; none without [`WEB`].
    pub(crate) fn page(&self, commit: &Sha) -> Result<Option<Source>, Stop> {
        if self.printed(&["ls-tree", commit.as_str(), "--", WEB])?.is_empty() {
            return Ok(None);
        }
        let named = self.printed(&["show", &format!("{commit}:{WEB}")])?;
        let web: Web = toml::from_str(&String::from_utf8_lossy(&named)).map_err(|e| {
            Stop::new(
                None,
                Step::Page,
                format!("{WEB} does not read: {e}; {CURRENT} still serves"),
            )
        })?;
        Ok(Some(Source {
            repo: web.repository,
            rev: web.commit,
        }))
    }

    /// Lays the page of `sources` beside its `binary` once `binary` read it, or takes away the one that no settings
    /// name any more; the page's server restarts for either. A program that has no command for a page gets none.
    pub(crate) fn lay(&self, sources: &Sources, binary: &Path) -> Result<(), Stop> {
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
                return Ok(());
            }
        };
        let name = format!("{NAMED}{}", page.rev);
        if stands.as_deref() == Some(Path::new(&name)) {
            return Ok(());
        }
        let folder = bin.join(&name);
        let read = |folder: &Path| {
            let argv = CHECK.map(str::to_owned).into_iter();
            self.asked(binary, argv.chain([folder.display().to_string()]).collect())
                .map(drop)
                .map_err(|e| unfit(format!("{} {e} with the page {page}", tree.binary())))
        };
        // A folder of this name is whole: another program's update proved, fetched and renamed it.
        if fs::symlink_metadata(&folder).if_there().map_err(unwritten)?.is_some() {
            read(&folder)?;
        } else {
            page.prove(self.github).map_err(|e| unfit(e.to_string()))?;
            let staged = bin.join(format!(".{name}"));
            self.fetch_page(page, tree)?.stage(&staged).map_err(unwritten)?;
            if let Err(stop) = read(&staged) {
                fs::remove_dir_all(&staged).map_err(unwritten)?;
                return Err(stop);
            }
            fs::rename(&staged, &folder).map_err(unwritten)?;
        }
        let turned = WebPage::beside(&bin.join(tree.staged()));
        fs::remove_file(&turned).if_there().map_err(unwritten)?;
        symlink(&name, &turned).map_err(unwritten)?;
        Update::mark(&bin, tree, &[Job::Page])?;
        fs::rename(&turned, &link).map_err(unwritten)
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
        let commit = name.strip_prefix('.').unwrap_or(name).strip_prefix(NAMED);
        commit.is_some_and(|commit| commit.parse::<Sha>().is_ok())
    }
}
