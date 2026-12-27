//! `page.roles`: what it says of each role, and which parts of a prompt it keeps off the page.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Build,
    Config,
    Effort,
    MemberName,
    StaffLimits,
    daemon::Serves as _,
};
use co_fixtures::{
    github::Repo as _,
    roles::{
        ORG,
        REVIEWER,
        ROLES,
    },
    settings::configured,
};
use co_page::{
    link::PrLink,
    roles::{
        ALWAYS,
        Commits,
        PromptPart,
        RoleSetup,
        RoleSetups,
        Setups,
    },
};
use co_shown::{
    Line,
    Passage,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER as STAFF,
    },
    store::CURRENT,
};

use crate::day::{
    Page,
    at,
};

/// The developer's prompt at first.
const PROMPT: &str = "\
---
name: developer
---
# Developer

You write code.

## Tests

Load `tests-first`:

```sh
# not a heading
```
";

/// A company whose checkout has the roles of the developer and the reviewer on `main`.
struct Company(Page);

impl Company {
    fn open() -> Company {
        let company = Company(Page::open());
        company.write(
            "build/roles.toml",
            &format!("{ROLES}\n{REVIEWER}\neffort = \"xhigh\"\n"),
        );
        company.write("docs/org.md", ORG);
        company.write(".claude/agents/reviewer.md", "# Reviewer\n");
        company.write("skills/tests-first/SKILL.md", "");
        company.write("skills/unused/SKILL.md", "");
        let root = company.0.home.path();
        root.init("main");
        root.run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/shop.git",
        ]);
        company.prompt(PROMPT, "Write the roles (#7)");
        company
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.home.path().join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        fs::write(path, text).expect("a file");
    }

    /// Commits `prompt` as the developer's with `message`, and moves origin's `main` there; the commit.
    fn prompt(&self, prompt: &str, message: &str) -> String {
        self.write(".claude/agents/developer.md", prompt);
        let root = self.0.home.path();
        root.commit_paths(&["build/roles.toml", "docs", ".claude"], message);
        root.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        root.head()
    }

    /// The developers `names` on the staff.
    fn hire(&self, names: &[&str]) {
        let lines = names.iter().map(|name| {
            let hired = Change::Hired {
                at: at(0),
                session: format!("local_{name}"),
                name: (*name).into(),
                role: "developer".into(),
                harness: "claude".into(),
            };
            hired.line().expect("a line") + "\n"
        });
        self.write(
            &format!("tasks/{STAFF}/{CURRENT}"),
            &lines.collect::<String>(),
        );
    }

    fn setups(&self) -> Setups {
        self.route().serve(()).expect("an answer")
    }

    fn route(&self) -> RoleSetups {
        let home = self.0.home.path();
        let mut config = Config::load(&Build::compiled()).expect("the settings");
        let either = vec!["developer".to_owned(), "reviewer-b".to_owned()];
        config.routing.importance["security"].push(either);
        RoleSetups {
            main: home.to_owned(),
            settings: configured(config, StaffLimits::default()),
            build: Build::at(home.join("build")),
            skills: home.join("skills"),
            staff: Arc::clone(&self.0.days.staff),
            screens: Arc::clone(&self.0.days.screens),
            commits: Commits::default(),
        }
    }

    /// The developer's setup.
    fn developer(&self) -> RoleSetup {
        let mut roles = self.setups().roles.into_iter();
        roles
            .find(|role| role.id.as_str() == "developer")
            .expect("the role")
    }

    /// The developer's prompt, each part its heading and text, `-` for one held back.
    fn parts(&self) -> Vec<String> {
        let parts = self.developer().prompt;
        parts.iter().map(shown).collect()
    }
}

fn shown(PromptPart { depth, title, text }: &PromptPart) -> String {
    let title = title.as_ref().map_or("", Line::as_str);
    let text = text.as_ref().map_or("-", Passage::as_str);
    format!("{depth} {title}|{text}")
}

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(Line::as_str).collect()
}

/// Break: give every role the default effort, leave out the reads all roles share, or show another importance's paths.
#[test]
fn a_role_says_how_it_is_set_up() {
    let company = Company::open();
    let Setups { roles, unread } = company.setups();
    let ids: Vec<&str> = roles.iter().map(|role| role.id.as_str()).collect();
    assert_eq!((ids, unread), (vec!["developer", "reviewer"], 0));
    let [developer, reviewer] = &roles[..] else {
        panic!("two roles")
    };
    assert_eq!(developer.title.as_str(), "Developer");
    let description = developer.description.as_ref().map(Line::as_str);
    assert_eq!(description, Some("Writes code: tests first."));
    assert_eq!(developer.model.as_str(), "opus");
    assert_eq!(
        (developer.effort, reviewer.effort),
        (Effort::Medium, Effort::Xhigh)
    );
    assert_eq!(texts(&developer.tools), ["Read", "Edit"]);
    assert_eq!(texts(&developer.skills), ["tests-first"]);
    let opens = |role: &RoleSetup| {
        let opens = role.opens.iter();
        opens
            .map(|open| open.what.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(opens(developer), ["roles/THINKING.md §1"]);
    assert_eq!(opens(reviewer), ["roles/THINKING.md §1", "roles/HABITS.md"]);
    assert_eq!(reviewer.reviews, []);
    let reviews = developer.reviews.iter();
    let reviews: Vec<_> = reviews
        .map(|review| {
            (
                review.asked.as_str(),
                texts(&review.any_of),
                review.paths.len(),
            )
        })
        .collect();
    assert_eq!(
        reviews,
        [
            (ALWAYS, vec!["developer"], 0),
            ("security", vec!["developer", "reviewer-b"], 4)
        ]
    );
    let first = &developer.reviews[1].paths[0];
    assert_eq!(
        (first.repo.as_str(), texts(&first.globs)),
        ("*", vec![".github/workflows/**"])
    );
}

/// Break: show the head of the prompt's file as its first part, or take the `#` inside the block of code for a heading.
#[test]
fn a_prompt_is_cut_at_its_headings_past_its_head() {
    let company = Company::open();
    let code = "Load `tests-first`:\n\n```sh\n# not a heading\n```";
    let parts = [
        "1 Developer|You write code.".to_owned(),
        format!("2 Tests|{code}"),
    ];
    assert_eq!(company.parts(), parts);
}

/// Break: judge a part line by line, or without the headings above it.
#[test]
fn a_part_that_names_a_listed_thing_is_held() {
    let company = Company::open();
    company.prompt(
        "# Work\n\nSee task\n8 first.\n\n# Rest\n\nSleep.\n",
        "Two parts",
    );
    assert_eq!(company.parts(), ["1 |-", "1 Rest|Sleep."]);
    company.prompt(
        "# T-0004\n\nIts plan.\n\n## Rows\n\nPrices\n\n# Rest\n",
        "A row below",
    );
    assert_eq!(company.parts(), ["1 T-0004|Its plan.", "2 |-", "1 Rest|"]);
}

/// Break: judge the parts one by one alone.
#[test]
fn parts_that_name_a_listed_thing_together_are_all_held() {
    let company = Company::open();
    company.prompt(
        "# Plan\n\nT-0004 is next.\n\n# Rows\n\nPrices\n",
        "A row in two parts",
    );
    assert_eq!(company.parts(), ["1 |-", "1 |-"]);
    assert_eq!(company.developer().title.as_str(), "Developer");
}

/// Break: show a part's text without asking it for a credential.
#[test]
fn a_part_with_a_credential_is_held() {
    let company = Company::open();
    let token = format!("ghp_{}", "a1B2".repeat(9));
    company.prompt(&format!("# Keys\n\nuse {token}\n\n# Rest\n"), "A key");
    assert_eq!(company.parts(), ["1 |-", "1 Rest|"]);
}

/// Break: read the prompt from the checkout's file.
#[test]
fn a_prompt_that_did_not_merge_does_not_show() {
    let company = Company::open();
    company.write(".claude/agents/developer.md", "# Mine alone\n");
    assert_eq!(company.parts().len(), 2);
}

/// Break: call every member's prompt current.
#[test]
fn a_member_that_read_another_prompt_says_so() {
    let company = Company::open();
    company.hire(&["dev-1", "dev-2", "dev-3", "dev-4"]);
    let old = company.prompt("# Old\n", "Old");
    let same = company.prompt(PROMPT, "New");
    company.write("notes.md", "unread");
    let gone = "0123456789abcdef0123456789abcdef01234567";
    company.write(
        "personality/.keep",
        &format!("{old} dev-1\n{same} dev-2\n{gone} dev-3\n"),
    );
    let members = company.developer().members;
    let read: Vec<_> = members
        .iter()
        .map(|m| (MemberName::as_str(&m.name), m.current))
        .collect();
    let told = [
        ("dev-1", Some(false)),
        ("dev-2", Some(true)),
        ("dev-3", None),
        ("dev-4", None),
    ];
    assert_eq!(read, told);
}

/// Break: ask git at each answer, or keep the roles of the commit `main` left.
#[test]
fn a_commit_is_read_once_and_the_next_one_shows() {
    let company = Company::open();
    company.hire(&["dev-1", "dev-2"]);
    let old = company.prompt("# Old\n", "Old");
    let new = company.prompt(PROMPT, "New");
    company.write("personality/.keep", &format!("{old} dev-1\n{new} dev-2\n"));
    let route = company.route();
    let first = route.serve(()).expect("an answer");
    let git = company.0.home.path().join(".git");
    fs::rename(git.join("objects"), git.join("aside")).expect("a move");
    assert_eq!(route.serve(()).expect("an answer without git"), first);
    fs::rename(git.join("aside"), git.join("objects")).expect("a move back");
    company.prompt("# Newest\n", "Newest");
    let next = route.serve(()).expect("an answer");
    let developer = next
        .roles
        .iter()
        .find(|role| role.id.as_str() == "developer")
        .expect("the role");
    assert_eq!(
        texts(&[developer
            .changed
            .as_ref()
            .and_then(|c| c.subject.clone())
            .expect("a subject")]),
        ["Newest"]
    );
    assert!(
        developer
            .members
            .iter()
            .all(|member| member.current == Some(false))
    );
}

/// Break: take a merge's own subject for the change's, or show the number of a listed pull request.
#[test]
fn a_change_says_what_it_does_and_where_it_came_from() {
    let company = Company::open();
    let changed = |message: &str| {
        let count = message.len();
        company.prompt(&format!("# Developer {count}\n"), message);
        let changed = company.developer().changed.expect("a change");
        let subject = changed.subject.map(|subject| subject.as_str().to_owned());
        (subject, changed.pr)
    };
    let pr = |number| {
        Some(PrLink {
            owner: "acme".into(),
            repo: "shop".into(),
            number,
        })
    };
    assert_eq!(
        changed("Tests first (#12)"),
        (Some("Tests first".into()), pr(12))
    );
    let merge = "Merge pull request #13 from ada/tests\n\nTests before code";
    assert_eq!(changed(merge), (Some("Tests before code".into()), pr(13)));
    assert_eq!(changed("By hand"), (Some("By hand".into()), None));
    assert_eq!(changed("Say it (#70)"), (None, None));
}

/// Break: leave a role without a prompt out uncounted.
#[test]
fn a_role_without_a_prompt_is_counted() {
    let company = Company::open();
    company
        .0
        .home
        .path()
        .run(&["rm", "-q", ".claude/agents/reviewer.md"]);
    company.prompt("# Developer\n", "One left");
    let Setups { roles, unread } = company.setups();
    assert_eq!((roles.len(), unread), (1, 1));
}
