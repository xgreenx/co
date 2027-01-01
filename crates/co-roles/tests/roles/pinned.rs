//! A personality remote with one commit, and a company checkout pinned to it, holding the
//! sample templates and its own origin, so a fetch for a commit it lacks runs and finds nothing, as on GitHub.

use std::{
    fs,
    os::unix::fs::{
        PermissionsExt,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_core::{
    Build,
    Sha,
};
use co_fixtures::{
    Prepared,
    github::Repo,
    roles::{
        ORG,
        REVIEWER,
        ROLES,
        THINKING,
    },
};
use co_github::{
    Git,
    GitReads,
    PinState,
};
use co_roles::roles::{
    Catalog,
    Checkout,
    Compose,
    EXPORT,
    KEEP,
    PROMPTS,
    Pass,
    Personality,
    PinStateError,
    Roles,
    Served,
};
use tempfile::TempDir;

use super::fixture::Outcome;

/// The commit the fixture's `build/roles.toml` names, which each company replaces with its remote's.
const FIXTURE_PIN: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// `agents/CORE.md` at the remote's first commit.
pub(crate) const CORE: &str = "# Core\n\n- **LN-59** Answer first.\n";

/// Whether a task pin is on origin's main, as `co roles` reads it.
pub(crate) fn merged(root: &Path, commit: &Sha) -> Result<PinState, PinStateError> {
    Ok(Git::new("git").pin_state(root, commit)?)
}

/// A personality remote and a company checkout pinned to it.
pub(crate) struct Pinned {
    folder: TempDir,
    /// The personality repository.
    pub(crate) remote: PathBuf,
    /// The company checkout.
    pub(crate) root: PathBuf,
    /// The personality commit `build/roles.toml` pins.
    pub(crate) commit: String,
}

impl Pinned {
    /// A remote with one commit, and a company on branch `main` pinned to it with the developer's and the reviewer's
    /// roles.
    pub(crate) fn open() -> Outcome<Pinned> {
        static PERSONALITY: Prepared = Prepared::new("personality", |remote| {
            for (path, text) in [
                ("README.md", "# personality\n"),
                ("agents/CORE.md", CORE),
                ("agents/developer.md", "# Developer\n\nTests first.\n"),
                ("agents/reviewer.md", "# Reviewer\n\nVerify each finding.\n"),
                ("roles/THINKING.md", THINKING),
                ("roles/HABITS.md", "# Habits\n"),
                ("raw/history/big.json", "{}\n"),
            ] {
                remote.join(path).write(text)?;
            }
            remote.init("main");
            remote.commit_paths(&["."], "cards");
            Ok(())
        });
        let folder = TempDir::new()?;
        let remote = folder.path().join("personality");
        PERSONALITY.copy(&remote)?;
        let commit = remote.head();
        let root = folder.path().join("company");
        root.join("docs/org.md").write(ORG)?;
        let company = Pinned {
            folder,
            remote,
            root,
            commit,
        };
        company.roles(true)?;
        let templates = Build::compiled().path().join("templates");
        let copied = Command::new("cp")
            .arg("-R")
            .arg(&templates)
            .arg(company.root.join("build"))
            .status()?;
        if !copied.success() {
            return Err(format!("cp -R {}: {copied}", templates.display()).into());
        }
        company.root.init("main");
        let origin = company.root.display().to_string();
        company.root.run(&["remote", "add", "origin", &origin]);
        Ok(company)
    }

    /// The same company with the texts in its own repository and no pin, and no `origin` that anything could come from.
    pub(crate) fn unpinned() -> Outcome<Pinned> {
        let company = Pinned::open()?;
        for folder in ["agents", "roles"] {
            let copied = Command::new("cp")
                .arg("-R")
                .arg(company.remote.join(folder))
                .arg(&company.root)
                .status()?;
            assert!(copied.success(), "{folder}");
        }
        let pin = format!(
            "repo = \"ada/personality\"\ncommit = \"{}\"\n",
            company.commit
        );
        company.edit_roles(&pin, "")?;
        company
            .root
            .commit_paths(&["agents", "roles", "build", "docs"], "texts");
        fs::remove_dir_all(&company.remote)?;
        Ok(company)
    }

    /// The temporary folder holding the remote and the company.
    pub(crate) fn tmp(&self) -> &Path {
        self.folder.path()
    }

    /// The company's keep list and exports.
    pub(crate) fn checkout(&self) -> Checkout {
        Checkout(self.root.clone())
    }

    /// `build/roles.toml` pinned at [`Pinned::commit`], with the reviewer's role when `reviewer`.
    pub(crate) fn roles(&self, reviewer: bool) -> Outcome {
        let roles = match reviewer {
            true => format!("{ROLES}\n{REVIEWER}"),
            false => ROLES.to_owned(),
        };
        self.toml().write(&roles.replace(FIXTURE_PIN, &self.commit))
    }

    /// `build/roles.toml` with `from` replaced by `to`.
    pub(crate) fn edit_roles(&self, from: &str, to: &str) -> Outcome {
        let text = fs::read_to_string(self.toml())?;
        Ok(fs::write(self.toml(), text.replace(from, to))?)
    }

    fn toml(&self) -> PathBuf {
        self.root.join("build/roles.toml")
    }

    /// `build/roles.toml` pinned at `commit`.
    pub(crate) fn set_pin(&mut self, commit: &str) -> Outcome {
        self.edit_roles(&self.commit.clone(), commit)?;
        commit.clone_into(&mut self.commit);
        Ok(())
    }

    /// A new personality commit whose `agents/CORE.md` is `core`, pinned in `build/roles.toml`; returns it.
    pub(crate) fn bump(&mut self, core: &str) -> Outcome<String> {
        fs::write(self.remote.join("agents/CORE.md"), core)?;
        self.remote.run(&["commit", "-qam", "revise"]);
        let commit = self.remote.head();
        self.set_pin(&commit)?;
        Ok(commit)
    }

    /// Generates the agents at the current pin and commits the company; returns the company's commit.
    pub(crate) fn commit_company(&self, message: &str) -> Outcome<String> {
        let catalog = self.catalog()?;
        let personality = self.personality(&catalog);
        personality.sync()?;
        self.compose(&catalog).write(&personality)?;
        self.root
            .commit_paths(&["build", "docs", ".claude"], message);
        Ok(self.root.head())
    }

    /// The company's catalog.
    pub(crate) fn catalog(&self) -> Outcome<Catalog> {
        Ok(Catalog::load(&Build::at(self.root.join("build")))?)
    }

    /// The texts the catalog names, pinned ones fetched from the remote.
    pub(crate) fn personality(&self, catalog: &Catalog) -> Personality {
        Personality::new(&self.root, catalog.texts.clone(), Some(self.url()))
            .expect("the version of the texts")
    }

    /// The composer of the company's files.
    pub(crate) fn compose<'c>(&'c self, catalog: &'c Catalog) -> Compose<'c> {
        Compose {
            root: &self.root,
            catalog,
        }
    }

    /// The remote as a fetch URL.
    pub(crate) fn url(&self) -> String {
        self.remote.display().to_string()
    }

    /// SessionStart's output in the company.
    pub(crate) fn hook(&self) -> String {
        Roles::hook(&self.root, &merged, Some(self.url()))
    }

    /// `co roles sync` with no pin: every export and prompts folder compared with its commit.
    pub(crate) fn verify(&self) -> Outcome<Served> {
        let personality = self.personality(&self.catalog()?);
        let roles = Roles {
            root: &self.root,
            personality: &personality,
            pin_state: &merged,
        };
        Ok(roles.serve(Pass::Verify)?)
    }

    /// The names in the company's `personality/`, sorted.
    pub(crate) fn exports(&self) -> Outcome<Vec<String>> {
        self.root.join(EXPORT).names()
    }

    /// The name of the one export of texts, and its file `path`.
    pub(crate) fn exported(&self, path: &str) -> Outcome<(String, String)> {
        let names = self.exports()?;
        let texts: Vec<&String> = names
            .iter()
            .filter(|name| *name != KEEP && !name.ends_with(PROMPTS))
            .collect();
        let [name] = texts[..] else {
            return Err(format!("not one export: {names:?}").into());
        };
        let file = self.root.join(EXPORT).join(name).join(path);
        Ok((name.clone(), fs::read_to_string(file)?))
    }

    /// A folder outside the checkout with a private file, a script and a role-named file.
    pub(crate) fn victim(&self) -> Outcome<PathBuf> {
        let victim = self.tmp().join("victim");
        fs::create_dir(&victim)?;
        for (name, text, mode) in [
            ("secret", "key\n", 0o600),
            ("run.sh", "#!/bin/sh\n", 0o755),
            ("developer.md", "mine\n", 0o644),
        ] {
            fs::write(victim.join(name), text)?;
            fs::set_permissions(victim.join(name), fs::Permissions::from_mode(mode))?;
        }
        Ok(victim)
    }
}

/// What a test reads and writes at a path.
pub(crate) trait Files {
    /// `text` at this path, its folders made.
    fn write(&self, text: &str) -> Outcome;

    /// The names in this folder, sorted.
    fn names(&self) -> Outcome<Vec<String>>;

    /// A link at this path to `target`.
    fn link_to(&self, target: &Path) -> Outcome;

    /// Fails unless this folder, a [`Pinned::victim`], holds its files' text and modes.
    fn untouched(&self) -> Outcome;
}

impl Files for Path {
    fn write(&self, text: &str) -> Outcome {
        if let Some(parent) = self.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(fs::write(self, text)?)
    }

    fn names(&self) -> Outcome<Vec<String>> {
        let mut names = fs::read_dir(self)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<Outcome<Vec<String>>>()?;
        names.sort();
        Ok(names)
    }

    fn link_to(&self, target: &Path) -> Outcome {
        Ok(symlink(target, self)?)
    }

    fn untouched(&self) -> Outcome {
        let mut found = Vec::new();
        for name in self.names()? {
            let path = self.join(&name);
            let mode = fs::symlink_metadata(&path)?.permissions().mode() & 0o777;
            found.push((name, fs::read_to_string(&path)?, mode));
        }
        let want = [
            ("developer.md", "mine\n", 0o644),
            ("run.sh", "#!/bin/sh\n", 0o755),
            ("secret", "key\n", 0o600),
        ]
        .map(|(name, text, mode)| (name.to_owned(), text.to_owned(), mode));
        assert_eq!(found, want);
        Ok(())
    }
}

/// A file gone from the export is still the commit's. Break: answer from the export alone, and the commit seems to hold
/// no such file.
#[test]
fn a_file_missing_from_the_export_is_still_held_by_its_commit() -> Outcome {
    let company = Pinned::open()?;
    let personality = company.personality(&company.catalog()?);
    personality.sync()?;
    assert!(personality.has("agents/CORE.md")?);
    fs::remove_file(personality.export.join("agents/CORE.md"))?;
    assert!(personality.has("agents/CORE.md")?);
    assert!(!personality.has("agents/none.md")?);
    Ok(())
}

/// The commit has one name for each file, and the export's folder would answer to more. Break: join a path to the export
/// with a `.`, a `..` or an empty part in it.
#[test]
fn a_path_that_git_does_not_name_a_file_by_is_not_looked_up_in_the_export() -> Outcome {
    let company = Pinned::open()?;
    let personality = company.personality(&company.catalog()?);
    personality.sync()?;
    fs::write(
        personality.export.with_file_name("outside.md"),
        "# Outside\n",
    )?;
    for path in [
        "agents/./CORE.md",
        "agents//CORE.md",
        "agents/../agents/CORE.md",
        "agents/../../outside.md",
    ] {
        assert!(!personality.has(path)?, "{path}");
        assert!(personality.read(path).is_err(), "{path}");
    }
    Ok(())
}
