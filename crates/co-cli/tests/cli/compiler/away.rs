//! The index that the daemon has another machine make: a script stands in for the calls to it, and one for this machine's own
//! build, which says that it was started.

use std::{
    collections::BTreeSet,
    error::Error,
    fs::{
        self,
        Permissions,
    },
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Mutex,
    },
    thread,
};

use co_callers::{
    Answered,
    Index,
    MAKER,
    Question,
    ReadBy,
    Shelf,
};
use co_cli::cmd::daemon::compiler::{
    OwnCompiler,
    away::{
        AwayCompiler,
        TARGET,
    },
};
use co_core::{
    Home,
    Repo,
    Sha,
    company::{
        PROGRAM_REPOSITORY,
        Place as CompanyPlace,
    },
};
use co_facts::flow::{
    Draft,
    ENDING,
    FORM,
};
use co_fixtures::github::Repo as _;
use co_github::{
    FetchLogin,
    Mirrors,
    Source,
};
use co_run::Calls;
use co_watch::callersindex::{
    Compiles as _,
    Left,
    Place,
    ToRead,
    Unmade,
};
use flate2::{
    Compression,
    write::GzEncoder,
};
use sha2::{
    Digest as _,
    Sha256,
};
use tempfile::TempDir;

use super::{
    compiler,
    script,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The settings: `acme/station` is read there, `acme/kept` here.
const LANES: &str = r#"programs = ["cargo"]
[leaves]
machine = "server"
here = ["acme/kept"]
unseen = []
threads = 4
"#;

/// What the search before a push refuses.
const REFUSED: &str = "[threads]\nrefuse = ['ghp_[A-Za-z0-9]{36,}']\n[notes]\nrefuse = ['(?i)token=(?P<mixed>\\w{8,})']\n";

/// What the other machine does with an order: it notes each commit that it reads, and has read it a moment later. An answer that
/// it forgets is another the next time, where that lies beside it.
const PROGRAM: &str = r#"at=$(dirname "$0")
read -r order
[ ! -e "$at/bare" ] || { echo 'lacks the program'; exit 3; }
case $order in
  *'"asks":{"give"'*)
    [ -e "$at/read" ] || exit 3
    cat "$at/answer" ;;
  *'"asks":{"forget"'*)
    rm "$at/read"
    [ ! -e "$at/next" ] || mv "$at/next" "$at/answer" ;;
  *'"asks":{"read"'*)
    echo 'holds nothing'
    read -r tree size
    head -c "$size" > /dev/null
    sleep 0.2
    echo "$order" >> "$at/orders"
    [ ! -e "$at/gone" ] || exit 255
    [ ! -e "$at/lacking" ] || { echo 'refused: it is full'; exit 2; }
    touch "$at/read"
    echo begins ;;
  *'"asks":{"code"'*)
    echo "$order" > "$at/asked"
    [ ! -e "$at/cut" ] || exit 255
    cat "$at/code" ;;
esac
"#;

/// A home folder with a clone of a repository that GitHub shows.
struct World {
    home: TempDir,
    clone: PathBuf,
    commit: Sha,
}

impl World {
    fn new() -> Outcome<World> {
        let home = tempfile::tempdir()?;
        let clone = home.path().join("clone");
        for folder in [
            "clone/src",
            "server",
            "build",
            "github/acme",
            ".claude/skills",
        ] {
            fs::create_dir_all(home.path().join(folder))?;
        }
        clone.init("main");
        fs::write(clone.join("Cargo.toml"), "\n")?;
        fs::write(clone.join("src/lib.rs"), "\n")?;
        let commit = clone.commit_all("a station").parse()?;
        let github = home.path().join("github/acme/station");
        clone.run(&["clone", "-q", "--bare", ".", &github.display().to_string()]);
        for (file, text) in [
            ("build/lanes.toml", LANES),
            ("build/company.words", "Xyzzy\n"),
            ("build/approvals.toml", REFUSED),
            ("server/program", PROGRAM),
        ] {
            fs::write(home.path().join(file), text)?;
        }
        let world = World {
            home,
            clone,
            commit,
        };
        world.answers(&Answered::Index(world.index()?))?;
        Ok(world)
    }

    fn at(&self, file: &str) -> PathBuf {
        self.home.path().join(file)
    }

    /// An index of the commit with a find that no lint of the settings bears the name of.
    fn index(&self) -> Outcome<Index> {
        let text = format!(
            r#"{{"commit":"{}","items":[],"files":["src/lib.rs"],
                "lints":{{"finds":[{{"file":"src/lib.rs","line":1,"lint":"ask-not-known","key":"a","says":"a"}}],"copies":[],"uncalled":[]}},
                "remarks":{{"said":[],"more":0,"unread":[]}}}}"#,
            self.commit
        );
        Ok(Index::read(text.as_bytes())?)
    }

    /// The same with these files of its crates' code.
    fn with_code(&self, names: &[&str]) -> Outcome<Index> {
        let text = String::from_utf8(self.index()?.written()?)?;
        let crates = names.iter().enumerate().map(|(at, name)| {
            format!(
                r#"{{"name":"c{at}","package":"c{at}","root":"src/lib.rs","with_tests":false,"code":{{"file":"{name}"}}}}"#
            )
        });
        let crates = crates.collect::<Vec<_>>().join(",");
        let text = text.replacen('{', &format!("{{\"flows\":[{crates}],"), 1);
        Ok(Index::read(text.as_bytes())?)
    }

    /// Has the other machine give these files of code, whatever it is asked for.
    fn gives(&self, files: &[(&str, &[u8])]) -> Outcome {
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        for (name, bytes) in files {
            writeln!(packed, "{name} {}", bytes.len())?;
            packed.write_all(bytes)?;
        }
        Ok(fs::write(self.at("server/code"), packed.finish()?)?)
    }

    /// Has the other machine answer this of the commit once it read it.
    fn answers(&self, answered: &Answered) -> Outcome {
        self.answers_of("HEAD^{tree}", answered)
    }

    /// The same, where it says that it read the files of `tree`.
    fn answers_of(&self, tree: &str, answered: &Answered) -> Outcome {
        let question = Question {
            repo: "acme/station".parse()?,
            commit: self.commit.clone(),
            tree: self.clone.run(&["rev-parse", tree]).parse()?,
            maker: MAKER.to_owned(),
            features: BTreeSet::new(),
            functions: self.asks_for_code(),
            lent: BTreeSet::new(),
            target: TARGET.to_owned(),
        };
        let mut packed = Vec::new();
        question.answer(answered, &mut packed)?;
        Ok(fs::write(self.at("server/answer"), packed)?)
    }

    /// Whether the settings ask for the code of functions.
    fn asks_for_code(&self) -> bool {
        let compiles = fs::read_to_string(self.at("build/compiles.toml"));
        compiles.is_ok_and(|text| text.starts_with("functions"))
    }

    fn calls(folder: &Path) -> Calls {
        let program = folder.join("program").display().to_string();
        Calls {
            program: vec!["/bin/bash".to_owned(), program],
            installs: vec!["/usr/bin/false".to_owned()],
        }
    }

    /// The compiler of a program that was built from a commit, unless `is_dev`.
    fn compiler(&self, is_dev: bool) -> Outcome<AwayCompiler> {
        let program = self.at("co");
        fs::write(&program, script("never built here"))?;
        fs::set_permissions(&program, Permissions::from_mode(0o755))?;
        Ok(AwayCompiler {
            own: OwnCompiler {
                program,
                ..compiler(self.home.path(), &[])?
            },
            co: (!is_dev).then(|| "c".repeat(40).parse()).transpose()?,
            source: Mirrors {
                folder: self.at("source"),
                source: Source::github(FetchLogin::Nobody),
                forks: Arc::default(),
            },
            calls: |folder, _| Ok(World::calls(folder)),
            github: format!("file://{}", self.at("github").display()),
            searched: self.at("searched"),
            state: self.at("state"),
            building: Mutex::default(),
            under_way: Mutex::default(),
        })
    }

    /// The index of the commit by `compiler`, as its settings say.
    fn made(
        &self,
        compiler: &AwayCompiler,
        (place, by): (Place, &ReadBy),
    ) -> Outcome<Result<Index, Unmade>> {
        let read = ToRead::of(&self.commit, by);
        Ok(compiler.index(&"acme/station".parse()?, place, &self.clone, read))
    }

    /// How the settings have the commits of `repo` read.
    fn settings(compiler: &AwayCompiler, repo: &str) -> Outcome<ReadBy> {
        let repo: Repo = repo.parse()?;
        let settings = compiler.settings(&[repo.clone()].into());
        Ok(settings.get(&repo).ok_or("no settings")?.clone())
    }

    fn orders(&self) -> usize {
        let orders = fs::read_to_string(self.at("server/orders"));
        orders.map_or(0, |orders| orders.lines().count())
    }
}

/// The name of a file of a crate's code with these bytes.
fn name_of(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{digest}.{ENDING}-{FORM}")
}

/// What the build on this machine says.
fn built_here() -> Unmade {
    Unmade::ByCommit("built here".to_owned())
}

/// Breaks: compile a commit here that the other machine reads; read one twice that two ask for at once; or leave a kind of find
/// out of those that are known.
#[test]
fn a_commit_of_ours_is_read_once_and_on_the_other_machine() -> Outcome {
    let world = World::new()?;
    let compiler = world.compiler(false)?;
    let by = World::settings(&compiler, "acme/station")?;
    assert_eq!(by.target.as_deref(), Some(TARGET));
    assert!(compiler.goes_beside(&"acme/station".parse()?));
    let index = world.index()?;
    thread::scope(|scope| {
        let both = [Place::Main, Place::Request(7)].map(|place| {
            let (world, compiler, by) = (&world, &compiler, &by);
            scope.spawn(move || {
                let made = world.made(compiler, (place, by));
                made.map_err(|error| error.to_string())
            })
        });
        for made in both {
            let made = made.join().expect("no panic").expect("an answer");
            assert_eq!(made.as_ref(), Ok(&index));
        }
    });
    assert_eq!(world.orders(), 1);
    assert!(compiler.under_way.lock().expect("them").is_empty());
    Ok(())
}

/// Breaks: call a reading lost that the machine ended with a word of its own; or call one by any other name that it gave no end,
/// that found no program there, or for which the settings name no machine.
#[test]
fn a_reading_without_an_end_is_lost() -> Outcome {
    let world = World::new()?;
    let mut compiler = world.compiler(false)?;
    // It holds no commit of the program, so none is brought.
    let holds_none = CompanyPlace {
        repo: PROGRAM_REPOSITORY.parse()?,
        checkout: "clone".to_owned(),
        main: "main".to_owned(),
    };
    let source = compiler.source.source.clone();
    compiler.source.source =
        source.with_places(slice::from_ref(&holds_none), &Home::at(world.home.path()));
    let by = World::settings(&compiler, "acme/station")?;
    for (file, is_lost) in [
        ("server/gone", true),
        ("server/lacking", false),
        ("server/bare", true),
    ] {
        fs::write(world.at(file), "")?;
        let made = world.made(&compiler, (Place::Main, &by))?;
        assert_eq!(matches!(made, Err(Unmade::Lost(_))), is_lost, "{made:?}");
        fs::remove_file(world.at(file))?;
    }
    for lanes in ["[", ""] {
        fs::write(world.at("build/lanes.toml"), lanes)?;
        let made = world.made(&compiler, (Place::Main, &by))?;
        assert!(matches!(made, Err(Unmade::Lost(_))), "{lanes}: {made:?}");
    }
    Ok(())
}

/// Breaks: miss a change of one of the files that say what a commit is read with; or tell one where none was.
#[test]
fn a_change_of_the_settings_is_known_by_their_sum() -> Outcome {
    let world = World::new()?;
    let compiler = world.compiler(false)?;
    let mut sums = vec![compiler.settings_sum().ok_or("no sum")?];
    for file in ["build/compiles.toml", "build/server.toml"] {
        fs::write(world.at(file), "# one\n")?;
        let sum = compiler.settings_sum().ok_or("no sum")?;
        assert_eq!(compiler.settings_sum().as_ref(), Some(&sum));
        assert!(!sums.contains(&sum), "{file}");
        sums.push(sum);
    }
    Ok(())
}

/// Breaks: build here what the other machine does not read for now, or what it says of another commit or of other files; or try
/// a commit again that gives no index; or leave out that this machine alone has a folder which its build may need.
#[test]
fn what_the_other_machine_does_not_read_is_not_built_here() -> Outcome {
    let world = World::new()?;
    let compiler = world.compiler(false)?;
    let by = World::settings(&compiler, "acme/station")?;
    let made = || world.made(&compiler, (Place::Main, &by));
    fs::write(world.at("server/lacking"), "")?;
    let full = made()?;
    assert!(
        matches!(&full, Err(Unmade::ForNow(why)) if why.contains("it is full")),
        "{full:?}"
    );
    fs::remove_file(world.at("server/lacking"))?;
    world.answers(&Answered::Never("it is cut".to_owned()))?;
    assert_eq!(made()?, Err(Unmade::ByCommit("it is cut".to_owned())));
    fs::write(
        world.at("build/projects.toml"),
        "shop = [\"acme/station\"]\n",
    )?;
    let reads = "[reads]\nCIRCUITS = \"~/circuits\"\n";
    fs::write(world.at("build/compiles.toml"), reads)?;
    let lacks = made()?;
    assert!(
        matches!(&lacks, Err(Unmade::ByCommit(why)) if why.starts_with("it is cut.") && why.contains("belongs in `here`")),
        "{lacks:?}"
    );
    fs::write(world.at("server/answer"), "no answer")?;
    let garbled = made()?;
    assert!(
        matches!(&garbled, Err(Unmade::ForNow(why)) if why.contains("does not read")),
        "{garbled:?}"
    );
    world.answers_of("HEAD:src", &Answered::Index(world.index()?))?;
    let other = made()?;
    assert!(
        matches!(&other, Err(Unmade::ForNow(why)) if why.contains("other files were read")),
        "{other:?}"
    );
    Ok(())
}

/// Breaks: build a repository here because the code of its functions is asked for; ask for a file that lies here; keep one that
/// is not what its name says, or no code; lose the index
/// where one is missing; read a commit anew more than once for that; or end without another try where the call fails.
#[test]
fn the_code_of_functions_comes_from_the_other_machine() -> Outcome {
    let world = World::new()?;
    let compiler = world.compiler(false)?;
    fs::write(
        world.at("build/compiles.toml"),
        "functions = [\"acme/station\"]\n",
    )?;
    let by = World::settings(&compiler, "acme/station")?;
    assert!(by.functions);
    assert_eq!(by.target.as_deref(), Some(TARGET));
    let code = |name: &str| Draft::new(name.to_owned()).written();
    let (one, two, three) = (code("one")?, code("two")?, code("three")?);
    let of_three = name_of(&three);
    let [of_one, of_two, of_none] = [&*one, &*two, b"no code"].map(name_of);
    let shelf = Shelf::of(&world.at("state"), &"acme/station".parse()?);
    let keeps = |names: &[&str]| -> Outcome<String> {
        world.answers(&Answered::Index(world.with_code(names)?))?;
        let made = world.made(&compiler, (Place::Main, &by))?;
        let made = made.map_err(|why| why.to_string())?;
        shelf.keep(&made, None)?;
        Ok(String::from_utf8(made.written()?)?)
    };
    let asked = || fs::read_to_string(world.at("server/asked"));
    let room = world.at("state/indexes/acme/station/flows");

    world.gives(&[(&of_one, &one)])?;
    assert!(keeps(&[&of_one])?.contains(&of_one));
    assert_eq!(fs::read(room.join(&of_one))?, one);
    assert!(asked()?.contains(&of_one));

    let absent = name_of(b"absent");
    let other = name_of(b"other");
    world.gives(&[(&of_two, &two), (&of_none, b"no code"), (&other, &one)])?;
    let told = keeps(&[&of_one, &of_two, &of_none, &other, &absent])?;
    assert_eq!(world.orders(), 2, "it is read anew once");
    assert!(!asked()?.contains(&of_one) && asked()?.contains(&of_two));
    for name in [&of_one, &of_two] {
        assert!(
            told.contains(name.as_str()) && room.join(name).is_file(),
            "{told}"
        );
    }
    for name in [&of_none, &other, &absent] {
        assert!(
            !told.contains(name.as_str()) && !room.join(name).exists(),
            "{told}"
        );
    }
    for why in [
        "its file is not read: ",
        "that of another build",
        "its file is gone",
    ] {
        assert!(told.contains(why), "{why}: {told}");
    }

    fs::remove_file(world.at("server/code"))?;
    world.answers(&Answered::Index(world.with_code(&[&of_two, &absent])?))?;
    fs::write(world.at("server/cut"), "")?;
    let cut = world.made(&compiler, (Place::Main, &by))?;
    assert!(cut.map_err(|why| why.to_string())?.is_lost());
    fs::remove_file(world.at("server/cut"))?;
    let silent = world.made(&compiler, (Place::Main, &by))?;
    let silent = silent.map_err(|why| why.to_string())?;
    assert!(silent.may_grow() && !silent.is_lost());
    let told = String::from_utf8(silent.written()?)?;
    assert!(
        told.contains(&of_two) && told.contains("its file did not come: "),
        "{told}"
    );
    let orders = world.orders();
    world.gives(&[(&of_three, &three)])?;
    world.answers(&Answered::Index(world.with_code(&[&of_two, &of_three])?))?;
    let again = world.made(&compiler, (Place::Main, &by))?;
    let again = again.map_err(|why| why.to_string())?;
    assert!(
        !again.may_grow() && String::from_utf8(again.written()?)?.contains(&of_three)
    );
    assert_eq!(world.orders(), orders, "it is not read anew");
    world.answers(&Answered::Index(world.index()?))?;
    let without = world.made(&compiler, (Place::Main, &by))?;
    assert!(
        matches!(&without, Err(Unmade::ForNow(why)) if why.contains("lacks the code of its functions")),
        "{without:?}"
    );
    fs::remove_file(world.at("server/asked"))?;
    assert!(keeps(&[&of_one, &of_two])?.contains(&of_one));
    assert!(!world.at("server/asked").exists(), "all of it lies here");
    Ok(())
}

/// Breaks: ask for a refused answer again and again, as it is; have a commit read more than once for one try; or read one
/// anew whose answer is good.
#[test]
fn a_refused_answer_is_made_anew_once() -> Outcome {
    let world = World::new()?;
    let compiler = world.compiler(false)?;
    let by = World::settings(&compiler, "acme/station")?;
    let made = || world.made(&compiler, (Place::Main, &by));
    let index = world.index()?;
    assert_eq!(made()?, Ok(index.clone()));
    fs::rename(world.at("server/answer"), world.at("server/next"))?;
    fs::write(world.at("server/answer"), "no answer")?;
    assert_eq!(made()?, Ok(index.clone()));
    assert_eq!(made()?, Ok(index));
    assert_eq!(world.orders(), 2);

    fs::write(world.at("server/answer"), "no answer")?;
    assert!(matches!(made()?, Err(Unmade::ForNow(_))));
    assert_eq!(world.orders(), 3);
    Ok(())
}

/// Breaks: send the code of others, a repository that the settings keep here, or anything of a program that no commit names;
/// or a commit whose submodules this machine alone fetches.
#[test]
fn what_no_other_machine_may_read_is_built_here() -> Outcome {
    let world = World::new()?;
    let compiler = world.compiler(false)?;
    for repo in ["acme/kept", "other/yard"] {
        assert_eq!(World::settings(&compiler, repo)?.target, None, "{repo}");
        assert!(!compiler.goes_beside(&repo.parse()?), "{repo}");
    }
    let dev = world.compiler(true)?;
    let here = World::settings(&dev, "acme/station")?;
    assert_eq!(here.target, None);
    let pointed = Place::Pointed {
        left: Left::ByOthers,
    };
    for place in [Place::Main, pointed] {
        assert_eq!(world.made(&compiler, (place, &here))?, Err(built_here()));
    }

    let mut world = world;
    let info = format!("160000,{},lib", world.commit);
    world
        .clone
        .run(&["update-index", "--add", "--cacheinfo", &info]);
    world.clone.run(&["commit", "-q", "-m", "a library"]);
    world.commit = world.clone.head().parse()?;
    let by = World::settings(&compiler, "acme/station")?;
    assert!(by.target.is_some());
    let made = world.made(&compiler, (Place::Main, &by))?;
    assert_eq!(made, Err(built_here()));
    assert_eq!(world.orders(), 0);
    Ok(())
}
