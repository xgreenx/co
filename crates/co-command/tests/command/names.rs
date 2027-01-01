//! What the search for the company finds in a push, a text and a folder, on made-up names.

use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::ErrorKind,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_command::names::{
    Finds,
    Going,
    Names,
    NamesError,
};
use co_core::{
    Build,
    Env,
    Home,
    Repo,
    company::PROGRAM_REPOSITORY,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The owner of the made-up company.
const OWNER: &str = "Grace";
/// The owner's own address, as git's settings hold it.
const ADDRESS: &str = "grace@example.org";
/// The commit git names where a ref is not there.
const NONE: &str = "0000000000000000000000000000000000000000";

/// The login that holds the public repository of the sample company.
fn login() -> &'static str {
    PROGRAM_REPOSITORY
        .split_once('/')
        .map_or("", |(login, _)| login)
}

/// A credential, in two parts, so that no search takes this file for a leak.
fn token() -> String {
    format!("ghp_{}", "a1B2c3D4e5F6".repeat(3))
}

/// The company's home with its settings, a bare repository, and a clone of it.
struct Company {
    home: TempDir,
}

impl Company {
    fn new() -> Outcome<Company> {
        let company = Company {
            home: tempfile::tempdir()?,
        };
        for folder in ["build", "clone", ".claude/skills/tidy-prose"] {
            fs::create_dir_all(company.home.path().join(folder))?;
        }
        company.setting(
            "company.words",
            &format!("{OWNER}\\w*\n(?i:{})\\w*\n", login()),
        )?;
        company.setting(
            "approvals.toml",
            "[threads]\nrefuse = ['ghp_[A-Za-z0-9]{36,}']\n[notes]\nrefuse = ['(?i)token=(?P<mixed>\\w{8,})']\n",
        )?;
        fs::write(
            company
                .home
                .path()
                .join(".claude/skills/tidy-prose/SKILL.md"),
            "",
        )?;
        fs::write(
            company.home.path().join(".gitconfig"),
            format!("[user]\n\tname = {OWNER}\n\temail = {ADDRESS}\n"),
        )?;
        let remote = company.home.path().join("remote.git").display().to_string();
        company.git(&["init", "-q", "--bare", &remote])?;
        company.git(&["init", "-q", "-b", "main"])?;
        company.git(&["remote", "add", "origin", &remote])?;
        company.commit("README.md", "What co does.", "co: say what it does")?;
        Ok(company)
    }

    fn setting(&self, name: &str, text: &str) -> Outcome {
        Ok(fs::write(self.home.path().join("build").join(name), text)?)
    }

    fn clone(&self) -> PathBuf {
        self.home.path().join("clone")
    }

    fn env(&self) -> Env {
        let vars = [
            ("PATH", OsString::from("/usr/bin:/bin")),
            ("HOME", self.home.path().into()),
            ("GIT_CONFIG_NOSYSTEM", "1".into()),
        ];
        Env(vars
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect())
    }

    fn names(&self) -> Result<Names, NamesError> {
        let build = Build::at(self.home.path().join("build"));
        Names::of(&build, &Home::at(self.home.path()), self.env())
    }

    fn git(&self, args: &[&str]) -> Outcome<String> {
        let mut git = Command::new("git");
        let done = git
            .args(args)
            .current_dir(self.clone())
            .env_clear()
            .envs(&self.env().0)
            .output()?;
        match done.status.success() {
            true => Ok(String::from_utf8(done.stdout)?.trim().to_owned()),
            false => Err(String::from_utf8(done.stderr)?.into()),
        }
    }

    fn commit(&self, path: &str, text: &str, message: &str) -> Outcome {
        let file = self.clone().join(path);
        fs::create_dir_all(file.parent().ok_or("a file has a folder")?)?;
        fs::write(file, format!("{text}\n"))?;
        self.git(&["add", path])?;
        self.git(&["commit", "-q", "-m", message])?;
        Ok(())
    }

    /// What a push of `HEAD` to `branch` would send, found as git's hook asks.
    fn finds(&self, branch: &str) -> Outcome<Finds> {
        let (there, new) = (
            format!("refs/heads/{branch}"),
            self.git(&["rev-parse", "HEAD"])?,
        );
        let told = self.git(&["ls-remote", "origin", &there])?;
        let old = told.split_whitespace().next().unwrap_or(NONE);
        let line = format!("HEAD {new} {there} {old}\n");
        Ok(self.names()?.push(&self.clone(), "origin", &line)?)
    }

    /// Fails unless a push to `branch` is refused with a line that holds `found`.
    fn refused(&self, branch: &str, found: &str) -> Outcome {
        let said = self.finds(branch)?.to_string();
        assert!(said.contains(found), "{found:?} is not in {said:?}");
        Ok(())
    }

    /// Fails unless a push to `branch` holds nothing, and sends it.
    fn sent(&self, branch: &str) -> Outcome {
        let finds = self.finds(branch)?;
        assert!(finds.is_empty(), "{finds}");
        self.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")])?;
        Ok(())
    }
}

/// Break: leave any one of the places out of the search, or print a credential.
#[test]
fn a_name_an_id_or_a_credential_is_found_wherever_it_is_sent() -> Outcome {
    let (id, token) = (format!("P-{}", 1234), token());
    let company = Company::new()?;
    company.sent("main")?;
    company.refused(
        &format!("{OWNER}-words"),
        &format!("refs/heads/{OWNER}-words:1: {OWNER}"),
    )?;
    for (path, text, message, found) in [
        ("a.md", OWNER, "co: a file", format!("a.md:1: {OWNER}")),
        ("b.md", id.as_str(), "co: a file", format!("b.md:1: {id}")),
        (
            "c.md",
            token.as_str(),
            "co: a file",
            "c.md:1: a credential".to_owned(),
        ),
        ("d.md", "x", OWNER, format!("its text:1: {OWNER}")),
        (
            "e.md",
            "x",
            &format!("co: a file\n\nAs {id} says."),
            format!("its text:3: {id}"),
        ),
        (
            &format!("{OWNER}.md"),
            "x",
            "co: a file",
            format!("{OWNER}.md: {OWNER}, in its name"),
        ),
        (
            "tests/f.rs",
            OWNER,
            "co: a test",
            format!("tests/f.rs:1: {OWNER}"),
        ),
    ] {
        let company = Company::new()?;
        company.commit(path, text, message)?;
        company.refused("main", &found)?;
        assert!(!company.finds("main")?.to_string().contains(&token));
    }
    company.commit(
        "tests/g.rs",
        &format!("{id} and P-0001"),
        "co: a test\n\nLike P-0001.",
    )?;
    company.sent("main")?;
    company.git(&["tag", "-a", "v1", "-m", OWNER])?;
    let tag = company.git(&["rev-parse", "v1"])?;
    let line = format!("refs/tags/v1 {tag} refs/tags/v1 {NONE}\n");
    let said = company
        .names()?
        .push(&company.clone(), "origin", &line)?
        .to_string();
    assert!(said.contains(&format!("its text:1: {OWNER}")), "{said}");
    Ok(())
}

/// Break: search for the strict form in a title, or for the loose one in every line.
#[test]
fn a_loose_id_counts_in_a_title_and_a_branch_alone() -> Outcome {
    let (short, long) = (format!("t{}", 315), format!("task {}", 315));
    let company = Company::new()?;
    company.refused(&format!("{short}-methods"), &format!(":1: {short}"))?;
    company.refused(&format!("{short}_methods"), &format!(":1: {short}"))?;
    company.commit(
        "a.md",
        &long,
        &format!("co: P-256 and p384\n\nA {long} apart."),
    )?;
    company.sent("main")?;
    company.commit("a.md", "x", &format!("co: {long}"))?;
    company.refused("next", &format!("its text:1: {long}"))
}

/// Break: leave any one of the shapes out, search `tests/` for the last two, or pass over all of `answers/`.
#[test]
fn a_home_counts_everywhere_and_a_skill_and_a_session_outside_the_tests() -> Outcome {
    let home = format!("/Users/{}", "bo");
    let session = format!("local_{}", "80a5cd001");
    let skill = "tidy-prose";
    for (path, text, found) in [
        ("tests/a.rs", home.as_str(), Some(home.as_str())),
        ("tests/a.rs", "/Users/someone/clone or /Users/...", None),
        ("a.md", &session, Some(&session)),
        ("a.md", "local_deadbeef and local_variable", None),
        ("tests/a.rs", &session, None),
        ("page/answers/page.a.json", &session, None),
        ("page/answers/a.md", &session, Some(&session)),
        ("answers/deep/a.json", &session, Some(&session)),
        ("a.md", "Read tidy-prose first.", Some(skill)),
        ("a.md", "A tidy-prose-like text.", None),
        ("tests/a.rs", skill, None),
    ] {
        let company = Company::new()?;
        company.commit(path, text, "co: a file")?;
        match found {
            Some(found) => company.refused("main", &format!("{path}:1: {found}"))?,
            None => company.sent("main")?,
        }
    }
    Ok(())
}

/// Break: search the text of a commit alone, pass over the lines that sign it, or let the owner's name out beside any
/// address.
#[test]
fn a_commit_is_made_and_signed_under_nobody_s_own_address() -> Outcome {
    let private = "1+lin@users.noreply.github.com";
    let other = "lin@example.net";
    for (name, address, found) in [
        ("Lin", other, Some("a mail address")),
        ("Lin", "lin-noreply@github.com", Some("a mail address")),
        ("Lin", private, None),
        ("GitHub", "noreply@github.com", None),
        (OWNER, private, None),
        ("Grace H.", ADDRESS, None),
        ("Grace H.", private, Some(OWNER)),
        ("dev-1", ADDRESS, Some("dev-1")),
    ] {
        for signs in [false, true] {
            let company = Company::new()?;
            let who = format!("{name} <{address}>");
            let signed = format!("co: a change\n\nReviewed-by: {who}");
            let place = match signs {
                true => {
                    company.git(&["commit", "-q", "--allow-empty", "-m", &signed])?;
                    "its text:3"
                }
                false => {
                    company.git(&[
                        "commit",
                        "-q",
                        "--allow-empty",
                        "-m",
                        "co: a change",
                        "--author",
                        &who,
                    ])?;
                    "its author"
                }
            };
            match found {
                Some(found) => company.refused("main", &format!("{place}: {found}"))?,
                None => company.sent("main")?,
            }
            assert!(!company.finds("other")?.to_string().contains(other));
        }
    }
    Ok(())
}

/// Break: search the last commit's files alone, or the whole history at each push.
#[test]
fn a_push_is_searched_from_what_the_remote_holds_to_its_last_commit() -> Outcome {
    let company = Company::new()?;
    company.commit("a.md", OWNER, "co: a file")?;
    company.git(&["push", "-q", "origin", "HEAD:refs/heads/main"])?;
    company.commit("a.md", "the owner", "co: a better word")?;
    company.sent("main")?;
    company.commit("b.md", OWNER, "co: a file")?;
    company.commit("b.md", "the owner", "co: a better word")?;
    company.refused("main", &format!("b.md:1: {OWNER}"))
}

/// Break: search a merge's title whole, or pass over the whole of it.
#[test]
fn a_merge_s_title_may_name_the_owner_of_the_repository() -> Outcome {
    let login = login();
    let opening = format!("Merge pull request #12 from {login}/");
    for (message, found) in [
        (
            format!("{opening}lighter-start\n\nThe page starts lighter."),
            None,
        ),
        (
            format!("{opening}{OWNER}-words"),
            Some(format!("its text:1: {OWNER}")),
        ),
        (
            format!("{opening}a-b\n\n{opening}a-b"),
            Some(format!("its text:3: {login}")),
        ),
        (
            format!("Merge branch 'a' of {login}/b"),
            Some(format!("its text:1: {login}")),
        ),
    ] {
        let company = Company::new()?;
        company.git(&["commit", "-q", "--allow-empty", "-m", &message])?;
        match found {
            Some(found) => company.refused("main", &found)?,
            None => company.sent("main")?,
        }
    }
    Ok(())
}

/// Break: search a line only as it stands.
#[test]
fn what_follows_an_escape_is_found() -> Outcome {
    let (id, token) = (format!("P-{}", 1234), token());
    let names = Company::new()?.names()?;
    for (escape, word, found) in [
        (r"\n", OWNER, OWNER),
        (r"\t", &id, &id),
        (r"\u000a", &token, "a credential"),
    ] {
        let said = names
            .text(&format!(r#"{{"body":"Fixed.{escape}{word}"}}"#))
            .to_string();
        assert_eq!(said, format!("text:1: {found}\n"));
    }
    Ok(())
}

/// The sign between two words stands beside both. Breaks: take `\w` for a letter, a digit or `_`; go on behind the sign
/// after a word; or give up a word whose beginning is another word.
#[test]
fn a_word_counts_beside_any_sign_that_is_no_letter_digit_or_underscore() -> Outcome {
    let company = Company::new()?;
    company.setting("company.words", "Ada\nAdas\n")?;
    let names = company.names()?;
    let (id, session) = (format!("P-{}", 1234), format!("local_{}", "80a5cd001"));
    for word in ["Ada", "Adas", "tidy-prose", &id, &session] {
        for sign in ["\u{200d}", "\u{301}", "\u{203f}", ".", " "] {
            let said = names.text(&format!("so\n{sign}{word}{sign}")).to_string();
            assert_eq!(said, format!("text:2: {word}\n"), "{sign:?}");
        }
    }
    assert_eq!(
        names.text("Ada Adas").to_string(),
        "text:1: Ada\ntext:1: Adas\n"
    );
    for other in ["Adam", "xAda", "Ada_", "1Ada", "\u{e9}Ada"] {
        assert!(names.text(other).is_empty(), "{other}");
    }
    Ok(())
}

/// Break: ask git for the new objects alone, keep one path for each content, or ask for no merge's files.
#[test]
fn a_content_the_remote_holds_is_searched_at_each_new_place() -> Outcome {
    let id = format!("P-{}", 1234);
    for (to, found) in [
        (format!("tests/{OWNER}.md"), "in its name".to_owned()),
        ("n.md".to_owned(), format!("n.md:1: {id}")),
    ] {
        let company = Company::new()?;
        company.commit("tests/n.md", &id, "co: a test")?;
        company.sent("main")?;
        company.git(&["mv", "tests/n.md", &to])?;
        company.git(&["commit", "-q", "-m", "co: a move"])?;
        company.refused("moved", &found)?;
    }
    let company = Company::new()?;
    for path in ["tests/n.md", "z.md"] {
        company.commit(path, &id, "co: one content twice")?;
    }
    company.refused("main", &format!("z.md:1: {id}"))?;

    let company = Company::new()?;
    company.commit("tests/n.md", &id, "co: a test")?;
    company.sent("main")?;
    company.git(&["checkout", "-q", "-b", "side"])?;
    company.commit("s.md", "x", "co: a side")?;
    company.git(&["checkout", "-q", "main"])?;
    company.commit("m.md", "x", "co: the main line")?;
    company.git(&["merge", "-q", "--no-commit", "--no-ff", "side"])?;
    company.git(&["mv", "tests/n.md", "n.md"])?;
    company.git(&["commit", "-q", "-m", "co: a merge"])?;
    company.refused("main", &format!("n.md:1: {id}"))
}

/// Break: compare the path alone, the content alone, or leave the whole file out of the search.
#[test]
fn a_file_of_others_keeps_its_own_words_and_nothing_else() -> Outcome {
    let id = format!("P-{}", 1234);
    let (theirs, with_id) = (format!("a {OWNER}n hue"), format!("a {OWNER}n hue, {id}"));
    for (path, text, found) in [
        ("web/three.js", &theirs, None),
        (
            "web/three.js",
            &with_id,
            Some(format!("web/three.js:1: {id}")),
        ),
        (
            "web/other.js",
            &theirs,
            Some(format!("web/other.js:1: {OWNER}n")),
        ),
        (
            "web/three.js",
            &format!("{theirs}s"),
            Some(format!("web/three.js:1: {OWNER}n")),
        ),
    ] {
        let company = Company::new()?;
        let mut listed = String::new();
        for theirs in [&theirs, &with_id] {
            let file = company.home.path().join("theirs");
            fs::write(&file, format!("{theirs}\n"))?;
            let blob = company.git(&[
                "hash-object",
                "--no-filters",
                &file.display().to_string(),
            ])?;
            listed.push_str(&format!(
                "[[outside]]\npath = \"web/three.js\"\nblob = \"{blob}\"\n"
            ));
        }
        company.setting("names.toml", &listed)?;
        company.commit(path, text, "co: a file of others")?;
        let tree = company.names()?.tree(&company.clone())?.to_string();
        match found {
            Some(found) => {
                assert!(tree.contains(&found), "{tree}");
                company.refused("main", &found)?;
            }
            None => {
                assert_eq!(tree, "");
                company.sent("main")?;
            }
        }
    }
    Ok(())
}

/// A worktree's `.git` is a file with the path of its clone. Break: skip `.git` only where it is a folder, read what a
/// build left in `target` or `node_modules`, wait on a pipe, or count a skill in a folder.
#[test]
fn a_folder_is_searched_without_what_git_never_sends() -> Outcome {
    let company = Company::new()?;
    let folder = company.home.path().join("worktree");
    fs::create_dir_all(folder.join("target"))?;
    fs::create_dir_all(folder.join("web/node_modules/theirs"))?;
    fs::create_dir_all(folder.join("src/deep"))?;
    let home = format!("/Users/{}", "bo");
    fs::write(
        folder.join(".git"),
        format!("gitdir: {home}/clone/.git/worktrees/a"),
    )?;
    fs::write(folder.join("target/out"), OWNER)?;
    fs::write(folder.join("web/node_modules/theirs/color.ts"), OWNER)?;
    let pipe = Command::new("mkfifo")
        .arg(folder.join("src/pipe"))
        .status()?;
    assert!(pipe.success());
    fs::write(folder.join("src/deep/a.md"), "Read tidy-prose first.")?;
    let names = company.names()?;
    assert_eq!(names.tree(&folder)?.to_string(), "");
    fs::write(folder.join("src/deep/a.md"), format!("In {home}."))?;
    symlink(&home, folder.join("link"))?;
    let said = names.tree(&folder)?.to_string();
    let mut lines: Vec<&str> = said.lines().collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            format!("link:1: {home}"),
            format!("src/deep/a.md:1: {home}.")
        ]
    );
    assert!(matches!(
        names.tree(Path::new("/no/such/folder")),
        Err(NamesError::Read { .. })
    ));
    Ok(())
}

/// Break: take one of these for a clean text, or let a line of spaces stand.
#[test]
fn a_search_that_cannot_run_finds_no_text_clean() -> Outcome {
    let company = Company::new()?;
    for words in ["", "\n", "  \n", &format!("{OWNER}\n\n"), "x*\n", "(\n"] {
        company.setting("company.words", words)?;
        assert!(company.names().is_err(), "{words:?}");
    }
    fs::remove_file(company.home.path().join("build/company.words"))?;
    assert!(matches!(company.names(), Err(NamesError::Settings(_))));
    let company = Company::new()?;
    let names = company.names()?;
    let gone = "1".repeat(40);
    for lines in [
        format!("HEAD {gone} refs/heads/main {NONE}\n"),
        "HEAD main\n".to_owned(),
    ] {
        assert!(
            names.push(&company.clone(), "origin", &lines).is_err(),
            "{lines}"
        );
    }
    let deleted = format!("(delete) {NONE} refs/heads/{OWNER} {gone}\n");
    assert!(names.push(&company.clone(), "origin", &deleted)?.is_empty());
    Ok(())
}

/// Break: name the word for a text that doesn't hold it, or none for one that does.
#[test]
fn a_word_with_another_in_its_place_is_told() -> Outcome {
    let company = Company::new()?;
    company.setting(
        "names.toml",
        &format!("[instead]\n{OWNER} = \"`the owner`\"\n"),
    )?;
    let names = company.names()?;
    let told = |text: &str| names.told(&names.text(text), Going::Said);
    let instead = format!("In place of `{OWNER}` write `the owner`.");
    assert!(told(&format!("What {OWNER} said.")).ends_with(&instead));
    assert!(!told(&format!("What {} said.", login())).contains("In place of"));
    Ok(())
}

/// Its own name stands in each link to a public repository. Break: let it out where more follows, or any case but one.
#[test]
fn a_public_repository_s_own_name_is_no_name() -> Outcome {
    let names = Company::new()?.names()?;
    let link = |repo: &str| {
        names
            .text(&format!("https://github.com/{repo}/pull/9"))
            .to_string()
    };
    assert_eq!(link(&PROGRAM_REPOSITORY), "");
    assert_eq!(link(&PROGRAM_REPOSITORY.to_uppercase()), "");
    assert_eq!(
        link(&format!("{}-private", &*PROGRAM_REPOSITORY)),
        format!("text:1: {}\n", login())
    );
    assert_eq!(
        link(&format!("{}/other", login())),
        format!("text:1: {}\n", login())
    );
    Ok(())
}

/// A request's own repository is no secret to who reads it. Breaks: refuse its name there, or let out that of another one of its owner's,
/// an id or a credential beside it.
#[test]
fn a_request_may_name_its_own_repository_and_no_other_of_its_owner_s() -> Outcome {
    let names = Company::new()?.names()?;
    let own: Repo = format!("{}/shop", login()).parse()?;
    let on = |text: &str| names.text_on(text, &own).to_string();
    assert_eq!(
        on(&format!("see https://github.com/{own}/pull/9 there")),
        ""
    );
    assert_eq!(on(&format!("the job of {}", login())), "");
    assert_eq!(on(&PROGRAM_REPOSITORY), "");
    let other = format!("{}/vault", login()).to_lowercase();
    assert_eq!(
        on(&format!("as {other}/src does")),
        format!("text:1: {other}\n")
    );
    let id = format!("P-{}", 1234);
    assert_eq!(on(&format!("{own} by {id}")), format!("text:1: {id}\n"));
    assert_eq!(
        on(&format!("{own} has {}", token())),
        "text:1: a credential\n"
    );
    Ok(())
}

/// The search of what goes to nobody but the company's own machine. Breaks: ask for a part of a word; let the pattern that
/// finds a word speak for it; let out an id, a session, a skill or a home by the word beside it; ask another commit than the
/// base.
#[test]
fn a_name_that_the_base_holds_is_no_news() -> Outcome {
    let (id, session) = (format!("P-{}", 1234), format!("local_{}", "0a1b2c3d"));
    let home = format!("/Users/{}", "somebody");
    let strict = [
        id.as_str(),
        &session,
        &home,
        "tidy-prose",
        &token(),
        &format!("{OWNER}New"),
        &format!("{OWNER}Pa"),
    ]
    .map(str::to_owned);
    let company = Company::new()?;
    // A line of the settings that matches an id and a skill makes no name of them.
    company.setting(
        "company.words",
        &format!("{OWNER}\\w*\n(?i:{})\\w*\nP-\\d+\ntidy-prose\n", login()),
    )?;
    let held = format!(
        "{OWNER} and {OWNER}Old\nsee \\n{}\n{}",
        login(),
        strict[..5].join("\n")
    );
    company.commit("held.md", &held, "co: a file")?;
    company.commit(&format!("{OWNER}Path.md"), "x", "co: a file")?;
    let base = company.git(&["rev-parse", "HEAD"])?;
    company.git(&["push", "-q", "origin", "HEAD:refs/heads/main"])?;
    let news = |path: &str, line: &str| -> Outcome<(String, String)> {
        company.git(&["reset", "-q", "--hard", &base])?;
        company.commit(path, line, "co: a change")?;
        let all = company.finds("main")?;
        let before = all.to_string();
        let news = company.names()?.news(&company.clone(), &base, all)?;
        Ok((before, news.to_string()))
    };
    for word in [
        OWNER,
        &format!("{OWNER}Old"),
        login(),
        &format!("{OWNER}Path"),
    ] {
        let (before, after) = news("new.md", &format!("a line with {word}"))?;
        assert!(before.contains(&format!("new.md:1: {word}\n")), "{before}");
        assert_eq!(after, "", "{word}");
        for kept in &strict {
            let told = match *kept == token() {
                true => "a credential",
                false => kept,
            };
            let (_, after) = news("new.md", &format!("a line with {word} {kept}"))?;
            assert_eq!(after.lines().count(), 1, "{after}");
            assert!(after.ends_with(&format!("new.md:1: {told}\n")), "{after}");
        }
    }
    assert_eq!(news(&format!("{OWNER}/new.md"), "x")?.1, "");
    let (_, after) = news(&format!("{OWNER}New.md"), "x")?;
    assert_eq!(after, format!("{OWNER}New.md: {OWNER}New, in its name\n"));
    company.git(&["reset", "-q", "--hard", &base])?;
    let other = format!("Ada <ada@{}>", "example.com");
    company.git(&[
        "commit",
        "-q",
        "--allow-empty",
        "--author",
        &other,
        "-m",
        "x",
    ])?;
    let finds = company.finds("main")?;
    let news = company.names()?.news(&company.clone(), &base, finds)?;
    assert!(news.to_string().contains("a mail address"), "{news}");
    // The clone's own commits speak for nothing.
    company.commit("own.md", &format!("{OWNER}New"), "co: a file")?;
    let finds = company.finds("main")?;
    let news = company.names()?.news(&company.clone(), &base, finds)?;
    assert!(
        news.to_string().contains(&format!("own.md:1: {OWNER}New")),
        "{news}"
    );
    Ok(())
}

/// Breaks: stop private code for a name, an id, a home or a mail address in it; or pass a key, one of its first commit too.
#[test]
fn private_code_is_searched_for_secrets_alone() -> Outcome {
    let company = Company::new()?;
    company.setting(
        "approvals.toml",
        "[threads]\nrefuse = ['ghp_[A-Za-z0-9]{36,}']\n[notes]\nrefuse = ['(?i)token=(?P<mixed>\\w{8,})']\n",
    )?;
    let tree = company.git(&["hash-object", "-w", "-t", "tree", "/dev/null"])?;
    let nothing = company.git(&["commit-tree", "-m", "co: nothing", &tree])?;
    let (id, home) = (format!("P-{}", 1234), format!("/Users/{}", "somebody"));
    let mail = format!("ann{}example.org", '@');
    let text = format!("{id}\n{home}\n{}\n{mail}\n", token());
    company.commit("held.md", &text, &format!("co: {}", token()))?;
    let commit = company.git(&["rev-parse", "HEAD"])?;
    let finds = company
        .names()?
        .secrets(&company.clone(), &nothing, &commit)?
        .to_string();
    let held: Vec<&str> = finds
        .lines()
        .filter_map(|line| line.split_once("held.md:"))
        .map(|(_, found)| found)
        .collect();
    assert_eq!(held, ["3: a credential"], "{finds}");
    let told = finds.lines().filter(|line| line.ends_with("a credential"));
    assert_eq!(
        (told.count(), finds.lines().count()),
        (2, 2),
        "its message too: {finds}"
    );
    Ok(())
}

/// What goes to the company's own machine is searched beyond the files that strangers read. Breaks: take a line for public
/// that stands in another file, or whose text differs; compare the first line of a find alone, so that a new value goes
/// below a public name, or a new key below a public opening; take an old name and an old value from two places for one
/// find; read a link, or what is no text, as public lines; look for a key's end anywhere but behind its opening; or let a
/// find on public lines hide another on the same line.
#[test]
fn a_line_that_is_public_at_its_path_is_no_news() -> Outcome {
    let company = Company::new()?;
    let key = |edge: &str| format!("-----{edge} EC {} KEY-----", "PRIVATE");
    company.setting(
        "approvals.toml",
        "[threads]\nrefuse = ['ghp_[A-Za-z0-9]{36,}', '-----BEGIN [A-Z ]*PRIVATE KEY-----']\n[notes]\nrefuse = \
         ['(?i)token=(?P<mixed>\\w{8,})', '(?i)code:\\s*(?P<mixed>\\w{8,})', '(?i)code:\\s*\\w+ \\w{8,}']\n",
    )?;
    let (id, home) = (format!("P-{}", 1234), format!("/Users/{}", "somebody"));
    let (opens, closes, token) = (key("BEGIN"), key("END"), token());
    let block = format!("{opens}\nMIIBb0dy\n{closes}");
    let held = format!(
        "one {token}\ntwo {id}\nthree {home}\n{block}\ncode:\n  a1b2c3d4\nlast\n  z9y8x7w6"
    );
    company.commit("held.md", &held, "co: a file")?;
    company.commit("open.md", &format!("{opens}\nMIIBb0dy"), "co: a file")?;
    symlink(&token, company.clone().join("link.md"))?;
    let bytes = [token.as_bytes(), b"\n\xff\n"].concat();
    fs::write(company.clone().join("bytes.md"), bytes)?;
    company.git(&["add", "link.md", "bytes.md"])?;
    company.git(&["commit", "-q", "-m", "co: no texts"])?;
    let base = company.git(&["rev-parse", "HEAD"])?;
    let news = |path: &str, text: &str| -> Outcome<String> {
        company.git(&["reset", "-q", "--hard", &base])?;
        // A write to a link would go to what it names.
        fs::remove_file(company.clone().join(path)).or_else(|error| {
            match error.kind() {
                ErrorKind::NotFound => Ok(()),
                _ => Err(error),
            }
        })?;
        company.commit(path, text, "co: a change")?;
        let commit = company.git(&["rev-parse", "HEAD"])?;
        let names = company.names()?;
        let said = names.change(&company.clone(), &base, &commit)?.to_string();
        // Each line opens with the start of the content's object.
        let said = said
            .lines()
            .map(|line| line.split_once(' ').unwrap_or_default().1);
        Ok(said.collect::<Vec<_>>().join("\n"))
    };
    let changed = |old: &str, new: &str| {
        assert!(held.contains(old), "{old}");
        news("held.md", &held.replacen(old, new, 1))
    };

    assert_eq!(
        news("held.md", &format!("a new line\n{held}\nanother"))?,
        ""
    );
    assert_eq!(changed("last", &format!("one {token}\nlast"))?, "");
    assert_eq!(changed(&format!("one {token}\n"), "")?, "");

    let first = "held.md:1: a credential";
    assert_eq!(changed("one ghp_", "one  ghp_")?, first);
    assert_eq!(changed(&token, &format!("{token}\r"))?, first);
    assert_eq!(changed("two ", "2 ")?, format!("held.md:2: {id}"));
    assert_eq!(changed("three ", "3 ")?, format!("held.md:3: {home}"));
    let opening = "held.md:4: a credential";
    assert_eq!(changed("MIIBb0dy", "MIIBn3w")?, opening);
    assert_eq!(changed("MIIBb0dy\n", "MIIBb0dy\nMIIBn3w\n")?, opening);
    assert_eq!(changed(&format!("\n{closes}"), "")?, opening);
    assert_eq!(changed("a1b2c3d4", "a1b2c3d5")?, "held.md:7: a credential");
    assert_eq!(
        changed("code:\n  a1b2c3d4", "code:\n  z9y8x7w6")?,
        "held.md:7: a credential"
    );
    // One find ends on the public line, the other goes on to a new one.
    assert_eq!(
        changed("code:\n  a1b2c3d4", "code:\n  a1b2c3d4 n3wn3wn3w")?,
        "held.md:7: a credential"
    );
    assert_eq!(
        news("open.md", &format!("{opens}\nMIIBb0dy\nMIIBn3w"))?,
        "open.md:1: a credential"
    );
    assert_eq!(
        news("open.md", &format!("{closes}\n{opens}\nMIIBn3w"))?,
        "open.md:2: a credential"
    );
    for path in ["link.md", "bytes.md"] {
        assert_eq!(news(path, &token)?, format!("{path}:1: a credential"));
    }
    assert_eq!(
        news("new.md", &format!("one {token}\ntwo {id}"))?,
        format!("new.md:2: {id}\nnew.md:1: a credential")
    );
    Ok(())
}

/// Breaks: have git fetch nothing for a push of the member's own, which is then refused; or fetch for a clone whose settings
/// others may have written.
#[test]
fn a_clone_that_fetches_on_demand_is_searched_whole_but_where_others_wrote_it() -> Outcome
{
    let company = Company::new()?;
    company.commit("held.md", OWNER, "co: a file")?;
    let base = company.git(&["rev-parse", "HEAD"])?;
    company.git(&["push", "-q", "origin", "HEAD:refs/heads/main"])?;
    let remote = company.home.path().join("remote.git").display().to_string();
    for key in ["uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"] {
        company.git(&["-C", &remote, "config", key, "true"])?;
    }
    let partial = company.home.path().join("partial");
    let (from, to) = (format!("file://{remote}"), partial.display().to_string());
    let only = ["--no-checkout", "--filter=blob:none", "--branch=main"];
    company.git(&[&["clone", "-q"], &only[..], &[&from, &to]].concat())?;

    company.commit("new.md", OWNER, "co: a change")?;
    let finds = company.finds("main")?;
    assert!(!finds.is_empty());
    // Some versions of git end with an error where they may not fetch, and others go on.
    let _ = company.names()?.steady().news(&partial, &base, finds);
    let held = company.git(&["rev-parse", &format!("{base}:held.md")])?;
    let objects = ["rev-list", "--objects", "--missing=print", &base];
    let objects = company.git(&[&["-C", &to], &objects[..]].concat())?;
    assert!(objects.contains(&format!("?{held}")), "git fetched it");
    let finds = company.finds("main")?;
    let news = company.names()?.news(&partial, &base, finds)?;
    assert_eq!(news.to_string(), "");
    Ok(())
}

/// A mark is bound to whole lines. Breaks: pass a credential with one sign changed, a new key behind a marked opening, or a new
/// one beside a marked one on its line; let a mark count in a push, a text, a folder or a commit's message; take the sum
/// from anything but the file's own lines without their indent; or take a mark that no sum can equal, or that says not where
/// it stands and who read it.
#[test]
fn a_marked_key_goes_to_the_company_s_own_machine_alone() -> Outcome {
    let company = Company::new()?;
    let key = |edge: &str| format!("-----{edge} EC {} KEY-----", "PRIVATE");
    company.setting(
        "approvals.toml",
        "[threads]\nrefuse = ['ghp_[A-Za-z0-9]{36,}', '-----BEGIN [A-Z ]*PRIVATE KEY-----']\n[notes]\nrefuse = ['(?i)token=(?P<mixed>\\w{8,})']\n",
    )?;
    let token = token();
    let one = format!("one {token}");
    let block = |body: &str| format!("{}\n  {body}\n{}", key("BEGIN"), key("END"));
    // `printf 'one <token>' | shasum -a 256`, and the same of the three lines of the block.
    let [line_sum, block_sum] = [
        "47f5083f0c40ae143f9b45d5d8d19fe99ead6c23869059479d50e6fbe03d203b",
        "4c558a5bdeb639d8e0f5399d34c950c322bfb9e1d9e92e943d7395214f275381",
    ];
    let unread =
        |sum: &str| format!("[[made_up]]\nlines = \"{sum}\"\nplace = \"a test\"\n");
    let row = |sum: &str| format!("{}read_by = \"cleo\"\n", unread(sum));
    company.commit("a.md", "nothing", "co: a start")?;
    let base = company.git(&["rev-parse", "HEAD"])?;
    let stops = |text: &str, message: &str| -> Outcome<[Option<String>; 2]> {
        company.git(&["reset", "-q", "--hard", &base])?;
        company.commit("tests/held.md", text, message)?;
        let commit = company.git(&["rev-parse", "HEAD"])?;
        let (names, clone) = (company.names()?, company.clone());
        let of_run = names.change(&clone, &base, &commit)?.stops();
        Ok([of_run, names.secrets(&clone, &base, &commit)?.stops()])
    };
    let finds = |text: &str, sum: Option<&str>| -> Outcome {
        for told in stops(text, "co: a test")? {
            let told = told.ok_or("nothing was found")?;
            assert!(told.contains("tests/held.md:1: a credential"), "{told}");
            assert!(told.contains("a row `[[made_up]]`"), "{told}");
            if let Some(sum) = sum {
                assert!(told.contains(&format!("lines = \"{sum}\"")), "{told}");
            }
        }
        Ok(())
    };
    let made_up = block("MIIBb0dy");
    finds(&format!("\t{one}"), Some(line_sum))?;
    finds(&made_up, Some(block_sum))?;

    company.setting(
        "names.toml",
        &format!("{}{}", row(line_sum), row(block_sum)),
    )?;
    for text in [&one, &format!("  {one}\r"), &made_up] {
        assert_eq!(stops(text, "co: a test")?, [None, None], "{text}");
    }
    finds(&format!("{one}7"), None)?;
    finds(&block("MIIBn3w"), None)?;
    finds(&format!("{one} {}", token.replace("a1", "a2")), None)?;
    finds(&format!("{made_up} {token}"), None)?;

    let said = stops(&one, &format!("co: a test\n\n{one}"))?;
    assert!(said.iter().all(Option::is_some), "a message: {said:?}");
    company.refused("main", "tests/held.md:1: a credential")?;
    let names = company.names()?;
    assert!(!names.text(&one).is_empty());
    let tree = names.tree(&company.clone())?.to_string();
    assert!(tree.contains("tests/held.md:1: a credential"), "{tree}");

    for odd in ["", "abc", &line_sum.to_uppercase()] {
        company.setting("names.toml", &row(odd))?;
        let refused = company.names().err().ok_or("it was taken")?.to_string();
        assert!(refused.contains("64 small hex digits"), "{refused}");
    }
    let marked = row(line_sum);
    for (odd, why) in [
        (unread(line_sum), "missing field `read_by`"),
        (marked.replace("cleo", " "), "`read_by` who read it"),
        (marked.replace("a test", ""), "`place` says where"),
        (
            format!("{marked}reader = \"cleo\"\n"),
            "unknown field `reader`",
        ),
    ] {
        company.setting("names.toml", &odd)?;
        let refused = company.names().err().ok_or("it was taken")?.to_string();
        assert!(refused.contains(why), "{refused}");
    }
    Ok(())
}
