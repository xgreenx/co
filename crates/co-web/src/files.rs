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
        path: "/versions.js",
        kind: Kind::Js,
        text: include_str!("../../../web/versions.js"),
    },
    File {
        path: "/map.css",
        kind: Kind::Css,
        text: include_str!("../../../web/map.css"),
    },
    File {
        path: "/map/camera.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/camera.js"),
    },
    File {
        path: "/map/edges.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/edges.js"),
    },
    File {
        path: "/map/hands.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/hands.js"),
    },
    File {
        path: "/map/map.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/map.js"),
    },
    File {
        path: "/map/names.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/names.js"),
    },
    File {
        path: "/map/places.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/places.js"),
    },
    File {
        path: "/map/planet.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/planet.js"),
    },
    File {
        path: "/map/small.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/small.js"),
    },
    File {
        path: "/map/svg.js",
        kind: Kind::Js,
        text: include_str!("../../../web/map/svg.js"),
    },
    File {
        path: "/space.css",
        kind: Kind::Css,
        text: include_str!("../../../web/space.css"),
    },
    File {
        path: "/space/arrows.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/arrows.js"),
    },
    File {
        path: "/space/ground.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/ground.js"),
    },
    File {
        path: "/space/hands.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/hands.js"),
    },
    File {
        path: "/space/look.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/look.js"),
    },
    File {
        path: "/space/look/drops.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/look/drops.js"),
    },
    File {
        path: "/space/look/far.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/look/far.js"),
    },
    File {
        path: "/space/look/plain.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/look/plain.js"),
    },
    File {
        path: "/space/look/sky.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/look/sky.js"),
    },
    File {
        path: "/space/look/square.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/look/square.js"),
    },
    File {
        path: "/space/numbers.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/numbers.js"),
    },
    File {
        path: "/space/ring.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/ring.js"),
    },
    File {
        path: "/space/space.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/space.js"),
    },
    File {
        path: "/space/titles.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/titles.js"),
    },
    File {
        path: "/space/touch.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/touch.js"),
    },
    File {
        path: "/space/view.js",
        kind: Kind::Js,
        text: include_str!("../../../web/space/view.js"),
    },
    File {
        path: "/three/three.js",
        kind: Kind::Js,
        text: include_str!("../../../web/three/three.js"),
    },
];

impl File {
    /// The file at `path`, compared as sent.
    pub(crate) fn at(path: &str) -> Option<&'static File> {
        FILES.iter().find(|file| file.path == path)
    }
}
