//! The entry points that a program shows without a file that tells them: each kind in a small program of its own.

use crate::{
    Told as _,
    code::{
        Name,
        Post,
    },
    compiled::Outcome,
    opens::Entered as _,
};

/// The ways from the one function that the change of `old` changes in `code`, up to its entry points.
fn ways(code: &str, names: &[Name], test: &str, old: &str) -> Vec<String> {
    let changed =
        Post::plain(code, names, test).changed(&[(old, &format!("{old} // Changed."))]);
    let ways = changed.iter().flat_map(|one| &one.ways);
    ways.map(|way| way.told()).collect()
}

const SERVER: &str = r#"fn app() {
    Router::new()
        .route("/status", get(status))
        .route(
            "/say/{word}",
            post(Talk::say).layer(limit(")")),
        )
        .route("/raw", get(|| async { raw() }))
        .route(PATH, any(rest))
        .layer(from_fn_with_state(state.clone(), admit));
}

async fn status() {
    1;
}

impl Talk {
    async fn say() {
        2;
    }
}

fn raw() {
    3;
}

async fn rest() {
    4;
}

async fn admit() {
    5;
}

fn limit() {
    6;
}
"#;

const SERVER_NAMES: &[Name] = &[
    ("fn app()", "app().", Some("fn app()")),
    (
        ".route(\"/status\"",
        "axum routing/method_routing/get().",
        None,
    ),
    ("get(status)", "status().", None),
    (
        "post(Talk::say)",
        "axum routing/method_routing/post().",
        None,
    ),
    ("post(Talk::say)", "impl#[Talk]say().", None),
    ("post(Talk::say)", "limit().", None),
    (
        ".route(\"/raw\"",
        "axum routing/method_routing/get().",
        None,
    ),
    ("async { raw() }", "raw().", None),
    ("any(rest)", "axum routing/method_routing/any().", None),
    ("any(rest)", "rest().", None),
    (
        ".layer(from_fn",
        "axum middleware/from_fn/from_fn_with_state().",
        None,
    ),
    (".layer(from_fn", "admit().", None),
    ("async fn status()", "status().", Some("async fn status()")),
    (
        "async fn say()",
        "impl#[Talk]say().",
        Some("async fn say()"),
    ),
    ("fn raw()", "raw().", Some("fn raw()")),
    ("async fn rest()", "rest().", Some("async fn rest()")),
    ("async fn admit()", "admit().", Some("async fn admit()")),
    ("fn limit()", "limit().", Some("fn limit()")),
];

/// Breaks, each in turn: name a route by its function; take the function that a handler's layer calls for the handler;
/// close a call at a bracket inside a string; or pass over a closure.
#[test]
fn what_a_server_is_given_is_a_route() {
    let test = "#[test]\nfn it_answers() {\n    ask(\"/say/hello\");\n}\n";
    let ways = |old| ways(SERVER, SERVER_NAMES, test, old);
    assert_eq!(
        ways("    1;"),
        [
            "Route GET /status, untested: ",
            "Route GET /raw, untested: app"
        ]
    );
    assert_eq!(ways("        2;")[0], "Route POST /say/{word}: ");
    assert_eq!(ways("    3;")[0], "Route GET /raw, untested: app");
    assert_eq!(ways("    4;")[0], "Route PATH, untested: ");
    assert_eq!(ways("    5;")[0], "Route admit, untested: ");
    assert!(
        !ways("    6;").iter().any(|way| way.contains("limit")),
        "{:?}",
        ways("    6;")
    );
}

/// Break: take the column on trust, and an index out of the compiler's lists, which has lines alone, shows no route.
#[test]
fn a_route_is_found_by_the_line_of_its_call() {
    for (old, way) in [
        ("    1;", "Route GET /status, untested: "),
        ("        2;", "Route POST /say/{word}, untested: "),
        ("    3;", "Route GET /raw, untested: app"),
        ("    4;", "Route PATH, untested: "),
        ("    5;", "Route admit, untested: "),
    ] {
        let changed = Post::by_lines(SERVER, SERVER_NAMES)
            .changed(&[(old, &format!("{old} // Changed."))]);
        let ways: Vec<String> = changed
            .iter()
            .flat_map(|one| &one.ways)
            .map(|way| way.told())
            .collect();
        assert_eq!(ways[0], way, "{old}");
    }
}

const TASKS: &str = r#"fn main() {
    tokio::spawn(watch(first()));
    thread::spawn(|| {
        counted();
    });
    Command::new("ls").spawn();
}

async fn watch() {
    1;
}

fn first() {
    2;
}

fn counted() {
    3;
}
"#;

const TASK_NAMES: &[Name] = &[
    ("fn main()", "main().", Some("fn main()")),
    ("tokio::spawn", "tokio task/spawn/spawn().", None),
    ("tokio::spawn", "watch().", None),
    ("tokio::spawn", "first().", None),
    ("thread::spawn", "std thread/functions/spawn().", None),
    ("    counted();", "counted().", None),
    ("Command::new", "std process/impl#[Command]spawn().", None),
    ("async fn watch()", "watch().", Some("async fn watch()")),
    ("fn first()", "first().", Some("fn first()")),
    ("fn counted()", "counted().", Some("fn counted()")),
];

/// Breaks, each in turn: end the way up at the task, and the program that starts it is told no more; or take what the
/// task is given for a task.
#[test]
fn what_goes_on_beside_the_rest_is_a_task() {
    let ways = |old| ways(TASKS, TASK_NAMES, "", old);
    assert_eq!(
        ways("    1;"),
        ["Task watch, untested: ", "Command post: main"]
    );
    assert_eq!(ways("    2;"), ["Command post: main"]);
    assert_eq!(
        ways("    3;"),
        ["Command post: main"],
        "the program itself holds the closure"
    );
}

/// Breaks: have a row that says who takes a function switch off the usual row for commands; or leave that on beside another
/// kind of row, which has always taken its place.
#[test]
fn a_row_of_takers_leaves_the_usual_commands() -> Outcome {
    let post = Post::new();
    let of = |rules: &str| -> Outcome<_> { post.with_rules(rules)?.entered() };
    let usual = of("")?;
    let takes = "[[entry]]\nkind = \"task\"\ntakes = [\"tokio::spawn\"]\n";
    let duty = "[[entry]]\nkind = \"duty\"\ntrait = \"Nobody\"\n";
    assert_eq!(of(takes)?, usual);
    assert_ne!(of(duty)?, usual);
    assert_eq!(of(&format!("{takes}{duty}"))?, of(duty)?);
    Ok(())
}

/// Break: take a row that would never match, as if it did.
#[test]
fn a_taker_that_nothing_is_told_of_is_refused() {
    let post = Post::new();
    let refused = |row: &str| {
        let rules = format!("[[entry]]\nkind = \"task\"\n{row}\n");
        let read = post.with_rules(&rules).map(drop);
        read.map_err(|error| error.to_string())
    };
    assert_eq!(refused("takes = [\"std::spawn_scoped\"]"), Ok(()));
    for (row, why) in [
        ("takes = [\"spawn\"]", "is no `<package>::<function>`"),
        (
            "takes = [\"tokio::task::spawn\"]",
            "is no `<package>::<function>`",
        ),
        (
            "takes = [\"std::map\"]",
            "nothing is told but `std::spawn` and `std::spawn_scoped`",
        ),
        (
            "takes = [\"core::map\"]",
            "nothing is told but `std::spawn` and `std::spawn_scoped`",
        ),
        (
            "takes = [\"tokio::spawn\"]\ncalls = \"tokio::spawn\"",
            "has one of `command`, `trait`, `calls` and `takes`",
        ),
    ] {
        let error = refused(row).expect_err(row);
        assert!(error.contains(why), "{row}: {error}");
    }
}

const OPEN: &str = r#"#[rpc(server, namespace = "eth")]
pub trait Eth {
    async fn balance(&self);
}

impl EthServer for Node {
    async fn balance(&self) {
        1;
    }
}

#[tonic::async_trait]
impl greeter_server::Greeter for Node {
    async fn hello(&self) {
        2;
    }
}

#[get("/hello/{name}")]
async fn greets() {
    3;
}

#[utoipa::path(
    get,
    path = "/words/{word}",
    responses((status = 200, description = "a word")),
)]
async fn defines() {
    10;
}

#[unsafe(no_mangle)]
pub extern "C" fn door() {
    4;
}

#[wasm_bindgen]
impl Held {
    pub fn opens(&self) {
        5;
    }

    fn inner(&self) {
        6;
    }
}

impl Handler<Ping> for Node {
    fn handle(&self) {
        7;
    }
}

pub fn offered() {
    8;
}

pub(crate) fn kept() {
    9;
}
"#;

const OPEN_NAMES: &[Name] = &[
    ("pub trait Eth", "Eth#", Some("pub trait Eth")),
    (
        "    async fn balance(&self) {",
        "impl#[Node]balance().",
        Some("    async fn balance(&self) {"),
    ),
    (
        "async fn hello",
        "impl#[Node]hello().",
        Some("async fn hello"),
    ),
    ("async fn greets()", "greets().", Some("#[get(\"/hello")),
    ("fn defines()", "defines().", Some("#[utoipa::path(")),
    ("fn door()", "door().", Some("#[unsafe(no_mangle)]")),
    ("fn opens", "impl#[Held]opens().", Some("pub fn opens")),
    ("fn inner", "impl#[Held]inner().", Some("fn inner")),
    (
        "fn handle",
        "impl#[Node][`Handler<Ping>`]handle().",
        Some("fn handle"),
    ),
    ("fn offered()", "offered().", Some("pub fn offered()")),
    ("fn kept()", "kept().", Some("pub(crate) fn kept()")),
];

/// Break, for each: leave its rule out.
#[test]
fn what_other_programs_call_is_an_entry_point() {
    let cases = [
        ("        1;", &["Route EthServer::balance, untested: "][..]),
        ("        2;", &["Route Greeter::hello, untested: "]),
        ("    3;", &["Route GET /hello/{name}, untested: "]),
        ("    10;", &["Route GET /words/{word}, untested: "]),
        ("    4;", &["Export door, untested: "]),
        ("        5;", &["Export Held::opens, untested: "]),
        ("        6;", &[]),
        ("        7;", &["Handler Node::handle, untested: "]),
        ("    8;", &["Public offered, untested: "]),
        ("    9;", &[]),
    ];
    for (old, told) in cases {
        assert_eq!(ways(OPEN, OPEN_NAMES, "", old), told, "{old}");
    }
}

/// Breaks: offer each public function, and those that a program of the repository uses are called entry points too; or
/// those of a package that other packages use in their tests alone.
#[test]
fn a_public_function_that_the_repository_uses_is_none() {
    let code = "fn main() {\n    kit::cut();\n}\n\npub fn cut() {\n    1;\n}\n\npub fn sewn() {\n    2;\n}\n\npub fn \
                dyed() {\n    3;\n}\n\n#[test]\nfn holds() {\n    dye::dyed();\n}\n";
    let names: &[Name] = &[
        ("fn main()", "main().", Some("fn main()")),
        ("kit::cut()", "kit cut().", None),
        ("pub fn cut()", "kit cut().", Some("pub fn cut()")),
        ("pub fn sewn()", "yarn sewn().", Some("pub fn sewn()")),
        ("pub fn dyed()", "dye dyed().", Some("pub fn dyed()")),
        ("fn holds()", "holds().", Some("#[test]")),
        ("dye::dyed()", "dye dyed().", None),
    ];
    assert_eq!(ways(code, names, "", "    1;"), ["Command post: main"]);
    assert_eq!(ways(code, names, "", "    2;"), ["Public sewn, untested: "]);
    assert_eq!(ways(code, names, "", "    3;"), Vec::<String>::new());
}

const LISTS: &str = r#"#[derive(Parser)]
enum Cli {
    Verify(verify::Opts),
    Yank(yank::Opts),
}

fn main() {
    0;
}

mod verify {
    #[derive(Parser)]
    pub struct Opts {}

    impl Opts {
        fn run() {
            1;
        }
    }
}

mod yank {
    #[derive(Parser)]
    pub struct Opts {}

    impl Opts {
        fn run() {
            2;
        }
    }
}
"#;

const LIST_NAMES: &[Name] = &[
    ("enum Cli", "Cli#", Some("#[derive(Parser)]\nenum")),
    ("derive(Parser)]\nenum", "clap_derive Parser:", None),
    ("    Verify(", "Cli#Verify#", Some("    Verify(")),
    ("    Verify(", "verify/Opts#", None),
    ("    Yank(", "Cli#Yank#", Some("    Yank(")),
    ("    Yank(", "yank/Opts#", None),
    ("fn main()", "main().", Some("fn main()")),
    (
        "pub struct Opts {}\n\n    impl Opts {\n        fn run() {\n            1;",
        "verify/Opts#",
        Some(
            "    #[derive(Parser)]\n    pub struct Opts {}\n\n    impl Opts {\n        fn run() {\n            1;",
        ),
    ),
    (
        "derive(Parser)]\n    pub struct Opts {}\n\n    impl Opts {\n        fn run() {\n            1;",
        "clap_derive Parser:",
        None,
    ),
    (
        "fn run() {\n            1;",
        "verify/impl#[Opts]run().",
        Some("        fn run() {\n            1;"),
    ),
    (
        "pub struct Opts {}\n\n    impl Opts {\n        fn run() {\n            2;",
        "yank/Opts#",
        Some(
            "    #[derive(Parser)]\n    pub struct Opts {}\n\n    impl Opts {\n        fn run() {\n            2;",
        ),
    ),
    (
        "derive(Parser)]\n    pub struct Opts {}\n\n    impl Opts {\n        fn run() {\n            2;",
        "clap_derive Parser:",
        None,
    ),
    (
        "fn run() {\n            2;",
        "yank/impl#[Opts]run().",
        Some("        fn run() {\n            2;"),
    ),
];

/// Breaks: know a command by the bare name of its type, and one stands for all of that name; pass over a list that
/// derives `Parser`; or begin with a type that such a list holds, and its word is lost.
#[test]
fn commands_whose_types_share_a_name_keep_their_words() {
    assert_eq!(
        ways(LISTS, LIST_NAMES, "", "            1;"),
        ["Command verify, untested: "]
    );
    assert_eq!(
        ways(LISTS, LIST_NAMES, "", "            2;"),
        ["Command yank, untested: "]
    );
}

/// Break: name each program by its package.
#[test]
fn a_program_is_named_by_its_file() {
    let names: &[Name] = &[("fn main()", "main().", Some("fn main()"))];
    for (file, program) in [
        ("src/main.rs", "post"),
        ("src/bin/sweep.rs", "sweep"),
        ("crates/post/src/bin/wash/main.rs", "wash"),
        ("crates/src/binary/main.rs", "post"),
    ] {
        let post = Post::placed(file, "fn main() {\n    1;\n}\n", names, "");
        let changed = post.changed(&[("    1;", "    2;")]);
        let ways: Vec<String> = changed
            .iter()
            .flat_map(|one| &one.ways)
            .map(|way| way.told())
            .collect();
        assert_eq!(ways, [format!("Command {program}: ")], "{file}");
    }
}

/// Breaks: tell a new type's function that a library calls as if nothing led to it; tell one that every type has as a
/// door; or one whose trait the program has itself.
#[test]
fn what_a_change_adds_for_a_librarys_trait_is_an_entry_point() {
    let code = "fn main() {\n    1;\n}\n\npub trait Own {}\n";
    let names: &[Name] = &[
        ("fn main()", "main().", Some("fn main()")),
        ("pub trait Own", "Own#", Some("pub trait Own")),
    ];
    let added = |of: &str| {
        let new = format!(
            "    1;\n}}\n\nimpl {of} for Capped {{\n    fn fill() {{\n        4;\n    }}"
        );
        let changed = Post::plain(code, names, "").changed_with(
            &[("    1;", &new)],
            &[(
                "    fn fill()",
                &format!("impl#[Capped][{}]fill().", of.trim_end_matches("<N>")),
                Some("    fn fill()"),
            )],
        );
        let fill = changed
            .iter()
            .find(|one| one.name.ends_with("fill"))
            .expect("the new function");
        fill.ways.iter().map(|way| way.told()).collect::<Vec<_>>()
    };
    assert_eq!(added("TxFiller<N>"), ["Handler Capped::fill, untested: "]);
    assert_eq!(added("Display"), Vec::<String>::new());
    assert_eq!(added("Own"), Vec::<String>::new());
}

/// Breaks: tell a public function that a change adds to a library as if nothing led to it; or tell one that the crate keeps
/// to itself, or one of a crate that a program here uses.
#[test]
fn what_a_change_adds_to_a_library_for_others_is_an_entry_point() {
    let library = "pub fn cut() {\n    1;\n}\n";
    let library_names: &[Name] = &[("pub fn cut()", "cut().", Some("pub fn cut()"))];
    let program = "fn main() {\n    1;\n}\n";
    let program_names: &[Name] = &[("fn main()", "main().", Some("fn main()"))];
    let added = |code: &str, names: &[Name], new: &str| {
        let new = format!("    1;\n}}\n\n{new} {{\n    2;");
        let changed = Post::plain(code, names, "").changed_with(
            &[("    1;", &new)],
            &[("fn sewn()", "sewn().", Some("fn sewn()"))],
        );
        let sewn = changed
            .iter()
            .find(|one| one.name == "sewn")
            .expect("the new function");
        sewn.ways.iter().map(|way| way.told()).collect::<Vec<_>>()
    };
    let none = Vec::<String>::new();
    assert_eq!(
        added(library, library_names, "pub fn sewn()"),
        ["Public sewn, untested: "]
    );
    assert_eq!(added(library, library_names, "pub(crate) fn sewn()"), none);
    assert_eq!(added(library, library_names, "fn sewn()"), none);
    assert_eq!(added(program, program_names, "pub fn sewn()"), none);
}

/// cargo names the package of both files alike, so an indexer gives both `main`s one name. Breaks: take the build script's
/// for the program's, and the program has no entry point and each public function of it one; or tell what the build
/// script calls as if the program did.
#[test]
fn a_program_with_a_build_script_starts_at_its_own_main() {
    let script = "fn main() {\n    paint();\n}\n\nfn paint() {\n    1;\n}\n";
    let script_names: &[Name] = &[
        ("fn main()", "main().", Some("fn main()")),
        ("    paint();", "build_script/paint().", None),
        ("fn paint()", "build_script/paint().", Some("fn paint()")),
    ];
    let program = "fn main() {\n    sort();\n}\n\npub fn sort() {\n    2;\n}\n";
    let names: &[Name] = &[
        ("fn main()", "main().", Some("fn main()")),
        ("    sort();", "sort().", None),
        ("pub fn sort()", "sort().", Some("pub fn sort()")),
    ];
    let files = [
        ("build.rs", script, script_names),
        ("src/main.rs", program, names),
    ];
    for (file, text, old, told) in [
        (
            "src/main.rs",
            program,
            "    2;",
            &["Command post: main"][..],
        ),
        ("build.rs", script, "    1;", &[]),
    ] {
        let post = Post::page(&files, "", &[]);
        post.write(file, &text.replace(old, "    3;"));
        let head = post.commit();
        let changed = post.reaches(&post.base, head).changed;
        let ways = changed.iter().flat_map(|one| &one.ways);
        assert_eq!(
            ways.map(|way| way.told()).collect::<Vec<_>>(),
            told,
            "{file}"
        );
    }
}

/// Breaks: tell no option that the code builds; name one of a function's options alone; name an option
/// that a constant names by nothing; or take the program's own `Arg` for clap's.
#[test]
fn what_builds_an_option_is_an_entry_point() {
    const NEW: &str = "clap_builder builder/arg/impl#[Arg]new().";
    let code = r#"fn main() {
    cli();
    own();
    named();
}

fn cli() {
    Command::new("post")
        .arg(Arg::new("speed").long("speed"))
        .arg(Arg::new("route"))
        .arg(Arg::new("colour"))
        .arg(Arg::new("weight"));
}

fn own() {
    Arg::new("mine");
}

fn named() {
    Arg::new(NAME);
}
"#;
    let names: &[Name] = &[
        ("fn main()", "main().", Some("fn main()")),
        ("    cli();", "cli().", None),
        ("    own();", "own().", None),
        ("fn cli()", "cli().", Some("fn cli()")),
        ("new(\"speed\")", NEW, None),
        ("new(\"route\")", NEW, None),
        ("new(\"colour\")", NEW, None),
        ("new(\"weight\")", NEW, None),
        ("fn own()", "own().", Some("fn own()")),
        ("new(\"mine\")", "impl#[Arg]new().", None),
        ("    named();", "named().", None),
        ("fn named()", "named().", Some("fn named()")),
        ("new(NAME)", NEW, None),
    ];
    let option = "        .arg(Arg::new(\"route\"))";
    let main = || "Command post: main".to_owned();
    let told = "Command post with speed, route, colour and 1 more";
    assert_eq!(
        ways(code, names, "", option),
        [format!("{told}, untested: "), main()]
    );
    let test = "fn runs() {\n    post([\"--weight\"]);\n}\n";
    assert_eq!(
        ways(code, names, test, option),
        [format!("{told}: "), main()]
    );
    assert_eq!(ways(code, names, "", "    Arg::new(\"mine\");"), [main()]);
    assert_eq!(
        ways(code, names, "", "    Arg::new(NAME);"),
        ["Command post with options, untested: ".to_owned(), main()]
    );
}
