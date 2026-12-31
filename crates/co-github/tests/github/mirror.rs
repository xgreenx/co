//! What git alone says of a merge, and the commits of a base.

use std::{
    collections::BTreeSet,
    env,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::Path,
    slice,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Home,
    PullRequestRef,
    Sha,
    company::Place,
};
use co_fixtures::{
    Suite,
    github::{
        Answer,
        Repo as _,
        ScriptedGh,
    },
    store::command,
};
use co_github::{
    FetchLogin,
    Merging,
    Mirror,
    Mirrors,
    Source,
    TakenBack,
};
use co_sys::FileLock;

use crate::{
    repo,
    sha,
};

/// Break: take every exit but zero for a conflict.
#[test]
fn a_merge_is_clean_or_conflicts_or_fails() {
    let suite = Suite::open().expect("a folder");
    let at = suite.root().join("work");
    at.init("main");
    let commit = |file: &str, text: &str| {
        fs::write(at.join(file), text).expect("a file");
        at.commit_all(file)
    };
    let start = commit("a.txt", "one\n");
    let ours = commit("a.txt", "ours\n");
    at.run(&["checkout", "-q", "--detach", &start]);
    let beside = commit("b.txt", "beside\n");
    let theirs = commit("a.txt", "theirs\n");
    let merge = |theirs: &str| Merging::of(&at.join(".git"), &ours, theirs);
    let Merging::Clean(tree) = merge(&beside).expect("a merge") else {
        panic!("the two merge")
    };
    assert_eq!(at.run(&["cat-file", "-t", &tree]), "tree");
    let conflict = merge(&theirs).expect("a merge");
    assert!(
        matches!(&conflict, Merging::Conflicts { files, .. } if files == &["a.txt"]),
        "{conflict:?}"
    );
    assert!(merge(&"f".repeat(40)).is_err(), "no such commit");
}

/// Break: end at the merge git cannot make, or give its error to another.
#[test]
fn many_merges_each_have_their_answer_and_one_that_fails_holds_up_no_other() {
    let suite = Suite::open().expect("a folder");
    let at = suite.root().join("work");
    at.init("main");
    let commit = |file: &str, text: &str| {
        fs::write(at.join(file), text).expect("a file");
        sha(&at.commit_all(file))
    };
    let start = commit("a.txt", "one\n");
    let ours = commit("a.txt", "ours\n");
    at.run(&["checkout", "-q", "--detach", start.as_str()]);
    let beside = commit("b.txt", "beside\n");
    let theirs = commit("a.txt", "theirs\n");
    let lacking = sha(&"f".repeat(40));
    let heads = [&beside, &lacking, &theirs, &lacking, &beside];
    let merges = Merging::all(&at.join(".git"), &heads.map(|head| (&ours, head)))
        .expect("git runs");
    let told: Vec<_> = merges
        .iter()
        .map(|merging| match merging {
            Ok(Merging::Clean(_)) => "clean".to_owned(),
            Ok(Merging::Conflicts { files, .. }) => files.join(" "),
            Err(_) => "failed".to_owned(),
        })
        .collect();
    assert_eq!(told, ["clean", "failed", "a.txt", "failed", "clean"]);
    assert!(
        Merging::all(&at.join(".git"), &[])
            .expect("nothing to run")
            .is_empty()
    );
}

/// The request's own repository, as GitHub names a branch's.
const SITE: &str = r#"{"full_name":"Acme/Site"}"#;

/// The request changes `a.txt`, and so does the base, twice. Breaks, each in turn: compare no tree, and a line hidden in a
/// merge is covered; look at the newest step alone, and one hidden below it is; ask nothing of the second parent, and any
/// branch comes in; or cover a fork's, and a stranger writes what merges.
#[test]
fn a_head_that_only_takes_the_base_brings_nothing_of_its_own() {
    let suite = Suite::open().expect("a folder");
    let at = suite.root().join("work");
    at.init("main");
    let commit = |files: &[(&str, &str)]| {
        for (file, text) in files {
            fs::write(at.join(file), text).expect("a file");
        }
        at.commit_all("a step")
    };
    // A merge of `theirs` into `ours` that leaves `files` so.
    let merged = |ours: &str, theirs: &str, files: &[(&str, &str)]| {
        at.run(&["checkout", "-q", "--detach", ours]);
        at.run(&[
            "merge",
            "-q",
            "--no-commit",
            "--no-ff",
            "-s",
            "ours",
            theirs,
        ]);
        commit(files)
    };
    commit(&[("a.txt", "one\n"), ("b.txt", "b\n")]);
    at.run(&["checkout", "-q", "-b", "request"]);
    let pressed = commit(&[("a.txt", "request\n")]);
    at.run(&["checkout", "-q", "main"]);
    let base = commit(&[("a.txt", "base\n"), ("c.txt", "c\n")]);
    let tip = commit(&[("d.txt", "d\n")]);

    let mended = [("a.txt", "both\n"), ("c.txt", "c\n")];
    let once = merged(&pressed, &base, &mended);
    let twice = merged(&once, &tip, &[("d.txt", "d\n")]);
    let hidden = merged(
        &pressed,
        &base,
        &[mended[0], mended[1], ("b.txt", "more\n")],
    );
    let above_it = merged(&hidden, &tip, &[("d.txt", "d\n")]);
    let clean_and_more = merged(&once, &tip, &[("d.txt", "d\n"), ("a.txt", "more\n")]);
    at.run(&["checkout", "-q", "--detach", &once]);
    let plain = commit(&[("a.txt", "again\n")]);
    at.run(&["checkout", "-q", "--detach", &base]);
    let beside = commit(&[("e.txt", "e\n")]);
    let foreign = merged(&pressed, &beside, &[mended[0], mended[1], ("e.txt", "e\n")]);

    let origin = suite.root().join("acme/site.git");
    fs::create_dir_all(&origin).expect("a folder");
    at.run(&["clone", "-q", "--bare", ".", &origin.display().to_string()]);
    let mirrors = Site::copies(suite.root());
    let cases = [
        ("the pressed commit", &pressed, "open", SITE, false),
        ("one merge", &once, "open", SITE, true),
        (
            "one merge in a fork",
            &once,
            "open",
            r#"{"full_name":"eve/site"}"#,
            false,
        ),
        (
            "one merge in a fork that is gone",
            &once,
            "open",
            "null",
            false,
        ),
        ("one merge of a closed one", &once, "closed", SITE, false),
        ("two merges", &twice, "open", SITE, true),
        ("a line more in another file", &hidden, "open", SITE, false),
        (
            "the same below a clean merge",
            &above_it,
            "open",
            SITE,
            false,
        ),
        (
            "a line more in a clean merge",
            &clean_and_more,
            "open",
            SITE,
            false,
        ),
        ("a plain commit", &plain, "open", SITE, false),
        (
            "a branch that is not the base",
            &foreign,
            "open",
            SITE,
            false,
        ),
    ];
    for (why, head, state, repo, covered) in cases {
        let to = format!("+{head}:refs/pull/12/head");
        at.run(&["push", "-q", &origin.display().to_string(), &to]);
        let script = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"state":"{state}","merged":false,"merged_by":null,"head":{{"sha":"{head}","repo":{repo}}},"base":{{"ref":"main"}},
                "mergeable_state":"clean","draft":false,"node_id":"PR_12"}}"#
        ))]);
        let request = "https://github.com/acme/site/pull/12"
            .parse()
            .expect("a pull request");
        let found = mirrors.mended(&script.gh(), &request, &sha(&pressed), "main");
        assert_eq!(
            found.expect("git answers"),
            covered.then(|| sha(head)),
            "{why}"
        );
    }
}

/// A merged request, as a revert of it is judged.
struct Undone {
    /// The last commit it landed as.
    landed: String,
    /// Its own newest commit.
    head: String,
    /// How many it has.
    commits: usize,
}

/// Breaks, each in turn: compare the files that differ and not what is in them; try the revert on the merge's own commit,
/// not on the base as it stands; take a request for merged that isn't; begin each merge one commit before its last; begin
/// it where the request left its base; take the copies of another merge for its own; take back the last of its commits
/// where they were pushed as they are; or take a word older than the merge for one on its revert.
#[test]
fn a_request_takes_a_merge_back_where_it_leaves_what_git_would() {
    let suite = Suite::open().expect("a folder");
    let at = suite.root().join("work");
    at.init("main");
    let commit = |files: &[(&str, &str)]| {
        for (file, text) in files {
            fs::write(at.join(file), text).expect("a file");
        }
        at.commit_all(&format!("{files:?}"))
    };
    let on = |start: &str| at.run(&["checkout", "-q", "--detach", start]);
    let good = [
        "a", "b", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p",
    ]
    .map(|name| (format!("{name}.txt"), format!("{name}\n")));
    let good = good
        .each_ref()
        .map(|(file, text)| (file.as_str(), text.as_str()));
    let start = commit(&good);
    let of = |landed: &str, head: &str| Undone {
        landed: landed.to_owned(),
        head: head.to_owned(),
        commits: 1,
    };
    let squashed = commit(&[("a.txt", "bad\n"), ("b.txt", "bad\n")]);
    let squashed = of(&squashed, &squashed);
    commit(&[("c.txt", "c\n")]);
    on(&start);
    let side = commit(&[("d.txt", "bad\n")]);
    at.run(&["checkout", "-q", "main"]);
    at.run(&["merge", "-q", "--no-ff", "-m", "a merge", &side]);
    let joined = of(&at.head(), &side);

    // Two commits that land as two.
    on(&start);
    commit(&[("e.txt", "bad\n")]);
    let two = commit(&[("g.txt", "bad\n")]);
    at.run(&["checkout", "-q", "main"]);
    let land = |own: &str, moment: &str| {
        let mut copied = command(&at);
        let copied = copied
            .args(["cherry-pick", own])
            .env("GIT_COMMITTER_DATE", moment);
        assert!(copied.output().expect("git runs").status.success(), "{own}");
        at.head()
    };
    let rebased = of(
        &land(&format!("{start}..{two}"), "2026-05-04T10:00:00Z"),
        &two,
    );

    // Two commits with a merge of the base between them, which land as one.
    on(&rebased.landed);
    commit(&[("h.txt", "bad\n")]);
    at.run(&["checkout", "-q", "main"]);
    let others = commit(&[("f.txt", "another's\n")]);
    at.run(&["checkout", "-q", "-"]);
    at.run(&["merge", "-q", "--no-ff", "-m", "the base", &others]);
    let updated = commit(&[("i.txt", "bad\n")]);
    at.run(&["checkout", "-q", "main"]);
    let updated = of(&commit(&[("h.txt", "bad\n"), ("i.txt", "bad\n")]), &updated);

    // One that stands on another request, each of which lands as one.
    on(&updated.landed);
    commit(&[("j.txt", "bad\n")]);
    commit(&[("k.txt", "bad\n")]);
    let upper = commit(&[("l.txt", "bad\n")]);
    at.run(&["checkout", "-q", "main"]);
    commit(&[("j.txt", "bad\n"), ("k.txt", "bad\n")]);
    let upper = of(&commit(&[("l.txt", "bad\n")]), &upper);

    // The same, each rebased.
    on(&upper.landed);
    let lower = commit(&[("m.txt", "bad\n")]);
    let above = commit(&[("n.txt", "bad\n")]);
    at.run(&["checkout", "-q", "main"]);
    commit(&[("c.txt", "between\n")]);
    land(&lower, "2026-05-04T11:00:00Z");
    let above = of(&land(&above, "2026-05-04T12:00:00Z"), &above);

    // Two commits pushed as they are.
    commit(&[("o.txt", "bad\n")]);
    let pushed = commit(&[("p.txt", "bad\n")]);
    let pushed = Undone {
        commits: 2,
        ..of(&pushed, &pushed)
    };
    let tip = commit(&[("c.txt", "more\n")]);

    let whole = commit(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let more = commit(&[("c.txt", "hidden\n")]);
    on(&tip);
    let part = commit(&[("a.txt", "a\n")]);
    on(&tip);
    let otherwise = commit(&[("a.txt", "a\n"), ("b.txt", "else\n")]);
    on(&squashed.landed);
    let from_below = commit(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    on(&tip);
    let of_the_joined = commit(&[("d.txt", "d\n")]);
    let on_the_tip = |files: &[(&str, &str)]| {
        on(&tip);
        commit(files)
    };
    let both = on_the_tip(&[("e.txt", "e\n"), ("g.txt", "g\n")]);
    let last_alone = on_the_tip(&[("g.txt", "g\n")]);
    let its_own = on_the_tip(&[("h.txt", "h\n"), ("i.txt", "i\n")]);
    let and_another_s =
        on_the_tip(&[("f.txt", "f\n"), ("h.txt", "h\n"), ("i.txt", "i\n")]);
    let upper_alone = on_the_tip(&[("l.txt", "l\n")]);
    let last_pushed = on_the_tip(&[("p.txt", "p\n")]);
    let both_rebased = on_the_tip(&[("m.txt", "m\n"), ("n.txt", "n\n")]);
    let and_the_lower =
        on_the_tip(&[("j.txt", "j\n"), ("k.txt", "k\n"), ("l.txt", "l\n")]);
    at.run(&["branch", "-f", "main", &tip]);

    let origin = suite.root().join("acme/site.git");
    fs::create_dir_all(&origin).expect("a folder");
    at.run(&["clone", "-q", "--bare", ".", &origin.display().to_string()]);
    let mirrors = Site::copies(suite.root());
    let request: PullRequestRef = "https://github.com/acme/site/pull/12"
        .parse()
        .expect("a pull request");
    let undone = "https://github.com/acme/site/pull/11";
    let elsewhere = "https://github.com/acme/other/pull/11";
    let cases = [
        ("the whole of it", &whole, undone, &squashed, true, true),
        (
            "from an older base",
            &from_below,
            undone,
            &squashed,
            true,
            true,
        ),
        (
            "of a merge commit",
            &of_the_joined,
            undone,
            &joined,
            true,
            true,
        ),
        ("a line more", &more, undone, &squashed, true, false),
        ("a part of it", &part, undone, &squashed, true, false),
        (
            "other lines in the same files",
            &otherwise,
            undone,
            &squashed,
            true,
            false,
        ),
        ("another merge", &whole, undone, &joined, true, false),
        ("an open one", &whole, undone, &squashed, false, false),
        (
            "a commit beside the base",
            &whole,
            undone,
            &of(&more, &more),
            true,
            false,
        ),
        (
            "another repository's",
            &whole,
            elsewhere,
            &squashed,
            true,
            false,
        ),
        ("of a rebase", &both, undone, &rebased, true, true),
        (
            "the last commit of a rebase",
            &last_alone,
            undone,
            &rebased,
            true,
            false,
        ),
        (
            "of one that took the base in",
            &its_own,
            undone,
            &updated,
            true,
            true,
        ),
        (
            "another's with it",
            &and_another_s,
            undone,
            &updated,
            true,
            false,
        ),
        (
            "of one on another",
            &upper_alone,
            undone,
            &upper,
            true,
            true,
        ),
        (
            "the one below with it",
            &and_the_lower,
            undone,
            &upper,
            true,
            false,
        ),
        (
            "the one below, rebased",
            &both_rebased,
            undone,
            &above,
            true,
            false,
        ),
        (
            "the last one pushed",
            &last_pushed,
            undone,
            &pushed,
            true,
            false,
        ),
    ];
    let look = |head: &str,
                undone: &str,
                of: &Undone,
                merged: bool,
                said: Option<&str>| {
        let Undone {
            landed,
            head: theirs,
            commits,
        } = of;
        let to = [
            format!("+{head}:refs/pull/12/head"),
            format!("+{theirs}:refs/pull/11/head"),
        ];
        at.run(&["push", "-q", &origin.display().to_string(), &to[0], &to[1]]);
        let state = if merged { "closed" } else { "open" };
        let script = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"state":"{state}","merged":{merged},"merged_by":null,"merge_commit_sha":"{landed}","commits":{commits},
                "merged_at":"2026-05-04T13:00:00Z",
                "head":{{"sha":"{theirs}","repo":{SITE}}},"base":{{"ref":"main"}},"mergeable_state":"unknown","draft":false,
                "node_id":"PR_11"}}"#
        ))]);
        let back = TakenBack {
            undone: &undone.parse().expect("a pull request"),
            said: said.map(|at| at.parse().expect("a moment")),
        };
        let found =
            mirrors.takes_back(&script.gh(), (&request, &sha(head)), "main", back);
        found.expect("git answers")
    };
    for (why, head, undone, of, merged, takes_back) in cases {
        let found = look(head, undone, of, merged, None);
        assert_eq!(found.is_none(), takes_back, "{why}: {found:?}");
    }
    let said = |at: &str| look(&whole, undone, &squashed, true, Some(at));
    assert_eq!(said("2026-05-04T13:00:01+00:00"), None);
    let older = said("2026-05-04T12:59:59+00:00").expect("a reason");
    assert!(older.contains("older than the merge"), "{older}");

    // Break: heed `refs/replace`, and a line in the copy passes one request off as another.
    let copy = Mirrors::git_dir(&mirrors.folder, &repo("acme/site"));
    assert_eq!(look(&whole, undone, &squashed, true, None), None);
    copy.run(&["update-ref", &format!("refs/replace/{more}"), &whole]);
    assert!(look(&more, undone, &squashed, true, None).is_some());
}

/// Break: list what a merge brought in from its other side.
#[test]
fn the_landings_are_the_base_s_own_commits() {
    let suite = Suite::open().expect("a folder");
    let origin = suite.root().join("acme/site.git");
    fs::create_dir_all(&origin).expect("a folder");
    origin.run(&["init", "-q", "--bare", "-b", "main"]);
    let work = suite.root().join("work");
    work.init("main");
    let commit = |subject: &str| {
        work.run(&["commit", "-q", "--allow-empty", "-m", subject]);
        sha(&work.head())
    };
    let start = commit("The start");
    let squashed = commit("Squashed");
    work.run(&["checkout", "-q", "-b", "side"]);
    commit("On the side");
    work.run(&["checkout", "-q", "main"]);
    work.run(&["merge", "-q", "--no-ff", "-m", "The side", "side"]);
    let merged = sha(&work.head());
    let last = commit("By hand");
    let push = |at: &Path| work.run(&["push", "-q", &at.display().to_string(), "main"]);
    push(&origin);
    let mirrors = Site::copies(suite.root());
    let mirror = mirrors.of(&repo("acme/site"));
    mirror
        .fetch(&["main".to_owned()].into(), &[].into())
        .expect("a fetch");
    let tip = mirror.base("main").expect("the base");
    let found = mirror.landings(&start, &tip).expect("the landings");
    assert_eq!(found, [squashed, merged, last]);
}

/// Whoever works in the checkout stands on a branch of theirs. Breaks: ask the server of the others for it; take the commit
/// that is checked out for the newest one; or look for the main branch under that commit's name.
#[test]
fn a_copy_of_a_repository_here_is_fetched_from_its_checkout() {
    let suite = Suite::open().expect("a folder");
    let checkout = suite.root().join("work/shop");
    fs::create_dir_all(&checkout).expect("a folder");
    checkout.init("main");
    let commit = |what: &str| {
        checkout.run(&["commit", "-q", "--allow-empty", "-m", what]);
        sha(&checkout.run(&["rev-parse", "HEAD"]))
    };
    let main = commit("The start");
    checkout.run(&["checkout", "-q", "-b", "brakes"]);
    let left = commit("A try");
    checkout.run(&["reset", "-q", "--hard", main.as_str()]);
    let head = commit("The brakes");
    let place = Place {
        repo: repo("this.computer/shop"),
        checkout: "work/shop".to_owned(),
        main: "main".to_owned(),
    };
    let nowhere = Source {
        address: "file:///dev/null/".to_owned(),
        protocol: "file",
        login: FetchLogin::Nobody,
        checkouts: Default::default(),
    };
    let copies = |folder: &str| Mirrors {
        folder: suite.root().join(folder),
        source: nowhere
            .clone()
            .with_places(slice::from_ref(&place), &Home::at(suite.root())),
        forks: Arc::default(),
    };
    let mirrors = copies("mirrors");
    let mirror = mirrors.of(&place.repo);
    mirror
        .fetch(&["main".to_owned()].into(), &[].into())
        .expect("a fetch");
    assert_eq!(mirror.base("main").expect("the base"), main);
    // No branch holds the first one any more.
    mirror.hold(&[&left, &head]).expect("the commits");
    assert!(mirror.has(&[&left, &head]).expect("a look"));

    let newest = copies("newest");
    let newest = newest.of(&place.repo);
    let brought = newest.git_dir().to_owned();
    newest.fetch_newest().expect("a fetch");
    assert_eq!(brought.run(&["rev-parse", Mirror::NEWEST]), main.as_str());
}

/// A site with a commit on `main` and one that no branch holds, and the copies of it.
struct Site {
    suite: Suite,
    left: Sha,
    mirrors: Mirrors,
}

impl Site {
    fn open() -> Site {
        let suite = Suite::open().expect("a folder");
        let origin = suite.root().join("acme/site.git");
        fs::create_dir_all(&origin).expect("a folder");
        origin.init("main");
        let commit = |what: &str| {
            origin.run(&["commit", "-q", "--allow-empty", "-m", what]);
            sha(&origin.run(&["rev-parse", "HEAD"]))
        };
        let main = commit("The start");
        let left = commit("A try");
        origin.run(&["reset", "-q", "--hard", main.as_str()]);
        origin.run(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
        let mirrors = Site::copies(suite.root());
        Site {
            suite,
            left,
            mirrors,
        }
    }

    /// The copies of the repositories that lie below `root`.
    fn copies(root: &Path) -> Mirrors {
        Mirrors {
            folder: root.join("mirrors"),
            source: Source {
                address: format!("file://{}/", root.display()),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: Default::default(),
            },
            forks: Arc::default(),
        }
    }

    fn copy(&self) -> Mirror<'_> {
        self.mirrors.of(&repo("acme/site"))
    }

    fn fetches(&self, copy: &Mirror<'_>) {
        copy.fetch(&["main".to_owned()].into(), &[].into())
            .expect("a fetch");
    }
}

/// Breaks: make a copy that its owner makes at that moment, or remove one that grew under its readers; or say of a commit that it is
/// there where it is not.
#[test]
fn who_does_not_own_a_copy_adds_to_one_that_serves_alone() {
    let site = Site::open();
    let copy = site.copy();
    assert!(!copy.adds(&[&site.left]).expect("a look"));
    assert!(!copy.git_dir().exists());
    site.fetches(&copy);
    assert!(copy.adds(&[&site.left]).expect("the commit"));
    assert!(copy.has(&[&site.left]).expect("a look"));

    let large = copy.git_dir().join("objects/pack/tmp_large");
    let file = fs::File::create(&large).expect("a file");
    file.set_len(2 << 30).expect("a file without blocks");
    assert!(!copy.adds(&[&site.left]).expect("a look"));
    assert!(large.exists());
}

/// A fetch that is ended at its deadline leaves its tidying running, beside the next one. Breaks: tidy up as who does not own the
/// copy adds to it; or never.
#[test]
fn the_owner_of_a_copy_alone_tidies_it_up() {
    let site = Site::open();
    let copy = site.copy();
    site.fetches(&copy);
    let folder = copy.git_dir();
    // Each fetch is a pack, and two are too many. A newer git tidies by another strategy, which has other limits.
    for (name, value) in [
        ("fetch.unpackLimit", "1"),
        ("gc.autoPackLimit", "1"),
        ("maintenance.strategy", "gc"),
    ] {
        folder.run(&["config", name, value]);
    }
    folder.run(&["repack", "-q", "-a", "-d"]);
    let packs = || {
        let files = fs::read_dir(folder.join("objects/pack")).expect("the packs");
        let names = files.map(|file| file.expect("a file").path());
        names
            .filter(|path| path.extension().is_some_and(|kind| kind == "pack"))
            .count()
    };
    assert!(copy.adds(&[&site.left]).expect("the commit"));
    assert_eq!(packs(), 2);
    site.fetches(&site.copy().keeping([site.left.clone()]));
    assert_eq!(packs(), 1);
    assert!(copy.has(&[&site.left]).expect("a look"));
}

/// Break: fetch into a copy while another does, whose tidying throws away what no ref holds yet.
#[test]
fn one_at_a_time_writes_to_a_copy() {
    let site = Site::open();
    site.fetches(&site.copy());
    let lock = site.suite.root().join("mirrors/acme/site.lock");
    let held = FileLock::open(&lock).expect("the lock");
    let hurried = site.copy().within(Duration::from_millis(200));
    let refused = hurried.adds(&[&site.left]).expect_err("another writes");
    assert!(
        refused
            .to_string()
            .contains("another fetch into it goes on"),
        "{refused}"
    );
    drop(held);
    assert!(site.copy().adds(&[&site.left]).expect("the commit"));
}

/// Breaks: let go of the commit of a review as another fetch comes, or while nobody knows which are read; or keep each one for
/// ever.
#[test]
fn a_fetch_lets_go_of_all_but_what_stays() {
    let site = Site::open();
    let copy = site.copy();
    copy.hold(&[&site.left]).expect("the commit");
    let is_held = || {
        let refs = copy.git_dir().run(&["for-each-ref"]);
        refs.contains(site.left.as_str())
    };
    site.fetches(&site.copy().keeping([site.left.clone()]));
    assert!(is_held());
    site.fetches(&site.copy().keeping_all());
    assert!(is_held());
    site.fetches(&site.copy());
    assert!(!is_held());
}

/// Break: keep the name of a branch that the repository has no longer, whose commit then passes for its newest one.
#[test]
fn a_base_that_is_gone_goes_also_where_all_stays() {
    let site = Site::open();
    let copy = site.copy().keeping_all();
    copy.hold(&[&site.left]).expect("the commit");
    site.fetches(&copy);
    let origin = site.suite.root().join("acme/site.git");
    origin.run(&["branch", "-m", "main", "next"]);
    let main = BTreeSet::from(["main".to_owned()]);
    assert_eq!(copy.fetch(&main, &[].into()).expect("a fetch"), main);
    assert!(copy.base("main").is_err());
    assert!(copy.has(&[&site.left]).expect("a look"));
}

/// git reads the logins of the home folder's `.netrc` by itself. Breaks, each in turn: leave a fetch that nobody signs in
/// for the user's home; or take it from one that signs in with it.
#[test]
fn a_fetch_has_the_user_s_home_only_where_that_signs_in() {
    let suite = Suite::open().expect("a folder");
    let origin = suite.root().join("origin");
    origin.init("main");
    origin.run(&["commit", "-q", "--allow-empty", "-m", "The start"]);
    let (serves, seen) = (suite.root().join("serves"), suite.root().join("seen"));
    let script = format!(
        "#!/bin/sh\nprintf %s \"$HOME\" > '{}'\nexec git upload-pack '{}'\n",
        seen.display(),
        origin.display()
    );
    fs::write(&serves, script).expect("the server");
    fs::set_permissions(&serves, Permissions::from_mode(0o755)).expect("a program");
    let home_of = |login: FetchLogin| {
        let mirrors = Mirrors {
            folder: suite.root().join("mirrors"),
            source: Source {
                address: format!("ext::{} ", serves.display()),
                protocol: "ext",
                login,
                checkouts: Default::default(),
            },
            forks: Arc::default(),
        };
        let mirror = mirrors.of(&repo("acme/site"));
        mirror
            .fetch(&["main".to_owned()].into(), &[].into())
            .expect("a fetch");
        let home = fs::read_to_string(&seen).expect("the home");
        (home, mirror.git_dir().display().to_string())
    };
    let (home, copy) = home_of(FetchLogin::Nobody);
    assert_eq!(home, copy);
    let (home, _) = home_of(FetchLogin::Helper(String::new()));
    assert_eq!(home, env::var("HOME").expect("the user's home"));
}
