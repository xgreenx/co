//! The code of a commit's functions: what the build leaves of each crate, and how long a shelf keeps it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    io::{
        BufRead as _,
        BufReader,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

use co_callers::{
    Build,
    Index,
    ReadBy,
    Shelf,
};
use co_core::{
    Sha,
    System,
};
use co_facts::flow::{
    CrateFacts,
    End,
    Inside,
};
use co_fixtures::github::Repo as _;
use flate2::read::GzDecoder;
use jiff::Timestamp;
use tempfile::TempDir;

use crate::compiled::{
    Program,
    clippy_that,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const POT: &str = "pub const GRAMS: u8 = 7;\npub fn pour() -> u8 {\n    1\n}\n";
const CUP: &str = "pub async fn grind() -> u8 {
    1
}
pub async fn boil() {}
pub async fn brew() -> u8 {
    let ground = grind().await;
    boil().await;
    ground + pot::pour()
}
fn beans() -> impl Iterator<Item = u8> {
    [1, 2].into_iter()
}
pub async fn count() -> u8 {
    let first = grind().await;
    first + beans().sum::<u8>()
}
const SIZES: [u8; 2] = [pot::GRAMS, 2];
static LID: &str = \"lid\";
unsafe extern \"C\" {
    static KETTLE: u8;
}
pub async fn weigh() -> usize {
    let sizes = &[1, 2];
    let ground = usize::from(grind().await + pot::GRAMS + unsafe { KETTLE });
    ground + sizes.len() + SIZES.len() + LID.len()
}
";

/// A workspace of two crates, `cup`, which has async functions, and `pot`, which it uses.
fn shop() -> Outcome<Program> {
    Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"cup\", \"pot\"]\nresolver = \"3\"\n",
        ),
        (
            "cup/Cargo.toml",
            "[package]\nname = \"cup\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\npot = { path = \"../pot\" }\n",
        ),
        (
            "pot/Cargo.toml",
            "[package]\nname = \"pot\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("cup/src/lib.rs", CUP),
        ("pot/src/lib.rs", POT),
    ])
}

/// How a repository is read whose functions' code is kept.
static KEPT: LazyLock<ReadBy> = LazyLock::new(|| ReadBy {
    functions: true,
    ..ReadBy::default()
});

trait Keeps {
    /// The index of `commit` with the code of its functions, as the process that makes it hands it on: the folder in which it
    /// was built is empty by then.
    fn keeping(&self, commit: &Sha) -> Outcome<Index>;

    /// That of the files as they are now.
    fn kept_now(&self) -> Outcome<Index>;
}

impl Keeps for Program {
    fn keeping(&self, commit: &Sha) -> Outcome<Index> {
        let build = Build {
            read_by: &KEPT,
            ..self.build()
        };
        let mut index = build.index(commit, &System::default())?;
        let laid = tempfile::tempdir()?.keep();
        index.lay_at(&laid);
        Ok(Index::read(index.written()?.as_slice())?.laid_in(laid))
    }

    fn kept_now(&self) -> Outcome<Index> {
        self.keeping(&self.path().commit_all("the program").parse()?)
    }
}

/// A shelf, and its room.
struct Kept {
    state: TempDir,
    shelf: Shelf,
    room: PathBuf,
}

impl Kept {
    fn new() -> Outcome<Kept> {
        let state = tempfile::tempdir()?;
        Ok(Kept {
            shelf: Shelf::of(state.path(), &"a/shop".parse()?),
            room: state.path().join("indexes/a/shop/flows"),
            state,
        })
    }

    fn files(&self) -> Outcome<BTreeSet<String>> {
        self.room.flow_files()
    }
}

/// A folder of files of code.
trait FlowFiles {
    /// Their names.
    fn flow_files(&self) -> Outcome<BTreeSet<String>>;
}

impl FlowFiles for Path {
    fn flow_files(&self) -> Outcome<BTreeSet<String>> {
        let mut names = BTreeSet::new();
        for one in fs::read_dir(self)? {
            let name = one?.file_name().to_string_lossy().into_owned();
            if name.contains(".flow-") {
                names.insert(name);
            }
        }
        Ok(names)
    }
}

/// What an index tells of its crates' code.
trait Names {
    /// The file of each crate, or why it has none, by the crate's name and whether its tests are in it.
    fn named(&self) -> Outcome<BTreeMap<(String, bool), Result<String, String>>>;
}

impl Names for Index {
    fn named(&self) -> Outcome<BTreeMap<(String, bool), Result<String, String>>> {
        #[derive(serde::Deserialize)]
        struct Whole {
            flows: Vec<One>,
        }
        #[derive(serde::Deserialize)]
        struct One {
            name: String,
            with_tests: bool,
            code: In,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case")]
        enum In {
            File(String),
            None(String),
        }
        let whole: Whole = serde_json::from_slice(&self.written()?)?;
        let named = whole.flows.into_iter().map(|one| {
            let code = match one.code {
                In::File(name) => Ok(name),
                In::None(why) => Err(why),
            };
            ((one.name, one.with_tests), code)
        });
        Ok(named.collect())
    }
}

trait Called {
    /// The functions that the code calls, from its first block on, as far as one way leads.
    fn called(&self) -> Vec<String>;
}

impl Called for Inside<&str> {
    fn called(&self) -> Vec<String> {
        let mut called = Vec::new();
        let (mut todo, mut seen) = (vec![0], BTreeSet::new());
        while let Some(at) = todo.pop() {
            if !seen.insert(at) {
                continue;
            }
            match &self.blocks[at].end {
                End::Call(call) => {
                    called.push(call.to.to_owned());
                    todo.extend(call.next);
                }
                End::Switch { values, other, .. } => {
                    todo.push(*other);
                    todo.extend(values.iter().map(|(_, at)| *at));
                }
                End::Drop { next, .. } | End::Go(next) => todo.push(*next),
                End::Return | End::Dead => {}
            }
        }
        called.retain(|name| ["cup::", "pot::"].iter().any(|of| name.starts_with(of)));
        called
    }
}

/// The functions that the async body of `brew` calls, by the file `name` in `folder`.
fn brewed(folder: &Path, name: &str) -> Outcome<Vec<String>> {
    let facts = CrateFacts::checked(&fs::read(folder.join(name))?)?;
    let at = facts
        .bodies()
        .position(|body| body.item == "cup::brew" && body.path != body.item);
    Ok(facts.inside(at.ok_or("no body of `brew`")?).called())
}

/// Breaks: write no code of a crate; tell an async function as the state machine that the compiler makes of it, in which no
/// step stands behind another; or read one otherwise where the build took up an earlier one.
#[test]
fn an_async_function_is_told_as_it_is_written() -> Outcome {
    let steps = ["cup::grind", "cup::boil", "pot::pour"];
    let program = shop()?;
    let kept = Kept::new()?;
    let first = program.kept_now()?;
    kept.shelf.keep(&first, None)?;
    let cup = ("cup".to_owned(), false);
    let name = first.named()?[&cup].clone()?;
    assert_eq!(brewed(&kept.room, &name)?, steps);

    program.write("cup/src/lib.rs", &format!("{CUP}pub fn rinse() {{}}\n"))?;
    let taken_up = program.kept_now()?;
    let taken_up = taken_up.named()?[&cup].clone()?;
    assert_ne!(taken_up, name);
    let anew = shop()?;
    anew.write("cup/src/lib.rs", &format!("{CUP}pub fn rinse() {{}}\n"))?;
    assert_eq!(anew.kept_now()?.named()?[&cup].clone()?, taken_up);
    Ok(())
}

/// Breaks: leave out the code of a build script without a word.
#[test]
fn a_build_script_s_code_is_kept_too() -> Outcome {
    let program = shop()?;
    program.write(
        "pot/build.rs",
        "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n}\n",
    )?;
    let index = program.kept_now()?;
    let named = index.named()?;
    let script = named.get(&("build_script_build".to_owned(), false));
    assert!(matches!(script, Some(Ok(_))), "{named:?}");
    Ok(())
}

/// Breaks: keep a file twice; let one go that a commit still names, whether it came with this one or long before; keep one that
/// none names; or lose the names as an index is put off or taken for another commit.
#[test]
fn a_file_stays_as_long_as_a_commit_names_it() -> Outcome {
    let program = shop()?;
    let kept = Kept::new()?;
    let first = program.kept_now()?;
    kept.shelf.keep(&first, None)?;
    let of_first = kept.files()?;
    program.write("cup/src/lib.rs", &format!("{CUP}pub fn rinse() {{}}\n"))?;
    let second = program.kept_now()?;
    kept.shelf.keep(&second, None)?;
    let both = kept.files()?;
    let names = |index: &Index| -> Outcome<BTreeSet<String>> {
        Ok(index.named()?.into_values().flatten().collect())
    };
    assert_eq!(names(&first)?, of_first);
    let shared = names(&first)?.intersection(&names(&second)?).count();
    assert!(shared > 0, "the crate that did not change has one file");
    assert_eq!(both.len(), of_first.len() * 2 - shared);

    let (one, two) = (first.commit().clone(), second.commit().clone());
    kept.shelf
        .keep_only(&[one, two.clone()].into(), &BTreeMap::new())?;
    assert_eq!(kept.files()?, both);
    assert!(kept.shelf.put_off(&two, None, Some(Timestamp::now()))?);
    fs::remove_file(kept.shelf.file_of(first.commit(), &kept.room)?)?;
    kept.shelf.keep_only(&[two].into(), &BTreeMap::new())?;
    assert_eq!(kept.files()?, names(&second)?);
    Ok(())
}

/// Breaks: let the files of all commits grow without end, or have those of the newest go before those of an older one.
#[test]
fn the_oldest_commit_s_files_go_first_for_room() -> Outcome {
    let program = shop()?;
    let kept = Kept::new()?;
    let first = program.kept_now()?;
    kept.shelf.keep(&first, None)?;
    let of_first = kept.files()?;
    program.write("cup/src/lib.rs", &format!("{CUP}pub fn rinse() {{}}\n"))?;
    let second = program.kept_now()?;
    kept.shelf.keep(&second, None)?;
    let of_second: BTreeSet<String> = second.named()?.into_values().flatten().collect();
    let big = of_first.difference(&of_second).next().ok_or("no file")?;
    let big = fs::File::options().write(true).open(kept.room.join(big))?;
    // It takes no place on the disk.
    big.set_len(2 * 1024 * 1024 * 1024)?;
    kept.shelf.keep_only(&BTreeSet::new(), &BTreeMap::new())?;
    assert!(kept.shelf.holds(first.commit())?, "its index stays");
    assert_eq!(kept.files()?, of_second);
    Ok(())
}

trait FileOf {
    /// The file of the index of `commit`, beside the folder `room`.
    fn file_of(&self, commit: &Sha, room: &Path) -> Outcome<PathBuf>;
}

impl FileOf for Shelf {
    fn file_of(&self, commit: &Sha, room: &Path) -> Outcome<PathBuf> {
        for one in fs::read_dir(room.parent().ok_or("no shelf")?)? {
            let path = one?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with(&format!("{commit}.10-")) {
                return Ok(path);
            }
        }
        Err("no index".into())
    }
}

/// Breaks: take an index from another shelf and leave its files there; or have a stranger's folder of files keep what no longer
/// belongs there from going.
#[test]
fn files_go_with_their_index_from_shelf_to_shelf() -> Outcome {
    let program = shop()?;
    let kept = Kept::new()?;
    let index = program.kept_now()?;
    kept.shelf.keep(&index, None)?;
    let pointed = kept.shelf.pointed();
    assert!(pointed.takes(&kept.shelf, index.commit(), Timestamp::now())?);
    let shelf = kept.room.parent().ok_or("no shelf")?;
    assert_eq!(shelf.join("pointed/flows").flow_files()?, kept.files()?);

    let stranger_s = kept.shelf.stranger_s(7);
    stranger_s.keep(&program.keeping(index.commit())?, None)?;
    let theirs = shelf.join("strangers/7");
    fs::write(theirs.join("left"), "")?;
    let open = [(7, index.commit().clone())].into();
    kept.shelf.keep_only(&BTreeSet::new(), &open)?;
    assert!(!theirs.join("left").exists());
    let code = shelf.join("flows-of-strangers/7");
    assert_eq!(code.flow_files()?, kept.files()?);
    kept.shelf.keep_only(&BTreeSet::new(), &BTreeMap::new())?;
    assert!(!code.exists(), "it goes with the request");
    Ok(())
}

/// Breaks: fail a build, or lose the index or what the lints find, where the code of a crate was not written or is not what was
/// written; or read such a file.
#[test]
fn a_build_goes_on_without_the_code_of_a_crate() -> Outcome {
    let bad = [
        ("rm -f \"${facts%.facts}.flow\"", "its file is gone"),
        (
            "printf x >> \"${facts%.facts}.flow\"",
            "its file is that of another build",
        ),
        (
            "{ rm -f \"${facts%.facts}.flow\"; ln -s /etc/hosts \"${facts%.facts}.flow\"; }",
            "its file is gone",
        ),
        (
            "sed -i.of-ours 's/\"flow\":{\"written\":[0-9]*}/\"flow\":{\"not\":\"no reason\"}/' \"$facts\"",
            "no reason",
        ),
    ];
    for (changes, why) in bad {
        let program = shop()?;
        let commit: Sha = program.path().commit_all("the program").parse()?;
        let folder = tempfile::tempdir()?;
        let clippy = folder.path().join("clippy");
        clippy_that(changes, &clippy)?;
        let build = Build {
            clippy: &clippy,
            read_by: &KEPT,
            ..program.build()
        };
        let index = build.index(&commit, &System::default())?;
        let named = index.named()?;
        assert!(!named.is_empty());
        for (of, code) in named {
            assert_eq!(code, Err(why.to_owned()), "{of:?}");
        }
        let told = String::from_utf8(index.written()?)?;
        assert!(told.contains("brew"), "{why}");
    }
    Ok(())
}

/// Breaks: lose the index where the code does not come to the shelf; or keep one that names files which are not there.
#[test]
fn an_index_is_kept_without_the_code_that_is_gone() -> Outcome {
    let program = shop()?;
    let index = program.kept_now()?;
    let named = index.named()?;
    let gone = named.values().flatten().next().ok_or("no file")?.clone();
    let state = tempfile::tempdir()?;
    let laid = state.path().join("laid");
    let mut moved = Index::read(index.written()?.as_slice())?.laid_in(laid.clone());
    fs::create_dir(&laid)?;
    for name in named.values().flatten().filter(|name| **name != gone) {
        fs::write(laid.join(name), "its code")?;
    }
    for room_is_there in [true, false] {
        let kept = Kept::new()?;
        if !room_is_there {
            fs::create_dir_all(kept.room.parent().ok_or("no shelf")?)?;
            fs::write(&kept.room, "")?;
        }
        kept.shelf.keep(&moved, None)?;
        let file = fs::File::open(kept.shelf.file_of(moved.commit(), &kept.room)?)?;
        let mut file = BufReader::new(GzDecoder::new(file));
        file.read_line(&mut String::new())?;
        let read = Index::read(file)?;
        assert_eq!(read.named()?.len(), named.len());
        for (of, code) in read.named()? {
            let came = room_is_there && named[&of] != Ok(gone.clone());
            assert_eq!(code.is_ok(), came, "{of:?}: {code:?}");
        }
    }
    moved = moved.laid_in(state.path().join("none"));
    assert!(!laid.exists(), "it goes with the index");
    drop(moved);
    Ok(())
}

/// Breaks: write the code of functions where nobody asked, which doubles the time of a build after a change; or take an index
/// without it for one that has it, once somebody asks.
#[test]
fn the_code_is_written_where_the_settings_ask_alone() -> Outcome {
    let program = shop()?;
    let kept = Kept::new()?;
    let index = program.indexed()?;
    assert!(!String::from_utf8(index.written()?)?.contains("\"flows\""));
    kept.shelf.keep(&index, None)?;
    assert!(!kept.room.exists());

    let state = kept.state.path();
    let now = Timestamp::UNIX_EPOCH;
    assert!(!kept.shelf.is_due(index.commit(), None, now)?);
    kept.shelf.keep_settings(&KEPT)?;
    let asked = Shelf::of(state, &"a/shop".parse()?);
    assert!(asked.is_due(index.commit(), None, now)?);
    asked.keep(&program.keeping(index.commit())?, None)?;
    assert!(!kept.files()?.is_empty());
    assert!(!asked.is_due(index.commit(), None, now)?);
    Ok(())
}

/// Breaks: tell another reason for code that does not compile, or end without one, where its async functions are read before the
/// compiler has looked at the crate.
#[test]
fn async_code_that_does_not_compile_has_the_same_reason() -> Outcome {
    for (old, new) in [
        ("ground + pot", "ground + \"one\" + pot"),
        (
            "boil().await;",
            "boil().await; drop(ground); missing(&ground);",
        ),
        (
            "boil().await;",
            "let cup = String::new(); drop(cup); drop(cup);",
        ),
        ("[1, 2].into_iter()", "missing()"),
        (
            "[1, 2].into_iter()",
            "let cup = [1, 2].into_iter(); drop(cup); cup",
        ),
        ("[pot::GRAMS, 2]", "[missing(), 2]"),
        ("[pot::GRAMS, 2]", "[pot::GRAMS, \"two\"]"),
        ("[pot::GRAMS, 2]", "[pot::GRAMS, 2 - 3]"),
        (
            "[pot::GRAMS, 2]",
            "{ let cup = [String::new()]; let _one = cup; let _two = cup; [1, 2] }",
        ),
    ] {
        let program = shop()?;
        assert_eq!(CUP.matches(old).count(), 1);
        program.write("cup/src/lib.rs", &CUP.replace(old, new))?;
        let plain = program.indexed()?;
        let keeping = program.keeping(plain.commit())?;
        let why = |index: &Index| -> Outcome<BTreeMap<String, String>> {
            #[derive(serde::Deserialize)]
            struct Told {
                unread: BTreeMap<String, String>,
            }
            Ok(serde_json::from_slice::<Told>(&index.written()?)?.unread)
        };
        let told = why(&plain)?;
        assert!(told.values().any(|why| why.contains("error")), "{told:?}");
        assert_eq!(why(&keeping)?, told);
    }
    Ok(())
}
