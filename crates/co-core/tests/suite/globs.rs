//! Path globs, whose matchers are built once a path is asked for.

use co_core::Globs;
use globset::GlobBuilder;

/// Each kind of path that a rule or a review names.
const KINDS: [&str; 12] = [
    "/home/ada/.keys",
    "/home/ada/.keys/**",
    "/home/ada/work/*/target",
    "/home/ada/work/*/target/**",
    "/home/**/.env",
    "**/.env",
    "**/.env.*",
    "/home/ada/key?.txt",
    "/home/ada/[kt]*.pem",
    "/home/{ada,ben}/notes/**",
    "/home/ada/a\\b",
    "!/home/ada/not",
];

const PATHS: [&str; 18] = [
    "/home/ada/.keys",
    "/home/ada/.keys/",
    "/home/ada/.keys/a/b",
    "/home/ada/.keysmith",
    "/home/ada/work/co/target",
    "/home/ada/work/co/target/debug/co",
    "/home/ada/work/co/deep/target",
    "/home/ada/.env",
    "/home/ada/work/.env.local",
    ".env",
    "/home/ada/key1.txt",
    "/home/ada/key12.txt",
    "/home/ada/token.pem",
    "/home/ben/notes/a",
    "/home/eve/notes/a",
    "/home/ada/a\\b",
    "!/home/ada/not",
    "/home/ada/./.keys//a",
];

/// Breaks: build a matcher by other rules than a glob is read by; or keep the answer for the first path.
#[test]
fn a_glob_holds_the_paths_that_its_matcher_does() {
    for kind in KINDS {
        let globs = Globs::new(vec![kind.to_owned()]).expect("a glob");
        let mut glob = GlobBuilder::new(kind);
        let glob = glob.literal_separator(true).backslash_escape(false);
        let matcher = glob.build().expect("a glob").compile_matcher();
        for path in PATHS {
            let plain = path.replace("/./", "/").replace("//", "/");
            let plain = plain.trim_end_matches('/');
            assert_eq!(globs.holds(path), matcher.is_match(plain), "{kind} {path}");
        }
        assert!(PATHS.iter().any(|path| globs.holds(path)), "{kind}");
        assert!(!PATHS.iter().all(|path| globs.holds(path)), "{kind}");
    }
}

/// Break: tell of a bad glob only once a path is asked for.
#[test]
fn a_text_that_is_no_glob_is_refused_before_a_path_is_asked_for() {
    for glob in ["/home/ada/[a", "/home/{ada", "/home/a**b/[z-a]"] {
        assert!(Globs::new(vec![glob.to_owned()]).is_err(), "{glob}");
    }
}
