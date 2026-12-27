//! `page.wishes`: each wish with its state, read from the rows it names.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Build,
    Created,
    daemon::Serves as _,
};
use co_page::{
    link::PrLink,
    plans::Progress,
    wishes::{
        Kind,
        Wish,
        WishList,
        Wishes,
    },
};
use co_shown::Line;

use crate::{
    day::{
        LIST,
        Page,
        created,
    },
    tasks::plan,
};

/// The list's two tables, the first of actions, with the lines `actions` and `wishes`.
fn list(actions: &[&str], wishes: &[&str]) -> String {
    let lines = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| format!("| {line} |\n"))
            .collect::<String>()
    };
    let actions = lines(actions);
    let wishes = lines(wishes);
    format!(
        "# Wishes\n\n## On the page\n\n| # | action | what happens | row | owner | state |\n|---|---|---|---|---|---|\n\
         {actions}\n## The shop\n\n| # | wish | said | row | state |\n|---|---|---|---|---|\n{wishes}"
    )
}

impl Page {
    /// The route over this company, whose `page.toml` names T-0001's `wishes.md`.
    fn wishes(&self, actions: &[&str], wishes: &[&str]) -> Wishes {
        self.write("T-0001", "wishes.md", &list(actions, wishes));
        let build = self.home.path().join("build");
        let named = fs::read_to_string(build.join("page.toml")).expect("the settings");
        if !named.contains("wishes") {
            let named = format!("{named}\nwishes = \"T-0001/wishes.md\"\n");
            fs::write(build.join("page.toml"), named).expect("the settings");
        }
        self.listed().serve(()).expect("an answer")
    }

    fn listed(&self) -> WishList {
        WishList {
            build: Build::at(self.home.path().join("build")),
            store: Arc::clone(self.store().reading()),
            questions: self.questions.clone(),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
        }
    }
}

/// A company with a plan whose rows stand at every state, held by the standing member dev-1 or by nobody.
fn company() -> Page {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    let rows = [
        "Cart | dev-1 (took; was free (developer)) | open",
        "Till | dev-1 | done",
        "Shelf | free (developer) | open",
        "Door | dev-1 | open after Cart",
        "Roof | dev-1 | dropped",
        "Sign | dev-1 | done",
        "Lamp | dev-1 | done (but for its switch)",
    ];
    page.write("T-0001", "plan.md", &plan(&rows));
    page
}

/// What a wish names.
trait ItsRows {
    /// Its rows with their states, then those no plan has.
    fn rows_and_lost(&self) -> (Vec<(&str, Progress)>, Vec<&str>);
}

impl ItsRows for Wish {
    fn rows_and_lost(&self) -> (Vec<(&str, Progress)>, Vec<&str>) {
        let rows = self.rows.iter().map(|row| (row.row.as_str(), row.state));
        (
            rows.collect(),
            self.lost.iter().map(|row| row.row.as_str()).collect(),
        )
    }
}

/// Break: read the columns by their place, or take every wish for one kind.
#[test]
fn a_wish_says_what_it_is_and_which_rows_make_it() {
    let page = company();
    let Wishes { wishes, unread } = page.wishes(
        &["1 | Pay | the till opens | T-0001 Till | dev-1 | in work"],
        &["7 | A shelf of books | 23 Dec | T-0001 Shelf; https://github.com/acme/shop/pull/9 | planned"],
    );
    let [action, wish] = &wishes[..] else {
        panic!("two wishes")
    };
    assert_eq!(
        (unread, action.kind, wish.kind),
        (0, Kind::Action, Kind::Wish)
    );
    let text = |line: &Option<Line>| {
        line.as_ref()
            .map(|line| line.as_str().to_owned())
            .unwrap_or_default()
    };
    assert_eq!(
        (
            action.wish.as_str(),
            text(&action.what),
            text(&action.section)
        ),
        ("Pay", "the till opens".into(), "On the page".into())
    );
    assert_eq!(
        (
            wish.number,
            wish.wish.as_str(),
            text(&wish.said),
            text(&wish.section)
        ),
        (
            Some(7),
            "A shelf of books",
            "23 Dec".into(),
            "The shop".into()
        )
    );
    assert_eq!(
        wish.rows_and_lost(),
        (vec![("Shelf", Progress::Waiting)], vec![])
    );
    let link = PrLink {
        owner: "acme".into(),
        repo: "shop".into(),
        number: 9,
    };
    assert_eq!(wish.prs, [link]);
}

/// Break: leave out a wish without a state, call one live once its rows are done, take `in work` back, or read a state no row knows from the rows.
#[test]
fn the_rows_tell_planned_from_in_work_alone() {
    let page = company();
    let told = |row: &str, written: &str| {
        let line = format!("1 | Something | today | {row} | {written}");
        let wish = page.wishes(&[], &[&line]).wishes.remove(0);
        let written = wish.written.map(|line| line.as_str().to_owned());
        (wish.state.as_str().to_owned(), written)
    };
    let agrees = |state: &str| (state.to_owned(), None);
    let differs =
        |state: &str, written: &str| (state.to_owned(), Some(written.to_owned()));
    assert_eq!(told("T-0001 Shelf", "planned"), agrees("planned"));
    assert_eq!(
        told("T-0001 Cart, Shelf", "planned"),
        differs("in work", "planned")
    );
    assert_eq!(
        told("T-0001 Till, Shelf", "planned"),
        differs("in work", "planned")
    );
    assert_eq!(
        told("T-0001 Lamp", "in work"),
        differs("in work", "in work")
    );
    assert_eq!(told("T-0001 Door, Roof", "planned"), agrees("planned"));
    assert_eq!(told("T-0001 Door", "in work"), agrees("in work"));
    assert_eq!(
        told("T-0001 Till, Roof", "in work"),
        differs("in work", "in work")
    );
    assert_eq!(told("T-0001 Shelf", "live"), agrees("live"));
    assert_eq!(told("T-0001 Cart", "with him"), agrees("with him"));
    assert_eq!(told("by hand", "in work"), agrees("in work"));
    assert_eq!(told("by hand", ""), agrees("planned"));
    assert_eq!(told("T-0001 Cart", ""), agrees("in work"));
}

/// Break: take the two ends of a range alone, or any word after a task for a row.
#[test]
fn rows_are_found_in_the_list_s_own_words() {
    let page = company();
    let named = |row: &str| {
        let line = format!("1 | Something | today | {row} | planned");
        let wish = page.wishes(&[], &[&line]).wishes.remove(0);
        let (rows, lost) = wish.rows_and_lost();
        let rows: Vec<String> = rows.into_iter().map(|(row, _)| row.to_owned()).collect();
        let lost: Vec<String> = lost.into_iter().map(str::to_owned).collect();
        (rows.join(" "), lost.join(" "))
    };
    let told = |rows: &str, lost: &str| (rows.to_owned(), lost.to_owned());
    assert_eq!(named("T-0001 Till to Door"), told("Till Shelf Door", ""));
    assert_eq!(
        named("T-0001 Cart, its button Till, Cart"),
        told("Cart Till", "")
    );
    assert_eq!(named("T-0001 Cart: some words. Not Rows"), told("Cart", ""));
    assert_eq!(
        named("T-0001 Cart, Window; idea 10"),
        told("Cart", "Window")
    );
    assert_eq!(named("T-0001 Cart, P-0013"), told("Cart", ""));
    assert_eq!(named("T-0009 Cart"), told("", "Cart"));
    assert_eq!(named("Cart"), told("", ""));
}

/// Break: judge a wish by its shown cells alone, or show a listed row that a range takes in.
#[test]
fn a_wish_that_names_a_listed_thing_is_missing() {
    let page = company();
    page.log("T-0004", 0, "local_manager", created());
    page.write(
        "T-0004",
        "plan.md",
        &plan(&[
            "Ink | dev-1 | open",
            "Prices | dev-1 | open",
            "Quill | dev-1 | open",
        ]),
    );
    let Wishes { wishes, .. } = page.wishes(
        &[],
        &[
            "1 | Hidden | today | T-0008 | planned",
            "2 | Prices | today | T-0004 | planned",
            "3 | Seen | today | T-0004 Ink to Quill | planned",
        ],
    );
    let [seen] = &wishes[..] else {
        panic!("one wish: {wishes:?}")
    };
    let ids: Vec<&str> = seen
        .rows_and_lost()
        .0
        .into_iter()
        .map(|(row, _)| row)
        .collect();
    assert_eq!((seen.wish.as_str(), ids), ("Seen", vec!["Ink", "Quill"]));
}

/// Break: read a bare number by the repositories of the task that keeps the list alone, or as nobody's where a log does
/// not read.
#[test]
fn a_bare_number_is_a_pull_request_of_the_task_beside_it() {
    let page = company();
    let of = |repo: &str| Created {
        title: "Other".into(),
        repos: vec![repo.into()],
        differs: None,
    };
    page.log("T-0002", 0, "local_manager", of("acme/site").into());
    page.log("T-0003", 0, "local_manager", of("acme/menu").into());
    page.line("T-0005", "no event");
    page.write(
        "T-0001",
        "plan.md",
        &plan(&["Cart | dev-1 | open, see #71", "Till | dev-1 | open"]),
    );
    page.write("T-0003", "plan.md", &plan(&["Ink | dev-1 | open, see #71"]));
    page.write("T-0005", "plan.md", &plan(&["Pen | dev-1 | open, see #71"]));
    let lines = [
        "1 | By the row | today | T-0001 Cart | planned",
        "2 | By the list | today | T-0001 Till, #71 | planned",
        "3 | Of another | today | T-0003 Ink | planned",
        "4 | Of an unread one | today | T-0005 Pen | planned",
    ];
    page.write("T-0002", "wishes.md", &list(&[], &lines));
    let named = format!("{LIST}\nwishes = \"T-0002/wishes.md\"\n");
    fs::write(page.home.path().join("build/page.toml"), named).expect("the settings");

    let Wishes { wishes, .. } = page.listed().serve(()).expect("an answer");

    let shown = wishes
        .iter()
        .map(|wish| (wish.wish.as_str(), wish.rows_and_lost().0.len()));
    let shown: Vec<_> = shown.collect();
    assert_eq!(
        shown,
        [
            ("By the row", 0),
            ("Of another", 1),
            ("Of an unread one", 0)
        ]
    );
}

/// Break: answer an empty list where the file is gone.
#[test]
fn no_list_is_empty_and_a_missing_one_refuses() {
    let page = company();
    assert_eq!(page.listed().serve(()).expect("an answer").wishes, []);
    page.wishes(&[], &[]);
    fs::remove_file(page.home.path().join("tasks/T-0001/wishes.md"))
        .expect("the list goes");
    let refusal = page.listed().serve(()).expect_err("no list");
    assert!(
        refusal.to_string().contains("T-0001/wishes.md"),
        "{refusal}"
    );
}
