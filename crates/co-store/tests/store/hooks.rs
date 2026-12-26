//! `HookFolder::lay`: a hook of co's is laid where none stands or one of co's, and somebody's own stays.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
};

use co_store::hooks::{
    HookFolder,
    Laying,
    ReplaceAs as _,
};
use tempfile::TempDir;

/// The newest text of a hook co lays.
const TEXT: &str = "#!/bin/sh\n# Laid by co.\n# What it does.\nexec co update\n";

/// A repository's folder of hooks, as git names it where no setting sends it elsewhere.
fn folder() -> (TempDir, HookFolder) {
    let root = tempfile::tempdir().expect("a repository");
    let hooks = HookFolder::of(root.path(), ".git\n", "").expect("its hooks");
    (root, hooks)
}

/// Break: lay over a hook that stands as co lays it, or leave it unrunnable.
#[test]
fn a_missing_hook_is_laid_runnable_and_then_stands() {
    let (_root, hooks) = folder();
    assert_eq!(hooks.lay("post-merge", TEXT).expect("laid"), Laying::Laid);
    let path = hooks.path("post-merge");
    assert_eq!(fs::read_to_string(&path).expect("the hook"), TEXT);
    assert_eq!(
        fs::metadata(&path).expect("its mode").permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(hooks.lay("post-merge", TEXT).expect("laid"), Laying::Stood);
}

/// A hook laid by hand before co laid any has no mark, and its lines of code are co's. Break: count only a marked hook
/// as co's.
#[test]
fn a_hook_without_the_mark_and_with_cos_lines_is_replaced() {
    let (_root, hooks) = folder();
    let path = hooks.path("post-merge");
    fs::create_dir_all(path.parent().expect("its folder")).expect("its folder");
    fs::write(
        &path,
        "#!/bin/sh\n# An older word on it.\n\nexec co update\n",
    )
    .expect("the hook");
    assert_eq!(hooks.lay("post-merge", TEXT).expect("laid"), Laying::Laid);
    assert_eq!(fs::read_to_string(&path).expect("the hook"), TEXT);
}

/// Break: lay over any hook, or over one whose code is not co's.
#[test]
fn a_hook_with_another_line_of_code_stays() {
    let (_root, hooks) = folder();
    let path = hooks.path("post-merge");
    fs::create_dir_all(path.parent().expect("its folder")).expect("its folder");
    let own = "#!/bin/sh\nexec co update\nmake\n";
    fs::write(&path, own).expect("the hook");
    assert_eq!(
        hooks.lay("post-merge", TEXT).expect("laid"),
        Laying::Someone(path.clone())
    );
    assert_eq!(fs::read_to_string(&path).expect("the hook"), own);
}

/// An older text of co's carries the mark. Break: count a hook as co's only where its code is today's.
#[test]
fn an_older_marked_hook_is_replaced() {
    let (_root, hooks) = folder();
    let path = hooks.path("post-merge");
    fs::create_dir_all(path.parent().expect("its folder")).expect("its folder");
    fs::write(
        &path,
        "#!/bin/sh\n# Laid by co: an older text.\nexec co build\n",
    )
    .expect("the hook");
    fs::set_permissions(&path, Permissions::from_mode(0o644)).expect("its mode");
    assert_eq!(hooks.lay("post-merge", TEXT).expect("laid"), Laying::Laid);
    assert_eq!(fs::read_to_string(&path).expect("the hook"), TEXT);
}

/// A program is laid runnable, and a mode that lets others write is refused before a file is made. Break: set the mode
/// after the write, or drop the refusal.
#[test]
fn a_file_replaced_with_a_mode_takes_it_and_never_one_others_write() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("hook");
    path.replace_as(b"#!/bin/sh\n", 0o755).expect("replaced");
    let mode = fs::metadata(&path)
        .expect("the file's mode")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
    path.replace_as(b"other", 0o775)
        .expect_err("a mode the group writes is refused");
    assert_eq!(fs::read(&path).expect("the file"), b"#!/bin/sh\n");
    assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 1);
}
