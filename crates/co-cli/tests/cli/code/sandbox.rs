//! What a plain command brings of a clone that the lock closes: the look for it starts under the lock.

use std::path::Path;

use co_command::lock::{
    Lock,
    LockFolder,
};

use super::*;

/// Breaks: look outside the lock into the closed clone, or into an open folder that leads there: by its git folder, the shared one,
/// borrowed objects, or a link in either; or bring nothing of an open clone while the lock is on.
#[test]
fn a_closed_clone_brings_nothing_whatever_leads_there() -> Outcome {
    let world = World::adding()?;
    let lock = LockFolder::of(&Home::at(world.folder.path()))?;
    let locks = |on: bool, place: &str| -> Outcome {
        let table =
            format!("on = {on}\nwho = {{ all-but = [] }}\nplaces = [\"~/{place}\"]\n");
        lock.lay(&toml::from_str::<Lock>(&table)?)?;
        Ok(fs::write(
            world.folder.path().join("company/build/shell.toml"),
            format!("[lock]\n{table}"),
        )?)
    };
    let closed = world.clone.join(".git").canonicalize()?;
    let named = closed.display();
    let head = (".git/HEAD", format!("{}\n", world.head));
    let config = (".git/config", fs::read_to_string(closed.join("config"))?);
    let refs = (".git/refs/none", String::new());
    let borrows = (".git/objects/info/alternates", format!("{named}/objects\n"));
    let written: [(&str, Vec<(&str, String)>); 5] = [
        ("whole", vec![(".git", format!("gitdir: {named}\n"))]),
        (
            "shared",
            vec![head.clone(), (".git/commondir", format!("{named}\n"))],
        ),
        (
            "borrowed",
            vec![head.clone(), config.clone(), refs.clone(), borrows],
        ),
        ("linked", vec![head, config, refs]),
        ("folder", Vec::new()),
    ];
    let root = world.folder.path();
    for (way, files) in &written {
        for (file, text) in files {
            let file = root.join(way).join(file);
            fs::create_dir_all(file.parent().ok_or("a folder")?)?;
            fs::write(file, text)?;
        }
    }
    symlink(closed.join("objects"), root.join("linked/.git/objects"))?;
    symlink(&world.clone, root.join("folder"))?;

    let ways = written.iter().map(|(way, _)| root.join(way));
    let ways: Vec<PathBuf> = ways.chain([world.clone.clone()]).collect();
    let told = |way: &Path| {
        let show = format!("cd {} && git show HEAD:src/main.rs", way.display());
        // A conversation of its own each time, which holds no function yet.
        fs::remove_dir_all(root.join(".cache")).ok();
        Plain::of(&world).adds(&show, "src/main.rs:4:}")
    };
    for way in &ways {
        locks(true, "station")?;
        assert_eq!(told(way)?, "", "{}", way.display());
        // Without the lock the same folder leads there, so it is the lock that keeps it out.
        locks(false, "station")?;
        let told = told(way)?;
        assert!(told.contains("fn start() {"), "{}: {told}", way.display());
    }
    // Where the system has no such lock, nothing starts under it.
    if cfg!(target_os = "macos") {
        locks(true, "elsewhere")?;
        let told = told(&world.clone)?;
        assert!(told.contains("fn start() {"), "{told}");
    }
    Ok(())
}
