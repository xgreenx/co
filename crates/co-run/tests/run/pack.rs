//! The files of a run on their way from a clone into the folder that builds them: both sides, with real git.

use std::{
    fs,
    os::unix::fs::{
        MetadataExt as _,
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_core::{
    Sha,
    System,
};
use co_run::{
    Pack,
    RunFolder,
    Stays,
};
use tempfile::TempDir;

use super::away::Outcome;

/// A clone and the folder in which its runs build.
struct Bench {
    top: TempDir,
    system: System,
}

/// A folder in which git runs as its user does.
pub(crate) trait Repository {
    fn git(&self, words: &[&str]) -> Outcome<String>;

    /// The tree of all that stands in it now.
    fn tree(&self) -> Outcome<Sha>;

    fn put(&self, path: &str, text: &str) -> Outcome;
}

impl Repository for Path {
    fn git(&self, words: &[&str]) -> Outcome<String> {
        let set = [
            "user.name=ada",
            "user.email=ada@localhost",
            "protocol.file.allow=always",
        ];
        let told = Command::new("git")
            .args(set.iter().flat_map(|set| ["-c", set]))
            .args(words)
            .current_dir(self)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()?;
        if !told.status.success() {
            let why = String::from_utf8_lossy(&told.stderr);
            return Err(format!("git {words:?}: {why}").into());
        }
        Ok(String::from_utf8(told.stdout)?.trim().to_owned())
    }

    fn tree(&self) -> Outcome<Sha> {
        self.git(&["add", "--all"])?;
        self.git(&["commit", "--quiet", "--allow-empty", "--message=a step"])?;
        Ok(self.git(&["rev-parse", "HEAD^{tree}"])?.parse()?)
    }

    fn put(&self, path: &str, text: &str) -> Outcome {
        let path = self.join(path);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        Ok(fs::write(path, text)?)
    }
}

impl Bench {
    fn new() -> Outcome<Bench> {
        let bench = Bench {
            top: tempfile::tempdir()?,
            system: System::default(),
        };
        bench.repository("clone")?;
        Ok(bench)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.top.path().join(name)
    }

    fn repository(&self, name: &str) -> Outcome<PathBuf> {
        let path = self.at(name);
        fs::create_dir(&path)?;
        path.git(&["init", "--quiet", "--initial-branch=main"])?;
        Ok(path)
    }

    /// Brings `tree` of the clone into the run folder `name`, and gives the pack that went over.
    fn brings(&self, tree: &Sha, name: &str) -> Outcome<Pack> {
        let mut folder = RunFolder::open(&self.at(name), &self.system)?;
        let pack = Pack::of(&self.at("clone"), tree, folder.held(), &self.system)?;
        folder.lay(&pack.tree, pack.bytes.clone())?;
        assert_eq!(folder.held(), Some(&pack.tree));
        let again = RunFolder::open(&self.at(name), &self.system)?;
        assert_eq!(again.held(), Some(&pack.tree));
        Ok(pack)
    }
}

/// How many objects a pack says that it holds.
trait Counted {
    fn objects(&self) -> Option<u32>;
}

impl Counted for Pack {
    fn objects(&self) -> Option<u32> {
        let count = self.bytes.get(8..12)?;
        Some(u32::from_be_bytes(count.try_into().ok()?))
    }
}

/// Break: leave out what the other side holds, or ask git for a tree that the clone doesn't know.
#[test]
fn only_what_differs_goes_over() -> Outcome {
    let bench = Bench::new()?;
    let clone = bench.at("clone");
    clone.put("a/one.txt", "one\n")?;
    clone.put("b/two.txt", "two\n")?;
    let first = clone.tree()?;
    // Two files, two folders and the top.
    assert_eq!(bench.brings(&first, "runs")?.objects(), Some(5));
    assert_eq!(bench.brings(&first, "runs")?.objects(), Some(0));
    clone.put("a/one.txt", "another\n")?;
    let second = clone.tree()?;
    assert_eq!(bench.brings(&second, "runs")?.objects(), Some(3));
    let unknown = "1111111111111111111111111111111111111111".parse()?;
    let whole = Pack::of(&clone, &second, Some(&unknown), &bench.system)?;
    assert_eq!(whole.objects(), Some(5));
    Ok(())
}

/// Break: lay the files without a refresh of the index, by which git writes each file of a copied folder anew.
#[test]
fn an_equal_file_of_a_copied_folder_is_not_written() -> Outcome {
    let bench = Bench::new()?;
    let clone = bench.at("clone");
    clone.put("same.txt", "same\n")?;
    clone.put("changed.txt", "before\n")?;
    bench.brings(&clone.tree()?, "main")?;
    let copied = Command::new("cp")
        .arg("-Rp")
        .args([bench.at("main"), bench.at("branch")])
        .status()?;
    assert!(copied.success());
    let of = |name: &str| fs::metadata(bench.at("branch").join(name));
    let before = of("same.txt")?;
    clone.put("changed.txt", "after\n")?;
    bench.brings(&clone.tree()?, "branch")?;
    let after = of("same.txt")?;
    assert_eq!(
        (before.ino(), before.modified()?),
        (after.ino(), after.modified()?)
    );
    let changed = fs::read_to_string(bench.at("branch/changed.txt"))?;
    assert_eq!(changed, "after\n");
    Ok(())
}

/// Break: clean nothing, or what is ignored too.
#[test]
fn the_files_of_the_run_before_go_and_what_was_built_stays() -> Outcome {
    let bench = Bench::new()?;
    let (clone, runs) = (bench.at("clone"), bench.at("runs"));
    clone.put(".gitignore", "target/\n")?;
    clone.put("gone.txt", "gone\n")?;
    clone.put("folder/inner.txt", "inner\n")?;
    clone.put("linked/inner.txt", "inner\n")?;
    clone.put("file", "file\n")?;
    bench.brings(&clone.tree()?, "runs")?;
    runs.put("target/debug/built", "built\n")?;
    runs.put("stray/left.txt", "left\n")?;
    runs.put("folder/left.txt", "left\n")?;
    let nested = runs.join("stray/nested");
    fs::create_dir(&nested)?;
    nested.git(&["init", "--quiet"])?;
    fs::remove_file(clone.join("gone.txt"))?;
    for folder in ["folder", "linked"] {
        fs::remove_dir_all(clone.join(folder))?;
    }
    clone.put("folder", "a file now\n")?;
    symlink("file", clone.join("linked"))?;
    fs::remove_file(clone.join("file"))?;
    clone.put("file/inner.txt", "a folder now\n")?;
    fs::set_permissions(clone.join("folder"), fs::Permissions::from_mode(0o755))?;
    let pack = bench.brings(&clone.tree()?, "runs")?;
    let mut names = fs::read_dir(&runs)?
        .map(|entry| Ok(entry?.file_name().into_string().map_err(|_| "a name")?))
        .collect::<Outcome<Vec<String>>>()?;
    names.sort();
    assert_eq!(
        names,
        [".git", ".gitignore", "file", "folder", "linked", "target"]
    );
    assert_eq!(fs::read_link(runs.join("linked"))?, Path::new("file"));
    let built = fs::read_to_string(runs.join("target/debug/built"))?;
    assert_eq!(built, "built\n");
    // The commit that a build script asks for holds the same files.
    assert_eq!(runs.tree()?, pack.tree);
    Ok(())
}

/// Break: read the clone, or lay the files, by a git that takes the settings of either folder.
#[test]
fn no_program_that_a_clone_or_a_run_names_starts() -> Outcome {
    let bench = Bench::new()?;
    let (clone, runs) = (bench.at("clone"), bench.at("runs"));
    let mark = bench.at("started");
    let program = format!("touch '{}'; cat", mark.display());
    clone.put("ends.txt", "a\r\nb\n")?;
    let first = clone.tree()?;
    bench.brings(&first, "runs")?;
    clone.put(".gitattributes", "* text=auto eol=crlf filter=starts\n")?;
    clone.put("more.txt", "c\nd\n")?;
    let second = clone.tree()?;
    for top in [&clone, &runs] {
        for step in ["smudge", "clean", "process"] {
            top.git(&["config", &format!("filter.starts.{step}"), &program])?;
        }
        top.git(&["config", "core.fsmonitor", &program])?;
        for hook in ["post-checkout", "reference-transaction", "pre-auto-gc"] {
            let hook = format!(".git/hooks/{hook}");
            top.put(&hook, &format!("#!/bin/sh\n{program}\n"))?;
            fs::set_permissions(top.join(&hook), fs::Permissions::from_mode(0o755))?;
        }
    }
    bench.brings(&second, "runs")?;
    assert!(!mark.exists(), "a program started");
    for name in ["ends.txt", "more.txt", ".gitattributes"] {
        assert_eq!(fs::read(runs.join(name))?, fs::read(clone.join(name))?);
    }
    Ok(())
}

/// Break: send the tree as it is, with a submodule as the name of a commit alone.
#[test]
fn the_files_of_submodules_stand_in_the_one_tree() -> Outcome {
    let bench = Bench::new()?;
    let (inner, outer) = (bench.repository("inner")?, bench.repository("outer")?);
    inner.put("deep.txt", "deep\n")?;
    inner.tree()?;
    let add = |to: &Path, from: &Path, path: &str| {
        let from = from.display().to_string();
        to.git(&["submodule", "--quiet", "add", &from, path])
    };
    add(&outer, &inner, "lib/inner")?;
    outer.put("mid.txt", "mid\n")?;
    outer.tree()?;
    let clone = bench.at("clone");
    clone.put("top.txt", "top\n")?;
    add(&clone, &outer, "lib/outer")?;
    clone.git(&["submodule", "--quiet", "update", "--init", "--recursive"])?;
    let tree = clone.tree()?;
    let pack = bench.brings(&tree, "runs")?;
    assert_ne!(pack.tree, tree);
    let runs = bench.at("runs");
    for (path, text) in [
        ("top.txt", "top\n"),
        ("lib/outer/mid.txt", "mid\n"),
        ("lib/outer/lib/inner/deep.txt", "deep\n"),
    ] {
        assert_eq!(fs::read_to_string(runs.join(path))?, text);
    }
    fs::remove_file(clone.join("lib/outer/lib/inner/.git"))?;
    let commit = inner.git(&["rev-parse", "HEAD"])?;
    assert_eq!(
        Pack::of(&clone, &tree, None, &bench.system),
        Err(Stays::Here(format!(
            "the clone lacks {commit} of the submodule lib/outer/lib/inner/"
        )))
    );
    Ok(())
}

/// Break: leave the locks of a git that was killed or the settings that a run wrote, or say that a folder holds a tree before all of it is there.
#[test]
fn a_run_that_was_cut_leaves_a_folder_for_the_next() -> Outcome {
    let bench = Bench::new()?;
    let clone = bench.at("clone");
    clone.put("one.txt", "one\n")?;
    let first = clone.tree()?;
    bench.brings(&first, "runs")?;
    clone.put("two.txt", "two\n")?;
    let second = clone.tree()?;
    let runs = bench.at("runs");
    let mut folder = RunFolder::open(&runs, &bench.system)?;
    let pack = Pack::of(&clone, &second, folder.held(), &bench.system)?;
    let half = pack.bytes[..pack.bytes.len() / 2].to_vec();
    assert!(folder.lay(&pack.tree, half).is_err());
    for lock in ["config.lock", "index.lock", "HEAD.lock"] {
        runs.put(&format!(".git/{lock}"), "")?;
    }
    runs.put(".git/config", "[broken")?;
    assert_eq!(RunFolder::open(&runs, &bench.system)?.held(), Some(&first));
    bench.brings(&second, "runs")?;
    assert_eq!(fs::read_to_string(runs.join("two.txt"))?, "two\n");
    Ok(())
}

/// Break: let each run leave its pack for good.
#[test]
fn the_packs_of_many_runs_become_one() -> Outcome {
    /// More than the 50 at which git joins them.
    const RUNS: usize = 52;
    let bench = Bench::new()?;
    let clone = bench.at("clone");
    for run in 0..RUNS {
        clone.put("count.txt", &format!("{run}\n"))?;
        bench.brings(&clone.tree()?, "runs")?;
    }
    let packs = fs::read_dir(bench.at("runs/.git/objects/pack"))?
        .map(|entry| Ok(entry?.path()))
        .collect::<Outcome<Vec<PathBuf>>>()?;
    let packs = packs
        .iter()
        .filter(|path| path.extension().is_some_and(|kind| kind == "pack"));
    assert!(packs.count() < 10);
    Ok(())
}

/// Break: look for the objects of a clone in its folder `.git` alone.
#[test]
fn a_bare_clone_and_a_work_tree_give_the_same_pack() -> Outcome {
    let bench = Bench::new()?;
    let clone = bench.at("clone");
    clone.put("a.txt", "one\n")?;
    let tree = clone.tree()?;
    let whole = Pack::of(&clone, &tree, None, &bench.system)?;
    let (bare, beside) = (bench.at("bare.git"), bench.at("beside"));
    let words = |path: &Path| path.display().to_string();
    clone.git(&["clone", "--quiet", "--bare", ".", &words(&bare)])?;
    clone.git(&["worktree", "add", "--quiet", "--detach", &words(&beside)])?;
    for other in [bare, beside] {
        let pack = Pack::of(&other, &tree, None, &bench.system)?;
        assert_eq!((&pack.tree, pack.objects()), (&tree, whole.objects()));
    }
    Ok(())
}
