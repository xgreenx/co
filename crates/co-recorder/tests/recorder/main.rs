//! What a test ran is recorded, whatever became of the programs that it started.
#![cfg(target_os = "linux")]

use co_callers::{
    RanFunction,
    Record,
    Test,
};
use co_core::Sha;
use co_recorder::{
    Counts,
    CountsError,
    Folder,
    List,
    RecordError,
};
use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs,
    path::Path,
    process::Command,
};
use tempfile::TempDir;

/// A test program: its test starts programs that end in each way.
const SHOP: &str = r#"use std::{env, io::{BufRead, BufReader}, os::unix::process::CommandExt, process::{Command, Stdio}};
fn by_nobody() { println!("nobody"); }
fn by_the_test() { println!("test"); }
fn by_the_killed() { println!("ready"); }
fn before_it_turned() { println!("before"); }
fn after_it_turned() { println!("after"); }
fn main() {
    let shop = || Command::new("/proc/self/exe");
    match env::args().nth(1).as_deref() {
        Some("killed") => { by_the_killed(); loop { std::thread::park(); } }
        Some("turns") => { before_it_turned(); panic!("{}", shop().arg("turned").exec()); }
        Some("turned") => after_it_turned(),
        Some("nobody") => by_nobody(),
        _ => {
            by_the_test();
            let mut killed = shop().arg("killed").env_clear().stdout(Stdio::piped()).spawn().unwrap();
            BufReader::new(killed.stdout.take().unwrap()).read_line(&mut String::new()).unwrap();
            killed.kill().unwrap();
            killed.wait().unwrap();
            assert!(shop().arg("turns").status().unwrap().success());
        }
    }
}
"#;

/// A repository with one counted test program.
struct Shop {
    root: TempDir,
    folder: Folder,
}

impl Shop {
    fn built() -> Shop {
        let root = TempDir::new().unwrap();
        let folder = Folder(root.path().join("ran"));
        folder.prepare(&root.path().join("name.o")).unwrap();
        fs::write(root.path().join("shop.rs"), SHOP).unwrap();
        let compiled = Command::new(env!("CARGO_BIN_EXE_co-recorder"))
            .args(["rustc", "--crate-name", "shop", "shop.rs"])
            .env("CO_RECORDER_FOLDER", &folder.0)
            .current_dir(root.path())
            .status();
        assert!(compiled.unwrap().success());
        Shop { root, folder }
    }

    fn program(&self) -> OsString {
        self.root.path().join("shop").into()
    }

    /// Its list, in which stand tests of these names, and one that runs only when it is asked for.
    fn list(&self, names: &[&str]) -> List {
        let mut cases: Vec<String> = names
            .iter()
            .map(|name| format!(r#""{name}": {{"ignored": false}}"#))
            .collect();
        cases.push(r#""slow": {"ignored": true}"#.to_owned());
        let text = format!(
            r#"{{"rust-build-meta": {{"target-directory": "{root}", "non-test-binaries": {{}}}},
                "rust-suites": {{"shop::shop": {{"binary-path": "{root}/shop", "testcases": {{{cases}}}}}}}}}"#,
            root = self.root.path().display(),
            cases = cases.join(",")
        );
        serde_json::from_str(&text).unwrap()
    }

    fn record(&self, names: &[&str]) -> Result<Record, RecordError> {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let commit: Sha = commit.parse().unwrap();
        let root = self.root.path().to_str().unwrap();
        self.folder.record(&self.list(names), commit, root)
    }
}

fn test(name: &str) -> Test {
    Test {
        program: "shop::shop".to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn a_test_is_recorded_with_what_its_programs_ran() {
    let shop = Shop::built();
    let ended = shop.folder.run(&test("sells"), &[shop.program()]).unwrap();
    assert!(ended.success());

    let record = shop.record(&["sells"]).unwrap();
    let ran: BTreeSet<&RanFunction> = record.tests[&test("sells")]
        .iter()
        .map(|number| &record.functions[*number as usize])
        .collect();
    let lines: Vec<&str> = SHOP.lines().collect();
    let ran_line = |line: &usize| {
        let at = u32::try_from(line + 1).unwrap();
        ran.iter()
            .any(|one| (one.file.as_str(), one.first, one.last) == ("shop.rs", at, at))
    };
    let ran: Vec<&str> = (0..lines.len())
        .filter(ran_line)
        .map(|line| lines[line].split(['(', ' ']).nth(1).unwrap())
        .filter(|name| name.contains("by_") || name.contains("turned"))
        .collect();
    assert_eq!(
        ran,
        [
            "by_the_test",
            "by_the_killed",
            "before_it_turned",
            "after_it_turned"
        ]
    );
    assert_eq!(record.skipped, [test("slow")].into());
}

#[test]
fn a_test_without_a_record_leaves_none_for_all() {
    let shop = Shop::built();
    shop.folder.run(&test("sells"), &[shop.program()]).unwrap();
    let refused = shop.record(&["sells", "buys"]).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "1 tests have no record, such as shop::shop buys"
    );
}

#[test]
fn a_test_whose_counts_are_lost_has_no_record() {
    let shop = Shop::built();
    let hides = format!(
        "cd {} && own=$(ls) && mv $own ../away && ../shop nobody && mv ../away $own",
        shop.folder.0.display()
    );
    let ended = shop
        .folder
        .run(&test("hides"), &["sh".into(), "-c".into(), hides.into()]);
    assert!(ended.unwrap().success());
    shop.folder.run(&test("sells"), &[shop.program()]).unwrap();
    let record = shop.record(&["hides", "sells"]).unwrap();
    let named: Vec<&Test> = record.tests.keys().collect();
    assert_eq!(named, [&test("sells")]);
}

#[test]
fn a_test_that_fails_ends_as_its_program_does() {
    let shop = Shop::built();
    let ended = shop.folder.run(&test("fails"), &["false".into()]).unwrap();
    assert_eq!(ended.code(), Some(1));
}

/// The program, which records `commit` by the files in `folder`.
fn recorder(commit: &str, folder: &Path) -> Command {
    let mut recorder = Command::new(env!("CARGO_BIN_EXE_co-recorder"));
    recorder.arg(commit).current_dir(folder);
    // The test itself may be one that nextest started.
    let of_cargo = env::vars_os().map(|(name, _)| name).filter(|name| {
        let name = name.to_string_lossy();
        name.starts_with("NEXTEST") || name.starts_with("CARGO_TARGET")
    });
    for name in of_cargo {
        recorder.env_remove(name);
    }
    recorder
}

/// Prints the record of this repository's own commit, as a run of the program does.
#[test]
#[ignore = "it builds this repository with counters and runs every test of it"]
fn this_repository_is_recorded() {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&top)
        .output()
        .unwrap();
    let commit = String::from_utf8(head.stdout).unwrap();
    let ended = recorder(commit.trim(), &top).status().unwrap();
    assert!(ended.success(), "{ended}");
}

/// Breaks: hand cargo settings that it does not read, or print no record below the tests' output.
#[test]
fn a_workspace_s_tests_are_recorded_by_the_program_alone() {
    let root = TempDir::new().unwrap();
    let write = |file: &str, text: &str| {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
    );
    write("src/lib.rs", "pub fn sells() {}\npub fn closes() {}\n");
    write("src/main.rs", "fn main() {\n    shop::closes();\n}\n");
    write(
        "tests/day.rs",
        "#[test]\nfn it_sells() {\n    shop::sells();\n}\n#[test]\nfn it_closes() {\n    \
         assert!(std::process::Command::new(env!(\"CARGO_BIN_EXE_shop\")).status().unwrap().success());\n    \
         std::process::Command::new(\"sh\").args([\"-c\", \"while echo late; do sleep 0.1; done\"]).spawn().unwrap();\n}\n",
    );
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let ended = recorder(commit, root.path()).output().unwrap();
    let said = String::from_utf8_lossy(&ended.stderr);
    assert!(ended.status.success(), "{said}");
    let output = String::from_utf8(ended.stdout).unwrap();
    assert_eq!(output.lines().last(), Some("co-recorder: ends"));
    let record = Record::in_output(&output, &commit.parse().unwrap())
        .unwrap()
        .unwrap();
    let of_library = |name: &str| -> Vec<u32> {
        let test = Test {
            program: "shop::day".to_owned(),
            name: name.to_owned(),
        };
        let ran = record.tests[&test].iter();
        let ran = ran.map(|number| &record.functions[*number as usize]);
        ran.filter(|one| one.file == "src/lib.rs")
            .map(|one| one.first)
            .collect()
    };
    assert_eq!(
        (of_library("it_sells"), of_library("it_closes")),
        (vec![1], vec![2])
    );
    assert_eq!(record.commit.to_string(), commit);
}

#[test]
fn counts_of_another_form_are_refused() {
    assert_eq!(Counts(&[0; 200]).ran(), Ok(BTreeSet::new()));
    let head: Vec<u8> = [0xff_6c_70_72_6f_66_72_81_u64, 12]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .chain([0; 200])
        .collect();
    assert_eq!(
        Counts(&head).ran(),
        Err(CountsError::Form(0xff_6c_70_72_6f_66_72_81, 12))
    );
}
