//! The layer table: every workspace crate names its layer, and depends only on crates of a lower layer; its tests
//! also use the test drivers of a crate marked `harness`. Every crate takes the workspace's lints, which forbid
//! `unsafe`, but the one marked `unsafe_allowed`. A library or binary that builds no test program holds no test, and
//! a library is checked once. No two test programs share a name, and a crate's tests are one program but for those in
//! [`APART`]. The crate below all others names the most lines its source may have. No item is shown to some modules of
//! its crate alone, and an error becomes a refusal in one way.

use cargo_metadata::{
    DependencyKind,
    Metadata,
    MetadataCommand,
    Package,
    Target,
};
use co_core::{
    MAC_TESTED,
    MAC_TESTS,
};
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    ffi::OsStr,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

/// The test programs beside their crate's own, each `<crate>: <program>`, since `cargo test` runs a program's tests as
/// threads of one process. Each is linked in every build of the crate's tests.
const APART: [&str; 5] = [
    // The first command of a process settles what counts its programs.
    "co-cli: ended",
    // It runs a binary it has just written, which Linux refuses while a child another test started still holds it open.
    "co-cli: update",
    // Its code takes over its process's signals.
    "co-command: timeout",
    // A child another test starts holds a copy of a listener until it execs.
    "co-core: daemon_client",
    // A child another test starts holds a copy of the publisher's lock until it execs.
    "co-store: publish",
];

/// How a line names the branch `main` by hand.
const MAIN: [&str; 3] = ["\"main\"", "origin/main", "heads/main"];

/// The files that may, below `crates/`, by what they name so. The branch of the company's own repository is
/// `co_core::company::MAIN`, the default branch of any other what `co_github::FoundRepo` finds.
const NAMES_MAIN: [(&str, &[&str]); 6] = [
    (
        "what the branch of the company's own repository is called where its settings name none",
        &["co-core/src/company.rs"],
    ),
    (
        "the branch that `co` itself is built from",
        &[
            "co-changes/src/number.rs",
            "co-cli/src/provenance.rs",
            "co-github/src/github/commit.rs",
        ],
    ),
    (
        "Rust's own `main`",
        &[
            "co-callers/src/build.rs",
            "co-callers/src/lints/uncalled.rs",
            "co-callers/src/picks.rs",
            "co-run/src/away/macos.rs",
        ],
    ),
    (
        "a folder or a repository that `co` makes",
        &[
            "co-cli/src/cmd/daemon/compiler.rs",
            "co-run/src/copies.rs",
            "co-stranger/src/stranger.rs",
        ],
    ),
    (
        "the key of a settings row that holds the branch",
        &["co-cli/src/cmd/init.rs"],
    ),
    (
        "a repository that a test makes",
        &["co-fixtures/src/github.rs", "co-fixtures/src/knowledge.rs"],
    ),
];

/// A lint table: each tool's lints by name, each with its level, or its level and priority.
type LintTable = BTreeMap<String, BTreeMap<String, Lint>>;

/// A lint in a `Cargo.toml`: its level, alone or with a priority.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
enum Lint {
    Level(Level),
    Ranked { level: Level, priority: i8 },
}

impl Lint {
    fn level(&self) -> Level {
        match self {
            Lint::Level(level) | Lint::Ranked { level, .. } => *level,
        }
    }
}

/// How the compiler takes a lint.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    Allow,
    Warn,
    Deny,
    Forbid,
}

/// A crate's `[lints]`: the workspace's, or a table of its own.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(untagged)]
enum Lints {
    Workspace { workspace: bool },
    Own(LintTable),
}

/// The part of a crate's `Cargo.toml` the lint check reads.
#[derive(Deserialize)]
struct CrateLints {
    lints: Option<Lints>,
}

/// The part of the workspace's `Cargo.toml` the lint check reads.
#[derive(Deserialize)]
struct WorkspaceLints {
    workspace: SharedLints,
}

/// `[workspace.lints]`.
#[derive(Deserialize)]
struct SharedLints {
    lints: LintTable,
}

/// The part of a crate's `Cargo.toml` that says which programs cargo makes of its library.
#[derive(Deserialize)]
struct Targets {
    lib: Option<Library>,
}

/// A crate's `[lib]`.
#[derive(Deserialize)]
struct Library {
    /// Whether it holds benches: cargo takes it so where this is missing.
    bench: Option<bool>,
}

/// A crate's `[package.metadata.co]`.
#[derive(Debug, Deserialize)]
struct Manifest {
    co: Place,
}

/// Where a crate sits in the layer table.
#[derive(Debug, Clone, Copy, Deserialize)]
struct Place {
    layer: u8,
    /// The crate holds test drivers, which any crate's tests may use.
    #[serde(default)]
    harness: bool,
    /// The crate leaves the workspace's `unsafe_code = "forbid"`.
    #[serde(default)]
    unsafe_allowed: bool,
    /// The most lines its source may have; none for a crate that may grow.
    lines: Option<usize>,
}

impl Place {
    /// Whether a crate here may depend on a crate at `theirs` with a dependency of `kind`.
    fn reaches(self, theirs: Place, kind: DependencyKind) -> bool {
        theirs.layer < self.layer
            || (kind == DependencyKind::Development && theirs.harness)
    }

    /// The lints a crate here builds with: the workspace's; or, marked `unsafe_allowed`, a table of its own with the
    /// workspace's lints but `unsafe_code`, an `unsafe` operation forbidden outside an `unsafe` block, and an
    /// `unsafe` block forbidden without its `// SAFETY:` line, so no `allow` in the source lifts either.
    fn lints(self, workspace: &LintTable) -> Lints {
        if !self.unsafe_allowed {
            return Lints::Workspace { workspace: true };
        }
        let mut own = workspace.clone();
        let rust = own.entry("rust".into()).or_default();
        rust.remove("unsafe_code");
        rust.insert("unsafe_op_in_unsafe_fn".into(), Lint::Level(Level::Forbid));
        own.entry("clippy".into()).or_default().insert(
            "undocumented_unsafe_blocks".into(),
            Lint::Level(Level::Forbid),
        );
        Lints::Own(own)
    }
}

impl TryFrom<&Package> for Place {
    type Error = String;

    fn try_from(package: &Package) -> Result<Self, Self::Error> {
        Manifest::deserialize(&package.metadata)
            .map(|manifest| manifest.co)
            .map_err(|e| {
                format!(
                    "{} names no `[package.metadata.co] layer`: {e}",
                    package.name
                )
            })
    }
}

/// The workspace's crates, as `cargo metadata` reads their manifests.
struct Workspace(Metadata);

impl Workspace {
    fn read() -> Result<Self, cargo_metadata::Error> {
        Workspace::at(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/Cargo.toml"
        )))
    }

    /// The workspace of the manifest at `manifest`.
    fn at(manifest: &Path) -> Result<Self, cargo_metadata::Error> {
        MetadataCommand::new()
            .manifest_path(manifest)
            .no_deps()
            .exec()
            .map(Self)
    }

    /// Each crate by name, with its place or why it has none.
    fn places(&self) -> BTreeMap<String, Result<Place, String>> {
        self.0
            .workspace_packages()
            .into_iter()
            .map(|package| (package.name.to_string(), Place::try_from(package)))
            .collect()
    }

    /// Each dependency of a crate on another crate of its own layer or a higher one, but a test's on a harness. A
    /// crate's dev-dependency on itself switches on its own features for its tests, and is no edge.
    fn upward(&self) -> Vec<String> {
        let places: BTreeMap<String, Place> = self
            .places()
            .into_iter()
            .filter_map(|(name, place)| Some((name, place.ok()?)))
            .collect();
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            let Some(own) = places.get(package.name.as_str()) else {
                continue;
            };
            for dependency in &package.dependencies {
                if dependency.name != package.name.as_str()
                    && let Some(theirs) = places.get(&dependency.name)
                    && !own.reaches(*theirs, dependency.kind)
                {
                    found.push(format!(
                        "{} (layer {}) depends on {} (layer {})",
                        package.name, own.layer, dependency.name, theirs.layer
                    ));
                }
            }
        }
        found
    }

    /// `[workspace.lints]`, from the workspace's `Cargo.toml`.
    fn lints(&self) -> Result<LintTable, Box<dyn Error>> {
        let text = fs::read_to_string(self.0.workspace_root.join("Cargo.toml"))?;
        Ok(toml::from_str::<WorkspaceLints>(&text)?.workspace.lints)
    }

    /// The crates marked `unsafe_allowed`.
    fn unsafe_allowed(&self) -> Vec<String> {
        self.places()
            .into_iter()
            .filter_map(|(name, place)| place.ok()?.unsafe_allowed.then_some(name))
            .collect()
    }

    /// Each crate whose `[lints]` is not the one its place sets.
    fn unlinted(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let workspace = self.lints()?;
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            let wanted = Place::try_from(package)?.lints(&workspace);
            let lints = toml::from_str::<CrateLints>(&fs::read_to_string(
                &package.manifest_path,
            )?)?
            .lints;
            if lints.as_ref() != Some(&wanted) {
                found.push(format!("{}: {lints:?}, not {wanted:?}", package.name));
            }
        }
        Ok(found)
    }

    /// The crates that name the most lines their source may have.
    fn bounded(&self) -> Vec<String> {
        self.places()
            .into_iter()
            .filter_map(|(name, place)| place.ok()?.lines.map(|_| name))
            .collect()
    }

    /// Each crate whose source has more lines than its manifest allows.
    fn outgrown(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            let Some(most) = Place::try_from(package)?.lines else {
                continue;
            };
            let mut lines = 0;
            for file in Workspace::sources(package, "src")? {
                lines += fs::read_to_string(file)?.lines().count();
            }
            if lines > most {
                found.push(format!(
                    "{}: {lines} lines, at most {most}: move what only some crates use to a crate above it, or raise \
                     the bound to the next full thousand",
                    package.name
                ));
            }
        }
        Ok(found)
    }

    /// The Rust files under the `folder` of `package`; none where it has no such folder.
    fn sources(package: &Package, folder: &str) -> Result<Vec<PathBuf>, Box<dyn Error>> {
        let mut found = Vec::new();
        let mut folders = vec![
            package
                .manifest_path
                .with_file_name(folder)
                .into_std_path_buf(),
        ];
        folders.retain(|folder| folder.is_dir());
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder)? {
                let path = entry?.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    found.push(path);
                }
            }
        }
        Ok(found)
    }

    /// Each name that test programs of more than one crate have, with those crates.
    fn shared_test_names(&self) -> Vec<String> {
        let mut crates: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for package in self.0.workspace_packages() {
            for target in package.targets.iter().filter(|target| target.is_test()) {
                crates
                    .entry(&target.name)
                    .or_default()
                    .push(package.name.as_str());
            }
        }
        let shared = crates.into_iter().filter(|(_, crates)| crates.len() > 1);
        shared
            .map(|(test, crates)| format!("{test}: {}", crates.join(", ")))
            .collect()
    }

    /// The test programs of each crate beside the one of its folder, each `<crate>: <program>`, in the order of names.
    fn programs_apart(&self) -> Vec<String> {
        let mut apart = Vec::new();
        for package in self.0.workspace_packages() {
            let mut tests: Vec<&Target> = package
                .targets
                .iter()
                .filter(|target| target.is_test())
                .collect();
            if let Some(own) = tests
                .iter()
                .position(|test| test.src_path.ends_with("main.rs"))
            {
                tests.remove(own);
            }
            apart.extend(
                tests
                    .iter()
                    .map(|test| format!("{}: {}", package.name, test.name)),
            );
        }
        apart.sort();
        apart
    }

    /// Each line that marks a test under the `src/` of a crate with a library or binary there set `test = false`:
    /// cargo builds no test program for that target, so its tests never run, and no lint names them.
    fn unrun_tests(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            let src = package.manifest_path.with_file_name("src");
            let untested =
                |target: &Target| !target.test && target.src_path.starts_with(&src);
            if !package.targets.iter().any(untested) {
                continue;
            }
            found.extend(self.lines_where(package, |line| {
                let line = line.trim_start();
                line.starts_with("#[test]") || line.starts_with("#[tokio::test")
            })?);
        }
        Ok(found)
    }

    /// The crates whose library does not say `bench = false`: with `--all-targets` cargo then checks all of it once more, as a
    /// program of benches, which none of them has.
    fn checked_twice(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            if !package.targets.iter().any(Target::is_lib) {
                continue;
            }
            let manifest = fs::read_to_string(&package.manifest_path)?;
            let Targets { lib } = toml::from_str(&manifest)?;
            if lib.is_none_or(|lib| lib.bench != Some(false)) {
                found.push(package.name.to_string());
            }
        }
        Ok(found)
    }

    /// Each test for macOS alone, or module of such, that stands in none of the [`MAC_TESTS`], as `<path>:<line>`.
    fn mac_tests_elsewhere(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            let tests = package.manifest_path.with_file_name("tests");
            for path in Workspace::sources(package, "tests")? {
                let modules = path.strip_prefix(&tests)?.with_extension("");
                if modules.iter().any(Workspace::is_for_mac) {
                    continue;
                }
                let shown = path.strip_prefix(&self.0.workspace_root)?.display();
                let text = fs::read_to_string(&path)?;
                let lines = Workspace::mac_tests(&text).into_iter();
                found.extend(lines.map(|at| format!("{shown}:{at}")));
            }
        }
        found.sort();
        Ok(found)
    }

    /// Whether `module` is one of the [`MAC_TESTS`].
    fn is_for_mac(module: &OsStr) -> bool {
        MAC_TESTS.iter().any(|one| module == *one)
    }

    /// The lines of `text` that begin a test for macOS alone, a module of another name than the [`MAC_TESTS`] that only macOS
    /// compiles, or a test inside one of the [`MAC_TESTS`] written in `text` itself: the Mac finds a program by its files.
    fn mac_tests(text: &str) -> Vec<usize> {
        let (mut mac, mut test) = (false, false);
        let mut found = Vec::new();
        // How far the module of the [`MAC_TESTS`] that is open here stands in.
        let mut inside = None;
        for (at, whole) in text.lines().enumerate() {
            let line = whole.trim_start();
            let indent = whole.len() - line.len();
            if line == "}" && inside == Some(indent) {
                inside = None;
            }
            if line.starts_with("#[") {
                mac |= line.starts_with("#[cfg(")
                    && line.contains("target_os = \"macos\"")
                    && !line.contains("not(");
                test |= line.starts_with("#[test]");
                continue;
            }
            if line.starts_with("//") {
                continue;
            }
            let item = line.strip_prefix("pub(crate) ").unwrap_or(line);
            let module = item.strip_prefix("mod ").map(|name| {
                let end = name.find([';', ' ']).unwrap_or(name.len());
                OsStr::new(&name[..end])
            });
            let is_for_mac = module.map(Workspace::is_for_mac);
            if mac && (test || is_for_mac == Some(false)) || test && inside.is_some() {
                found.push(at + 1);
            }
            if is_for_mac == Some(true) && line.ends_with('{') {
                inside = Some(indent);
            }
            (mac, test) = (false, false);
        }
        found
    }

    /// Each line under the `src/` of `package` that `breaks` a rule, as `<path>:<line>`.
    fn lines_where(
        &self,
        package: &Package,
        breaks: impl Fn(&str) -> bool,
    ) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for path in Workspace::sources(package, "src")? {
            let shown = path.strip_prefix(&self.0.workspace_root)?.display();
            let text = fs::read_to_string(&path)?;
            let lines = text.lines().enumerate().filter(|(_, line)| breaks(line));
            found.extend(lines.map(|(at, _)| format!("{shown}:{}", at + 1)));
        }
        Ok(found)
    }

    /// Each line of a crate's source that shows an item to some modules of its crate alone.
    fn half_shown(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            found.extend(self.lines_where(package, |line| {
                line.contains("pub(super)") || line.contains("pub(in ")
            })?);
        }
        Ok(found)
    }

    /// What stands before the bracket that closes the call `given` goes on with; the whole line where it closes later.
    fn argument(given: &str) -> &str {
        let mut open = 0;
        let end = given.find(|letter| {
            open += i32::from(letter == '(') - i32::from(letter == ')');
            open < 0
        });
        &given[..end.unwrap_or(given.len())]
    }

    /// Each line of a crate's source that switches a repository's hooks or programs off by itself.
    fn own_switches(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            found.extend(self.lines_where(package, |line| {
                [
                    "\"core.hooksPath=/",
                    "\"core.fsmonitor=",
                    "\"--attr-source=",
                ]
                .iter()
                .any(|switch| line.contains(switch))
            })?);
        }
        let shared = "crates/co-core/src/process/run.rs:";
        found.retain(|line| !line.starts_with(shared));
        Ok(found)
    }

    /// Each file of a crate's source that names the branch `main` by hand, but in a comment.
    fn main_by_hand(&self) -> Result<BTreeSet<String>, Box<dyn Error>> {
        let mut found = BTreeSet::new();
        for package in self.0.workspace_packages() {
            let lines = self.lines_where(package, |line| {
                !line.trim_start().starts_with("//")
                    && MAIN.iter().any(|named| line.contains(named))
            })?;
            let files = lines.iter().filter_map(|line| line.rsplit_once(':'));
            found.extend(files.map(|(file, _)| file.to_owned()));
        }
        Ok(found)
    }

    /// The names of the fields of the log's line that `given`, what follows its opening bracket, writes.
    fn log_fields(given: &str) -> BTreeSet<&str> {
        // Its words come last, and only they and a field's value stand in quotes.
        let (mut names, mut rest) = (BTreeSet::new(), given.trim_start());
        while !rest.starts_with(['"', ')']) {
            let (mut open, mut quoted) = (0, false);
            let end = rest.find(|letter| {
                quoted ^= letter == '"';
                open += i32::from(!quoted && letter == '(');
                open -= i32::from(!quoted && letter == ')');
                open < 0 || open == 0 && !quoted && letter == ','
            });
            let (field, after) = rest.split_at(end.unwrap_or(rest.len()));
            let name = field.split('=').next().unwrap_or(field);
            names.insert(name.trim().trim_start_matches(['%', '?']));
            rest = after.trim_start_matches(',').trim_start();
            if rest.is_empty() {
                break;
            }
        }
        names
    }

    /// Each error line of `text` that has another before it with fields of the same names, by its line and those names.
    fn alike_in(text: &str) -> Vec<String> {
        let mut before = BTreeSet::new();
        let lines = text.match_indices("tracing::error!(");
        lines
            .filter_map(|(at, written)| {
                let names = Workspace::log_fields(&text[at + written.len()..]);
                let line = text[..at].matches('\n').count() + 1;
                let told = format!("{line}: {names:?}");
                (!before.insert(names)).then_some(told)
            })
            .collect()
    }

    /// The same of each file of a crate's source.
    fn errors_alike(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            for path in Workspace::sources(package, "src")? {
                let shown = path.strip_prefix(&self.0.workspace_root)?.display();
                let alike = Workspace::alike_in(&fs::read_to_string(&path)?);
                found.extend(alike.iter().map(|line| format!("{shown}:{line}")));
            }
        }
        Ok(found)
    }

    /// Each line of a crate's source that makes a refusal of the bare words of a value by hand.
    fn refused_by_hand(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let mut found = Vec::new();
        for package in self.0.workspace_packages() {
            found.extend(self.lines_where(package, |line| {
                let bare =
                    |given: &str| Workspace::argument(given).ends_with(".to_string()");
                let hands_on =
                    line.contains("| Refusal::of(") && !line.contains("|| Refusal::of(");
                hands_on || line.split("Refusal::new(").skip(1).any(bare)
            })?);
        }
        Ok(found)
    }
}

/// GitHub runs these tests on every pull request by the name of this module, and a name that no test has passes there.
/// Break: name the module otherwise.
#[test]
fn github_finds_these_tests_by_the_name_of_their_module() {
    assert_eq!(module_path!(), "lints::layers");
}

#[test]
fn every_crate_names_its_layer() -> Result<(), Box<dyn Error>> {
    let unplaced: Vec<String> = Workspace::read()?
        .places()
        .into_values()
        .filter_map(Result::err)
        .collect();
    assert_eq!(unplaced, Vec::<String>::new());
    Ok(())
}

#[test]
fn every_crate_depends_only_on_lower_layers() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.upward(), Vec::<String>::new());
    Ok(())
}

/// A crate's dev-dependency on itself is no edge; another crate's on it, at its own layer, is.
/// Break: count a crate's dependency on itself, and `a`'s own line joins `b`'s.
#[test]
fn a_crate_s_dev_dependency_on_itself_is_no_upward_edge() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let manifest = |crate_name: &str, dependency: &str| {
        format!(
            "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [package.metadata.co]\nlayer = 1\n\n[features]\ntest-helpers = []\n\n{dependency}"
        )
    };
    for (crate_name, dependency) in [
        (
            "a",
            "[dev-dependencies]\na = { path = \".\", features = [\"test-helpers\"] }\n",
        ),
        ("b", "[dependencies]\na = { path = \"../a\" }\n"),
    ] {
        fs::create_dir_all(root.path().join(crate_name).join("src"))?;
        fs::write(root.path().join(crate_name).join("src/lib.rs"), "")?;
        fs::write(
            root.path().join(crate_name).join("Cargo.toml"),
            manifest(crate_name, dependency),
        )?;
    }
    fs::write(
        root.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"3\"\n",
    )?;
    let workspace = Workspace::at(&root.path().join("Cargo.toml"))?;
    assert_eq!(workspace.upward(), ["b (layer 1) depends on a (layer 1)"]);
    Ok(())
}

#[test]
fn the_workspace_forbids_unsafe_code() -> Result<(), Box<dyn Error>> {
    let lints = Workspace::read()?.lints()?;
    let unsafe_code = lints.get("rust").and_then(|rust| rust.get("unsafe_code"));
    assert_eq!(unsafe_code.map(Lint::level), Some(Level::Forbid));
    Ok(())
}

#[test]
fn co_sys_alone_is_marked_unsafe_allowed() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.unsafe_allowed(), ["co-sys"]);
    Ok(())
}

#[test]
fn every_crate_takes_the_workspace_lints_but_the_one_marked_unsafe_allowed()
-> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.unlinted()?, Vec::<String>::new());
    Ok(())
}

/// A change of `co-core` builds every other crate again, so what only some of them use stands in a crate above it.
/// Break: take `lines` out of its manifest, or set it to 100.
#[test]
fn co_core_alone_is_bounded_and_keeps_its_bound() -> Result<(), Box<dyn Error>> {
    let workspace = Workspace::read()?;
    assert_eq!(workspace.bounded(), ["co-core"]);
    assert_eq!(workspace.outgrown()?, Vec::<String>::new());
    Ok(())
}

/// Break: leave `license.workspace` out of one crate.
#[test]
fn every_crate_carries_the_licence() -> Result<(), Box<dyn Error>> {
    let Workspace(workspace) = Workspace::read()?;
    let packages = workspace.workspace_packages();
    let others = packages
        .iter()
        .filter(|package| package.license.as_deref() != Some("FSL-1.1-ALv2"));
    let others: Vec<&str> = others.map(|package| package.name.as_str()).collect();
    assert_eq!(others, Vec::<&str>::new());
    Ok(())
}

#[test]
fn a_target_that_builds_no_test_program_holds_no_test() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.unrun_tests()?, Vec::<String>::new());
    Ok(())
}

/// Break: leave `bench = false` out of the `[lib]` of one crate.
#[test]
fn each_library_is_checked_once() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.checked_twice()?, Vec::<String>::new());
    Ok(())
}

/// An item is its module's own, its crate's (`pub(crate)`) or everybody's (`pub`).
/// Break: write `pub(super)` before one item of any crate.
#[test]
fn an_item_is_shown_to_its_whole_crate_or_to_nobody() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.half_shown()?, Vec::<String>::new());
    Ok(())
}

/// Break: write `.map_err(|error| Refusal::new(error.to_string()))` before a `?` of any crate.
#[test]
fn an_error_becomes_a_refusal_in_one_way() -> Result<(), Box<dyn Error>> {
    assert_eq!(
        Workspace::read()?.refused_by_hand()?,
        Vec::<String>::new(),
        "write `impl Refuses for` the error where its words say enough, else a refusal that names what failed",
    );
    Ok(())
}

/// The look at a new version knows an error by its module and the names of its fields: of two alike, a new one hides behind
/// one that came before.
/// Break: take `holds_save` out of its line in `dockerkeep.rs`, and `power` out of another.
#[test]
fn two_errors_of_one_file_differ_in_the_names_of_their_fields()
-> Result<(), Box<dyn Error>> {
    assert_eq!(
        Workspace::read()?.errors_alike()?,
        Vec::<String>::new(),
        "give each a field that names what is lost, such as `slack_door = \"shut\"`",
    );
    Ok(())
}

/// `cargo test --workspace --test <program>` builds the crates as every other run of the workspace does, and runs one
/// program only where no other has its name.
/// Break: name `co-sys`'s `new_session.rs` `session.rs`, as `co-session`'s program is.
#[test]
fn every_test_program_has_a_name_of_its_own() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.shared_test_names(), Vec::<String>::new());
    Ok(())
}

/// Break: move a crate's test file beside its folder of tests.
#[test]
fn a_crate_s_tests_are_one_program_but_for_those_named() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.programs_apart(), APART);
    Ok(())
}

/// `a` turns its library's test program off, `b` does not; each marks a test in a module of its library.
/// Break: read `src/lib.rs` alone, and the test in `a`'s module goes unnamed.
#[test]
fn a_test_in_a_library_without_a_test_program_is_named() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    for (crate_name, library) in [("a", "[lib]\ntest = false\n"), ("b", "")] {
        let folder = root.path().join(crate_name);
        fs::create_dir_all(folder.join("src/parts"))?;
        fs::write(folder.join("src/lib.rs"), "mod parts;\n")?;
        fs::write(folder.join("src/parts/mod.rs"), "#[test]\nfn holds() {}\n")?;
        fs::write(
            folder.join("Cargo.toml"),
            format!(
                "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n{library}"
            ),
        )?;
    }
    fs::write(
        root.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"3\"\n",
    )?;
    let workspace = Workspace::at(&root.path().join("Cargo.toml"))?;
    assert_eq!(workspace.unrun_tests()?, ["a/src/parts/mod.rs:1"]);
    Ok(())
}

/// The daemon's Mac runs the tests of these modules alone, and no other system compiles a test for macOS. Break: write a test
/// for macOS alone beside the others of its file.
#[test]
fn each_test_for_macos_alone_stands_where_it_is_run() -> Result<(), Box<dyn Error>> {
    assert_eq!(
        Workspace::read()?.mac_tests_elsewhere()?,
        Vec::<String>::new(),
        "move it to a module `macos` in a file of its own, or to `sandbox` where it starts one",
    );
    Ok(())
}

/// A change of these starts the tests for macOS alone. Breaks: rename one of them, and its changes start none; or say in a file
/// that is not listed what a fence lets through.
#[test]
fn the_code_that_the_tests_for_macos_answer_for_is_listed() -> Result<(), Box<dyn Error>>
{
    let workspace = Workspace::read()?;
    let root = &workspace.0.workspace_root;
    let gone = MAC_TESTED.iter().filter(|path| !root.join(path).exists());
    assert_eq!(gone.collect::<Vec<_>>(), Vec::<&&str>::new());
    let mut unlisted = Vec::new();
    for package in workspace.0.workspace_packages() {
        for path in Workspace::sources(package, "src")? {
            let shown = path.strip_prefix(root)?;
            let text = fs::read_to_string(&path)?;
            let opens = ["May {", "Fence::around("];
            if opens.iter().any(|word| text.contains(word))
                && !MAC_TESTED.iter().any(|listed| shown.starts_with(listed))
            {
                unlisted.push(shown.display().to_string());
            }
        }
    }
    assert_eq!(unlisted, Vec::<String>::new(), "name it in `MAC_TESTED`");
    Ok(())
}

/// Breaks: read the attributes in one order alone; pass over a module of a file of its own, or a test inside a module `macos`
/// of this file; or name what is no test, or runs elsewhere too.
#[test]
fn a_test_for_macos_alone_is_told_by_its_attributes() {
    let mac = "#[cfg(target_os = \"macos\")]\n";
    for (item, is_one) in [
        (format!("{mac}#[test]\nfn lists() {{}}\n"), true),
        (format!("#[test]\n{mac}fn lists() {{}}\n"), true),
        (format!("{mac}mod speech;\n"), true),
        (format!("{mac}pub(crate) mod speech {{\n"), true),
        (format!("{mac}mod macos;\n"), false),
        (format!("{mac}mod sandbox {{\n"), false),
        (
            "mod macos {\n    #[test]\n    fn lists() {}\n}\n".to_owned(),
            true,
        ),
        (
            "mod macos {\n    mod daemon;\n}\n#[test]\nfn lists() {}\n".to_owned(),
            false,
        ),
        (
            format!("{mac}use std::fs;\n#[test]\nfn lists() {{}}\n"),
            false,
        ),
        (format!("{mac}fn helps() {{}}\n"), false),
        (
            "#[cfg(not(target_os = \"macos\"))]\n#[test]\nfn lists() {}\n".to_owned(),
            false,
        ),
    ] {
        assert_eq!(!Workspace::mac_tests(&item).is_empty(), is_one, "{item}");
    }
}

/// Break: write `origin/main` in a file that reads a repository of anybody, or leave one in the list that names it no more.
#[test]
fn no_repository_s_default_branch_is_taken_for_main() -> Result<(), Box<dyn Error>> {
    let files = NAMES_MAIN.iter().flat_map(|(_, files)| *files);
    let named: BTreeSet<String> = files.map(|file| format!("crates/{file}")).collect();
    assert_eq!(
        Workspace::read()?.main_by_hand()?,
        named,
        "ask `co_github::FoundRepo` or `GitDir::origin_main` which branch is the default one",
    );
    Ok(())
}

/// `co_core::Command::STEADY` holds the switches, and `steady_git` runs with them. Break: write one beside a call of git.
#[test]
fn the_switches_of_a_steady_git_stand_in_one_list() -> Result<(), Box<dyn Error>> {
    assert_eq!(Workspace::read()?.own_switches()?, Vec::<String>::new());
    Ok(())
}
