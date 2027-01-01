//! The Rust files of a commit that no compiled crate names, read by the compiler's parser alone: no type, no dependency and
//! no build script is needed for it.

use super::{
    Build,
    CompileError,
    SoFar,
};
use crate::{
    Files,
    fenced::{
        Fenced,
        Step,
    },
    manifests::MANIFEST,
    texts::{
        MOST_TEXT,
        Texts,
    },
};
use co_core::{
    Command,
    CommandRunner,
};
use co_facts::{
    PARSES,
    ParseAsk,
    Parsed,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    path::Path,
};
use toml::{
    Table,
    Value,
};

/// The edition of code whose manifest names none, as cargo and the compiler have it.
const OLDEST: &str = "2015";

/// The manifests of a commit, each by its folder.
struct Editions(BTreeMap<String, Table>);

impl Editions {
    /// Those in `texts`. One that does not read says nothing.
    fn of(texts: &Texts) -> Editions {
        let read = texts.iter().filter_map(|(path, text)| {
            let folder = path.strip_suffix(MANIFEST)?;
            Some((folder.to_owned(), text.parse().ok()?))
        });
        Editions(read.collect())
    }

    /// What the innermost manifest above `file` that has the table at `table` says there of the edition.
    fn said(&self, file: &str, table: &[&str]) -> Option<&Value> {
        let above = Path::new(file).ancestors().skip(1);
        let said = above.filter_map(|folder| {
            let folder = folder.to_str()?;
            let manifest = match folder {
                "" => self.0.get(""),
                folder => self.0.get(&format!("{folder}/")),
            }?;
            let (name, within) = table.split_first()?;
            let table = manifest.get(*name)?;
            within.iter().try_fold(table, |at, name| at.get(name))
        });
        said.map(|table| table.get("edition")).next()?
    }

    /// That of `file`: its package's, or the one that this takes from its workspace.
    fn edition(&self, file: &str) -> &str {
        let own = self.said(file, &["package"]);
        let shared = || self.said(file, &["workspace", "package"]);
        let said = match own {
            Some(Value::Table(_)) => shared(),
            own => own,
        };
        said.and_then(Value::as_str).unwrap_or(OLDEST)
    }
}

impl Build<'_> {
    /// What stands in the `.rs` files of the commit that no crate compiled `so_far` names, whether another system wants
    /// them or their crate does not compile.
    pub(crate) fn parse(
        &self,
        files: &Files<'_>,
        so_far: &mut SoFar,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Parsed>, CompileError> {
        let compiled = &so_far.compiled;
        let facts = compiled.facts.values().flatten().chain(&compiled.scripts);
        let named: BTreeSet<&String> = facts.flat_map(|facts| &facts.files).collect();
        let ids = files.ids()?;
        // What stands behind a link stands in its own file too.
        let own = ids.0.iter().filter(|(_, about)| about.starts_with("100"));
        let paths: Vec<&String> = own.map(|(path, _)| path).collect();
        let rest = paths.iter().copied();
        let rest: Vec<&String> = rest
            .filter(|path| path.ends_with(".rs") && !named.contains(path))
            .collect();
        if rest.is_empty() {
            return Ok(None);
        }
        let manifests = paths
            .iter()
            .map(|path| path.as_str())
            .filter(|path| Path::new(path).file_name() == Some(OsStr::new(MANIFEST)));
        let texts = files.texts_within(manifests, MOST_TEXT)?;
        let editions = Editions::of(&texts.ok_or(CompileError::Manifests)?);
        let mut asks: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for path in rest {
            asks.entry(editions.edition(path))
                .or_default()
                .push(path.clone());
        }
        let fenced = self.fenced("", so_far, runner)?;
        let env = self.env(fenced.as_ref(), runner)?;
        let steps = fenced
            .as_ref()
            .map(|fenced| fenced.step(Step::Compile, runner));
        let parses = steps
            .as_ref()
            .map_or(runner, |steps| steps as &dyn CommandRunner);
        let wraps = fenced.as_ref().and_then(Fenced::programs);
        let program = wraps.map_or(self.program, |[program, _]| program);
        // The program hands over to the clippy where it stands before a compiler, as cargo starts it.
        let rustc = env.0.get(OsStr::new("RUSTC")).cloned().unwrap_or_default();
        let words = [
            &*program.to_string_lossy(),
            &*rustc.to_string_lossy(),
            PARSES,
        ];
        let mut whole: Option<Parsed> = None;
        for (edition, files) in asks {
            let ask = ParseAsk {
                edition: edition.to_owned(),
                files,
            };
            let command =
                Command::new(words.map(str::to_owned), self.read_by.limits.part)
                    .cwd(self.code())
                    .env(env.clone())
                    .input(ask.written().map_err(CompileError::Parsed)?)
                    .at_most("what the files hold", so_far.room);
            let told = parses.run(&command)?.checked()?.stdout;
            so_far.room = so_far.room.saturating_sub(told.len() as u64);
            let parsed = Parsed::read(&told).map_err(CompileError::Parsed)?;
            match &mut whole {
                Some(whole) => whole.join(parsed),
                None => whole = Some(parsed),
            }
        }
        Ok(whole)
    }
}
