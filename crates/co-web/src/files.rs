//! The page's files, compiled in.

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

/// A file of the page.
#[derive(Debug)]
pub(crate) struct File {
    /// The path the browser asks for.
    path: &'static str,
    /// What it is.
    pub(crate) kind: Kind,
    /// Its bytes.
    pub(crate) body: &'static [u8],
}

/// Every file a browser loads: `build.rs` writes the list from the folder `web`.
const FILES: &[File] = include!(concat!(env!("OUT_DIR"), "/files.rs"));

/// The files of the door's page, which a browser gets before it is signed in.
const AT_THE_DOOR: [&str; 5] = ["/door.js", "/passkey.js", "/door.css", "/look.css", "/dom.js"];

impl File {
    /// Whether a browser gets it before it is signed in. At every other address such a browser finds the door's page.
    pub(crate) fn is_at_the_door(path: &str) -> bool {
        AT_THE_DOOR.contains(&path)
    }

    /// The file at `path`, compared as sent.
    pub(crate) fn at(path: &str) -> Option<&'static File> {
        FILES.iter().find(|file| file.path == path)
    }
}
