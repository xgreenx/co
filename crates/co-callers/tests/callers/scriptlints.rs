//! What a change brings by the lints that the compiler of TypeScript reads scripts for. A program of the test's own stands in
//! the place of `node`: it writes the facts that the test gives it.

use crate::{
    compiled::{
        Outcome,
        Written as _,
    },
    older::Update as _,
    readers::Station,
};
use co_callers::{
    Asked,
    Brought,
    Find,
    Index,
    MAKER,
    NoPart,
    Shelf,
    Unseen,
};
use co_core::{
    Sha,
    System,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    slice::from_ref,
};
use tempfile::TempDir;

/// What the script writes, as its own test proves.
const TOLD: &str = include_str!("../../script/told.json");

/// The programs that read scripts, in a folder of their own.
pub(crate) struct Place(TempDir);

impl Place {
    /// With the version `version` of `typescript`, and a `node` that runs the lines `does`.
    fn with(version: &str, does: &str) -> Outcome<Place> {
        let place = tempfile::tempdir()?;
        let package = place.path().join("node_modules/typescript");
        fs::create_dir_all(&package)?;
        fs::write(
            package.join("package.json"),
            format!("{{\"version\": \"{version}\"}}"),
        )?;
        let node = place.path().join("node");
        fs::write(&node, format!("#!/bin/sh\n{does}\n"))?;
        fs::set_permissions(&node, fs::Permissions::from_mode(0o755))?;
        Ok(Place(place))
    }

    /// Whose `node` writes `facts`, and keeps what it was given.
    pub(crate) fn that_writes(facts: &str) -> Outcome<Place> {
        let place = Place::with("7.1.2", "")?;
        let folder = place.0.path();
        fs::write(folder.join("facts"), facts)?;
        let (from, given) = (folder.join("facts"), folder.join("given"));
        let does = format!(
            "#!/bin/sh\ncat > '{}'\ncp '{}' \"$4\"\n",
            given.display(),
            from.display()
        );
        fs::write(folder.join("node"), does)?;
        Ok(place)
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.path()
    }
}

/// A place that a lint asks about, as the script writes it.
fn place(file: &str, line: u32, lint: &str, of: &[&str], size: Option<u32>) -> String {
    let of: Vec<String> = of.iter().map(|name| format!("\"{name}\"")).collect();
    let size = size.map_or_else(String::new, |size| format!("\"size\":{size},"));
    format!(
        "{{\"file\":\"{file}\",\"line\":{line},\"lint\":\"{lint}\",\"of\":[{}],{size}\"says\":\"{lint}\"}}",
        of.join(",")
    )
}

/// The index of a page of the scripts `a.ts` and `b.ts`, of which the script tells `places`.
fn index(places: &[String]) -> Outcome<Index> {
    let facts = format!(
        "{{\"symbols\":[],\"files\":[],\"finds\":[{}],\"unread\":[],\"broken\":[]}}",
        places.join(",")
    );
    let station =
        Station::of(&[("package.json", "{}"), ("a.ts", "1\n"), ("b.ts", "2\n")])?;
    Ok(station.scripts(Place::that_writes(&facts)?.path())?)
}

/// What a change of `a.ts` brings where the script told `before` without it and tells `after` with it: the place and the key of
/// each.
fn brings(before: &[String], after: &[String]) -> Outcome<Vec<String>> {
    let touched = BTreeSet::from(["a.ts"]);
    let finds = index(after)?.brings(&index(before)?, &touched);
    let told = |find: &Find| format!("{}:{} {}", find.file, find.line, find.key);
    Ok(finds.expect("both have lints").iter().map(told).collect())
}

/// Breaks: read another form than the script writes; hand it other paths than the commit's; or lose the size in the key.
#[test]
fn what_the_script_tells_is_found_in_the_change() -> Outcome {
    let station = Station::of(&[("package.json", "{}"), ("page.ts", "1\n")])?;
    let place = Place::that_writes(TOLD)?;
    let after = station.scripts(place.path())?;
    let given = fs::read_to_string(place.path().join("given"))?;
    let paths = r#"{"paths":["package.json","page.ts"],"tests":[],"modules":"#;
    assert!(given.starts_with(paths), "{given}");
    let finds = after.brings(&index(&[])?, &BTreeSet::from(["page.ts"]));
    let finds = finds.expect("both have lints");
    let told: Vec<_> = finds
        .iter()
        .map(|find| (find.lint.as_str(), find.line, find.key.as_str()))
        .collect();
    assert_eq!(
        told,
        [
            ("branches-on-one-value", 2, "kind:3"),
            ("unused-code", 6, "spare")
        ]
    );
    Ok(())
}

/// Breaks: keep a project's own packages from the script; hand them over after ours, so that ours win; or take a crate for a
/// package of npm.
#[test]
fn the_packages_of_a_project_reach_the_script_before_ours() -> Outcome {
    let rules = "[[package]]\nname = \"plover\"\ncalls = [\"ask\"]\n\n[[module]]\nname = \"@gull/*\"\ncalls = [\"ask\"]\ngives = [\"ask\"]\n\n[[module]]\nname = \"axios\"\n";
    let station = Station::of(&[
        ("callers.toml", rules),
        ("package.json", "{}"),
        ("page.ts", "1\n"),
    ])?;
    let place = Place::that_writes(TOLD)?;
    station.scripts(place.path())?;
    let given = fs::read_to_string(place.path().join("given"))?;
    let own = r#""modules":[[{"name":"@gull/*","calls":["ask"],"sends":[],"gives":["ask"]},{"name":"axios","calls":[],"sends":[],"gives":[]}],[{"name":"axios","calls":["default","#;
    assert!(given.contains(own), "{given}");
    Ok(())
}

/// Breaks: tell the script of no test file, or forget those that the project's settings name.
#[test]
fn the_script_is_told_which_files_are_tests() -> Outcome {
    let station = Station::of(&[
        ("callers.toml", "[tests]\nfiles = [\"checks/**\"]\n"),
        ("package.json", "{}"),
        ("checks/page.ts", "1\n"),
        ("contest/page.ts", "1\n"),
        ("page.test.ts", "1\n"),
        ("page.ts", "1\n"),
        ("src/__tests__/page.ts", "1\n"),
    ])?;
    let place = Place::that_writes(TOLD)?;
    station.scripts(place.path())?;
    let given = fs::read_to_string(place.path().join("given"))?;
    let tests = r#""tests":["checks/page.ts","page.test.ts","src/__tests__/page.ts"]"#;
    assert!(given.contains(tests), "{given}");
    Ok(())
}

/// Breaks: take a row that no import fits, and leave its writer to wonder why nothing is found.
#[test]
fn a_row_for_a_part_of_a_package_is_refused() -> Outcome {
    for (name, package) in [
        ("crab/east", "crab"),
        ("crab/*", "crab"),
        ("@gull/crab/east", "@gull/crab"),
    ] {
        let rules = format!("[[module]]\nname = \"{name}\"\n");
        let station = Station::of(&[
            ("callers.toml", &rules),
            ("package.json", "{}"),
            ("page.ts", "1\n"),
        ])?;
        let refused = station.scripts(Place::that_writes(TOLD)?.path());
        let told = refused.expect_err("no index").to_string();
        let part = format!(
            "`{name}` is a part of the package `{package}`: a row goes by the package"
        );
        assert!(told.contains(&part), "{told}");
    }
    Ok(())
}

/// Breaks: take a call for an ask in one language and for a write in the other, and tell nobody.
#[test]
fn a_row_that_names_a_call_as_an_ask_and_as_a_write_is_refused() -> Outcome {
    for kind in ["package", "module"] {
        let rules = format!(
            "[[{kind}]]\nname = \"crab\"\ncalls = [\"ask\", \"dig\"]\nsends = [\"write\", \"dig\"]\n"
        );
        let station = Station::of(&[
            ("callers.toml", &rules),
            ("package.json", "{}"),
            ("page.ts", "1\n"),
        ])?;
        let refused = station.scripts(Place::that_writes(TOLD)?.path());
        let told = refused.expect_err("no index").to_string();
        let twice = "`dig` of `crab` stands in `calls` and in `sends`";
        assert!(told.contains(twice), "{told}");
    }
    Ok(())
}

/// Breaks: hold the text of all scripts at once, however much that is; or that of the pages.
#[test]
fn scripts_and_pages_of_too_much_text_are_not_read() -> Outcome {
    let large = "/".repeat(1 << 20);
    for (ending, told) in [("ts", 65), ("html", 1)] {
        let station = Station::of(&[("package.json", "{}"), ("0.ts", "1\n")])?;
        for nth in 0..65 {
            station.code().put(&format!("{nth}.{ending}"), &large)?;
        }
        let files = (0..told).map(|nth| format!(r#"{{"file":"{nth}.ts","names":[]}}"#));
        let files = files.collect::<Vec<_>>().join(",");
        let facts = format!(
            r#"{{"symbols":[],"files":[{files}],"finds":[],"unread":[],"broken":[]}}"#
        );
        let refused = station.scripts(Place::that_writes(&facts)?.path());
        assert_eq!(
            refused.expect_err("no index").to_string(),
            "its code, its pages and their settings take more than 64 MB"
        );
    }
    Ok(())
}

/// What the script tells of `a.js` with `names` in it, each by its line, its column and the number of what it means: the
/// script itself, `a`, `f`, what `f` takes, `g`, and what the browser calls to have a listener called.
fn told_of(names: &str) -> String {
    format!(
        r#"{{"symbols":["scip-typescript npm . . `a.js`/","scip-typescript npm . . `a.js`/a().",
        "scip-typescript npm . . `a.js`/f().","scip-typescript npm . . `a.js`/f().(cb)","scip-typescript npm . . `a.js`/g().",
        "scip-typescript npm typescript . lib/`lib.dom.d.ts`/Element#addEventListener()."],
        "files":[{{"file":"a.js","names":[[1,0,0,1,2],{names}]}}],"finds":[],"unread":[],"broken":[]}}"#
    )
}

/// Breaks: walk to each name from the begin of its line; look through all names, or all strings, for each listener; or look
/// for each name on its whole line, as a route of Rust is looked for: then this takes minutes or hours, and a run ends it.
/// Or count a column in bytes.
#[test]
fn a_packed_script_is_read_in_one_pass() -> Outcome {
    let shown = "/* \u{fc} \u{1f600} */const a = () => 1;";
    let heard = "x.addEventListener('click',a);";
    let (begins, many) = (shown.encode_utf16().count(), 10_000);
    let names = (0..many).map(|nth| {
        let begins = begins + nth * heard.len();
        format!("[1,{},5],[1,{},1]", begins + 2, begins + 27)
    });
    let names = names.collect::<Vec<_>>().join(",");
    let facts = told_of(&format!("[1,{},1,1,1],{names}", begins - 12));
    let packed = format!("{shown}{}", heard.repeat(many));
    let station = Station::of(&[("package.json", "{}"), ("a.js", &packed)])?;
    let index = station.scripts(Place::that_writes(&facts)?.path())?;
    let written = String::from_utf8(index.written()?)?;
    assert!(written.contains("click in a.js"), "{written}");
    Ok(())
}

/// Breaks: take what is called behind a listener for a part of it; or read the names of a line in the order they are told.
#[test]
fn a_listener_is_what_stands_in_its_argument() -> Outcome {
    let script = "const f = (cb) => { x.addEventListener('click',a); cb(); };\nfunction g() { f(b) }";
    let station = Station::of(&[("package.json", "{}"), ("a.js", script)])?;
    let names =
        "[1,51,3],[1,47,1],[1,22,5],[1,11,3,1,1],[1,6,2,1,1],[2,9,4,2,2],[2,15,2]";
    let index = station.scripts(Place::that_writes(&told_of(names))?.path())?;
    let written = String::from_utf8(index.written()?)?;
    assert!(
        written.contains("click in a.js::f\"") && !written.contains("click in a.js::g"),
        "{written}"
    );
    Ok(())
}

/// Break: take a script that the compiler gave nothing of for one that it read, and it looks clean.
#[test]
fn a_script_that_the_compiler_left_out_is_not_read() -> Outcome {
    let station =
        Station::of(&[("package.json", "{}"), ("a.ts", "1\n"), ("b.ts", "2\n")])?;
    let facts = r#"{"symbols":[],"files":[],"finds":[],"unread":["b.ts"],"broken":[]}"#;
    let index = station.scripts(Place::that_writes(facts)?.path())?;
    let written = String::from_utf8(index.written()?)?;
    assert!(
        written.contains("a.ts") && !written.contains("b.ts"),
        "{written}"
    );
    Ok(())
}

/// Breaks, each in turn: say nothing of settings that do not read; or name each of them.
#[test]
fn settings_that_do_not_read_are_told_in_one_line() -> Outcome {
    let gap = |broken: &str| -> Outcome<Option<String>> {
        let station = Station::of(&[("package.json", "{}"), ("a.ts", "1\n")])?;
        let facts = format!(
            r#"{{"symbols":[],"files":[],"finds":[],"unread":[],"broken":[{broken}]}}"#
        );
        let index = station.scripts(Place::that_writes(&facts)?.path())?;
        let written = String::from_utf8(index.written()?)?;
        let after = written.split_once("may be missing: ");
        let line = after.and_then(|(_, rest)| rest.split_once("whole"));
        Ok(line.and_then(|(first, rest)| {
            Some(format!("{first}whole{}", rest.split_once('.')?.0))
        }))
    };
    assert_eq!(gap("")?, None);
    let one = "`a/tsconfig.json` does not read whole";
    assert_eq!(gap(r#""a/tsconfig.json""#)?.as_deref(), Some(one));
    let all = gap(r#""a/tsconfig.json","b/tsconfig.json","c/tsconfig.json""#)?;
    assert_eq!(all, Some(format!("{one}, nor do 2 more")));
    Ok(())
}

/// Breaks: read a project at the top alone; or take the scripts beside one for a part of it.
#[test]
fn a_project_in_a_folder_is_read_and_scripts_without_one_are_not() -> Outcome {
    let place = Place::that_writes(TOLD)?;
    let read = |settings: &str| -> Outcome<Result<Index, NoPart>> {
        let station = Station::of(&[(settings, "{}"), ("page/page.js", "1\n")])?;
        Ok(station.scripts(place.path()))
    };
    read("page/package.json")??;
    read("page/tsconfig.json")??;
    let refused = read("pages/package.json")?.expect_err("no project");
    assert_eq!(
        refused.to_string(),
        "this repository holds no code that can be read here"
    );
    Ok(())
}

/// Breaks: ask about what stood before, wherever its line went; about a chain that lost a branch; or not about one that grew,
/// or about a short new one beside a long one that stood.
#[test]
fn only_what_a_change_adds_or_makes_worse_is_asked_about() -> Outcome {
    let chain =
        |line, size| place("a.ts", line, "branches-on-one-value", &["kind"], Some(size));
    assert_eq!(brings(&[chain(3, 4)], &[chain(9, 4)])?, [""; 0]);
    assert_eq!(brings(&[chain(3, 4)], &[chain(3, 3)])?, [""; 0]);
    assert_eq!(brings(&[chain(3, 4)], &[chain(3, 5)])?, ["a.ts:3 kind:5"]);
    let both = [chain(3, 3), chain(9, 4)];
    assert_eq!(brings(&[chain(3, 4)], &both)?, ["a.ts:3 kind:3"]);
    let twice = [chain(3, 3), chain(9, 3)];
    assert_eq!(brings(&[], &twice)?, ["a.ts:3 kind:3", "a.ts:9 kind:3 2"]);
    let flags = |of: &[&str]| place("a.ts", 1, "flags-for-one-state", of, None);
    let (two, three) = (flags(&["open", "shut"]), flags(&["shut", "late", "open"]));
    assert_eq!(brings(from_ref(&three), from_ref(&two))?, [""; 0]);
    assert_eq!(brings(&[two], &[three])?, ["a.ts:1 shut late open"]);
    Ok(())
}

/// Breaks: ask about a place in a file that the change leaves alone; take one that moved for a new one; or miss a name whose
/// last use went from another file.
#[test]
fn a_change_answers_for_other_files_where_it_takes_a_last_use() -> Outcome {
    let of = |file, lint| place(file, 1, lint, &["lamp"], None);
    assert_eq!(brings(&[], &[of("b.ts", "loop-in-loop")])?, [""; 0]);
    assert_eq!(brings(&[], &[of("b.ts", "unused-code")])?, ["b.ts:1 lamp"]);
    let moved = brings(&[of("b.ts", "loop-in-loop")], &[of("a.ts", "loop-in-loop")])?;
    assert_eq!(moved, [""; 0]);
    Ok(())
}

/// Breaks: say nothing of a script that the compiler did not read; or ask about what may have stood there before.
#[test]
fn a_script_that_was_not_read_is_named() -> Outcome {
    let station =
        Station::of(&[("package.json", "{}"), ("a.ts", "1\n"), ("b.ts", "2\n")])?;
    let index = |finds: &str, unread: &str| -> Outcome<Index> {
        let facts = format!(
            "{{\"symbols\":[],\"files\":[],\"finds\":[{finds}],\"unread\":[{unread}],\"broken\":[]}}"
        );
        let place = Place::that_writes(&facts)?;
        Ok(station.scripts_at(&station.commit()?, place.path())?)
    };
    let before = index("", "\"a.ts\",\"b.ts\"")?;
    fs::write(station.code().join("a.ts"), "3\n")?;
    fs::write(station.code().join("b.ts"), "4\n")?;
    let find = place("a.ts", 1, "loop-in-loop", &["lamp"], None);
    let after = index(&find, "\"b.ts\"")?;

    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/post".parse()?);
    shelf.keep(&before, None)?;
    shelf.keep(&after, None)?;
    let asked = Asked {
        clone: station.code(),
        base: before.commit().clone(),
        head: after.commit().clone(),
    };
    let touched = BTreeSet::from(["a.ts", "b.ts"]);
    let brought = shelf.brings(&asked, &touched, &System::default())?;
    let Brought::Looked { finds, unread, .. } = brought else {
        return Err(format!("{brought:?}").into());
    };
    assert_eq!(finds, []);
    let all = ["a.ts", "b.ts"].map(|file| (file.to_owned(), Unseen::ByAll));
    assert_eq!(unread, all.into());
    Ok(())
}

/// Breaks: say that a test, or a library's contract, was not read, which no lint asks about; or say nothing of a contract of
/// the repository's own.
#[test]
fn of_the_contracts_not_read_only_a_deployed_one_is_named() -> Outcome {
    let contracts = ["lib/x/Lamp.sol", "src/Lamp.sol", "test/Lamp.t.sol"];
    let mut files = vec![("package.json", "{}"), ("a.ts", "1\n")];
    files.extend(contracts.map(|file| (file, "contract Lamp {}\n")));
    let station = Station::of(&files)?;
    let place = Place::that_writes(
        "{\"symbols\":[],\"files\":[],\"finds\":[],\"unread\":[],\"broken\":[]}",
    )?;
    let before = station.scripts_at(&station.commit()?, place.path())?;
    for file in contracts {
        fs::write(
            station.code().join(file),
            "contract Lamp { uint256 lit; }\n",
        )?;
    }
    let after = station.scripts_at(&station.commit()?, place.path())?;

    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/post".parse()?);
    shelf.keep(&before, None)?;
    shelf.keep(&after, None)?;
    let asked = Asked {
        clone: station.code(),
        base: before.commit().clone(),
        head: after.commit().clone(),
    };
    let brought = |file: &str| -> Outcome<Vec<String>> {
        let touched = BTreeSet::from([file]);
        match shelf.brings(&asked, &touched, &System::default())? {
            Brought::Looked { unread, .. } => Ok(unread.into_keys().collect()),
            other => Err(format!("{other:?}").into()),
        }
    };
    let named = contracts
        .map(brought)
        .into_iter()
        .collect::<Outcome<Vec<_>>>()?;
    assert_eq!(named, [vec![], vec!["src/Lamp.sol".to_owned()], vec![]]);
    Ok(())
}

/// The version before had no lint for the place, which stands at both ends of a change. Breaks: compare a head that one version
/// read with a base that another one did, so that the change brings what only the lints brought; or say for good that there is
/// nothing to compare with.
#[test]
fn a_lint_that_came_with_an_update_is_no_fault_of_the_change() -> Outcome {
    let station = Station::of(&[("package.json", "{}"), ("a.ts", "1\n")])?;
    let base = station.commit()?;
    fs::write(station.code().join("a.ts"), "3\n")?;
    let head = station.commit()?;
    let index = |commit: &Sha, finds: &str| -> Outcome<Index> {
        let facts = format!(
            "{{\"symbols\":[],\"files\":[],\"finds\":[{finds}],\"unread\":[],\"broken\":[]}}"
        );
        Ok(station.scripts_at(commit, Place::that_writes(&facts)?.path())?)
    };
    let find = place("a.ts", 1, "loop-in-loop", &["lamp"], None);
    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/post".parse()?);
    let asked = Asked {
        clone: station.code(),
        base: base.clone(),
        head: head.clone(),
    };
    let brought = || shelf.brings(&asked, &["a.ts"].into(), &System::default());
    let nothing = Brought::Looked {
        finds: Vec::new(),
        unread: BTreeMap::new(),
        before: BTreeMap::new(),
        fault: None,
    };
    shelf.keep(&index(&head, "")?, Some(&base))?;
    let folder = state.path().join("indexes/a/post");
    folder.update("before");
    assert_eq!(brought()?, Brought::NotYet, "its base is on its way");
    shelf.keep(&index(&head, "")?, Some(&base))?;
    assert_eq!(
        brought()?,
        Brought::NoBase,
        "this version read the head, and no commit before it"
    );
    shelf.keep(&index(&base, "")?, None)?;
    folder.update("before");
    assert_eq!(brought()?, nothing);

    shelf.keep(&index(&base, &find)?, None)?;
    assert_eq!(brought()?, nothing, "the base is read again");
    shelf.keep(&index(&head, &find)?, Some(&base))?;
    assert_eq!(brought()?, nothing, "both are");
    fs::remove_file(folder.join(format!("{base}.10-{MAKER}.gz")))?;
    assert_eq!(brought()?, nothing, "the head is");
    Ok(())
}

/// Breaks: read by a compiler whose answers the script does not know; or take what this machine lacks for the commit's fault,
/// by itself or beside what is that.
#[test]
fn a_program_that_is_not_there_is_named() -> Outcome {
    let refused = |place: &Path| -> Outcome<NoPart> {
        let station = Station::of(&[("package.json", "{}"), ("page.ts", "1\n")])?;
        Ok(station.scripts(place).expect_err("no index"))
    };
    let older = Place::with("7.1.1", "")?;
    let why = refused(older.path())?;
    assert!(
        matches!(&why, NoPart::NotInstalled { why, .. } if why.contains("`typescript` 7.1.2 is not there") && why.contains("7.1.1")),
        "{why:?}"
    );
    let why = refused(crate::NOWHERE.as_ref())?;
    assert!(
        matches!(&why, NoPart::NotInstalled { why, .. } if why.contains("/nowhere/node is not there")),
        "{why:?}"
    );
    let station = Station::of(&[
        ("package.json", "{}"),
        ("page.ts", "1\n"),
        ("foundry.toml", "[profile.default]\nsrc = \"/etc\"\n"),
        ("src/Shop.sol", "contract Shop {}\n"),
    ])?;
    let why = station
        .scripts(crate::NOWHERE.as_ref())
        .expect_err("no index");
    assert!(
        matches!(&why, NoPart::NotInstalled { why, .. } if why.contains("lead out of their repository")),
        "{why:?}"
    );
    Ok(())
}

/// Breaks: tell the place in the script in place of the error; say nothing of an end without an error; take it for this
/// machine's fault, so that each later look tries again; keep a stop by others as the commit's; or try again a script that
/// ended itself, which costs the commit the index of its other languages each time.
#[test]
fn a_script_that_fails_says_why() -> Outcome {
    let ended = |does: &str| -> Outcome<NoPart> {
        let station = Station::of(&[("package.json", "{}"), ("page.ts", "1\n")])?;
        let place = Place::with("7.1.2", does)?;
        Ok(station.scripts(place.path()).expect_err("no index"))
    };
    let fails =
        "printf 'typescript.mjs:7\\n  const x\\nTypeError: no tree\\n' >&2; exit 1";
    let why = ended(fails)?;
    assert!(
        matches!(&why, NoPart::InCommit(why) if why == "TypeError: no tree"),
        "{why:?}"
    );
    let why = ended("printf 'dyld: no library\\n' >&2; exit 1")?;
    assert!(
        matches!(&why, NoPart::InCommit(why) if why == "dyld: no library"),
        "{why:?}"
    );
    for stop in ["KILL", "TERM"] {
        let why = ended(&format!("kill -{stop} $$"))?;
        assert!(matches!(why, NoPart::ForNow(_)), "{why:?}");
    }
    let full = "FATAL ERROR: JavaScript heap out of memory";
    let why = ended(&format!("printf '{full}\\n 1: main\\n' >&2; kill -ABRT $$"))?;
    assert!(
        matches!(&why, NoPart::InCommit(why) if why == full),
        "{why:?}"
    );
    Ok(())
}

/// Breaks: let the base of one older version go because a newer one, which has not read the head, read it too.
#[test]
fn a_pair_that_answers_stays_after_a_second_update() -> Outcome {
    let station = Station::of(&[("package.json", "{}"), ("a.ts", "1\n")])?;
    let base = station.commit()?;
    fs::write(station.code().join("a.ts"), "3\n")?;
    let head = station.commit()?;
    fs::write(station.code().join("a.ts"), "4\n")?;
    let main = station.commit()?;
    let index = |commit: &Sha| -> Outcome<Index> {
        let facts =
            "{\"symbols\":[],\"files\":[],\"finds\":[],\"unread\":[],\"broken\":[]}";
        Ok(station.scripts_at(commit, Place::that_writes(facts)?.path())?)
    };
    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/post".parse()?);
    shelf.keep_main(&main)?;
    let asked = Asked {
        clone: station.code(),
        base: base.clone(),
        head: head.clone(),
    };
    let brought = || shelf.brings(&asked, &["a.ts"].into(), &System::default());
    let drop = || shelf.keep_only(&[head.clone()].into(), &BTreeMap::new());
    let nothing = Brought::Looked {
        finds: Vec::new(),
        unread: BTreeMap::new(),
        before: BTreeMap::new(),
        fault: None,
    };
    let folder = state.path().join("indexes/a/post");
    shelf.keep(&index(&base)?, None)?;
    shelf.keep(&index(&head)?, Some(&base))?;
    folder.update("first");
    drop()?;
    assert_eq!(brought()?, nothing, "after one update");
    // The next version reads the base before the head, and an update comes between the two.
    shelf.keep(&index(&base)?, None)?;
    assert_eq!(brought()?, nothing, "while the second version reads");
    folder.update("second");
    assert_eq!(
        brought()?,
        nothing,
        "after the second update, before anything goes"
    );
    drop()?;
    assert_eq!(brought()?, nothing, "after the second update");
    Ok(())
}
