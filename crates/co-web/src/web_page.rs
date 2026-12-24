//! The files a browser loads, and which of them it gets before it is signed in.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use co_core::{IfThere as _, Sha};
use serde::Deserialize;
use thiserror::Error;

/// A page's own list, at the top of its folder.
const LIST: &str = "page.json";
/// What the link to a program's page adds to the program's name.
const BESIDE: &str = ".web";
/// Where a page keeps the samples of the answers it was built for, which no browser gets.
const SAMPLES: &str = "answers/";
/// The most bytes that the files of a page have together.
const LARGEST: u64 = 16_000_000;
/// The version of the list that this server reads.
const VERSION: u32 = 1;
/// The first parts of the addresses that the server answers itself.
const OWN: [&str; 4] = ["answers", "door", "files", "press"];

/// What a file is to the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Html,
    Css,
    Js,
    Webp,
}

impl Kind {
    /// Its `Content-Type`.
    pub(crate) fn content_type(self) -> &'static str {
        match self {
            Kind::Html => "text/html; charset=utf-8",
            Kind::Css => "text/css; charset=utf-8",
            Kind::Js => "text/javascript; charset=utf-8",
            Kind::Webp => "image/webp",
        }
    }
}

/// A file of a page.
#[derive(Debug)]
pub(crate) struct File {
    /// What it is.
    pub(crate) kind: Kind,
    /// Its bytes.
    pub(crate) body: Cow<'static, [u8]>,
}

/// `page.json`: which files of a page are what.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    version: u32,
    /// What `/` shows to a browser that is signed in.
    owner: String,
    /// What every other browser gets, at any address.
    stranger: String,
    /// The files that load without a sign-in.
    open: Vec<String>,
    /// The commit of co whose samples the page keeps.
    answers: Option<Sha>,
}

/// Why a folder is no page.
#[derive(Debug, Error)]
pub enum WebPageError {
    /// A folder or a file did not read.
    #[error("{} does not read: {error}", path.display())]
    Unread {
        /// Which.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
    /// Its list is none.
    #[error("{LIST}: {0}")]
    List(#[from] serde_json::Error),
    /// Its list is of a version that this server doesn't read.
    #[error("{LIST} has version {0}, where this co reads version {VERSION}")]
    Version(u32),
    /// It holds something that is neither a folder nor a file, a link among them.
    #[error("{0} is neither a file nor a folder")]
    NotPlain(String),
    /// A name that a browser would send in other letters.
    #[error("{0}: a name holds letters without accents, digits, `-`, `_` and `.` alone")]
    Name(String),
    /// An ending of which a browser would be told nothing true.
    #[error("{0}: a page holds html, css, js and webp, and beside them only .ts, {LIST} and {SAMPLES}*.json")]
    Kind(String),
    /// More than a browser should ever load.
    #[error("its files have more than {LARGEST} bytes")]
    Large,
    /// A file at an address that the server answers itself.
    #[error("{0} stands at an address of co")]
    Taken(String),
    /// The list names a file that is not there.
    #[error("{LIST} names {0}, which is no file of the page")]
    Missing(String),
    /// The list names something else than a document for a browser to open.
    #[error("{LIST} names {0} to be opened, which is no html")]
    NoDocument(String),
}

/// A page: its files, each at its address, and what each browser gets. It is whole, or there is none.
#[derive(Debug)]
pub struct WebPage {
    /// Each file but the owner's document, by its path from the page's folder.
    files: BTreeMap<String, Arc<File>>,
    owner: Arc<File>,
    stranger: Arc<File>,
    open: HashSet<String>,
    answers: Option<Sha>,
}

/// The files compiled in: `build.rs` writes the list from the folder `web`.
const BUILT_IN: &[(&str, Kind, &[u8])] = include!(concat!(env!("OUT_DIR"), "/files.rs"));

impl WebPage {
    /// The page compiled in.
    pub fn built_in() -> Result<WebPage, WebPageError> {
        let files = BUILT_IN.iter().map(|&(path, kind, body)| {
            let body = Cow::Borrowed(body);
            (path.to_owned(), File { kind, body })
        });
        let list = List {
            version: VERSION,
            owner: "index.html".to_owned(),
            stranger: "door.html".to_owned(),
            open: ["door.js", "passkey.js", "door.css", "look.css", "dom.js"]
                .map(str::to_owned)
                .to_vec(),
            answers: None,
        };
        WebPage::of(files.collect(), list)
    }

    /// The page that the installed `program` serves: the one beside it, else the one compiled in.
    pub fn of_program(program: &Path) -> Result<WebPage, WebPageError> {
        let folder = WebPage::beside(program);
        // The link itself counts, not what it leads to: a page that is gone is a refusal, and no other page.
        match fs::symlink_metadata(&folder).if_there() {
            Ok(None) => WebPage::built_in(),
            Ok(Some(_)) => WebPage::read(&folder),
            Err(error) => Err(WebPageError::Unread { path: folder, error }),
        }
    }

    /// Where the page of the installed `program` stands: a folder, or a link to one.
    pub fn beside(program: &Path) -> PathBuf {
        let mut name: OsString = program.into();
        name.push(BESIDE);
        name.into()
    }

    /// The page in `folder`, read whole.
    pub fn read(folder: &Path) -> Result<WebPage, WebPageError> {
        let unread = |path: &Path| {
            let path = path.to_owned();
            |error| WebPageError::Unread { path, error }
        };
        let list = folder.join(LIST);
        let list = serde_json::from_slice(&fs::read(&list).map_err(unread(&list))?)?;
        let mut files = BTreeMap::new();
        let mut size = 0;
        let mut folders = vec![(folder.to_owned(), String::new())];
        while let Some((folder, within)) = folders.pop() {
            for found in fs::read_dir(&folder).map_err(unread(&folder))? {
                let found = found.map_err(unread(&folder))?;
                let (path, name) = (found.path(), found.file_name());
                let served = format!("{within}{}", name.to_string_lossy());
                let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
                if !name.as_encoded_bytes().iter().copied().all(plain) {
                    return Err(WebPageError::Name(served));
                }
                let kind = found.file_type().map_err(unread(&path))?;
                if kind.is_dir() {
                    folders.push((path, format!("{served}/")));
                } else if !kind.is_file() {
                    return Err(WebPageError::NotPlain(served));
                } else if let Some(kind) = WebPage::kind(&served)? {
                    size += found.metadata().map_err(unread(&path))?.len();
                    if size > LARGEST {
                        return Err(WebPageError::Large);
                    }
                    let body = Cow::Owned(fs::read(&path).map_err(unread(&path))?);
                    files.insert(served, File { kind, body });
                }
            }
        }
        WebPage::of(files, list)
    }

    /// The kind of the file at `path`; none for one that no browser loads.
    fn kind(path: &str) -> Result<Option<Kind>, WebPageError> {
        match path.rsplit_once('.').map(|(_, ending)| ending) {
            Some("html") => Ok(Some(Kind::Html)),
            Some("css") => Ok(Some(Kind::Css)),
            Some("js") => Ok(Some(Kind::Js)),
            Some("webp") => Ok(Some(Kind::Webp)),
            Some("ts") => Ok(None),
            Some("json") if path == LIST || path.starts_with(SAMPLES) => Ok(None),
            _ => Err(WebPageError::Kind(path.to_owned())),
        }
    }

    fn of(files: BTreeMap<String, File>, list: List) -> Result<WebPage, WebPageError> {
        if list.version != VERSION {
            return Err(WebPageError::Version(list.version));
        }
        let own = |path: &&String| OWN.contains(&path.split('/').next().unwrap_or_default());
        if let Some(taken) = files.keys().find(own) {
            return Err(WebPageError::Taken(taken.clone()));
        }
        let mut files: BTreeMap<String, Arc<File>> =
            files.into_iter().map(|(path, file)| (path, Arc::new(file))).collect();
        let document = |path: &String| match files.get(path) {
            None => Err(WebPageError::Missing(path.clone())),
            Some(file) if file.kind != Kind::Html => Err(WebPageError::NoDocument(path.clone())),
            Some(file) => Ok(Arc::clone(file)),
        };
        let (owner, stranger) = (document(&list.owner)?, document(&list.stranger)?);
        // It stands at `/` alone, where a load of it counts as a use of the page.
        files.remove(&list.owner);
        if let Some(missing) = list.open.iter().find(|path| !files.contains_key(*path)) {
            return Err(WebPageError::Missing(missing.clone()));
        }
        Ok(WebPage {
            files,
            owner,
            stranger,
            open: list.open.into_iter().collect(),
            answers: list.answers,
        })
    }

    /// The commit of co whose samples the page keeps, as its list names it.
    pub fn answers(&self) -> Option<&Sha> {
        self.answers.as_ref()
    }

    /// What a browser gets that is not signed in, at every address but those of the open files.
    pub(crate) fn stranger(&self) -> Arc<File> {
        Arc::clone(&self.stranger)
    }

    /// The file at `address`, where it loads without a sign-in.
    pub(crate) fn open(&self, address: &str) -> Option<Arc<File>> {
        let path = address.strip_prefix('/')?;
        self.open.get(path).and_then(|path| self.files.get(path)).cloned()
    }

    /// What a signed-in browser gets at `address`, compared as sent.
    pub(crate) fn at(&self, address: &str) -> Option<Arc<File>> {
        match address.strip_prefix('/')? {
            "" => Some(Arc::clone(&self.owner)),
            path => self.files.get(path).cloned(),
        }
    }
}
