//! What another machine answers of a commit, and all that has it not read.

use std::{
    collections::BTreeSet,
    io::{
        Read as _,
        Write as _,
    },
    os::unix::fs::symlink,
};

use co_callers::{
    Answered,
    Files,
    Index,
    MAKER,
    MOST_PACKED,
    NotRead,
    Question,
};
use co_core::{
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use flate2::{
    Compression,
    read::GzDecoder,
    write::GzEncoder,
};
use tempfile::TempDir;

use crate::{
    compiled::{
        Outcome,
        Written,
    },
    form::WRITTEN,
};

/// The files that the index of [`WRITTEN`] names, in a workspace.
const FILES: [&str; 8] = [
    "Cargo.toml",
    "src/lamp.rs",
    "src/lantern.rs",
    "page.ts",
    "Lamp.sol",
    "build.rs",
    "fuzz/lamp.rs",
    "lines.txt",
];
/// The commit in it.
const WRITTEN_OF: &str = "1111111111111111111111111111111111111111";
/// What a build of the whole commit gives beside it.
const TESTS: &str = r#","tests":{"commit":"1111111111111111111111111111111111111111","files":["src/lamp.rs"],
"scripts":{"lamp":[{"path":"assets","code":false}]},"left_out":[["src/lamp.rs","lamp::dark"]],"lacks":[],
"links":{"packages":{"":{"name":"lamp","workspace":"","targets":{"src/lamp.rs":"Library"}}},"pieces":[
{"package":"","name":"lamp::on","file":"src/lamp.rs","first":2,"last":5,"test":null,"for_tests":false,"uses":[0],
"by_trait":[],"stands_for":null,"reads":[{"path":"lines.txt","code":false}]}]}}"#;
const REMARKS: &str = r#","remarks":{"said":["warning: unused\n  --> src/lamp.rs:3"],"more":0,"unread":[]}"#;

/// A commit here of which another machine is asked.
struct Asked {
    clone: TempDir,
    question: Question,
}

impl Asked {
    fn new() -> Outcome<Asked> {
        Asked::beside(|_| Ok(()))
    }

    /// The same, where `adds` puts more into the commit.
    fn beside(adds: impl FnOnce(&TempDir) -> Outcome) -> Outcome<Asked> {
        let clone = tempfile::tempdir()?;
        clone.path().init("main");
        for file in FILES {
            clone.path().put(file, "\n")?;
        }
        clone.path().run(&["add", "."]);
        adds(&clone)?;
        clone.path().run(&["commit", "-q", "-m", "a lamp"]);
        let commit = clone.path().head().parse()?;
        let tree = clone.path().run(&["rev-parse", "HEAD^{tree}"]).parse()?;
        Ok(Asked {
            question: Question {
                repo: "a/lamp".parse()?,
                commit,
                tree,
                maker: MAKER.to_owned(),
                features: ["dim".parse()?].into(),
                functions: false,
                lent: BTreeSet::new(),
                target: "x86_64-unknown-linux-gnu".to_owned(),
            },
            clone,
        })
    }

    /// The text of the whole index of its commit.
    fn text(&self) -> String {
        let end = WRITTEN.trim_end().strip_suffix('}').expect("an index");
        let whole = format!("{end}{TESTS}{REMARKS}}}");
        whole
            .replace(WRITTEN_OF, self.question.commit.as_str())
            .replace("\"lint\":\"loop\"", "\"lint\":\"nested-deep\"")
    }

    /// The bytes that answer it with the index of `text`.
    fn packed(&self, text: &str) -> Outcome<Vec<u8>> {
        let mut packed = Vec::new();
        let index = Index::read(text.as_bytes())?;
        self.question.answer(&Answered::Index(index), &mut packed)?;
        Ok(packed)
    }

    fn read(&self, packed: &[u8]) -> Result<Answered, NotRead> {
        let files = Files {
            clone: self.clone.path(),
            commit: &self.question.commit,
            runner: &System::default(),
        };
        let lints = BTreeSet::from(["nested-deep"]);
        self.question.read(packed, &files, &lints)
    }

    /// What is read of the answer with `new` in the place of `old`.
    fn told(&self, old: &str, new: &str) -> Outcome<Result<Index, String>> {
        let text = self.text();
        assert!(text.contains(old), "{old}");
        let read = self.read(&self.packed(&text.replace(old, new))?);
        Ok(match read {
            Ok(Answered::Index(index)) => Ok(index),
            Ok(other) => return Err(format!("{other:?}").into()),
            Err(why) => Err(why.to_string()),
        })
    }
}

/// Breaks: leave out the tests or the remarks, which a shelf keeps apart; drop a gap or a part that the commit keeps from the
/// compiler; refuse a commit for these.
#[test]
fn an_answer_gives_the_index_that_was_made() -> Outcome {
    let asked = Asked::new()?;
    let made = Index::read(asked.text().as_bytes())?;
    let read = asked.read(&asked.packed(&asked.text())?)?;
    assert_eq!(read, Answered::Index(made));
    for answered in [
        Answered::Never("no code".to_owned()),
        Answered::NotNow("no network".to_owned()),
    ] {
        let mut packed = Vec::new();
        asked.question.answer(&answered, &mut packed)?;
        assert_eq!(asked.read(&packed)?, answered);
    }
    Ok(())
}

/// Breaks: leave the index or its tests the commit that the machine which made it knows; answer with a part of an index.
#[test]
fn an_answer_names_the_commit_that_was_asked_for() -> Outcome {
    let asked = Asked::new()?;
    let own = asked.question.commit.as_str();
    let made = Index::read(asked.text().replace(own, WRITTEN_OF).as_bytes())?;
    let mut packed = Vec::new();
    let answered = Answered::of(made, &asked.question);
    asked.question.answer(&answered, &mut packed)?;
    let known = Index::read(asked.text().as_bytes())?;
    assert_eq!(asked.read(&packed)?, Answered::Index(known));

    let part = asked.text().replacen('{', "{\"later\":true,", 1);
    let answered = Answered::of(Index::read(part.as_bytes())?, &asked.question);
    assert!(matches!(answered, Answered::NotNow(_)), "{answered:?}");
    Ok(())
}

/// Breaks: compare one of the fields no more.
#[test]
fn an_answer_to_another_question_is_not_read() -> Outcome {
    let asked = Asked::new()?;
    let other: Sha = WRITTEN_OF.parse()?;
    let own = || asked.question.clone();
    let others = [
        (
            "another repository",
            Question {
                repo: "b/lamp".parse()?,
                ..own()
            },
        ),
        (
            "another commit",
            Question {
                commit: other.clone(),
                ..own()
            },
        ),
        (
            "other files",
            Question {
                tree: other,
                ..own()
            },
        ),
        (
            "another version",
            Question {
                maker: "0".to_owned(),
                ..own()
            },
        ),
        (
            "other features",
            Question {
                features: BTreeSet::new(),
                ..own()
            },
        ),
        (
            "the code of functions",
            Question {
                functions: true,
                ..own()
            },
        ),
        (
            "other folders",
            Question {
                lent: ["KEYS".to_owned()].into(),
                ..own()
            },
        ),
        (
            "another system",
            Question {
                target: "aarch64-apple-darwin".to_owned(),
                ..own()
            },
        ),
    ];
    for (why, question) in others {
        let mut packed = Vec::new();
        let index = Index::read(asked.text().as_bytes())?;
        question.answer(&Answered::Index(index), &mut packed)?;
        let refused = asked.read(&packed).unwrap_err().to_string();
        assert!(refused.contains(why), "{refused}");
    }
    let refused = asked.told(asked.question.commit.as_str(), WRITTEN_OF)?;
    assert!(refused.unwrap_err().contains("another commit"));
    Ok(())
}

/// Breaks: take a commit with Rust for one without a find where the answer leaves out what the lints, clippy or the compiler
/// read, where another try may give more, or where clippy is clean of code that was not read.
#[test]
fn what_was_not_looked_at_is_no_commit_without_a_find() -> Outcome {
    let asked = Asked::new()?;
    let clean = r#""said":[]"#;
    let warned = r#""said":["warning: unused\n  --> src/lamp.rs:3"]"#;
    let root = r#""unread":{"The Rust was not read":"no compiler"}"#;
    for (old, new, lacks) in [
        (REMARKS, "", "what clippy says"),
        ("\"lints\":{", "\"once\":{", "what the lints find"),
        (
            "\"files\":[\"src/lamp.rs\"],\n    \"gaps\"",
            "\"gaps\"",
            "the files",
        ),
        ("\"gaps\"", "\"later\":true,\"gaps\"", "another try"),
        (
            "\"gaps\"",
            "\"absent\":[\"/opt/solc\"],\"gaps\"",
            "another try",
        ),
    ] {
        let refused = asked.told(old, new)?.unwrap_err();
        assert!(refused.contains(lacks), "{refused}");
    }
    let text = asked
        .text()
        .replace(r#""unread":{"the page":"no compiler"}"#, root);
    // One that does not compile is kept, and is not clean.
    assert!(matches!(
        asked.read(&asked.packed(&text)?)?,
        Answered::Index(_)
    ));
    let refused = asked.read(&asked.packed(&text.replace(warned, clean))?);
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("why clippy did not look")
    );
    Ok(())
}

/// Breaks: leave the files of one part unlooked at; take a link or a submodule for a file.
#[test]
fn each_file_of_an_answer_is_a_regular_one_of_the_commit() -> Outcome {
    let asked = Asked::beside(|clone| {
        symlink("/etc/hosts", clone.path().join("linked.rs"))?;
        clone.path().run(&["add", "linked.rs"]);
        let info = format!("160000,{WRITTEN_OF},lib/oil");
        clone
            .path()
            .run(&["update-index", "--add", "--cacheinfo", &info]);
        Ok(())
    })?;
    let places = [
        r#""at":{"file":"src/lamp.rs","line":3},
            "first""#,
        r#""files":["src/lamp.rs"],
    "gaps""#,
        r#""finds":[{"file":"src/lamp.rs""#,
        r#""stands":[{"file":"src/lamp.rs""#,
        r#""blocks":[{"file":"src/lamp.rs""#,
        r#""uncalled":[{"at":{"file":"src/lamp.rs""#,
        r#""shapes":[
        {
            "file":"src/lamp.rs""#,
        r#"","files":["src/lamp.rs"],
"scripts""#,
        r#"[["src/lamp.rs","lamp::dark"]]"#,
        r#"{"src/lamp.rs":"Library"}"#,
        r#""name":"lamp::on","file":"src/lamp.rs""#,
    ];
    let others = [
        (r#""read":["page.ts"]"#, "page.ts"),
        (
            r#""places":[
                {"file":"page.ts""#,
            "page.ts",
        ),
        (r#""read":["Lamp.sol"]"#, "Lamp.sol"),
        (r#""into":["Lamp.sol""#, "Lamp.sol"),
        (r#""read_word":["Lamp.sol"]"#, "Lamp.sol"),
        (r#""built":["build.rs"]"#, "build.rs"),
        (r#""parsed":["fuzz/lamp.rs"]"#, "fuzz/lamp.rs"),
    ];
    let places = places.map(|place| (place, "src/lamp.rs"));
    for (place, file) in places.into_iter().chain(others) {
        for other in [
            "/etc/hosts",
            "../lamp.rs",
            "gone.rs",
            "linked.rs",
            "lib/oil",
        ] {
            let refused = asked.told(place, &place.replace(file, other))?;
            let refused = refused.expect_err(place);
            assert!(refused.contains("no regular file"), "{place}: {refused}");
        }
    }
    // A contract calls what a submodule holds.
    let (item, below) = (places[0].0, "lib/oil/src/Oil.sol");
    assert!(
        asked
            .told(item, &item.replace("src/lamp.rs", below))?
            .is_ok()
    );
    let out = "lib/oil/../../../x";
    assert!(
        asked
            .told(item, &item.replace("src/lamp.rs", out))?
            .is_err()
    );
    Ok(())
}

/// Breaks: read an answer without the code of functions that was asked for, or one whose crate begins in no file of the commit.
#[test]
fn an_answer_holds_the_code_of_functions_that_was_asked_for() -> Outcome {
    let mut asked = Asked::new()?;
    asked.question.functions = true;
    let flows = r#""flows":[{"name":"lamp","package":"lamp","root":"src/lamp.rs","with_tests":false,
        "code":{"none":"no reason"}}],"gaps""#;
    let without = asked
        .told("\"gaps\"", "\"gaps\"")?
        .expect_err("none is there");
    assert!(without.contains("the code of its functions"), "{without}");
    assert!(asked.told("\"gaps\"", flows)?.is_ok());
    let astray = flows.replace("src/lamp.rs", "gone.rs");
    let astray = asked.told("\"gaps\"", &astray)?.expect_err("no such file");
    assert!(astray.contains("no regular file"), "{astray}");
    Ok(())
}

/// Breaks: let a folder, or a path that a test reads, lead out of the repository.
#[test]
fn no_place_of_an_answer_leads_out_of_the_repository() -> Outcome {
    let asked = Asked::new()?;
    for (old, new) in [
        (r#"{"tool/":"tool"}"#, r#"{"../tool":"tool"}"#),
        (r#""folder":"contracts/""#, r#""folder":"/contracts/""#),
        (r#""path":"assets""#, r#""path":"/Users""#),
        (r#""path":"lines.txt""#, r#""path":"a/../../b""#),
        (r#""workspace":"""#, r#""workspace":"..""#),
        (r#""unread":[]}"#, r#""unread":[],"offers":{"/":["{}"]}}"#),
    ] {
        assert!(asked.told(old, new)?.is_err(), "{new}");
    }
    Ok(())
}

/// Breaks: take a lint that nobody can ask about, a number that leads nowhere, or a last line that has none after it.
#[test]
fn a_lint_and_a_number_of_an_answer_are_known() -> Outcome {
    let asked = Asked::new()?;
    for (old, new, why) in [
        (
            r#""lint":"nested-deep","key""#,
            r#""lint":"lamp","key""#,
            "`lamp`",
        ),
        (
            r#""lint":"nested-deep","of""#,
            r#""lint":"lamp","of""#,
            "`lamp`",
        ),
        (
            r#"{"by":0,"line":4,"how":"Type"}"#,
            r#"{"by":1,"line":4,"how":"Type"}"#,
            "a piece of code",
        ),
        (
            r#""users":[[0,4]]"#,
            r#""users":[[1,4]]"#,
            "a piece of code",
        ),
        (
            r#""name":"Lit","line":4"#,
            r#""name":"Lit","line":4294967295"#,
            "a line that no file has",
        ),
        (r#""uses":[0]"#, r#""uses":[1]"#, "a piece of code"),
        (r#""by_trait":[]"#, r#""by_trait":[7]"#, "a piece of code"),
        (
            "\"first\":2,\n            \"last\":5",
            "\"first\":2,\n            \"last\":4294967295",
            "a line that no file has",
        ),
    ] {
        let refused = asked.told(old, new)?.unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
    Ok(())
}

/// Breaks: hand on what a terminal obeys, or a text of any length.
#[test]
fn the_texts_of_an_answer_are_cut() -> Outcome {
    let asked = Asked::new()?;
    let long = "x".repeat(5_000);
    for old in [
        "a loop",
        "no calls of pages",
        "warning: unused",
        "name = \\\"lamp\\\"",
    ] {
        let read = asked.told(old, r"\u001b[31mred\u0007")?.expect("an index");
        let read = String::from_utf8(read.written()?)?;
        assert!(
            !read.contains(r"\u001b") && !read.contains(r"\u0007"),
            "{old}"
        );
        assert!(read.contains("red"), "{old}");
    }
    for old in ["a loop", "no calls of pages", "name = \\\"lamp\\\""] {
        let read = asked.told(old, &long)?.expect("an index").written()?;
        assert!(
            !String::from_utf8(read)?.contains(&"x".repeat(1_001)),
            "{old}"
        );
    }
    Ok(())
}

/// Breaks: unpack an answer without a bound, or read one of any size.
#[test]
fn an_answer_is_read_up_to_its_bounds() -> Outcome {
    let asked = Asked::new()?;
    let packed = asked.packed(&asked.text())?;
    let cut = packed.len() / 2;
    assert!(matches!(asked.read(&packed[..cut]), Err(NotRead::Text(_))));
    assert!(matches!(asked.read(b"no gzip"), Err(NotRead::Text(_))));
    // Blanks pack to a thousandth of their size.
    let mut text = Vec::new();
    GzDecoder::new(&*packed).read_to_end(&mut text)?;
    let mut large = GzEncoder::new(Vec::new(), Compression::fast());
    let blank = vec![b' '; 1 << 20];
    for _ in 0..257 {
        large.write_all(&blank)?;
    }
    large.write_all(&text)?;
    let large = large.finish()?;
    assert!(u64::try_from(large.len())? < MOST_PACKED);
    let refused = asked.read(&large).unwrap_err().to_string();
    assert!(
        refused.contains("larger than an answer may be"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: count a list, a map or what stands inside another one no more; refuse one that is as long as it may be.
#[test]
fn an_answer_with_a_list_past_its_bound_is_not_read() -> Outcome {
    let asked = Asked::new()?;
    let most = 500_000;
    let many = |count: usize, one: fn(usize) -> String| {
        (0..count).map(one).collect::<Vec<_>>().join(",")
    };
    let gaps = |count| format!("\"gaps\":[{}]", many(count, |_| "\"\"".to_owned()));
    let folders = many(most + 1, |at| format!("\"{at}\":\"\""));
    let names = many(most + 1, |_| "\"\"".to_owned());
    let own = r#""gaps":["no calls of pages"]"#;
    for (old, new) in [
        (own, gaps(most + 1)),
        (r#"{"tool/":"tool"}"#, format!("{{{folders}}}")),
        (r#""of":["lamp"]"#, format!("\"of\":[{names}]")),
    ] {
        let refused = asked.told(old, &new)?.expect_err(old);
        assert!(refused.contains("more than 500000 entries"), "{refused}");
    }
    assert!(asked.told(own, &gaps(most))?.is_ok());
    Ok(())
}

/// Break: check a path, and then take the signs out of it that no reader sees, so that it leads elsewhere.
#[test]
fn a_path_that_a_reader_sees_as_another_is_refused() -> Outcome {
    let asked = Asked::beside(|clone| {
        let info = format!("160000,{WRITTEN_OF},lib/oil");
        clone
            .path()
            .run(&["update-index", "--add", "--cacheinfo", &info]);
        Ok(())
    })?;
    let item = r#""at":{"file":"src/lamp.rs","line":3},
            "first""#;
    for (old, new) in [
        (
            item,
            item.replace("src/lamp.rs", r"lib/oil/.\\./.\\./.\\./x.rs"),
        ),
        (
            item,
            item.replace("src/lamp.rs", r"lib/oil/.\u0007./.\u0007./.\u0007./x.rs"),
        ),
        (r#"{"tool/":"tool"}"#, r#"{".\\./tool":"tool"}"#.to_owned()),
        (r#"{"tool/":"tool"}"#, r#"{"\\/Users":"tool"}"#.to_owned()),
    ] {
        let refused = asked.told(old, &new)?.expect_err(&new);
        assert!(
            refused.contains("no regular file of the commit"),
            "{refused}"
        );
    }
    Ok(())
}
