//! Stored conversations that nobody goes on with are deleted.

use std::fs::File;

use super::*;

/// Nothing was written in a conversation since then.
const WRITTEN: &str = "2026-12-17T12:00:00Z";

impl Case {
    /// A stored conversation at `path`, with what the hooks know of it, in which nothing was written since `written`.
    fn lies(&self, path: &Path, written: &str) -> Outcome {
        fs::create_dir_all(path.parent().ok_or("a folder")?)?;
        fs::write(path, "talk")?;
        let noted = path.with_extension("co-seen");
        fs::create_dir_all(&noted)?;
        fs::write(noted.join("read.jsonl"), "what it read")?;
        let written: jiff::Timestamp = written.parse()?;
        File::options()
            .append(true)
            .open(path)?
            .set_modified(written.into())?;
        Ok(())
    }
}

/// Breaks: keep for good what nobody goes on with; delete the conversation of a row that is still open, which its next member
/// needs, or one that was written in within thirty days; leave what the hooks know of a deleted one behind; or take that, or the
/// own conversation of a chat that has a lent one, for a conversation of the store; or delete any before each has its own name.
#[test]
fn a_stored_conversation_goes_thirty_days_after_its_work() -> Outcome {
    let mut case = Case::open()?;
    case.folder.create("Shop", &session("local_manager"));
    let plan = "| task | owner | state |\n|---|---|---|\n| Menu: the soup | dev-1 | done |\n| Bell: the ring | dev-1 | open |\n| Lamp: the oil | dev-1 | done |\n";
    fs::write(case.folder.root().join("T-0001/plan.md"), plan)?;
    let lamp = "developer/work/T-0001/Lamp";
    case.logs(&[
        holds_line(WORKER.session, "c-bell", &[BELL, lamp])?,
        holds_line(WORKER.session, "c-lamp", &[lamp])?,
    ])?;
    let over = case.stored(WORKER.action)?;
    let store = over
        .ancestors()
        .nth(4)
        .ok_or("the store's folder")?
        .to_owned();
    let aside = over.with_extension("1766000000000.jsonl");
    let unnamed = store.join(".unnamed/local_dev-1/1766000000000.jsonl");
    let open = case.stored(BELL)?;
    let young = case.stored(lamp)?;
    let own = store.join(".loans/local_dev-1.jsonl");
    for path in [&over, &aside, &unnamed, &open, &own] {
        case.lies(path, WRITTEN)?;
    }
    case.lies(&young, "2026-12-17T12:00:01Z")?;

    let lie = |paths: &[&PathBuf]| -> Vec<bool> {
        let noted = |path: &Path| path.with_extension("co-seen").exists();
        paths
            .iter()
            .map(|path| path.exists() && noted(path))
            .collect()
    };
    case.pass("2027-01-16T11:59:59Z")?;
    assert_eq!(
        lie(&[&over, &aside, &unnamed]),
        [true; 3],
        "a second is left"
    );
    // It looks once a day.
    case.pass("2027-01-17T11:59:58Z")?;
    assert_eq!(lie(&[&over, &aside, &unnamed]), [true; 3]);
    File::options()
        .append(true)
        .open(&young)?
        .set_modified("2026-12-18T12:00:00Z".parse::<jiff::Timestamp>()?.into())?;
    // What stepped aside may be a row's own one as long as the renames of misfiled ones are not done.
    let renames = store.join(".renames.json");
    fs::write(&renames, "no list")?;
    case.pass("2027-01-17T11:59:59Z")?;
    assert_eq!(lie(&[&over, &aside, &unnamed]), [true; 3]);
    fs::write(&renames, "[]")?;
    case.pass("2027-01-17T11:59:59Z")?;
    assert!(renames.exists(), "the renames would be looked for again");
    for path in [&over, &aside, &unnamed] {
        assert!(!path.exists(), "{}", path.display());
        assert!(
            !path.with_extension("co-seen").exists(),
            "{}",
            path.display()
        );
    }
    assert_eq!(lie(&[&open, &young, &own]), [true; 3]);
    Ok(())
}
