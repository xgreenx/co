//! A checkout of the repository: which code of others its program holds, and the page with their licences.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use cargo_metadata::{
    Error as MetadataError,
    MetadataCommand,
};
use indexmap::{
    IndexMap,
    IndexSet,
};
use serde::Deserialize;
use thiserror::Error;
use toml::de::Error as TomlError;

use crate::{
    html::{
        self,
        Unread,
    },
    package::{
        Package,
        grants,
    },
    table::{
        Elsewhere,
        Table,
    },
};

/// The table of the licences, by which a checkout is known.
const TABLE: &str = "licences/crates.toml";
/// The standard MIT text.
const MIT: &str = "mit.txt";
/// Where the toolchain tells the notices of Rust's library.
const LIBRARY: &str = "share/doc/rust/COPYRIGHT-library.html";

/// A text that the page has to hold and that was not found.
#[derive(Debug, Error)]
pub enum Missing {
    /// No folder from here up holds the table.
    #[error("no {TABLE} in {} or a folder above it", .0.display())]
    NoCheckout(PathBuf),
    /// A file or folder that can't be read.
    #[error("{}: {source}", .path.display())]
    File {
        /// Which one.
        path: PathBuf,
        /// What the system says.
        source: io::Error,
    },
    /// A table or a manifest of another shape.
    #[error("{}: {source}", .path.display())]
    Toml {
        /// Which one.
        path: PathBuf,
        /// What is wrong with it.
        source: Box<TomlError>,
    },
    /// A program that did not start, or ended with an error.
    #[error("`{command}` failed: {said}")]
    Failed {
        /// Its first words.
        command: String,
        /// What it wrote on standard error, or why it did not start.
        said: String,
    },
    /// What cargo tells of the packages.
    #[error(transparent)]
    Metadata(#[from] MetadataError),
    /// A target for which nothing of others is linked.
    #[error("cargo names no crate for {0}")]
    NoCrate(String),
    /// Crates without an accepted licence or its text, and lines of the table without a crate: one a line.
    #[error("{}", .0.join("\n"))]
    Texts(Vec<String>),
    /// The page of the toolchain.
    #[error("{}: {source}", .path.display())]
    Library {
        /// Where it lies.
        path: PathBuf,
        /// What is not read in it.
        source: Unread,
    },
}

impl Missing {
    pub(crate) fn at(path: &Path) -> impl FnOnce(io::Error) -> Missing {
        let path = path.to_owned();
        move |source| Missing::File { path, source }
    }
}

/// The manifest of clippy's own source.
#[derive(Deserialize)]
struct Manifest {
    package: ManifestPackage,
}

#[derive(Deserialize)]
struct ManifestPackage {
    name: String,
    version: String,
    license: String,
    repository: String,
}

/// A checkout of the repository.
#[derive(Clone, Debug)]
pub struct Checkout {
    root: PathBuf,
}

impl Checkout {
    /// The checkout that `folder` lies in.
    pub fn around(folder: &Path) -> Result<Checkout, Missing> {
        let root = folder.ancestors().find(|above| above.join(TABLE).is_file());
        let root = root
            .ok_or_else(|| Missing::NoCheckout(folder.into()))?
            .to_owned();
        Ok(Checkout { root })
    }

    /// The page with the licences of all code of others inside the program for `target`.
    pub fn page(&self, target: &str) -> Result<String, Missing> {
        let packages = self.packages(target)?;
        if packages.is_empty() {
            return Err(Missing::NoCrate(target.to_owned()));
        }
        let mut users: IndexMap<String, IndexSet<String>> = IndexMap::new();
        for (package, texts) in packages.iter().zip(self.texts(&packages)?) {
            for text in texts {
                users.entry(text).or_default().insert(package.to_string());
            }
        }
        let listed = packages.iter().map(|package| {
            let line = format!("{package}  {}  {}", package.license, package.repository);
            line.trim_end().to_owned()
        });
        let listed = listed.collect::<Vec<_>>().join("\n");
        let mut parts = vec![
            format!(
                "The `co` program for {target} contains the code of others listed here, under these licences.\n"
            ),
            section("Crates", &listed),
        ];
        for (text, by) in &users {
            let by: Vec<_> = by.iter().map(String::as_str).collect();
            parts.push(section(&format!("Licence of {}", by.join(", ")), text));
        }
        for package in &packages {
            let notices: Vec<_> = package.notices()?.into_iter().collect();
            if !notices.is_empty() {
                let title = format!("Notices in the sources of {package}");
                parts.push(section(&title, &notices.join("\n\n")));
            }
        }
        let title = "The MIT License, for notices above that name it without its text";
        parts.push(section(title, &self.beside(MIT)?));
        parts.push(section("Rust's standard library", &self.library()?));
        Ok(parts.join("\n"))
    }

    /// The crates of others inside the program, by name.
    fn packages(&self, target: &str) -> Result<Vec<Package>, Missing> {
        let mut found = self.linked(&self.root.join("Cargo.toml"), "co-cli", target)?;
        for manifest in self.clippies()? {
            found.extend(self.linked(&manifest, "co-clippy", target)?);
            // Its own crates share the texts at its root.
            let folder = manifest.with_file_name("source").join("src/tools/clippy");
            let Manifest { package } = toml_of(&folder.join("Cargo.toml"))?;
            found.push(Package {
                name: package.name,
                version: package.version,
                license: package.license,
                repository: package.repository,
                authors: Vec::new(),
                folder,
            });
        }
        found.sort_by_cached_key(ToString::to_string);
        found.dedup();
        Ok(found)
    }

    /// The manifest of each clippy that the program carries.
    fn clippies(&self) -> Result<Vec<PathBuf>, Missing> {
        let folder = self.root.join("clippy");
        let entries = match fs::read_dir(&folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Vec::new())
            }
            entries => entries.and_then(Iterator::collect::<Result<Vec<_>, _>>),
        };
        let entries = entries.map_err(Missing::at(&folder))?;
        let manifests = entries.iter().map(|entry| entry.path().join("Cargo.toml"));
        let mut manifests: Vec<_> =
            manifests.filter(|manifest| manifest.is_file()).collect();
        manifests.sort();
        Ok(manifests)
    }

    /// The crates of others inside what `package` of `manifest` builds.
    fn linked(
        &self,
        manifest: &Path,
        package: &str,
        target: &str,
    ) -> Result<Vec<Package>, Missing> {
        let path = manifest.to_string_lossy();
        let tree = self.ran(
            "cargo",
            &[
                "tree",
                "--locked",
                "--manifest-path",
                &path,
                "-p",
                package,
                "-e",
                "normal,no-proc-macro",
                "--target",
                target,
                "--prefix",
                "none",
                "--no-dedupe",
                "-f",
                "{p}",
            ],
        )?;
        let named = |line: &str| {
            let mut words = line.split(' ');
            Some((
                words.next()?.to_owned(),
                words.next()?.strip_prefix('v')?.to_owned(),
            ))
        };
        let names: IndexSet<_> = tree.lines().filter_map(named).collect();
        let told = MetadataCommand::new()
            .manifest_path(manifest)
            .current_dir(&self.root)
            .other_options(["--locked", "--filter-platform", target].map(str::to_owned))
            .exec()?;
        let ours = told.packages.into_iter().filter(|package| {
            let key = (package.name.to_string(), package.version.to_string());
            package.source.is_some() && names.contains(&key)
        });
        Ok(ours
            .map(|package| Package {
                folder: package.manifest_path.with_file_name("").into(),
                name: package.name.to_string(),
                version: package.version.to_string(),
                license: package.license.unwrap_or_default(),
                repository: package.repository.unwrap_or_default(),
                authors: package.authors,
            })
            .collect())
    }

    /// The licence texts of each of `packages`, each text once.
    fn texts(&self, packages: &[Package]) -> Result<Vec<IndexSet<String>>, Missing> {
        let mut table: Table = toml_of(&self.root.join(TABLE))?;
        let mut wrong: Vec<_> = packages
            .iter()
            .filter(|package| !table.accepted.contains(&package.license))
            .map(|package| {
                format!(
                    "{package} ({}): crates.toml accepts no licence '{}'",
                    package.repository, package.license
                )
            })
            .collect();
        let mut texts = Vec::with_capacity(packages.len());
        for package in packages {
            let mut own = package.texts()?;
            match (grants(&own), table.take(&package.to_string())) {
                (true, None) => {}
                (true, Some(_)) => wrong.push(format!(
                    "{package}: its package holds a licence text, so its line in crates.toml goes"
                )),
                (false, Some(Elsewhere::File(file))) => own.push(self.beside(&file)?),
                (false, Some(Elsewhere::Mit)) if package.license.contains("MIT") => {
                    own.push(package.mit(&self.beside(MIT)?));
                }
                (false, Some(Elsewhere::Mit)) => wrong.push(format!(
                    "{package}: crates.toml says MIT, its Cargo.toml says {}",
                    package.license
                )),
                (false, Some(Elsewhere::Crate(name))) => {
                    let other = packages.iter().rev().find(|other| other.name == name);
                    let other = other.filter(|other| other.repository == package.repository);
                    let others = other.map(Package::texts).transpose()?.unwrap_or_default();
                    if others.is_empty() {
                        wrong.push(format!(
                            "{package}: {name} is no crate of its repository with a licence text"
                        ));
                    }
                    own.extend(others);
                }
                (false, None) => wrong.push(format!(
                    "{package} ({}, {}): no text of a licence in its package",
                    package.license, package.repository
                )),
            }
            texts.push(own.into_iter().collect());
        }
        let named =
            |licence: &String| packages.iter().any(|package| package.license == *licence);
        let mut unused: Vec<_> = table
            .accepted
            .iter()
            .filter(|licence| !named(licence))
            .cloned()
            .collect();
        unused.extend(table.left());
        unused.sort();
        wrong.extend(
            unused
                .iter()
                .map(|key| format!("{key}: in crates.toml, but not in the program")),
        );
        if wrong.is_empty() {
            Ok(texts)
        } else {
            Err(Missing::Texts(wrong))
        }
    }

    /// The text of `file`, which lies beside the table.
    fn beside(&self, file: &str) -> Result<String, Missing> {
        let path = self.root.join("licences").join(file);
        let text = fs::read_to_string(&path).map_err(Missing::at(&path))?;
        Ok(text.trim().to_owned())
    }

    /// The notices of Rust's own library.
    fn library(&self) -> Result<String, Missing> {
        let path =
            Path::new(self.ran("rustc", &["--print", "sysroot"])?.trim()).join(LIBRARY);
        let page = fs::read_to_string(&path).map_err(Missing::at(&path))?;
        html::text(&page).map_err(|source| Missing::Library { path, source })
    }

    /// What `program` prints, started in this checkout.
    fn ran(&self, program: &str, args: &[&str]) -> Result<String, Missing> {
        let failed = |said: String| Missing::Failed {
            command: format!("{program} {}", args.first().unwrap_or(&"")),
            said,
        };
        let done = Command::new(program)
            .args(args)
            .current_dir(&self.root)
            .output();
        let done = done.map_err(|error| failed(error.to_string()))?;
        if !done.status.success() {
            return Err(failed(
                String::from_utf8_lossy(&done.stderr).trim().to_owned(),
            ));
        }
        String::from_utf8(done.stdout).map_err(|error| failed(error.to_string()))
    }
}

fn section(title: &str, text: &str) -> String {
    let rule = "=".repeat(100);
    format!("{rule}\n{title}\n{rule}\n\n{text}\n")
}

/// What the file at `path` holds.
fn toml_of<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, Missing> {
    let text = fs::read_to_string(path).map_err(Missing::at(path))?;
    toml::from_str(&text).map_err(|source| Missing::Toml {
        path: path.to_owned(),
        source: Box::new(source),
    })
}
