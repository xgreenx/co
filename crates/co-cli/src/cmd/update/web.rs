//! The page that the company's settings name, a commit of a repository of its own: fetched once GitHub says that it is
//! checked, read by the program that will serve it, and laid beside that program as a link to its folder.

use std::{
    collections::HashSet,
    fs,
    io::{
        self,
        Write,
    },
    os::unix::{
        ffi::OsStrExt as _,
        fs::symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Env,
    IfThere as _,
    Refusal,
    Replace as _,
    Repo,
    Sha,
    System,
};
use co_github::Commit;
use co_web::{
    Served,
    WebPage,
};
use serde::Deserialize;
use toml::de::Error as TomlError;

use super::{
    CURRENT,
    Job,
    Sources,
    Step,
    Stop,
    Tree,
    Unfit,
    Update,
    beside::{
        CONTENT,
        Folder,
        Listed,
    },
};

/// The settings that name the page.
pub(crate) const WEB: &str = "build/web.toml";
/// The page's folder in its repository.
pub(crate) const PAGE: &str = "page/";
/// The file of `bin` that holds the commit whose page did not answer: no update lays that page again.
const PUT_BACK: &str = ".co-page-put-back";
/// The file of `bin` that stands while nobody has yet heard whether the page laid last answers. It holds the folder of
/// the page before, or nothing where none stood, so an update after one that ended early asks and puts back as that one
/// would have.
const UNASKED: &str = ".co-page-unasked";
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
pub(crate) struct Web {
    repository: Repo,
    commit: Sha,
}

impl FromStr for Web {
    type Err = TomlError;

    fn from_str(text: &str) -> Result<Web, TomlError> {
        toml::from_str(text)
    }
}

impl From<Web> for Commit {
    fn from(Web { repository, commit }: Web) -> Commit {
        Commit {
            repo: repository,
            rev: commit,
        }
    }
}

impl Folder {
    /// The files of `page`, fetched into the empty folder `into`. They come from the commit's own objects and never from a
    /// checkout, so no filter and no hook of that repository runs.
    pub(crate) fn of_page(
        page: &Commit,
        into: &Path,
        env: &Env,
    ) -> Result<Folder, String> {
        let told = |args: &[&str], input: &str| {
            let command = Command::git(args, FETCH)
                .cwd(into)
                .env(env.clone().real().own_git());
            let command = command.input(input.as_bytes());
            let done = System::default().run(&command).and_then(Done::checked);
            done.map(|done| done.stdout).map_err(|e| e.to_string())
        };
        let git = |args: &[&str]| told(args, "");
        git(&["init", "-q", "--bare"])?;
        // Checked, or git takes a tree whose entry is `..` or `.git`.
        let checked = [
            "-c",
            "fetch.fsckObjects=true",
            "fetch",
            "-q",
            "--depth=1",
            "--no-tags",
        ];
        git(&[&checked[..], &[&page.url(), page.rev.as_str()]].concat())?;
        let listed = git(&["ls-tree", "-r", "-z", page.rev.as_str(), "--", PAGE])?;
        let listed = Listed::below(&listed, PAGE).map_err(|e| e.to_string())?;
        let content = told(&CONTENT, &listed.ids())?;
        listed.holding(&content).map_err(|e| e.to_string())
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
    pub(crate) fn page(&self, commit: &Sha) -> Result<Option<Commit>, Stop> {
        if self
            .printed(&["ls-tree", commit.as_str(), "--", WEB])?
            .is_empty()
        {
            return Ok(None);
        }
        let named = self.printed(&["show", &format!("{commit}:{WEB}")])?;
        let page: Web = String::from_utf8_lossy(&named).parse().map_err(|e| {
            Stop::new(
                None,
                Step::Page,
                format!("{WEB} does not read: {e}; {CURRENT} still serves"),
            )
        })?;
        Ok(Some(page.into()))
    }

    /// Lays the page of `sources` beside its `binary` once `binary` read it, or takes away the one that no settings
    /// name any more; the page's server restarts for either. A program that has no command for a page gets none. A page
    /// that was put back stays away until the settings name another: the one before stands beside `binary` instead.
    /// Answers the page it laid anew.
    pub(crate) fn lay(
        &self,
        sources: &Sources,
        binary: &Path,
    ) -> Result<Option<Laid>, Stop> {
        let tree = &sources.tree;
        let link = WebPage::beside(binary);
        let unwritten = Stop::file(Some(tree), &link);
        let unfit = |why: String| {
            Stop::new(
                Some(tree),
                Step::Page,
                format!("{why}; {CURRENT} still serves"),
            )
        };
        let bin = self.checkout.join("bin");
        let stands = fs::read_link(&link).if_there().map_err(unwritten)?;
        let page = match &sources.page {
            Some(page)
                if self
                    .lists(binary, &CHECK)
                    .map_err(|e| unfit(e.to_string()))? =>
            {
                page
            }
            _ => {
                if stands.is_some() {
                    Update::mark(&bin, tree, &[Job::Page])?;
                    fs::remove_file(&link).map_err(unwritten)?;
                }
                Update::settle_page(&bin, tree)?;
                return Ok(None);
            }
        };
        let unasked = Update::unasked(&bin).map_err(unwritten)?;
        let before = match (&unasked, &stands) {
            (Some(before), _) => before.clone(),
            (None, Some(_)) => stands.clone(),
            (None, None) => {
                let current = fs::canonicalize(bin.join(CURRENT))
                    .if_there()
                    .map_err(unwritten)?;
                let laid = current
                    .map(|current| fs::read_link(WebPage::beside(&current)).if_there());
                laid.transpose().map_err(unwritten)?.flatten()
            }
        };
        let put_back = fs::read_to_string(bin.join(PUT_BACK))
            .if_there()
            .map_err(unwritten)?;
        let away = put_back.as_deref() == Some(page.rev.as_str());
        let name = match &before {
            Some(before) if away => before.clone(),
            None if away => return Ok(None),
            _ => WebPage::folder(&page.rev).into(),
        };
        let laid = Laid {
            commit: page.rev.clone(),
            link: link.clone(),
            before: before.clone(),
        };
        if stands.as_ref() == Some(&name) {
            if away || unasked.is_none() {
                return Ok(None);
            }
            Update::mark(&bin, tree, &[Job::Page])?;
            return Ok(Some(laid));
        }
        let folder = bin.join(&name);
        let read = |folder: &Path| {
            self.reads_page(binary, folder)
                .map_err(|e| unfit(format!("{} {e} with the page {page}", tree.binary())))
        };
        // A folder of this name is whole: another program's update proved, fetched and renamed it.
        if away
            || fs::symlink_metadata(&folder)
                .if_there()
                .map_err(unwritten)?
                .is_some()
        {
            read(&folder)?;
        } else {
            page.prove_early(self.github)
                .map_err(|e| unfit(e.to_string()))?;
            let staged = bin.join(format!(".{}", name.display()));
            self.fetch_page(page, tree)?
                .stage(&staged)
                .map_err(unwritten)?;
            if let Err(stop) = read(&staged) {
                fs::remove_dir_all(&staged).map_err(unwritten)?;
                return Err(stop);
            }
            fs::rename(&staged, &folder).map_err(unwritten)?;
        }
        if !away {
            let before = before.unwrap_or_default();
            let file = bin.join(UNASKED);
            file.replace_with(before.as_os_str().as_bytes())
                .map_err(unwritten)?;
        }
        self.turn(tree, &link, &name)?;
        Ok((!away).then_some(laid))
    }

    /// The folder of the page before the one that nobody has yet asked for, as [`UNASKED`] holds it; none without it.
    fn unasked(bin: &Path) -> io::Result<Option<Option<PathBuf>>> {
        let before = fs::read_to_string(bin.join(UNASKED)).if_there()?;
        Ok(before.map(|before| (!before.is_empty()).then(|| before.into())))
    }

    /// Writes down that no page waits to be asked for.
    pub(crate) fn settle_page(bin: &Path, tree: &Tree) -> Result<(), Stop> {
        let file = bin.join(UNASKED);
        let gone = fs::remove_file(&file).if_there().map(drop);
        gone.map_err(Stop::file(Some(tree), &file))
    }

    /// Whether `binary` reads the page in `folder`.
    fn reads_page(&self, binary: &Path, folder: &Path) -> Result<(), Unfit> {
        let argv = CHECK.map(str::to_owned).into_iter();
        self.asked(binary, argv.chain([folder.display().to_string()]).collect())
            .map(drop)
    }

    /// Turns `link` to the page's folder `name` in one step, and marks the page's server for a restart.
    fn turn(&self, tree: &Tree, link: &Path, name: &Path) -> Result<(), Stop> {
        let unwritten = Stop::file(Some(tree), link);
        let bin = self.checkout.join("bin");
        let turned = WebPage::beside(&bin.join(tree.staged()));
        fs::remove_file(&turned).if_there().map_err(unwritten)?;
        symlink(name, &turned).map_err(unwritten)?;
        Update::mark(&bin, tree, &[Job::Page])?;
        fs::rename(&turned, link).map_err(unwritten)
    }

    /// Asks the page's server, which started again, for the commit of `laid`. Where it answers with another or not at
    /// all, the page before stands again if `binary` reads it, and the server is marked for another restart. If it does
    /// not, the page that did not answer stays, and the next update asks again.
    pub(crate) fn answered(
        &self,
        tree: &Tree,
        binary: &Path,
        laid: &Laid,
        err: &mut dyn Write,
    ) -> Result<(), Stop> {
        let Laid {
            commit,
            link,
            before,
        } = laid;
        let bin = self.checkout.join("bin");
        let said = match self.page.serves(commit, ANSWERS) {
            Ok(Served::Commit(serves)) if serves == *commit => {
                return Update::settle_page(&bin, tree)
            }
            Ok(Served::Unnamed) => {
                writeln!(
                    err,
                    "co update: the page's server names no commit, so nobody knows that it serves {commit}"
                )
                .ok();
                return Update::settle_page(&bin, tree);
            }
            Ok(Served::Commit(serves)) => format!("it serves {serves}"),
            Ok(Served::Nobody) => "nobody answers".to_owned(),
            Err(e) => e.to_string(),
        };
        let unwritten = Stop::file(Some(tree), link);
        let said = format!("the page's server did not answer with {commit}: {said}");
        let stands = match before {
            Some(before) => {
                if let Err(e) = self.reads_page(binary, &bin.join(before)) {
                    let why = format!(
                        "{said}; {} {e} with {}",
                        tree.binary(),
                        before.display()
                    );
                    return Err(Stop::new(Some(tree), Step::Unanswered, why));
                }
                self.turn(tree, link, before)?;
                format!("{} stands again", before.display())
            }
            None => {
                Update::mark(&bin, tree, &[Job::Page])?;
                fs::remove_file(link).map_err(unwritten)?;
                "none stood before it".to_owned()
            }
        };
        // After the turn: an update that ends in between finds the page before, and lays and asks anew.
        let file = bin.join(PUT_BACK);
        file.replace_with(commit.as_str().as_bytes())
            .map_err(unwritten)?;
        Update::settle_page(&bin, tree)?;
        let why = format!("{said}; {stands}");
        Err(Stop::new(Some(tree), Step::PutBack, why))
    }

    /// The files of `page`, out of its repository.
    fn fetch_page(&self, page: &Commit, tree: &Tree) -> Result<Folder, Stop> {
        let stopped = |why: String| {
            let why =
                format!("the page {page} was not fetched: {why}; {CURRENT} still serves");
            Stop::new(Some(tree), Step::Page, why)
        };
        let fetched = self.builds.join(FETCHED);
        let unwritten = Stop::file(Some(tree), &fetched);
        fs::remove_dir_all(&fetched).if_there().map_err(unwritten)?;
        fs::create_dir_all(&fetched).map_err(unwritten)?;
        let files = Folder::of_page(page, &fetched, self.env).map_err(stopped)?;
        fs::remove_dir_all(&fetched).map_err(unwritten)?;
        Ok(files)
    }

    /// Removes each folder of a page in `bin` that no program's link leads to and that no update may go back to, and
    /// each that an ended update left half written.
    pub(crate) fn prune_pages(bin: &Path) -> io::Result<()> {
        let mut folders = Vec::new();
        let before = Update::unasked(bin)?.flatten();
        let mut linked: HashSet<_> =
            before.map(PathBuf::into_os_string).into_iter().collect();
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
