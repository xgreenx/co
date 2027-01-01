//! What a push sends, read from the clone it leaves.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    path::Path,
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Env,
    Repo,
    RunError,
    SteadyGit,
    System,
    pattern,
};
use regex::Regex;

use super::{
    Counts,
    File,
    Finds,
    Names,
    NamesError,
    readings,
};

/// How long one git has: a first push of a branch reads all it adds.
const TIMEOUT: Duration = Duration::from_secs(60);
/// How the mode of a file begins, one that runs too; not that of a link.
const FILE: &str = "100";
/// The mode of a submodule, whose commit lies elsewhere.
const GITLINK: &str = "160000";

/// Who made an object, in its head.
static MADE: LazyLock<Regex> =
    pattern!(r"^(?<how>author|committer|tagger) (?<name>[^<>]*)<(?<address>[^<>]*)>");

/// The git that answers.
#[derive(Debug)]
pub(crate) struct Git {
    env: Env,
    /// Whether others may have written the clone's settings.
    steady: bool,
}

/// An object as `git cat-file --batch` gives it.
struct Object<'o> {
    sha: &'o str,
    kind: &'o str,
    held: &'o [u8],
}

/// What a file may hold though it is searched.
#[derive(Default)]
struct Passes {
    /// What its readers know already, by its path.
    public: BTreeMap<String, String>,
    /// Whether the marks of made-up credentials count.
    made_up: bool,
}

impl Passes {
    /// Of what goes to the company's own machine, whose readers know `public`.
    fn within(public: BTreeMap<String, String>) -> Passes {
        Passes {
            public,
            made_up: true,
        }
    }
}

impl Git {
    pub(crate) fn new(env: Env) -> Git {
        Git {
            env: env.real(),
            steady: false,
        }
    }

    /// The same over a clone whose settings others may have written: git fetches nothing that it lacks.
    pub(crate) fn steady(self) -> Git {
        Git {
            steady: true,
            ..self
        }
    }

    fn run(
        &self,
        clone: &Path,
        args: &[&str],
        input: impl Into<Vec<u8>>,
    ) -> Result<Done, RunError> {
        let command = Command::git(["--no-replace-objects"].iter().chain(args), TIMEOUT);
        let command = command.cwd(clone).env(self.env.clone()).input(input);
        match self.steady {
            true => SteadyGit::default().run(&command),
            false => System::default().run(&command),
        }
    }

    fn told(
        &self,
        clone: &Path,
        args: &[&str],
        input: impl Into<Vec<u8>>,
    ) -> Result<Vec<u8>, RunError> {
        Ok(self.run(clone, args, input)?.checked()?.stdout)
    }

    /// The user's own name and address, each none where they set none.
    pub(crate) fn user(&self) -> Result<[Option<String>; 2], RunError> {
        let of = [
            "config",
            "--global",
            "--null",
            "--get-regexp",
            r"^user\.(name|email)$",
        ];
        let told = String::from_utf8_lossy(&self.run(Path::new("."), &of, "")?.stdout)
            .into_owned();
        // Of a setting made twice the last counts.
        let last = |key: &str| {
            let of = told
                .split('\0')
                .rev()
                .find_map(|one| one.strip_prefix(key)?.strip_prefix('\n'));
            of.map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        Ok(["user.name", "user.email"].map(last))
    }

    /// The remotes of `clone` known to hold no more than `remote` does, its name or its address: `remote` itself, and each
    /// that git reads and pushes there alone. What git saw such a one hold, a push there sends no more.
    fn remotes(&self, clone: &Path, remote: &str) -> Result<BTreeSet<String>, RunError> {
        let there = Repo::of_remote(remote);
        let lies =
            |url: &str| url == remote || there.is_some() && Repo::of_remote(url) == there;
        let told = self.told(clone, &["remote", "-v"], "")?;
        // Each line is a name, a tab, an address, and in brackets what git does there.
        let mut remotes: BTreeMap<String, bool> = BTreeMap::new();
        for line in String::from_utf8_lossy(&told).lines() {
            let Some((name, rest)) = line.split_once('\t') else {
                continue;
            };
            let url = rest.rsplit_once(" (").map_or(rest, |(url, _)| url);
            *remotes.entry(name.to_owned()).or_insert(true) &= lies(url);
        }
        let known = remotes.into_iter().filter(|(_, lie)| *lie);
        let mut names: BTreeSet<String> = known.map(|(name, _)| name).collect();
        names.insert(remote.to_owned());
        Ok(names)
    }

    /// Each line and each path of the commit `base` in `clone` that holds one of `words`.
    fn lines_with(
        &self,
        clone: &Path,
        base: &str,
        words: &BTreeSet<&str>,
    ) -> Result<String, RunError> {
        // `:/` is the whole commit, also from a folder of the clone.
        let asks = "grep --no-color -h -I -F -f -";
        let mut asks: Vec<&str> = asks.split(' ').collect();
        asks.extend([base, "--", ":/"]);
        let asked: String = words.iter().map(|word| format!("{word}\n")).collect();
        let found = self.run(clone, &asks, asked)?;
        // 1 says that no line holds one.
        let mut told = match found.code {
            Some(1) => Vec::new(),
            _ => found.checked()?.stdout,
        };
        let paths = ["ls-tree", "-r", "-z", "--full-tree", "--name-only", base];
        for path in self.told(clone, &paths, "")?.split(|&byte| byte == 0) {
            told.push(b'\n');
            told.extend_from_slice(path);
        }
        Ok(String::from_utf8_lossy(&told).into_owned())
    }

    /// What each file that `commit` changes holds in the commit `base`, by its path; none for a link and what is no text.
    fn changed(
        &self,
        clone: &Path,
        base: &str,
        commit: &str,
    ) -> Result<BTreeMap<String, String>, NamesError> {
        let asks = "diff-tree -r --no-renames --raw --no-abbrev -z";
        let mut asks: Vec<&str> = asks.split(' ').collect();
        asks.extend([base, commit]);
        let told = self.told(clone, &asks, "")?;
        let told = String::from_utf8_lossy(&told);
        let mut shas = BTreeMap::new();
        let mut fields = told.split_terminator('\0');
        while let Some(meta) = fields.next() {
            // The mode there and here, the object there and here, and the status.
            let mut metas = meta.trim_start_matches(':').split(' ');
            let (Some(mode), Some(sha), Some(path)) =
                (metas.next(), metas.nth(1), fields.next())
            else {
                return Err(NamesError::Shape("list of changed files"));
            };
            if mode.starts_with(FILE) {
                shas.insert(path.to_owned(), sha.to_owned());
            }
        }
        let asked: String = shas.values().map(|sha| format!("{sha}\n")).collect();
        let held = self.told(clone, &["cat-file", "--batch"], asked)?;
        let mut rest = held.as_slice();
        let mut texts = BTreeMap::new();
        for (path, sha) in &shas {
            let held = Object::next(sha, &mut rest)?.held;
            if let Ok(text) = std::str::from_utf8(held) {
                texts.insert(path.clone(), text.to_owned());
            }
        }
        Ok(texts)
    }

    /// Whether `clone` holds the object `sha`.
    fn holds(&self, clone: &Path, sha: &str) -> Result<bool, RunError> {
        Ok(self.run(clone, &["cat-file", "-e", sha], "")?.succeeded())
    }
}

/// Whether `sha` stands for no object.
fn none(sha: &str) -> bool {
    sha.bytes().all(|byte| byte == b'0')
}

impl Names {
    /// What a push from `clone` to `remote`, a name or an address, sends beyond what the remote is known to hold. `lines` are
    /// git's to a `pre-push` hook, each a ref here, its commit, the ref there and that one's commit.
    pub fn push(
        &self,
        clone: &Path,
        remote: &str,
        lines: &str,
    ) -> Result<Finds, NamesError> {
        let mut finds = Finds::default();
        let known: Vec<String> = self
            .git
            .remotes(clone, remote)?
            .iter()
            .map(|name| format!("--remotes={name}"))
            .collect();
        for line in lines.lines() {
            let mut words = line.split_whitespace();
            let (Some(_), Some(new), Some(there), Some(old), None) = (
                words.next(),
                words.next(),
                words.next(),
                words.next(),
                words.next(),
            ) else {
                return Err(NamesError::Shape("line of a push"));
            };
            if none(new) {
                continue;
            }
            self.read_text(there, there, &mut finds);
            let mut range = vec![new, "--not"];
            range.extend(known.iter().map(String::as_str));
            if !none(old) && self.git.holds(clone, old)? {
                range.push(old);
            }
            self.read_range(clone, &range, &Passes::default(), &mut finds)?;
        }
        Ok(finds)
    }

    /// What `commit` of `clone` tells beyond `base`, a commit that strangers read: what stands on lines that a file of `base`
    /// holds word for word at the same path is public already, and so is what [`Names::news`] leaves out.
    pub fn change(
        &self,
        clone: &Path,
        base: &str,
        commit: &str,
    ) -> Result<Finds, NamesError> {
        let passes = Passes::within(self.git.changed(clone, base, commit)?);
        let mut finds = Finds::default();
        self.read_range(clone, &[commit, "--not", base], &passes, &mut finds)?;
        self.news(clone, base, finds)
    }

    /// The credentials that `commit` of `clone` holds beyond `base`, for readers who may know all else.
    pub fn secrets(
        &self,
        clone: &Path,
        base: &str,
        commit: &str,
    ) -> Result<Finds, NamesError> {
        let passes = Passes::within(self.git.changed(clone, base, commit)?);
        let mut finds = Finds::default();
        self.read_range(clone, &[commit, "--not", base], &passes, &mut finds)?;
        Ok(finds.credentials())
    }

    /// Those of `finds` that tell more than the commit `base` of `clone` does. A name of the company's that `base` holds, letter
    /// for letter, tells nothing more; an id, a session, a skill, a path of a home, an address and a credential always do.
    pub fn news(
        &self,
        clone: &Path,
        base: &str,
        finds: Finds,
    ) -> Result<Finds, NamesError> {
        let names: BTreeSet<&str> = finds
            .words()
            .into_iter()
            .filter(|word| self.is_name_alone(word))
            .collect();
        if names.is_empty() {
            return Ok(finds);
        }
        let lines = self.git.lines_with(clone, base, &names)?;
        let mut known = HashSet::new();
        for line in lines.lines() {
            for said in readings(line) {
                let held = self.words(&said, Counts::NAMES).into_iter();
                known.extend(held.filter(|word| names.contains(word)).map(str::to_owned));
            }
        }
        Ok(finds.without(&known))
    }

    /// Takes what the commits of `range` add: each object, at every path a commit gives it, but for what `passes`.
    fn read_range(
        &self,
        clone: &Path,
        range: &[&str],
        passes: &Passes,
        finds: &mut Finds,
    ) -> Result<(), NamesError> {
        let mut paths: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let listed =
            self.git
                .told(clone, &[&["rev-list", "--objects"], range].concat(), "")?;
        let mut commits = String::new();
        for entry in String::from_utf8_lossy(&listed).lines() {
            // Behind each object but a commit stands a space, and its path where it has one.
            let (sha, path) = entry.split_once(' ').unwrap_or_else(|| {
                commits.extend([entry, "\n"]);
                (entry, "")
            });
            paths
                .entry(sha.to_owned())
                .or_default()
                .insert(path.to_owned());
        }
        for (path, sha) in self.placed(clone, commits.into_bytes())? {
            self.read_path(&path, finds);
            if let Some(sha) = sha {
                paths.entry(sha).or_default().insert(path);
            }
        }
        let asked: String = paths.keys().map(|sha| format!("{sha}\n")).collect();
        let told = self.git.told(clone, &["cat-file", "--batch"], asked)?;
        let mut rest = told.as_slice();
        for (sha, paths) in &paths {
            let object = Object::next(sha, &mut rest)?;
            for path in paths {
                self.read_object(&object, path, passes, finds);
            }
        }
        Ok(())
    }

    /// Each path at which one of `commits` holds a content that none of its parents has there, moved files too, with the
    /// content's object; none for a submodule.
    fn placed(
        &self,
        clone: &Path,
        commits: Vec<u8>,
    ) -> Result<Vec<(String, Option<String>)>, NamesError> {
        let asks = "diff-tree --stdin -r -c --root --no-renames --no-commit-id --raw -z";
        let told = self
            .git
            .told(clone, &asks.split(' ').collect::<Vec<_>>(), commits)?;
        let told = String::from_utf8_lossy(&told);
        let mut placed = Vec::new();
        let mut fields = told.split_terminator('\0');
        while let Some(meta) = fields.next() {
            let shape = NamesError::Shape("list of changed files");
            // `:` once for each parent, then the modes and the objects, the commit's own last, and the status.
            let modes = meta.trim_start_matches(':');
            let parents = meta.len() - modes.len();
            let modes: Vec<&str> = modes.split(' ').collect();
            let (Some(path), Some(&mode), Some(&sha)) = (
                fields.next(),
                modes.get(parents),
                modes.get(2 * parents + 1),
            ) else {
                return Err(shape);
            };
            if !none(sha) {
                placed.push((path.to_owned(), (mode != GITLINK).then(|| sha.to_owned())));
            }
        }
        Ok(placed)
    }

    fn read_object(
        &self,
        object: &Object<'_>,
        path: &str,
        passes: &Passes,
        finds: &mut Finds,
    ) {
        let (sha, kind) = (object.sha, object.kind);
        let short = sha.get(..10).unwrap_or(sha);
        if kind == "tree" {
            return;
        }
        let held = String::from_utf8_lossy(object.held);
        if kind == "blob" {
            self.read_path(path, finds);
            let file = File {
                path,
                place: Cow::Owned(format!("{short} {path}")),
                outside: self.outside(path, || sha.to_owned()),
                sent: true,
                text: held,
                public: passes.public.get(path).map(String::as_str),
                marks: passes.made_up,
            };
            self.read_file(&file, finds);
            return;
        }
        // Before the empty line stand the tree, the parents and who made it.
        let (head, said) = held.split_once("\n\n").unwrap_or((&held, ""));
        for made in head.lines().filter_map(|line| MADE.captures(line)) {
            let place = format!("{kind} {short}, its {}", &made["how"]);
            self.read_person(&place, &made["name"], &made["address"], finds);
        }
        let opening = self.merge.as_ref().filter(|_| kind == "commit");
        let opening = opening
            .and_then(|merge| merge.find(said))
            .map_or(0, |found| found.end());
        self.read_text(
            &format!("{kind} {short}, its text"),
            &said[opening..],
            finds,
        );
    }
}

impl<'o> Object<'o> {
    /// The object `sha` from the start of `rest`, which then starts behind it.
    fn next(sha: &'o str, rest: &mut &'o [u8]) -> Result<Object<'o>, NamesError> {
        let shape = || NamesError::Shape("object");
        let end = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or_else(shape)?;
        let head = std::str::from_utf8(&rest[..end]).map_err(|_| shape())?;
        let mut words = head.split(' ');
        let (Some(name), Some(kind), Some(size)) =
            (words.next(), words.next(), words.next())
        else {
            return Err(shape());
        };
        let size: usize = size.parse().map_err(|_| shape())?;
        let held = rest.get(end + 1..end + 1 + size).ok_or_else(shape)?;
        *rest = rest.get(end + size + 2..).ok_or_else(shape)?;
        match name == sha {
            true => Ok(Object { sha, kind, held }),
            false => Err(shape()),
        }
    }
}
