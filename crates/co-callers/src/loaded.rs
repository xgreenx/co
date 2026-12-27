//! The entry points of a page or a worker that its other files tell: a script that a page of HTML names or `import()`
//! loads, and what Cloudflare starts, which `wrangler.jsonc` or its like names.

use crate::{
    Kind,
    build::Items,
    doors::Door,
    script::{
        self,
        Aside,
        Bytes,
    },
};
use co_core::{
    pattern,
    regex::Regex,
};
use std::{
    collections::BTreeSet,
    sync::LazyLock,
};

/// What a script loads while it runs, by a path beside its own file.
static IMPORTS: LazyLock<Regex> =
    pattern!(r#"\bimport\(\s*["'](\.{1,2}/[^"'\n]+)["']\s*\)"#);
/// A script that a page of HTML names.
static SCRIPT: LazyLock<Regex> = pattern!(r#"<script\b[^>]*\bsrc=["']([^"':?#]+)["'?#]"#);
/// The function, the class or the name that a file gives as its default.
static DEFAULT: LazyLock<Regex> = pattern!(
    r"(?m)^export default (?:(?:async )?function\*? ?|(?:abstract )?class )?([\w$]*)"
);
/// The worker's file in the settings of Cloudflare, and each class of its durable objects.
static MAIN: LazyLock<Regex> =
    pattern!(r#"(?m)^\s*"?main"?\s*[:=]\s*["']([^"'\n]+)["']"#);
static CLASS: LazyLock<Regex> = pattern!(r#"\bclass_name"?\s*[:=]\s*["']([\w$]+)["']"#);

/// The files that hold the settings of a worker.
const SETTINGS: [&str; 3] = ["wrangler.jsonc", "wrangler.json", "wrangler.toml"];
/// What Cloudflare calls of a durable object, beside `alarm`.
const ASKED: [&str; 4] = [
    "fetch",
    "webSocketMessage",
    "webSocketClose",
    "webSocketError",
];
/// What it calls of it at an hour that the object set.
const ALARM: &str = "alarm";
/// How a path that a script names may go on in the name of its file.
const ENDINGS: [&str; 11] = [
    "",
    ".ts",
    ".tsx",
    ".js",
    ".jsx",
    ".mjs",
    "/index.ts",
    "/index.tsx",
    "/index.js",
    "/index.jsx",
    "/index.mjs",
];

/// Whether `path` tells such entry points, though it is no script.
pub(crate) fn tells(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".html") || SETTINGS.contains(&name)
}

/// What loads the scripts of a repository.
pub(crate) struct Loaded<'p, 'c, 's> {
    pub(crate) items: &'p Items<'c, 's>,
}

impl<'c, 's> Loaded<'_, 'c, 's> {
    /// The entry points that they show.
    pub(crate) fn doors(&self) -> Vec<Door> {
        let mut doors = Vec::new();
        let mut loaded: BTreeSet<&str> = BTreeSet::new();
        for (path, text) in self.items.code.texts {
            if self.items.code.is_test_file(path) {
                continue;
            }
            if script::is_script(path) {
                let asides = Bytes(text.as_bytes()).asides();
                let is_code = |at: usize| {
                    !asides
                        .iter()
                        .any(|(aside, kind)| *kind == Aside::Other && aside.contains(&at))
                };
                let named = IMPORTS.captures_iter(text).filter(|found| {
                    found.get(0).is_some_and(|whole| is_code(whole.start()))
                });
                loaded.extend(named.filter_map(|found| self.file(path, &found[1])));
            } else if path.ends_with(".html") {
                let named = SCRIPT.captures_iter(text);
                loaded.extend(named.filter_map(|found| self.file(path, &found[1])));
            } else if tells(path) {
                doors.extend(self.worker(path, text));
            }
        }
        for file in loaded {
            let starts = [self.items.module(file), self.default(file)];
            doors.extend(starts.into_iter().flatten().map(|item| Door {
                item,
                kind: Kind::Handler,
                name: format!("load of {file}"),
                tested: self.items.is_tested(item),
            }));
        }
        doors
    }

    /// The file that `named` means in `from`: beside it, or for a path from `/` on below the page's folder.
    fn file(&self, from: &str, named: &str) -> Option<&'c str> {
        let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mut parts: Vec<&str> =
            folder.split('/').filter(|part| !part.is_empty()).collect();
        for part in named.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                part => parts.push(part),
            }
        }
        let path = parts.join("/");
        ENDINGS.iter().find_map(|ending| {
            let (file, _) = self
                .items
                .code
                .texts
                .get_key_value(&format!("{path}{ending}"))?;
            script::is_script(file).then_some(file.as_str())
        })
    }

    /// The name of what `file` gives as its default, and the line where it does.
    fn given(&self, file: &str) -> Option<(&'c str, u32)> {
        let text = self.items.code.texts.get(file)?;
        let found = DEFAULT.captures(text)?;
        let before = text.get(..found.get(0)?.start())?;
        let line = u32::try_from(before.matches('\n').count() + 1).ok()?;
        Some((found.get(1)?.as_str(), line))
    }

    /// The item that `file` gives as its default.
    fn default(&self, file: &str) -> Option<u32> {
        match self.given(file)? {
            ("", line) => self.items.innermost(file, line),
            (name, _) => self.items.named(file, name),
        }
    }

    /// What Cloudflare starts by the settings `text` in the file `path`.
    fn worker(&self, path: &str, text: &str) -> Vec<Door> {
        let door = |item: u32, kind: Kind, name: String| Door {
            item,
            kind,
            name,
            tested: self.items.is_tested(item),
        };
        let mut doors = Vec::new();
        let main = MAIN
            .captures(text)
            .and_then(|found| self.file(path, &found[1]));
        if let Some(main) = main {
            // What an object without a name does, and the table of its routes, stand at the top of the file.
            let name = self.given(main).map_or("", |(name, _)| name);
            let own = self.items.of_class(name, "fetch");
            doors.extend(
                self.items
                    .module(main)
                    .into_iter()
                    .chain(own)
                    .map(|item| door(item, Kind::Route, format!("requests to {main}"))),
            );
        }
        let classes: BTreeSet<&str> = CLASS
            .captures_iter(text)
            .filter_map(|found| Some(found.get(1)?.as_str()))
            .collect();
        for class in classes {
            let asked = ASKED.map(|method| (method, Kind::Route));
            for (method, kind) in asked.into_iter().chain([(ALARM, Kind::Duty)]) {
                let own = self.items.of_class(class, method);
                doors.extend(
                    own.map(|item| door(item, kind, format!("{method} of {class}"))),
                );
            }
        }
        doors
    }
}
