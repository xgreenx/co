//! The page's files, compiled in.

/// What a file is to the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Html,
    Css,
    Js,
}

impl Kind {
    /// Its `Content-Type`.
    pub(crate) fn content_type(self) -> &'static str {
        match self {
            Kind::Html => "text/html; charset=utf-8",
            Kind::Css => "text/css; charset=utf-8",
            Kind::Js => "text/javascript; charset=utf-8",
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
    /// Its text.
    pub(crate) text: &'static str,
}

/// Every file a browser loads.
const FILES: &[File] = &[
    File {
        path: "/",
        kind: Kind::Html,
        text: include_str!("../../../web/index.html"),
    },
    File {
        path: "/look.css",
        kind: Kind::Css,
        text: include_str!("../../../web/look.css"),
    },
    File {
        path: "/frame.css",
        kind: Kind::Css,
        text: include_str!("../../../web/frame.css"),
    },
    File {
        path: "/main.js",
        kind: Kind::Js,
        text: include_str!("../../../web/main.js"),
    },
    File {
        path: "/card.js",
        kind: Kind::Js,
        text: include_str!("../../../web/card.js"),
    },
    File {
        path: "/dom.js",
        kind: Kind::Js,
        text: include_str!("../../../web/dom.js"),
    },
    File {
        path: "/orbits.js",
        kind: Kind::Js,
        text: include_str!("../../../web/orbits.js"),
    },
    File {
        path: "/priorities.js",
        kind: Kind::Js,
        text: include_str!("../../../web/priorities.js"),
    },
    File {
        path: "/source.js",
        kind: Kind::Js,
        text: include_str!("../../../web/source.js"),
    },
    File {
        path: "/src/ring/ring.css",
        kind: Kind::Css,
        text: include_str!("../../../web/src/ring/ring.css"),
    },
    File {
        path: "/src/ring/ring.js",
        kind: Kind::Js,
        text: include_str!("../../../web/src/ring/ring.js"),
    },
    File {
        path: "/src/ring/lines.js",
        kind: Kind::Js,
        text: include_str!("../../../web/src/ring/lines.js"),
    },
    File {
        path: "/src/ring/links.js",
        kind: Kind::Js,
        text: include_str!("../../../web/src/ring/links.js"),
    },
    File {
        path: "/src/ring/seats.js",
        kind: Kind::Js,
        text: include_str!("../../../web/src/ring/seats.js"),
    },
    File {
        path: "/src/ring/svg.js",
        kind: Kind::Js,
        text: include_str!("../../../web/src/ring/svg.js"),
    },
    File {
        path: "/waiting.js",
        kind: Kind::Js,
        text: include_str!("../../../web/waiting.js"),
    },
    File {
        path: "/waits.js",
        kind: Kind::Js,
        text: include_str!("../../../web/waits.js"),
    },
    File {
        path: "/shapes/bubbles.js",
        kind: Kind::Js,
        text: include_str!("../../../web/shapes/bubbles.js"),
    },
    File {
        path: "/versions.js",
        kind: Kind::Js,
        text: include_str!("../../../web/versions.js"),
    },
];

impl File {
    /// The file at `path`, compared as sent.
    pub(crate) fn at(path: &str) -> Option<&'static File> {
        FILES.iter().find(|file| file.path == path)
    }
}
