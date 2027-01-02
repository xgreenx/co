//! `co pr link`, `merge`, `tag` and `diff` as `co` takes them on its command line: what each prints and
//! writes.

mod handed;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs::{
        self,
        Permissions,
    },
    io::{
        BufRead as _,
        BufReader,
        Read as _,
    },
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
    },
    time::Duration,
};

use clap::Parser;
use co_cli::{
    Cli,
    cmd::{
        company::{
            MergeArgs,
            Reached,
            ReviewsIn,
        },
        hook::{
            lines::Lines,
            longrun::{
                BehindRoute,
                InBackground,
                KeepsChat,
            },
            post::Conversation,
        },
        run::start::QUEUED,
    },
};
use co_command::ghapp::handed::{
    Handed,
    Secret,
    TokenRoute,
};
use co_core::{
    Assigned,
    At,
    Body,
    Build,
    ChangeId,
    ChangeName,
    ChangeOpened,
    Created,
    Fix,
    Home,
    LintsPassed,
    MANAGER,
    NamesChange as _,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    Ruling,
    RunError,
    Scope,
    Severity,
    Tags,
    Trigger,
    UnreadFiles,
    Verdict,
    company::OWNER,
    daemon::{
        Request,
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    Program,
    account,
    github::{
        APP_LOGIN,
        Repo,
    },
    name,
    staff::{
        NOON,
        fired,
        hired,
        nobody_at_work,
        rest,
    },
    store::{
        git,
        repository,
    },
    tasks::{
        REPO,
        TaskFolder,
        URL,
        linked,
        pull,
        session,
        subject,
        takes,
        verdict_of,
    },
};
use co_github::{
    FetchLogin,
    Gh,
    GitHubReadRoute,
    Mirrors,
    Read,
    Source,
};
use co_ledger::decisions::{
    Decision,
    Ends,
    Level,
    Reach,
    Wanted,
    WordGiven,
};
use co_lints::{
    Find,
    Found,
    Gap,
    LintName,
    Linted,
    Origin,
};
use co_messages::{
    envelope::{
        AnsweredBy,
        Kind,
        MergeAsk,
        Outgoing,
        SendRoute,
        SentTo,
        ShowRoute,
        Sort,
        StandsRoute,
    },
    messages::{
        left_open::Owed,
        record::MergeLine,
    },
    msg::runs::OwedAtRoute,
    question::{
        self,
        ChangeRoute,
        Placed,
        RaisedRoute,
    },
    queue::{
        Item,
        LastMergeLinesRoute,
        OpenRoute,
    },
};
use co_review::{
    at_rest::{
        Moves,
        MovesRoute,
    },
    merge::{
        FilesRoute,
        MergeRequest,
    },
    own_piece::{
        ActOn,
        GoesOn,
        Piece,
        Strange,
        StrangeRoute,
    },
    state::{
        Brief,
        BriefsRoute,
        Head,
        Remembered,
        StateRoute,
    },
};
use co_run::{
    Lane,
    OfPush,
    Place,
    Runs,
    Target,
    What,
};
use co_store::{
    action::Action,
    log::LogRow as _,
    raised::TaskQuestions,
    roster::{
        Began,
        Change,
        FOLDER,
        Holds,
        Roster,
    },
    spec::FeatureName,
    store::{
        StoreError,
        Writer,
    },
    task::{
        LinkedRequest,
        NoCarry,
        Of,
        Task,
        Tasks,
    },
};
use co_watch::{
    calls::{
        TakeRoute,
        Taken,
    },
    crowded::{
        CrowdAsk,
        CrowdRoute,
        FitsAsk,
        FitsRoute,
        NewDraft,
        NoDraftRoute,
        PlaceRoute,
        ThroughRoute,
    },
    lints::{
        LintAsk,
        LintRoute,
    },
    turns::{
        self,
        TurnRoute,
        Wait,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::{
    decided::Decides as _,
    msg::received,
    ran::{
        Ran,
        short_home,
    },
    settings::settings,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// A PR no task links yet.
pub(crate) const NEW: &str =
    concat!("https://github.com/", account!(), "/", name!(), "/pull/31");
/// Another PR a merge line names.
const FIRST: &str = concat!("https://github.com/", account!(), "/", name!(), "/pull/30");
/// A PR from the same branch, linked after PR 31.
const LATER: &str = concat!("https://github.com/", account!(), "/", name!(), "/pull/32");
/// A PR of the repository whose list of licences the build's `consents.toml` names.
const SHOP: &str = "https://github.com/ada/shop/pull/4";
/// The branch the checkout and PR 31 share.
pub(crate) const BRANCH: &str = "t-link";

/// What the stand-in daemon says of a review that a member took.
const TAKEN: &str = "yours: the review of a page";

/// What `gh pr view` prints of a PR.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Viewed<'a> {
    url: &'a str,
    head_ref_oid: &'a str,
    base_ref_name: &'a str,
    base_ref_oid: &'a str,
    author: Author<'a>,
    changed_files: u64,
    state: &'a str,
    head_ref_name: &'a str,
    is_cross_repository: bool,
    is_draft: bool,
    maintainer_can_modify: bool,
}

/// A PR's author in it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Author<'a> {
    pub(crate) login: &'a str,
    /// Whether it is an app.
    pub(crate) is_bot: bool,
}

/// co-fixtures' staffed task, a home short enough for the daemon's socket under it, a folder for stand-in tools, and
/// the messages its daemon took.
pub(crate) struct Case {
    pub(crate) folder: TaskFolder,
    pub(crate) home: TempDir,
    pub(crate) task: String,
    pub(crate) tools: TempDir,
    /// The `co` that its members start.
    pub(crate) program: PathBuf,
    /// Each message the daemon took, in order.
    sent: Arc<Mutex<Vec<Outgoing>>>,
    /// Each change of a point that was put to the owner through the daemon.
    put: Arc<Mutex<Vec<question::Change>>>,
    /// Whether the daemon hands out a token of the App, and reads GitHub for what takes the owner's login.
    hands: Arc<AtomicBool>,
    /// Whether the chat of who takes a review goes on with it in another conversation.
    moves: Arc<AtomicBool>,
    /// How the daemon tells that requests stand.
    briefs: Arc<Mutex<Vec<Brief>>>,
    /// The row that the member's chat does not work on.
    strange: Arc<Mutex<Option<String>>>,
}

/// The id of the message that the stand-in daemon took after `at` others.
fn number(at: usize) -> String {
    format!("M-{:04}", at + 1)
}

/// The same as an ask holds it.
fn quoted(at: usize) -> String {
    format!("\"{}\"", number(at))
}

/// A sent message as the daemon's records have it.
trait AsLine {
    /// The merge line that it is, by its author; none where it is none.
    fn line(&self, at: usize) -> Option<MergeLine>;
}

impl AsLine for Outgoing {
    fn line(&self, at: usize) -> Option<MergeLine> {
        let Kind::Ask(AnsweredBy::Merge(ask)) = &self.kind else {
            return None;
        };
        let MergeAsk {
            pr, sha, by_itself, ..
        } = ask;
        Some(MergeLine {
            by_itself: by_itself.clone(),
            ..line(&number(at), &pr.to_string(), sha)
        })
    }
}

/// The copies in `folder`, which fetch from the bare repositories in the folder `origin`.
pub(crate) fn copies_of(origin: &Path, folder: PathBuf) -> Mirrors {
    Mirrors {
        folder,
        source: Source {
            address: format!("file://{}/", origin.display()),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: BTreeMap::new(),
        },
        forks: Arc::default(),
    }
}

impl Case {
    fn new() -> Case {
        let case = Case::alone();
        case.daemon();
        case
    }

    /// The same with no daemon.
    pub(crate) fn alone() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        Case {
            folder,
            home,
            task,
            tools: TempDir::new().expect("a tools folder"),
            program: env!("CARGO_BIN_EXE_co").into(),
            sent: Arc::default(),
            put: Arc::default(),
            hands: Arc::default(),
            moves: Arc::default(),
            briefs: Arc::default(),
            strange: Arc::default(),
        }
    }

    /// `gh`'s login file is closed, and what `co` reads itself goes with a token of the App.
    fn login_closes(&self) {
        let gh = self.tools.path().join("gh");
        gh.login_closes(self.home.path()).expect("it closes");
        self.hands.store(true, Ordering::Relaxed);
    }

    /// A daemon at the store's socket that takes each message and names an empty queue to every other ask, for as long
    /// as the test runs.
    fn daemon(&self) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        let (sent, hands) = (Arc::clone(&self.sent), Arc::clone(&self.hands));
        let moves = Arc::clone(&self.moves);
        let gh = self.tools.path().join("gh");
        let put = Arc::clone(&self.put);
        let briefs = Arc::clone(&self.briefs);
        let strange = Arc::clone(&self.strange);
        stand_in.serve(move |asked: Request<Box<RawValue>>| {
            if asked.route == ChangeRoute::NAME {
                let change = serde_json::from_str(asked.ask.get()).expect("a change");
                put.lock().expect("the changes").push(change);
                return Answer::of(&Placed {
                    id: "Q-0007".parse().expect("an id"),
                    to: OWNER.to_owned(),
                    members: Vec::new(),
                    item: Some(1),
                });
            }
            if asked.route == BriefsRoute::NAME {
                return Answer::of(&*briefs.lock().expect("the briefs"));
            }
            if asked.route == StrangeRoute::NAME {
                let on: ActOn = serde_json::from_str(asked.ask.get()).expect("an act");
                let other = strange.lock().expect("the row");
                let mut rows = on.rows.into_iter();
                let to = rows.find(|row| Some(&row.row) == other.as_ref());
                return Answer::of(&to.map_or(GoesOn::Here, |row| {
                    GoesOn::Elsewhere(Strange {
                        to: Piece::Row(row),
                        does: on.does,
                        stays: None,
                    })
                }));
            }
            if asked.route == StandsRoute::NAME {
                return Answer::of(&None::<String>);
            }
            if asked.route == RaisedRoute::NAME {
                return Answer::of(&TaskQuestions::default());
            }
            if asked.route == MovesRoute::NAME {
                return Answer::of(&Moves::default());
            }
            if asked.route == LastMergeLinesRoute::NAME {
                let sent = sent.lock().expect("the messages");
                let lines = sent.iter().enumerate();
                let last = lines.filter_map(|(at, sent)| sent.line(at)).next_back();
                return Answer::of(&Vec::from_iter(last));
            }
            if asked.route == ShowRoute::NAME {
                let sent = sent.lock().expect("the messages");
                let mut numbered = sent.iter().enumerate();
                let shown = numbered.find(|(at, _)| asked.ask.get() == quoted(*at));
                let (at, shown) = shown.expect("a message that was sent");
                return Answer::of(&received(&number(at), Sort::Ask, &shown.text));
            }
            if asked.route == TakeRoute::NAME {
                return Answer::of(&Taken {
                    change: pull(NEW).into(),
                    said: TAKEN.to_owned(),
                    // Whoever has nothing of the change gets it whole all the same.
                    reads: Scope::Since,
                    action: Some(Action::review("developer", pull(NEW).into())),
                    moves: moves.load(Ordering::Relaxed),
                });
            }
            if asked.route == BehindRoute::NAME {
                return Answer::of(&KeepsChat {
                    commands: vec![InBackground {
                        command: "make all".to_owned(),
                        start: Timestamp::UNIX_EPOCH,
                        task: Some("b1".to_owned()),
                    }],
                    rests: false,
                });
            }
            if asked.route == OwedAtRoute::NAME {
                return Answer::of(&[Owed {
                    id: "M-0014".parse().expect("an id"),
                    from: "dry-developer".to_owned(),
                    text: "Which base?".to_owned(),
                }]);
            }
            if asked.route == TokenRoute::NAME && hands.load(Ordering::Relaxed) {
                return Answer::of(&Handed::Token(Secret("a-token".to_owned())));
            }
            if asked.route == GitHubReadRoute::NAME && hands.load(Ordering::Relaxed) {
                let read: Read = serde_json::from_str(asked.ask.get()).expect("a read");
                return Answer::of(&read.of(&Gh::new(&gh)));
            }
            match serde_json::from_str::<Option<Outgoing>>(asked.ask.get()) {
                Err(why) => Answer::refused(&why.to_string()),
                Ok(Some(outgoing)) if asked.route == SendRoute::NAME => {
                    sent.lock().expect("the messages").push(outgoing);
                    Answer::of(&sent_to_nobody())
                }
                Ok(_) => Answer::of(&Vec::<Item>::new()),
            }
        });
    }

    /// The texts the daemon took for `local_<key>`.
    fn inbox(&self, key: &str) -> Vec<String> {
        let address = format!("local_{key}");
        let sent = self.sent.lock().expect("the messages");
        let mine = sent.iter().filter(|outgoing| outgoing.address == address);
        mine.map(|outgoing| outgoing.text.clone()).collect()
    }

    /// A task the manager opened and staffed with a developer and a team lead, which no manager routed.
    fn unrouted(&self) -> String {
        let manager = session("local_manager");
        self.staffed(self.folder.create("Unrouted", &manager).id)
    }

    /// The owner stops all work but the rows `except` of the task.
    fn holds_but(&self, except: &[&str]) {
        let except: BTreeSet<String> = except
            .iter()
            .map(|row| format!("{}/{row}", self.task))
            .collect();
        let held = Change::Held {
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            entry: "0a1b2c3d-0000-4000-8000-000000000003".to_owned(),
            words: "stop all work but this".to_owned(),
            except: except.into(),
        };
        let line = held.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("the staff's log");
    }

    /// `task` with a developer and a team lead: its id.
    fn staffed(&self, task: String) -> String {
        let manager = session("local_manager");
        for key in ["developer", "team-lead"] {
            let assigned = Assigned {
                role: key.to_owned(),
                member: format!("local_{key}"),
                name: format!("dry-{key}"),
                repo: None,
                reviews: String::new(),
            };
            self.folder
                .append(&task, &manager, assigned.into(), None)
                .expect("an assignment");
        }
        task
    }

    /// `co <args>` run by the member `local_<key>` from the folder `cwd`, with the stand-in tools first on PATH.
    pub(crate) fn co(&self, key: &str, args: &[&str], cwd: &Path) -> Ran {
        Ran::of(&mut self.call(key, args, cwd))
    }

    /// That call before it starts.
    fn call(&self, key: &str, args: &[&str], cwd: &Path) -> Command {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.tools.path().to_path_buf()];
        paths.extend(std::env::split_paths(&path));
        let mut call = Command::new(&self.program);
        call.args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", std::env::join_paths(paths).expect("a PATH"))
            .env("HOME", self.home.path())
            .env("CO_STORE", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
            .env("CLAUDE_CODE_SESSION_ID", format!("claude-{key}"));
        call
    }

    /// The queue of its home.
    fn runs(&self) -> Runs {
        Runs::home(&Home::at(self.home.path())).expect("the queue")
    }

    /// A run that has a commit of `folder` checked for a push of ada to `branch`.
    fn pushes_to(&self, folder: PathBuf, branch: &str) -> Place {
        let target = Target {
            remote: "origin".to_owned(),
            refs: BTreeSet::from([format!("refs/heads/{branch}")]),
        };
        let what = What {
            repo: Some(pull(URL).repo),
            lane: Lane::Away,
            push: Some(OfPush::Sends(target)),
            ..What::of("ada", folder, ["git", "push"])
        };
        let added = self.runs().add(what, Timestamp::now().into());
        added.expect("a push")
    }

    /// How `call` ends that waits for `push`: once it said so, `meanwhile` runs, and then the push ends.
    fn waited(&self, mut call: Command, push: Place, meanwhile: impl FnOnce()) -> Ran {
        let id = push.id();
        let piped = call.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = piped.spawn().expect("co starts");
        let mut told = BufReader::new(child.stderr.take().expect("its words"));
        let mut line = String::new();
        told.read_line(&mut line).expect("a line");
        let says = format!("run {id} of ada still checks a push");
        assert!(line.contains(&says), "{line}");
        meanwhile();
        drop(push);
        // A run that ends writes into this folder; one whose process died does not.
        fs::write(self.runs().folder().join("ended"), "").expect("the news");
        let mut ran = Ran::from(child.wait_with_output().expect("co ends"));
        told.read_to_string(&mut ran.err).expect("the rest");
        ran
    }

    /// The staffed task as the store holds it now.
    fn task(&self) -> Task {
        self.folder.store().load(&self.task).expect("the task")
    }

    /// `url` linked to the staffed task by its author.
    fn linked(&self, url: &str) {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.folder
            .append(&self.task, &session("local_developer"), linked.into(), None)
            .expect("the link");
    }

    /// A stand-in `gh` that answers `pr view` with `head` on `base`, the compare and the default branch for PRs 31 and
    /// 32, and fails on anything else; it writes each call's arguments to `gh.calls` in the tools folder.
    fn gh(&self, head: &str, base: &str) {
        let author = Author {
            login: APP_LOGIN,
            is_bot: true,
        };
        self.gh_by(head, base, &author);
    }

    /// The same for a request that `author` opened.
    pub(crate) fn gh_by(&self, head: &str, base: &str, author: &Author<'_>) {
        let viewed = |url: &str| {
            let viewed = Viewed {
                url,
                head_ref_oid: head,
                base_ref_name: "main",
                base_ref_oid: base,
                author: Author {
                    login: author.login,
                    is_bot: author.is_bot,
                },
                changed_files: 1,
                state: "OPEN",
                head_ref_name: BRANCH,
                is_cross_repository: false,
                is_draft: false,
                maintainer_can_modify: false,
            };
            serde_json::to_string(&viewed).expect("a PR")
        };
        let merge_base = "b".repeat(40);
        let compared = format!(
            r#"{{"status":"ahead","files":[{{"filename":"docs/flow.md","status":"modified","patch":"@@ -1 +1 @@","changes":2}}],"merge_base_commit":{{"sha":"{merge_base}"}}}}"#
        );
        let changed = r#"[{"filename":"licences.toml","status":"modified","changes":1}]"#;
        let licences = |list: &str| {
            format!(
                r#"{{"data":{{"repository":{{"commit":{{"oid":"{head}"}},"file":{{"text":"accepted = [{list}]"}}}}}}}}"#
            )
        };
        let (added, agreed) = (licences("'MIT', 'Zlib'"), licences("'MIT'"));
        let repository = r#"{"default_branch":"main"}"#;
        // Where a request stands: its checks and its look in one answer, as each asks for its part.
        let stands = format!(
            r#"{{"data":{{"p0":{{"pullRequest":{{"title":"One","changedFiles":3,"additions":10,"deletions":2,"headRefName":"{BRANCH}","baseRefName":"main","isCrossRepository":false,"author":{{"login":"ada","__typename":"User"}},"authorAssociation":"MEMBER","isDraft":false,"head":{{"nodes":[{{"commit":{{"oid":"{head}","checkSuites":{{"nodes":[]}},"statusCheckRollup":null}}}}]}},"opinions":{{"nodes":[]}},"mergeStateStatus":"UNKNOWN","reviewDecision":null,"canBeRebased":true,"state":"OPEN","baseRepository":{{"defaultBranchRef":{{"name":"main"}},"rebaseMergeAllowed":true,"mergeCommitAllowed":true,"squashMergeAllowed":true}},"commits":{{"nodes":[]}},"comments":{{"nodes":[]}},"reviews":{{"nodes":[]}},"body":"","baseRefOid":"{base}","newest":{{"nodes":[{{"commit":{{"oid":"{head}","parents":{{"nodes":[]}}}}}}]}}}}}}}}}}"#
        );
        let script = [
            "#!/bin/sh".to_owned(),
            // `cat` adds a call in one write: two go out at once, and a shell writes a long one in several parts.
            format!(
                "echo \"$*\" > '{calls}'.$$; cat '{calls}'.$$ >> '{calls}'",
                calls = self.calls().display()
            ),
            "case \"$*\" in".to_owned(),
            format!("\"pr view {NEW} \"*) echo '{}' ;;", viewed(NEW)),
            format!("\"pr view {LATER} \"*) echo '{}' ;;", viewed(LATER)),
            format!("\"pr view {SHOP} \"*) echo '{}' ;;", viewed(SHOP)),
            format!("*\" repos/ada/shop/pulls/4/files\"*) echo '{changed}' ;;"),
            format!(
                "*\" file=refs/pull/4/head:licences.toml \"*) echo \"{}\" ;;",
                added.replace('"', "\\\"")
            ),
            format!(
                "*\" file=HEAD:licences.toml \"*) echo \"{}\" ;;",
                agreed.replace('"', "\\\"")
            ),
            format!("\"api repos/ada/shop/compare/\"*) echo '{compared}' ;;"),
            format!("\"api repos/ada/shop\") echo '{repository}' ;;"),
            format!("*\"fragment Checks \"*|*\"fragment Look \"*) echo '{stands}' ;;"),
            format!("*\" repos/{REPO}/pulls/\"*\"/files\"*) echo '[]' ;;"),
            format!("\"api repos/{REPO}/compare/\"*) echo '{compared}' ;;"),
            format!("\"api repos/{REPO}\") echo '{repository}' ;;"),
            "*) echo \"no stand-in for gh $*\" >&2; exit 1 ;;".to_owned(),
            "esac\n".to_owned(),
        ]
        .join("\n");
        let path = self.tools.path().join("gh");
        path.script(&script).expect("the stand-in gh");
    }
}

impl Case {
    /// The file the stand-in `gh` writes each call to.
    fn calls(&self) -> PathBuf {
        self.tools.path().join("gh.calls")
    }

    /// Each call the stand-in `gh` took, in order.
    fn gh_calls(&self) -> Vec<String> {
        fs::read_to_string(self.calls())
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// A git checkout on `branch`.
struct Checkout {
    folder: TempDir,
}

impl Checkout {
    fn on(branch: &str) -> Checkout {
        let folder = TempDir::new().expect("a checkout");
        folder.path().init(branch);
        Checkout { folder }
    }

    /// `text` committed as `file`: the new head.
    fn commit(&self, file: &str, text: &str) -> String {
        fs::write(self.folder.path().join(file), text).expect("the file");
        self.folder.path().commit_paths(&[file], file);
        self.folder.path().head()
    }

    fn path(&self) -> PathBuf {
        self.folder.path().to_path_buf()
    }
}

/// Break: drop the `Pr` arm's link (no write), or read the checkout from somewhere other than the working folder.
#[test]
fn a_link_from_the_prs_branch_reads_the_pr_and_the_checkout_and_links_it() {
    let case = Case::new();
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let ran = case.co(
        "developer",
        &["pr", "link", &case.task, NEW],
        &checkout.path(),
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert_eq!(
        case.task().prs.get(&pull(NEW)).map(String::as_str),
        Some("local_developer")
    );
    assert!(
        case.sent.lock().expect("the messages").is_empty(),
        "a first link replaces nobody"
    );
}

impl Case {
    /// It in a company whose build folder holds `text` as `file`, with that company's folder.
    fn set(mut self, file: &str, text: &str) -> Result<(Case, TempDir), Box<dyn Error>> {
        let company = TempDir::new()?;
        let copied = Command::new("cp")
            .arg("-R")
            .args([
                Build::compiled().path().join("."),
                company.path().join("build"),
            ])
            .status()?;
        assert!(copied.success());
        fs::write(company.path().join("build").join(file), text)?;
        fs::create_dir(company.path().join("bin"))?;
        let program = company.path().join("bin/co-test");
        program.copy_of(&self.program)?;
        fs::write(company.path().join("bin/co-test.toml"), settings("company"))?;
        company.path().init("main");
        company.path().commit_paths(&["build"], "settings");
        self.program = program;
        Ok((self, company))
    }

    /// It in a company whose lint of free functions keeps a request a draft.
    fn refusing(self) -> (Case, TempDir) {
        let rule = "[lint.free-function]\nmode = \"refuse\"\n";
        self.set("lints.toml", rule).expect("a company")
    }
}

/// Settings that ask an author about the points of the owner.
const QUESTIONS: &str = "author = \"Answer.\"\nasked_at_once = { small = 3, large = 5, lines = 100 }\n[points]\nbefore = \"As he asked?\"\n[points.question]\n\
                         name = \"as-asked\"\ntext = \"As the owner asked?\"\ncard = \"cards/developer.md:4\"\n";

/// A company whose program asks about the points of the owner, before the code and in a request, with its folder: the row
/// `Lock`, whose owner cell is `owner`, builds P-0001.1, "One key opens all".
fn of_a_point(owner: &str) -> Result<(Case, TempDir), Box<dyn Error>> {
    let (case, company) = Case::new().set("questions.toml", QUESTIONS)?;
    let plan = "| task | owner | feature | state |\n|---|---|---|---|\n\
                | Lock: one key | dry-developer | Keys | open |\n"
        .replace("dry-developer", owner);
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let keys = FeatureName {
        task: Some(case.task.parse()?),
        name: "Keys".to_owned(),
    };
    let decision = Decision {
        id: "P-0001".parse()?,
        at: "2026-12-01T10:00:00+00:00".parse()?,
        said: "2026-12-01".parse()?,
        words: "One key opens all.".to_owned(),
        settles: "One key.".to_owned(),
        task: Some(case.task.clone()),
        source: "chat:1".parse()?,
        supersedes: None,
        owes_word: false,
        reach: None,
        keeps: None,
        wanted: Some(Wanted::Features(vec![keys.clone()])),
        parts: BTreeMap::from([(keys, "One key opens all".to_owned())]),
        named: Vec::new(),
        word: None,
        message: None,
        question: None,
        by: None,
        asked: None,
    };
    let decisions = case.folder.root().join("decisions");
    fs::create_dir_all(&decisions)?;
    fs::write(
        decisions.join("events.jsonl"),
        decision.log_line().line()? + "\n",
    )?;
    Ok((case, company))
}

impl Case {
    /// Two developers are standing members, who take rows and review each other.
    fn hires_developers(&self) -> Result<(), Box<dyn Error>> {
        self.hires(&["developer", "peer"])
    }

    /// The developers `keys` are standing members, each under the session `local_<key>` and the name `dry-<key>`.
    fn hires(&self, keys: &[&str]) -> Result<(), Box<dyn Error>> {
        let hired = |key: &&str| -> Result<String, Box<dyn Error>> {
            let hired = Change::Hired {
                at: "2026-12-17T10:00:00+00:00".parse()?,
                session: format!("local_{key}"),
                name: format!("dry-{key}"),
                role: "developer".to_owned(),
                harness: "claude".to_owned(),
            };
            Ok(hired.line()?)
        };
        let hired = keys.iter().map(hired).collect::<Result<Vec<_>, _>>()?;
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(hired.clone()))?;
        Ok(())
    }
}

/// Breaks: link a request whose free row builds a point that nobody answered; keep no answer; or leave out the question that
/// a changed point puts to the owner; or take the row and leave out which conversation was given it, and its next take begins
/// an empty one.
#[test]
fn a_link_takes_a_free_row_once_its_points_are_answered() -> Result<(), Box<dyn Error>> {
    let (case, _company) = of_a_point("free (developer)")?;
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    let author = Author {
        login: "lin",
        is_bot: false,
    };
    case.gh_by(&head, &"b".repeat(40), &author);
    let link = |more: &[&str]| {
        let words =
            [&["pr", "link", &case.task, NEW, "--row", "Lock"][..], more].concat();
        case.co("developer", &words, &checkout.path())
    };

    let refused = link(&[]);
    assert_ne!(refused.code, Some(0), "{}", refused.out);
    for said in [
        "As he asked?",
        "One key opens all",
        "--point \"P-0001.1=<answer>\"",
    ] {
        assert!(refused.err.contains(said), "{said}: {}", refused.err);
    }
    let request: PullRequestRef = NEW.parse()?;
    assert!(!case.task().prs.contains_key(&request), "nothing is linked");

    let linked = link(&[
        "--point",
        "P-0001.1=changed: Two keys; why: one door is old",
    ]);
    assert_eq!(linked.code, Some(0), "{}{}", linked.out, linked.err);
    assert!(linked.out.contains("which is yours now"), "{}", linked.out);
    let rests = "Row Lock rests until he answers";
    assert!(linked.out.contains(rests), "{}", linked.out);
    let kept = case.task().points;
    let kept: Vec<String> = kept["Lock"]
        .values()
        .map(|said| said.answered.to_string())
        .collect();
    assert_eq!(kept, ["P-0001.1=changed: Two keys; why: one door is old"]);
    let roster = Roster::of(case.folder.store())?;
    let work = format!("developer/work/{}/Lock", case.task).parse()?;
    let holding = roster.holding(&work);
    let given: Vec<&str> = holding.iter().map(|one| one.conversation).collect();
    assert_eq!(given, ["claude-developer"]);
    Ok(())
}

/// Break: leave whoever takes a row by its link without the word on the order that they answered beside.
#[test]
fn a_link_that_takes_a_row_shows_the_word_on_its_order() -> Result<(), Box<dyn Error>> {
    let (case, company) = of_a_point("free (developer)")?;
    case.hires_developers()?;
    let routing = company.path().join("build/routing.toml");
    let asks = fs::read_to_string(&routing)?.replacen(
        "asks_word = false",
        "asks_word = true",
        1,
    );
    assert!(asks.contains("asks_word = true"));
    fs::write(routing, asks)?;
    company.path().commit_paths(&["build"], "the word");
    let word = WordGiven {
        order: "P-0001".parse()?,
        places: Vec::new(),
        otherwise: Vec::new(),
        again: Vec::new(),
        same: Vec::new(),
        met: Vec::new(),
        dropped: Vec::new(),
        rows: Vec::new(),
        by: "dry-lead".to_owned(),
        at: "2026-12-01T11:00:00+00:00".parse()?,
    };
    let log = case.folder.root().join("decisions/events.jsonl");
    let held = fs::read_to_string(&log)?;
    fs::write(&log, held + &word.line().line()? + "\n")?;
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    let author = Author {
        login: "lin",
        is_bot: false,
    };
    case.gh_by(&head, &"b".repeat(40), &author);
    let words = [
        "pr",
        "link",
        &case.task,
        NEW,
        "--row",
        "Lock",
        "--point",
        "P-0001.1=as asked",
    ];
    let linked = case.co("developer", &words, &checkout.path());
    assert_eq!(linked.code, Some(0), "{}{}", linked.out, linked.err);
    let told = "The word on P-0001, given beside yours: it says nothing of this row.";
    assert!(linked.out.contains(told), "{}", linked.out);
    Ok(())
}

/// Breaks: open a change whose free row builds a point that nobody answered; or drop the answer that comes with it.
#[test]
fn a_change_takes_a_free_row_once_its_points_are_answered() -> Result<(), Box<dyn Error>>
{
    let (case, _company) = of_a_point("free (developer)")?;
    case.hires_developers()?;
    let checkout = Checkout::on("main");
    checkout.commit("a.txt", "one\n");
    let at = checkout.path();
    at.run(&["switch", "-q", "-c", BRANCH]);
    let origin = format!("https://github.com/{REPO}");
    at.run(&["remote", "add", "origin", &origin]);
    at.holds_origins("main", "main");
    checkout.commit("b.txt", "two\n");
    let said = case.tools.path().join("text.md");
    fs::write(&said, "One key opens all.\n")?;
    let said = said.display().to_string();
    let open = |more: &[&str]| {
        let words = [
            "change",
            "open",
            &case.task,
            "--row",
            "Lock",
            "--body-file",
            &said,
        ];
        case.co("developer", &[&words[..], more].concat(), &at)
    };

    let refused = open(&[]);
    assert_ne!(refused.code, Some(0), "{}", refused.out);
    let missing = "--point \"P-0001.1=<answer>\"";
    assert!(refused.err.contains(missing), "{}", refused.err);
    assert!(case.task().changes.is_empty(), "nothing is opened");

    let opened = open(&["--point", "P-0001.1=as asked"]);
    assert_eq!(opened.code, Some(0), "{}{}", opened.out, opened.err);
    assert!(opened.out.contains("which is yours now"), "{}", opened.out);
    assert!(case.task().points.contains_key("Lock"));
    Ok(())
}

/// Breaks: record a changed point without asking the owner; tell its lead nothing, or without the question's number; or
/// tell the author that answered it.
#[test]
fn a_changed_point_is_put_to_the_owner_and_told_to_the_lead() -> Result<(), Box<dyn Error>>
{
    let (case, company) = of_a_point("dry-developer")?;
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    let author = Author {
        login: "lin",
        is_bot: false,
    };
    case.gh_by(&head, &"b".repeat(40), &author);
    let answers = company.path().join("answers.json");
    fs::write(
        &answers,
        r#"{"answers": [{"set": "points", "place": 1, "question": "as-asked",
            "changed": {"proposed": "Two keys", "why": "one door is old"}}]}"#,
    )?;
    let link = |more: &[&str]| {
        let words = [&["pr", "link", &case.task, NEW][..], more].concat();
        case.co("developer", &words, &checkout.path())
    };

    let first = link(&["--row", "Lock"]);
    assert!(
        first.out.contains("One key opens all"),
        "{}{}",
        first.out,
        first.err
    );
    let answered = link(&["--answers", &answers.display().to_string()]);
    assert_eq!(answered.code, Some(0), "{}", answered.err);
    let put = case.put.lock().expect("the changes").clone();
    let [change] = &put[..] else {
        panic!("one question to the owner: {put:?}");
    };
    assert_eq!(change.about.to_string(), format!("{}/Lock", case.task));
    assert_eq!(
        (change.proposed.as_str(), change.why.as_str()),
        ("Two keys", "one door is old")
    );
    let told = "Q-0007: P-0001.1";
    let heard = case.inbox("team-lead");
    assert_eq!(
        heard.iter().filter(|text| text.contains(told)).count(),
        1,
        "{heard:?}"
    );
    assert!(answered.out.contains(told), "{}", answered.out);
    assert!(
        !case
            .inbox("developer")
            .iter()
            .any(|text| text.contains(told))
    );
    Ok(())
}

/// Breaks: leave out the question that a take, or a later answer of the row, puts to the owner.
#[test]
fn a_take_and_a_later_answer_put_a_changed_point_to_the_owner()
-> Result<(), Box<dyn Error>> {
    let (case, _company) = of_a_point("free (developer)")?;
    case.hires_developers()?;
    let folder = TempDir::new()?;
    let put = || -> Vec<String> {
        let put = case.put.lock().expect("the changes");
        put.iter().map(|change| change.proposed.clone()).collect()
    };
    let two = "P-0001.1=changed: Two keys; why: one door is old";
    let took = case.co(
        "developer",
        &["take", &case.task, "Lock", "--point", two],
        folder.path(),
    );
    assert_eq!(took.code, Some(0), "{}{}", took.out, took.err);
    assert_eq!(put(), ["Two keys"]);
    let rests = "Row Lock rests until he answers";
    assert!(took.out.contains(rests), "{}", took.out);

    let three = "P-0001.1=changed: Three keys; why: two doors are old";
    let anew = case.co(
        "developer",
        &["point", &case.task, "Lock", three],
        folder.path(),
    );
    assert_eq!(anew.code, Some(0), "{}{}", anew.out, anew.err);
    assert_eq!(put(), ["Two keys", "Three keys"]);
    assert!(anew.out.contains(rests), "{}", anew.out);
    Ok(())
}

/// Breaks: drop the words of the first link, or of a later one; let a later one's row stand in place of the request's rows;
/// or take how to look without what that has to show.
#[test]
fn a_link_takes_how_to_see_each_row_live() {
    let case = Case::new();
    let plan = "| task | owner | state |\n|---|---|---|\n| Lock: one key | dry-developer | open |\n\
                | Door: it is red | dry-developer | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)
        .expect("the plan");
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let link = |words: &[&str]| {
        let mut call = vec!["pr", "link", &case.task, NEW];
        call.extend(words);
        case.co("developer", &call, &checkout.path())
    };
    let looks = || {
        let looks = case.task().looks.into_values();
        looks
            .map(|look| (look.row, look.how, look.shows))
            .collect::<Vec<_>>()
    };
    let said = |row: &str, how: &str, shows: &str| {
        (row.to_owned(), how.to_owned(), shows.to_owned())
    };

    assert_eq!(link(&["--look", "co costs"]).code, Some(2));
    let words = ["--row", "Lock", "--look", "co costs", "--shows", "a line"];
    let first = link(&words);
    assert_eq!(first.code, Some(0), "{}", first.err);
    assert_eq!(looks(), [said("Lock", "co costs", "a line")]);

    let both = link(&["--row", "Lock", "--row", "Door"]);
    assert_eq!(both.code, Some(0), "{}", both.err);
    let words = [
        "--row",
        "Door",
        "--look",
        "the door",
        "--shows",
        "it is red",
    ];
    let later = link(&words);
    assert_eq!(later.code, Some(0), "{}", later.err);
    let of_both = [
        said("Door", "the door", "it is red"),
        said("Lock", "co costs", "a line"),
    ];
    assert_eq!(looks(), of_both);
    let mut rows = case.task().rows_of(&pull(NEW), Of::Any).to_vec();
    rows.sort();
    assert_eq!(rows, ["Door", "Lock"]);
}

/// Breaks: ask the linker for a row of its own; tell nobody, or each time it is linked.
#[test]
fn a_link_of_a_repair_takes_the_rows_of_the_merged_request_and_tells_its_lead() {
    let case = Case::new();
    let peer = session("local_peer");
    let row = PrRow {
        url: pull(FIRST).into(),
        row: "Lights".to_owned(),
        beside: Vec::new(),
    };
    let settled = PrSettled {
        url: pull(FIRST).into(),
        state: PrState::Merged,
    };
    let link = PrLinked {
        url: pull(FIRST).into(),
        author: String::new(),
    };
    for body in [Body::from(link), row.into(), settled.into()] {
        case.folder
            .append(&case.task, &peer, body, None)
            .expect("the merged one");
    }
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));

    let words = ["pr", "link", &case.task, NEW, "--mends", FIRST];
    let ran = case.co("developer", &words, &checkout.path());

    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let mends = format!("{NEW} mends {FIRST}, and is for Lights as that was.\n");
    assert!(ran.out.contains(&mends), "{}", ran.out);
    assert_eq!(case.task().rows_of(&pull(NEW), Of::Any), ["Lights"]);
    let told = [format!("{NEW} mends {FIRST}, for Lights of {}.", case.task)];
    assert_eq!(case.inbox("team-lead"), told);
    let again = case.co("developer", &words, &checkout.path());
    assert_eq!(again.code, Some(0), "{}", again.err);
    assert_eq!(case.inbox("team-lead"), told, "once");
}

/// Breaks, each in turn: leave the decision out of a first link; go on with the whole link where the request is linked
/// already, which a lead does from a folder without its branch; drop the decision that comes with a look; link the
/// request before its decision is refused; refuse a first link one that is for its task alone; or take one for another.
#[test]
fn a_link_names_the_decision_that_a_request_is_to_merge_by() -> Result<(), Box<dyn Error>>
{
    let case = Case::new();
    let of = |task: &str| -> Result<Reach, Box<dyn Error>> {
        let level = Level::Task {
            task: task.parse()?,
            rows: Vec::new(),
        };
        Ok(Reach::of(level, Ends::Task)?)
    };
    let company = Reach::of(Level::Company, Ends::Replaced)?;
    let manager = session("local_manager");
    let another = case.folder.create("The shop", &manager).id;
    case.folder.root().decided_for(vec![
        ("P-0001", of(&case.task)?),
        ("P-0002", company),
        ("P-0003", of(&another)?),
    ])?;
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let elsewhere = Checkout::on("main");
    let link = |key: &str, id: &str, at: &Checkout| {
        let words = ["pr", "link", &case.task, NEW, "--decision", id];
        case.co(key, &words, &at.path())
    };
    let named = || {
        case.task()
            .request(&pull(NEW))
            .and_then(LinkedRequest::decision)
    };

    for (id, why) in [
        ("P-0009", "nobody recorded it"),
        ("P-0003", "it holds for something else"),
    ] {
        let refused = link("developer", id, &checkout);
        assert_eq!(refused.code, Some(1), "{}", refused.out);
        let why = format!("by {id}: {why}");
        assert!(refused.err.contains(&why), "{}", refused.err);
        assert!(!case.task().prs.contains_key(&pull(NEW)), "no link");
    }
    let first = link("developer", "P-0001", &checkout);
    assert_eq!(first.code, Some(0), "{}", first.err);
    assert_eq!(named(), Some("P-0001".parse()?));
    let lead = link("team-lead", "P-0002", &elsewhere);
    assert_eq!(lead.code, Some(0), "{}", lead.err);
    assert_eq!(lead.out, format!("{NEW} is to merge by P-0002.\n"));
    assert_eq!(named(), Some("P-0002".parse()?));

    let words = ["pr", "link", &case.task, NEW, "--decision", "P-0002"];
    let row = [&words[..], &["--row", "Nowhere"]].concat();
    let row = case.co("developer", &row, &checkout.path());
    assert_eq!(row.code, Some(1), "{}", row.out);
    assert!(row.err.contains("Nowhere"), "{}", row.err);
    assert_eq!(
        named(),
        Some("P-0002".parse()?),
        "nothing is written before"
    );
    Ok(())
}

/// Break: ask who may name the decision before the link, while another member stands as the author, and the real one is refused,
/// with a look or without.
#[test]
fn the_real_author_names_the_decision_in_the_link_that_corrects_another()
-> Result<(), Box<dyn Error>> {
    for look in [&[][..], &["--look", "the door", "--shows", "it opens"]] {
        let case = Case::new();
        case.hires_developers()?;
        let plan = "| task | owner | state |\n|---|---|---|\n\
                    | Lock: one key | dry-developer (took; was free (developer)) | open |\n";
        fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
        let member = session("local_developer");
        let wrong = session("local_architect");
        let on = |who, body| case.folder.append(&case.task, who, body, None);
        on(&member, takes("Lock"))?;
        on(&wrong, linked(NEW))?;
        let company = Reach::of(Level::Company, Ends::Replaced)?;
        case.folder.root().decided_for(vec![("P-0001", company)])?;
        let checkout = Checkout::on(BRANCH);
        let head = checkout.commit("a.txt", "one\n");
        case.gh(&head, &"b".repeat(40));
        let words = [
            "pr",
            "link",
            &case.task,
            NEW,
            "--row",
            "Lock",
            "--decision",
            "P-0001",
        ];
        let ran = case.co("developer", &[&words, look].concat(), &checkout.path());
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let task = case.task();
        let author = task.prs.get(&pull(NEW)).map(String::as_str);
        assert_eq!(author, Some("local_developer"));
        let named = task.request(&pull(NEW)).and_then(LinkedRequest::decision);
        assert_eq!(named, Some("P-0001".parse()?));
        assert_eq!(task.looks.contains_key("Lock"), !look.is_empty());
    }
    Ok(())
}

/// Breaks: write the decision before the look, and a look that is refused leaves it; or write the look before it is asked who
/// may name the decision, and a refused decision leaves the look.
#[test]
fn a_look_and_a_decision_are_recorded_together_or_not_at_all()
-> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let plan = "| task | owner | state |\n|---|---|---|\n\
                | Lock: one key | dry-developer (took; was free (developer)) | open |\n\
                | Bell: one tone | dry-developer (took; was free (developer)) | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let member = session("local_developer");
    let row = PrRow {
        url: pull(NEW).into(),
        row: "Lock".to_owned(),
        beside: vec!["Bell".to_owned()],
    };
    for body in [takes("Lock"), takes("Bell"), linked(NEW), row.into()] {
        case.folder.append(&case.task, &member, body, None)?;
    }
    let company = Reach::of(Level::Company, Ends::Replaced)?;
    case.folder.root().decided_for(vec![("P-0001", company)])?;
    let checkout = Checkout::on(BRANCH);
    let link = |key: &str, more: &[&str]| {
        let look = ["--look", "the door", "--shows", "it opens"];
        let words = ["pr", "link", &case.task, NEW, "--decision", "P-0001"];
        case.co(key, &[&words[..], &look, more].concat(), &checkout.path())
    };
    let kept = || {
        let task = case.task();
        let decision = task.request(&pull(NEW)).and_then(LinkedRequest::decision);
        (decision, task.looks.len())
    };

    for (key, more) in [("developer", &[][..]), ("peer", &["--row", "Lock"])] {
        let refused = link(key, more);
        assert_eq!(refused.code, Some(1), "{key}: {}", refused.out);
        assert_eq!(kept(), (None, 0), "{key}: {}", refused.err);
    }
    let both = link("developer", &["--row", "Lock"]);
    assert_eq!(both.code, Some(0), "{}", both.err);
    assert_eq!(kept(), (Some("P-0001".parse()?), 1));
    Ok(())
}

/// Break: look at how to see a row live once the link is written, and a refused one leaves the link and its decision.
#[test]
fn a_first_link_whose_look_is_refused_writes_nothing() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let plan = "| task | owner | state |\n|---|---|---|\n\
                | Lock: one key | dry-developer (took; was free (developer)) | open |\n\
                | Bell: one tone | dry-developer (took; was free (developer)) | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let member = session("local_developer");
    for body in [takes("Lock"), takes("Bell")] {
        case.folder.append(&case.task, &member, body, None)?;
    }
    let company = Reach::of(Level::Company, Ends::Replaced)?;
    case.folder.root().decided_for(vec![("P-0001", company)])?;
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let link = |look: &str, rows: &[&str]| {
        let look = ["--look", look, "--shows", "it opens"];
        let words = ["pr", "link", &case.task, NEW, "--decision", "P-0001"];
        case.co(
            "developer",
            &[&words[..], &look, rows].concat(),
            &checkout.path(),
        )
    };

    let token = format!("ghp_{}", "a1B2c3D4e5F6".repeat(3));
    let (door, one_row) = ("the door", "a look is for one row");
    for (look, rows, why) in [
        (door, &[][..], one_row),
        (door, &["--row", "Lock", "--row", "Bell"], one_row),
        (&token, &["--row", "Lock"], "holds a credential"),
    ] {
        let refused = link(look, rows);
        assert_eq!(refused.code, Some(1), "{rows:?}: {}", refused.out);
        assert!(refused.err.contains(why), "{rows:?}: {}", refused.err);
        let task = case.task();
        assert!(!task.prs.contains_key(&pull(NEW)), "{rows:?}: no link");
        assert!(task.looks.is_empty(), "{rows:?}: no look");
    }
    let one = link(door, &["--row", "Lock"]);
    assert_eq!(one.code, Some(0), "{}", one.err);
    let task = case.task();
    let named = task.request(&pull(NEW)).and_then(LinkedRequest::decision);
    assert_eq!((named, task.looks.len()), (Some("P-0001".parse()?), 1));
    Ok(())
}

/// Break: look for the row to see among those that the link names alone, and a request that shows a change of one row is refused.
#[test]
fn a_look_finds_the_row_of_the_change_that_a_request_shows() -> Result<(), Box<dyn Error>>
{
    let case = Case::new();
    case.hires_developers()?;
    let plan = "| task | owner | state |\n|---|---|---|\n\
                | Lock: one key | dry-developer (took; was free (developer)) | open |\n\
                | Bell: one tone | dry-developer (took; was free (developer)) | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let member = session("local_developer");
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    let change: ChangeId = "C-0001".parse()?;
    let opened = ChangeOpened {
        change,
        repo: pull(NEW).repo,
        branch: BRANCH.to_owned(),
        base: base.parse()?,
        head: head.parse()?,
    };
    let row = PrRow {
        url: change.into(),
        row: "Lock".to_owned(),
        beside: Vec::new(),
    };
    for body in [takes("Lock"), takes("Bell"), opened.into(), row.into()] {
        case.folder.append(&case.task, &member, body, None)?;
    }
    let ours = Author {
        login: APP_LOGIN,
        is_bot: true,
    };
    case.gh_by(&head, &"b".repeat(40), &ours);
    let look = ["--look", "the door", "--shows", "it opens"];
    let words = [&["pr", "link", &case.task, NEW][..], &look].concat();
    let ran = case.co("developer", &words, &checkout.path());
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let looks: Vec<String> = case.task().looks.into_keys().collect();
    assert_eq!(looks, ["Lock"]);
    Ok(())
}

/// Break: write the decision first, and a link that says that nothing was done has recorded it.
#[test]
fn a_link_refused_in_another_chat_records_no_decision() -> Result<(), Box<dyn Error>> {
    let (case, _company) = Case::new().set("questions.toml", QUESTIONS)?;
    case.hires_developers()?;
    let plan = "| task | owner | state |\n|---|---|---|\n\
                | Lock: one key | dry-developer (took; was free (developer)) | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let member = session("local_developer");
    for body in [takes("Lock"), linked(NEW)] {
        case.folder.append(&case.task, &member, body, None)?;
    }
    let company = Reach::of(Level::Company, Ends::Replaced)?;
    case.folder.root().decided_for(vec![("P-0001", company)])?;
    let answers = case.tools.path().join("answers.json");
    fs::write(&answers, "[]")?;
    let answers = answers.display().to_string();
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let link = || {
        let decides = ["--decision", "P-0001", "--answers", &answers];
        let words = [&["pr", "link", &case.task, NEW][..], &decides].concat();
        case.co("developer", &words, &checkout.path())
    };
    let decision = || {
        let task = case.task();
        task.request(&pull(NEW)).and_then(LinkedRequest::decision)
    };

    *case.strange.lock().expect("the row") = Some("Lock".to_owned());
    let refused = link();
    assert_eq!(refused.code, Some(1), "{}", refused.out);
    assert!(refused.err.contains("nothing was done"), "{}", refused.err);
    assert_eq!(decision(), None);

    *case.strange.lock().expect("the row") = None;
    let own = link();
    assert_eq!(own.code, Some(0), "{}{}", own.out, own.err);
    assert_eq!(decision(), Some("P-0001".parse()?));
    Ok(())
}

/// Each link prints it, the second of the same PR too. Break: leave the question to the push.
#[test]
fn a_link_of_a_pr_that_adds_a_licence_prints_the_command_that_asks_for_a_yes() {
    let case = Case::new();
    let manager = session("local_manager");
    let mut writer = Writer {
        session: &manager,
        routing: case.folder.routing(),
        carry: &mut NoCarry,
    };
    let opened = case
        .folder
        .store()
        .write(|write| {
            write.create(
                Created {
                    title: "The shop".into(),
                    repos: vec!["ada/shop".into()],
                    differs: None,
                },
                "",
                writer.again(),
                &Build::compiled(),
            )
        })
        .expect("a task");
    let task = case.staffed(opened.id);
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));

    for link in ["the first", "the second"] {
        let ran = case.co("developer", &["pr", "link", &task, SHOP], &checkout.path());

        assert_eq!(
            (ran.code, ran.err.as_str()),
            (Some(0), ""),
            "{link}: {}",
            ran.out
        );
        let asks = format!(
            "\n  co ask {task} \"May the shop's program carry code under Zlib\" "
        );
        assert!(ran.out.contains(&asks), "{link}: {}", ran.out);
    }
}

/// The first link of a task no manager routed prints
/// the route co gave it and tells its team lead once, with the command that sets another; the next link tells
/// nobody. Break: send the notice on every link, or to the linker.
#[test]
fn a_first_link_that_routes_a_task_says_so_and_tells_its_team_lead_once() {
    let case = Case::new();
    let task = case.unrouted();
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let ran = case.co("developer", &["pr", "link", &task, NEW], &checkout.path());
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let told = format!(
        "{task}: linking {NEW} routed it as direct, every triage answer no, as no manager routed it; its manager sets \
         its own route before learning with `co route {task} --yes <keys>` (multi-repo, parallel, unknown, research, \
         interface, core, security, performance)."
    );
    assert!(ran.out.starts_with(&format!("{told}\n")), "{}", ran.out);
    assert_eq!(case.inbox("team-lead"), slice::from_ref(&told));
    assert_eq!(
        (case.inbox("developer"), case.inbox("manager")),
        (vec![], vec![])
    );
    let ran = case.co("developer", &["pr", "link", &task, LATER], &checkout.path());
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(!ran.out.contains("routed it"), "{}", ran.out);
    assert_eq!(case.inbox("team-lead"), [told]);
}

/// Break: tell the lead or the manager of it, or leave the free rows out of what the link prints. The staffed task holds
/// one open PR of the developer already.
#[test]
fn a_link_for_a_members_last_row_names_its_free_rows_and_tells_no_lead() {
    let case = Case::new();
    // The second one is there to review what the first one links.
    let lines = ["developer", "second"].map(|key| {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            session: format!("local_{key}"),
            name: format!("dry-{key}"),
            role: "developer".into(),
            harness: "claude".into(),
        };
        hired.line().expect("a roster line")
    });
    let store = case.folder.store();
    store
        .log(FOLDER, "staff", |_| Ok::<_, StoreError>(lines.to_vec()))
        .expect("the staff's log");
    let plan =
        "| task | owner | state |\n|---|---|---|\n| A. lock | dry-developer | open |\n";
    fs::write(store.root().join(&case.task).join("plan.md"), plan).expect("the plan");
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let ran = case.co(
        "developer",
        &["pr", "link", &case.task, NEW],
        &checkout.path(),
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    for member in ["team-lead", "developer", "manager"] {
        assert_eq!(case.inbox(member), Vec::<String>::new(), "{member}");
    }
    let none = format!(
        "{}: no other row of yours is left to work on. No row is free for you now.\n",
        case.task
    );
    assert!(ran.out.contains(&none), "{}", ran.out);
}

/// A refusal the store decides reads nothing from GitHub. Break: read the PR before the store's checks.
#[test]
fn a_link_the_store_refuses_makes_no_github_call() {
    let case = Case::new();
    case.linked(NEW);
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let ran = case.co("peer", &["pr", "link", &case.task, NEW], &checkout.path());
    let refused = format!(
        "co: {NEW} is already linked to {} by dry-developer, and you review it, so you are not its author.\n",
        case.task
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), refused.as_str()));
    assert_eq!(case.gh_calls(), Vec::<String>::new());
}

/// Names: the member who linked a PR to the task links it there again: co says so, exits 0 and reads nothing from
/// GitHub. Break: refuse it as already linked.
#[test]
fn a_member_linking_its_own_pr_again_is_told_it_is_linked() {
    let case = Case::new();
    case.linked(NEW);
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let ran = case.co(
        "developer",
        &["pr", "link", &case.task, NEW],
        &checkout.path(),
    );
    let told = format!("{NEW} is linked to {} already, by you.\n", case.task);
    assert_eq!(
        (ran.code, ran.out.as_str(), ran.err.as_str()),
        (Some(0), told.as_str(), "")
    );
    assert_eq!(case.gh_calls(), Vec::<String>::new());
}

/// A PR's author links it on the task that names another member as its author: co says whose verdicts no longer count,
/// and tells that member who is the author now. Break: say it to the caller alone, and a member replaced by mistake
/// reviews its own change.
#[test]
fn a_pr_taken_from_a_member_is_told_to_both() {
    let case = Case::new();
    case.linked(NEW);
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let ran = case.co(
        "architect",
        &["pr", "link", &case.task, NEW],
        &checkout.path(),
    );
    let told = format!(
        "{NEW} is linked to {} by you now, no longer by dry-developer: a verdict dry-developer gave there does not \
         count; it records its review again.\n",
        case.task
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(ran.out.starts_with(&told), "{}", ran.out);
    assert_eq!(
        case.task().prs.get(&pull(NEW)).map(String::as_str),
        Some("local_architect")
    );
    let sent = case.sent.lock().expect("the messages");
    let sent: Vec<(&str, Kind, &str)> = sent
        .iter()
        .map(|message| {
            (
                message.address.as_str(),
                message.kind.clone(),
                message.text.as_str(),
            )
        })
        .collect();
    let replaced = format!(
        "{task}: dry-architect is the author of {NEW} now, in place of dry-developer, and a verdict dry-developer gave there does \
         not count. If dry-developer wrote it, `co pr link {task} {NEW}` from the checkout of its branch sets that right, \
         before dry-architect self-reviews it.",
        task = case.task
    );
    assert_eq!(sent, [("local_team-lead", Kind::Notice, replaced.as_str())]);
}

/// A harness member's client names the checkout itself: --head and --branch stand in for the working folder's.
/// Break: read the working folder even when --head is given.
#[test]
fn a_link_takes_the_checkout_a_harness_member_names() {
    let case = Case::new();
    let head = "c".repeat(40);
    case.gh(&head, &"b".repeat(40));
    let elsewhere = TempDir::new().expect("a folder that is no checkout");
    let ran = case.co(
        "developer",
        &[
            "pr", "link", &case.task, NEW, "--head", &head, "--branch", BRANCH,
        ],
        elsewhere.path(),
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(case.task().prs.contains_key(&pull(NEW)));
}

/// Each prints every tag the PR carries after its write, in order. Break: print the importance named rather than the
/// PR's tags, or print no tags as "".
#[test]
fn a_tag_and_its_taking_back_print_the_tags_the_pr_carries_after() {
    let case = Case::new();
    for (tag, carried) in [
        (&["security"][..], "security"),
        (&["design"], "security, design"),
        (&["security", "--off"], "design"),
        (&["design", "--off"], "none"),
    ] {
        let ran = case.co(
            "team-lead",
            &[&["pr", "tag", URL], tag].concat(),
            case.home.path(),
        );
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{tag:?}");
        assert_eq!(ran.out, format!("{URL} tagged: {carried}\n"), "{tag:?}");
    }
    assert_eq!(
        case.task()
            .tags
            .get(&pull(URL))
            .map(Vec::len)
            .unwrap_or_default(),
        0
    );
}

/// Breaks: take a help without its time, or print another line than the one recorded.
#[test]
fn a_help_prints_as_it_stands_and_names_its_time() {
    let case = Case::new();
    let words = ["pr", "helped", URL, "merged main in"];
    let ran = case.co("team-lead", &words, case.home.path());
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    let ran = case.co(
        "team-lead",
        &[&words[..], &["--took", "10m"]].concat(),
        case.home.path(),
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(
        ran.out,
        format!("{URL} helped by dry-team-lead, 10 min: merged main in\n")
    );
    assert_eq!(case.task().helps.len(), 1);
}

/// `diff` runs through the same `pr` arm: the PR's change read from its clone. Breaks: print nothing for `diff`; read no
/// marks of the base; or say nothing of the code that no lint reads.
#[test]
fn a_diff_prints_the_prs_change_from_its_clone() {
    let (case, _company) = Case::new().refusing();
    let checkout = Checkout::on(BRANCH);
    checkout.commit(".gitattributes", "made.json linguist-generated\n");
    let base = checkout.commit("a.txt", "one\n");
    checkout.commit("made.json", "[1]\n");
    checkout.commit("main.go", "package main\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    let clone = checkout.path().display().to_string();
    let ran = case.co(
        "developer",
        &["pr", "diff", NEW, "--clone", &clone],
        case.home.path(),
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let read = format!(
        "base: main {base}\nhead: {head}\nmerge base: {base}\nfiles:\na.txt\nmade.json\nmain.go\n\
         generated, by .gitattributes of the default branch; their text is left out:\nmade.json, 4 bytes\n\
         no lint reads its code in Go (1 file): \"main.go\"\n\n"
    );
    assert!(ran.out.starts_with(&read), "{}", ran.out);
    assert!(ran.out.contains("-one\n+two\n"), "{}", ran.out);
    assert!(!ran.out.contains("[1]"), "{}", ran.out);
}

/// Breaks: look for the commits in the folder alone; or write to it.
#[test]
fn a_diff_reads_in_any_folder_by_the_daemons_copy() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    let id = StoreId::of(case.folder.root())?;
    let copies = Home::at(case.home.path())
        .state_dir(&id)
        .join("copies/callers");
    let copy = copies.join(format!("{}.git", pull(NEW).repo));
    let copy = copy.to_str().ok_or("a path")?;
    let checkout = checkout.path();
    let path = checkout.to_str().ok_or("a path")?;
    git(
        &checkout,
        &["clone", "-q", "--bare", "--no-local", path, copy],
    );
    let folder = tempfile::tempdir()?;
    let ran = case.co("developer", &["pr", "diff", NEW], folder.path());
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(ran.out.contains("-one\n+two\n"), "{}", ran.out);
    assert!(fs::read_dir(folder.path())?.next().is_none());
    Ok(())
}

/// Breaks: end no request's diff with what the lints say, not that of another app's, or that of our App's too; leave out what
/// they did not read, what somebody looks at by hand, or that nobody tells; say that they looked at a change that they do not
/// read; or try the guards of a stranger's contracts here.
#[test]
fn a_diff_of_a_request_from_outside_ends_with_what_the_lints_say() {
    let (case, _company) = Case::alone().refusing();
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.sol", "contract A {}\n");
    let head = checkout.commit("a.sol", "contract A { uint a; }\n");
    let clone = checkout.path().display().to_string();
    let read = |author: Author<'_>| {
        case.gh_by(&head, &base, &author);
        let ran = case.co(
            "developer",
            &["pr", "diff", NEW, "--clone", &clone],
            case.home.path(),
        );
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
        ran.out
    };
    let stranger = Author {
        login: "stranger",
        is_bot: false,
    };
    let unheard = read(stranger);
    assert!(
        unheard.contains("the lints did not read this request: "),
        "{unheard}"
    );

    let lint: LintName = "free-function".parse().expect("a lint's name");
    let looked = Linted {
        looks: [(lint.clone(), BTreeMap::new())].into(),
        ..Linted::default()
    };
    let mut found = looked.clone();
    found.finds.push(Found {
        lint,
        file: "a.sol".to_owned(),
        find: Find {
            line: 1,
            key: "a".to_owned(),
            says: "a stands apart".to_owned(),
        },
    });
    found.by_hand.push("the guards: not checked".to_owned());
    let unread = missed(Gap::Tool("the system starts no sandbox here".to_owned()));
    let says = Arc::new(Mutex::new(Linted::default()));
    let told = Arc::clone(&says);
    let head_asked = head.clone();
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(move |asked: Request<Box<RawValue>>| {
        if asked.route != LintRoute::NAME {
            return Answer::refused("no word");
        }
        let ask: LintAsk = serde_json::from_str(asked.ask.get()).expect("a change");
        assert_eq!(ask.head.as_str(), head_asked);
        assert_eq!(ask.pr.expect("the request").to_string(), NEW);
        Answer::of(&*told.lock().expect("the answer"))
    });
    let to_post = "to post with your review:\n- ";
    for (linted, ends) in [
        (Linted::default(), None),
        (looked, Some("the lints find nothing in what".to_owned())),
        (
            found,
            Some(format!(
                "{to_post}a.sol:1: a stands apart\nlook at these by hand, which no lint tries:\n- the guards: not checked\n"
            )),
        ),
        (
            unread,
            Some(format!(
                "{to_post}`a/c.rs`: the system starts no sandbox here"
            )),
        ),
    ] {
        *says.lock().expect("the answer") = linted;
        let outside = read(stranger);
        assert_eq!(outside.contains("the lints"), ends.is_some(), "{outside}");
        assert!(outside.contains(&ends.unwrap_or_default()), "{outside}");
        assert!(
            !outside.contains("the guards of the contracts"),
            "{outside}"
        );
    }
    let of_an_app = read(Author {
        login: "dependabot[bot]",
        is_bot: true,
    });
    assert!(of_an_app.contains(to_post), "{of_an_app}");
    // The App of the company that the settings name.
    let app = || Author {
        login: "app/lin-app",
        is_bot: true,
    };
    let ours = read(app());
    assert!(ours.contains("+contract A { uint a; }"), "{ours}");
    assert!(!ours.contains("the lint"), "{ours}");
    says.lock().expect("the answer").origin = Origin::Outside;
    let of_a_fork = read(app());
    assert!(of_a_fork.contains(to_post), "{of_a_fork}");
}

/// Breaks: start gh without the empty settings: it ends at the login that it may not read, and each command here fails; or end a
/// verdict without how its request stands.
#[test]
fn a_request_is_linked_read_and_judged_while_gh_s_login_is_closed() {
    let case = Case::new();
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.login_closes();
    let clone = checkout.path().display().to_string();
    let review = case.tools.path().join("review.json");
    let held = r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "a", "held": true, "why": "it holds", "shown": ["a.rs:1"]}]}"#;
    fs::write(&review, held).expect("a review");
    let review = review.display().to_string();
    let calls: [(&str, &[&str]); 4] = [
        ("developer", &["pr", "link", &case.task, NEW]),
        ("developer", &["pr", "state", NEW]),
        ("peer", &["pr", "diff", NEW, "--clone", &clone]),
        (
            "peer",
            &[
                "verdict",
                &case.task,
                NEW,
                "--sha",
                &head,
                "--findings",
                &review,
            ],
        ),
    ];
    *case.briefs.lock().expect("the briefs") = vec![Brief {
        pr: pull(NEW),
        head: head.parse().expect("a commit"),
        draft: false,
        next: None,
        stands: "1 passed".to_owned(),
    }];
    let mut said = String::new();
    for (key, call) in calls {
        let ran = case.co(key, call, &checkout.path());
        assert_eq!(ran.code, Some(0), "{call:?}: {}", ran.err);
        assert!(
            !ran.err.contains("read configuration"),
            "{call:?}: {}",
            ran.err
        );
        said = ran.out;
    }
    assert!(said.starts_with("recorded: developer approve"), "{said}");
    assert!(said.contains(&format!("now: {NEW}: 1 passed\n")), "{said}");
}

/// Breaks: hand a reviewer the change alone; or refuse the change where the plan does not read.
#[test]
fn a_reviewer_s_diff_starts_with_what_it_is_for_and_prints_without_it_too() {
    let case = Case::new();
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.linked(NEW);
    let clone = checkout.path().display().to_string();
    let read = || {
        let ran = case.co(
            "peer",
            &["pr", "diff", NEW, "--clone", &clone],
            case.home.path(),
        );
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
        assert!(ran.out.contains("-one\n+two\n"), "{}", ran.out);
        ran.out
    };
    let handed = read();
    let size =
        "you read the whole of it as developer; files: 1, lines added: 1, removed: 1\n";
    assert!(handed.contains(size), "{handed}");
    let plan = case.folder.root().join(&case.task).join("plan.md");
    fs::set_permissions(&plan, Permissions::from_mode(0o000))
        .expect("a plan that nobody may read");
    let bare = read();
    assert!(
        bare.contains("what this change is for did not read: "),
        "{bare}"
    );
}

/// `check` is another name of `state`: the same answer from the same calls, in any order: two go out at once. Break: drop
/// the alias, and it asks GitHub nothing.
#[test]
fn a_check_answers_as_state_does() {
    let case = Case::new();
    case.gh(&"a".repeat(40), &"b".repeat(40));
    let asked = |verb: &str| {
        let ran = case.co("developer", &["pr", verb, NEW], case.home.path());
        (ran.code, ran.out, ran.err)
    };
    let state = asked("state");
    let calls = case.gh_calls();
    assert!(!calls.is_empty(), "{state:?}");
    assert_eq!(asked("check"), state);
    let (mut twice, mut all) = ([calls.clone(), calls].concat(), case.gh_calls());
    twice.sort_unstable();
    all.sort_unstable();
    assert_eq!(all, twice);
}

/// What the daemon keeps of a request is printed with its time, and GitHub is asked only where it keeps none. Breaks: ask
/// GitHub all the same; print nothing where the daemon has no answer.
#[test]
fn a_state_the_daemon_keeps_is_printed_without_github() {
    let printed = |kept: Option<Remembered>| {
        let case = Case::alone();
        case.gh(&"a".repeat(40), &"b".repeat(40));
        let stand_in = StandIn {
            home: case.home.path(),
            tasks: case.folder.root(),
        };
        stand_in.serve(move |asked: Request<IgnoredAny>| {
            match asked.route == StateRoute::NAME {
                true => Answer::of(&kept),
                false => Answer::of(&Vec::<Item>::new()),
            }
        });
        let ran = case.co("developer", &["pr", "state", NEW], case.home.path());
        (ran.out, case.gh_calls().is_empty())
    };
    let kept = Remembered {
        next: None,
        text: format!("{NEW}: open\n"),
        at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
        head: None,
        facts: None,
    };
    let told = format!("{NEW}: open\nas GitHub told it at 2026-12-17T10:00:00+00:00\n");
    assert_eq!(printed(Some(kept)), (told, true));
    assert!(!printed(None).1, "GitHub is asked");
}

/// Several links have a block each, and none stands for the request of the folder's branch. Breaks: ask of the first alone;
/// or end at the one that is not told.
#[test]
fn a_state_tells_of_each_link_and_without_one_of_the_branch_s_own() {
    let case = Case::alone();
    case.gh(&"a".repeat(40), &"b".repeat(40));
    let home = case.home.path();
    let stands =
        |args: &[&str]| case.co("developer", &[&["pr", "state"], args].concat(), home);

    let both = stands(&[SHOP, NEW]);
    let blocks: Vec<&str> = both
        .out
        .split("\n\n")
        .filter_map(|block| block.lines().next())
        .collect();
    assert_eq!(both.code, Some(0), "{}", both.err);
    assert_eq!(blocks, [format!("{SHOP}: open"), format!("{NEW}: open")]);

    assert_eq!(
        stands(&[]).code,
        Some(1),
        "no request of this folder's branch"
    );
}

/// What the settings check finds at a request's merge stands in its state, and so does its place in line; nothing does
/// where the daemon tells none.
/// Break: leave one out.
#[test]
fn a_state_has_what_the_settings_check_finds_and_the_place_in_line() {
    let printed = |found: Option<&str>, place: Option<&str>| {
        let case = Case::alone();
        let kept = Remembered {
            next: None,
            text: format!("{NEW}: open\n"),
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            head: None,
            facts: None,
        };
        let (kept, found) = (Some(kept), found.map(str::to_owned));
        let place = place.map(str::to_owned);
        let stand_in = StandIn {
            home: case.home.path(),
            tasks: case.folder.root(),
        };
        stand_in.serve(
            move |asked: Request<IgnoredAny>| match asked.route.as_str() {
                StateRoute::NAME => Answer::of(&kept),
                FilesRoute::NAME => Answer::of(&found),
                PlaceRoute::NAME => Answer::of(&place),
                _ => Answer::of(&Vec::<Item>::new()),
            },
        );
        case.co("developer", &["pr", "state", NEW], case.home.path())
            .out
    };
    let bare = printed(None, None);
    assert_eq!(
        printed(Some("a stale command"), None),
        format!("{bare}a stale command\n")
    );
    let waits = "it waits in line for a place, 1 before it";
    assert_eq!(printed(None, Some(waits)), format!("{bare}{waits}\n"));
}

/// Right after a push the daemon, and GitHub where the daemon keeps nothing, may still tell of the head before: the
/// checkout that pushed knows the new one.
///
/// Breaks: print what the daemon keeps all the same, or what GitHub tells; or take any other commit of the branch for a
/// newer one.
#[test]
fn a_state_after_a_push_names_the_new_head_and_not_the_one_before() {
    let folder = TempDir::new().expect("a folder");
    let clone = folder.path().join("clone");
    repository(&clone);
    let commit = |text: &str| {
        fs::write(clone.join("shop.rs"), text).expect("a file");
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", text]);
        git(&clone, &["rev-parse", "HEAD"]).trim().to_owned()
    };
    let (before, after) = (commit("one"), commit("two"));
    let printed = |told: &str, pushed: &str, keeps: bool| {
        let case = Case::alone();
        case.gh(told, &"b".repeat(40));
        let branch = format!("refs/remotes/origin/{BRANCH}");
        git(&clone, &["update-ref", &branch, pushed]);
        let kept = keeps.then(|| Remembered {
            next: None,
            text: format!("{NEW}: open\n"),
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            head: Some(Head {
                sha: told.parse().expect("a commit"),
                branch: BRANCH.to_owned(),
            }),
            facts: None,
        });
        let stand_in = StandIn {
            home: case.home.path(),
            tasks: case.folder.root(),
        };
        stand_in.serve(move |asked: Request<IgnoredAny>| {
            match asked.route == StateRoute::NAME {
                true => Answer::of(&kept),
                false => Answer::of(&Vec::<Item>::new()),
            }
        });
        let ran = case.co("developer", &["pr", "state", NEW], &clone);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    let new = format!(
        "{NEW}: open\nhead: {after}, pushed just now\nnot told yet at this head: "
    );
    let kept = format!("{NEW}: open\nas GitHub told it at 2026-12-17T10:00:00+00:00\n");
    let asked = format!("{NEW}: open\ntitle: One\nhead: {after}, {BRANCH} into main\n");
    for (keeps, told) in [(true, kept), (false, asked)] {
        let pushed = printed(&before, &after, keeps);
        assert!(pushed.starts_with(&new), "{pushed}");
        let newest = printed(&after, &after, keeps);
        assert!(newest.starts_with(&told), "{newest}");
        let elsewhere = printed(&after, &before, keeps);
        assert!(
            elsewhere.starts_with(&told),
            "somebody else pushed since: {elsewhere}"
        );
    }
}

/// The stand-in `gh` writes each call it gets, and a refused merge makes none.
#[test]
fn a_merge_from_a_copy_of_the_store_asks_github_nothing() {
    let case = Case::new();
    case.gh(&"a".repeat(40), &"b".repeat(40));
    let head = "a".repeat(40);
    let ran = case.co(
        "manager",
        &["pr", "merge", URL, "--at", &head],
        case.tools.path(),
    );
    assert_eq!(ran.code, Some(1), "{}", ran.err);
    assert!(ran.err.contains("the company's own store"), "{}", ran.err);
    assert!(!case.tools.path().join("gh.calls").exists());
}

/// `co pr merge`'s arguments, on their own.
#[derive(Debug, Parser)]
struct Merging {
    #[command(flatten)]
    args: MergeArgs,
}

impl Merging {
    fn of(words: &[&str]) -> Result<MergeArgs, clap::Error> {
        let words = ["merge"].iter().chain(words);
        Merging::try_parse_from(words).map(|merging| merging.args)
    }
}

/// The merge line `id` for `url` at `sha`.
fn line(id: &str, url: &str, sha: &str) -> MergeLine {
    MergeLine {
        id: id.parse().expect("an id"),
        by: "local_developer".to_owned(),
        pr: url.parse().expect("a PR"),
        sha: sha.to_owned(),
        tested_on: None,
        unnamed: None,
        by_itself: None,
        what: None,
    }
}

/// Break: end at the first id that is no merge line, and the good ones do not merge; take a short sha, and the head
/// that merges is not the one its author named; keep a PR two lines name twice, and its second merge fails.
#[test]
fn each_merge_line_gives_its_link_and_its_head() {
    let head = "a".repeat(40);
    let request = |url: &str| MergeRequest {
        pr: url.parse().expect("a PR"),
        sha: head.parse().expect("a sha"),
        unnamed: None,
        read: None,
        decision: None,
        reverts: None,
    };
    let lines = [
        line("M-0001", URL, &head),
        line("M-0002", FIRST, &head),
        line("M-0003", URL, &head),
        line("M-0004", NEW, "abc1234"),
    ];
    let args = Merging::of(&["--re", "M-0009", "M-0001", "M-0002", "M-0003", "M-0004"])
        .expect("merge lines");
    let (requests, refused) = args.requests(&lines);
    assert_eq!(requests, [request(URL), request(FIRST)]);
    let refused: Vec<String> = refused.iter().map(ToString::to_string).collect();
    let [unknown, short] = refused.as_slice() else {
        panic!("{refused:?}");
    };
    assert!(unknown.starts_with("M-0009 is no merge line"), "{unknown}");
    assert!(short.starts_with("M-0004 names no full commit"), "{short}");

    let args = Merging::of(&[URL, "--at", &head]).expect("a PR without a line");
    assert_eq!(args.requests(&[]).0, [request(URL)]);

    let decision = "P-0003".parse().ok();
    let args =
        Merging::of(&["--re", "M-0001", "--decision", "P-0003"]).expect("a merge line");
    let said = MergeRequest {
        decision,
        ..request(URL)
    };
    assert_eq!(args.requests(&lines).0, slice::from_ref(&said));
    let args = Merging::of(&[URL, "--at", &head, "--decision", "P-0003"])
        .expect("a PR without a line");
    assert_eq!(args.requests(&[]).0, slice::from_ref(&said));

    let undone = ["--at", &head, "--reverts", FIRST];
    let args = Merging::of(&[&[URL][..], &undone, &["--decision", "P-0003"]].concat())
        .expect("a revert");
    let reverts = FIRST.parse().ok();
    assert_eq!(args.requests(&[]).0, [MergeRequest { reverts, ..said }]);
    assert!(
        Merging::of(&[&[URL][..], &undone].concat()).is_err(),
        "nobody's word"
    );
}

/// Break: compare what two lines of one merge leave out, and the pull request merges twice.
#[test]
fn two_lines_of_one_merge_leave_out_only_the_run_neither_names() {
    let head = "a".repeat(40);
    let leaving = |id: &str, runs: Option<&[&str]>| MergeLine {
        unnamed: runs.map(|runs| runs.iter().map(|&run| run.to_owned()).collect()),
        ..line(id, URL, &head)
    };
    let lines = [
        leaving("M-0001", None),
        leaving("M-0002", Some(&["cargo test", "npm test"])),
        leaving("M-0003", Some(&["npm test"])),
    ];
    let args = Merging::of(&["--re", "M-0001", "M-0002", "M-0003"]).expect("merge lines");
    let (requests, refused) = args.requests(&lines);
    assert!(refused.is_empty(), "{refused:?}");
    let [request] = requests.as_slice() else {
        panic!("{requests:?}");
    };
    assert_eq!(request.unnamed, Some(vec!["npm test".to_owned()]));
}

/// Break: leave it to the parser, and it names two arguments that don't go together but not which of them to leave out.
#[test]
fn a_link_beside_a_merge_line_is_refused_with_what_to_leave_out() {
    let head = "a".repeat(40);
    let says = "Leave out the link and --at, or leave out --re";
    for words in [
        &[URL, "--re", "M-0001"][..],
        &[URL, "--at", &head, "--re", "M-0001"],
        &["--re", "M-0001", "--at", &head],
    ] {
        let args = Merging::of(words).expect("words that parse");
        let (requests, refused) = args.requests(&[line("M-0001", URL, &head)]);
        assert_eq!(requests, [], "{words:?}");
        let refused: Vec<String> = refused.iter().map(ToString::to_string).collect();
        assert!(
            matches!(refused.as_slice(), [why] if why.contains(says)),
            "{words:?}: {refused:?}"
        );
    }
    let refused = Merging::of(&["--re", "M-0001", URL]).expect_err("a link for a line");
    assert!(refused.to_string().contains(says), "{refused}");
}

/// Break: drop a `requires`, and a call without a head reaches GitHub.
#[test]
fn a_merge_names_its_lines_or_one_pr_at_its_head() {
    let head = "a".repeat(40);
    for words in [&[][..], &[URL], &["--at", &head], &["--re", "no-line"]] {
        assert!(Merging::of(words).is_err(), "{words:?}");
    }
}

/// A request as GitHub lists it among the open ones of its repository.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Listed<'a> {
    number: u64,
    title: &'a str,
    body: &'a str,
    is_draft: bool,
    created_at: &'a str,
    head_ref_name: &'a str,
    base_ref_name: &'a str,
    is_cross_repository: bool,
    additions: u64,
    deletions: u64,
    files: Nodes<Changed<'a>>,
    head: Nodes<Tip<'a>>,
    commits: Nodes<Held>,
}

/// One of its commits.
#[derive(Serialize)]
struct Held {
    commit: Oid,
}

#[derive(Serialize)]
struct Oid {
    oid: String,
}

#[derive(Serialize)]
struct Tip<'a> {
    commit: Committed<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Committed<'a> {
    committed_date: &'a str,
    status_check_rollup: Option<Rollup<'a>>,
}

#[derive(Serialize)]
struct Rollup<'a> {
    state: &'a str,
}

#[derive(Serialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Serialize)]
struct Changed<'a> {
    path: &'a str,
}

impl<'a> Listed<'a> {
    /// It as a draft.
    pub(crate) fn drafted(self) -> Listed<'a> {
        Listed {
            is_draft: true,
            ..self
        }
    }

    /// The request `number` from `branch`, which changes `path`.
    pub(crate) fn of(number: u64, branch: &'a str, path: &'a str) -> Listed<'a> {
        Listed {
            number,
            title: "Keep the order",
            body: "Why it is.",
            is_draft: false,
            created_at: "2026-01-02T03:04:05Z",
            head_ref_name: branch,
            base_ref_name: "main",
            is_cross_repository: false,
            additions: 1,
            deletions: 0,
            files: Nodes {
                nodes: vec![Changed { path }],
            },
            head: Nodes {
                nodes: vec![Tip {
                    commit: Committed {
                        committed_date: "2026-01-02T03:04:05Z",
                        status_check_rollup: Some(Rollup { state: "SUCCESS" }),
                    },
                }],
            },
            commits: Nodes {
                nodes: vec![Held {
                    commit: Oid {
                        oid: "c".repeat(40),
                    },
                }],
            },
        }
    }

    /// Has the stand-in `gh` that reads `open` list the open requests `listed` from now on.
    pub(crate) fn told_in(open: &Path, listed: &[Listed<'_>]) {
        fs::write(open, Joining::answer(listed)).expect("the open requests");
    }

    /// Puts a `gh` into `tools` that notes its calls in `calls`, lists the open requests `listed`, tells [`URL`] with the
    /// commit and the state given, and keeps the text of each it edits.
    pub(crate) fn told_by_gh(
        tools: &Path,
        calls: &Path,
        listed: &[Listed<'_>],
        (head, state): (&str, &str),
    ) {
        let open = tools.join("open.json");
        Listed::told_in(&open, listed);
        let viewed = Viewed {
            url: URL,
            head_ref_oid: head,
            base_ref_name: "main",
            base_ref_oid: head,
            author: Author {
                login: APP_LOGIN,
                is_bot: true,
            },
            changed_files: 1,
            state,
            head_ref_name: Joining::THEIRS,
            is_cross_repository: false,
            is_draft: false,
            maintainer_can_modify: false,
        };
        let script = [
            "#!/bin/sh".to_owned(),
            format!("printf '%s\\n' \"$*\" | head -1 >> '{}'", calls.display()),
            "case \"$*\" in".to_owned(),
            format!(
                "\"pr view \"*) echo '{}' ;;",
                serde_json::to_string(&viewed).expect("a PR")
            ),
            format!("*headRefName*) cat '{}' ;;", open.display()),
            format!(
                "\"pr edit \"*) cat > '{}'; for next in '{}'/*; do [ ! -e \"$next\" ] || mv \"$next\" '{}'; break; done ;;",
                tools.join("body").display(),
                tools.join(Joining::AFTER).display(),
                open.display()
            ),
            "\"pr close \"*|\"pr create \"*) ;;".to_owned(),
            "*) echo \"no stand-in for gh $*\" >&2; exit 1 ;;".to_owned(),
            "esac\n".to_owned(),
        ];
        tools
            .join("gh")
            .stand_in(&script.join("\n"))
            .expect("the stand-in gh");
    }
}

/// An origin whose `theirs` is the branch of [`URL`], and a checkout of it on [`BRANCH`].
struct Joining {
    case: Case,
    origin: TempDir,
    checkout: Checkout,
}

impl Joining {
    /// The branch of the request that takes the other in.
    const THEIRS: &'static str = "theirs";
    /// The folder of the answers that the stand-in `gh` lists after each edit of a text, one an edit in the order of their
    /// names; where none is left, the list stays.
    const AFTER: &'static str = "after";

    /// With `theirs` changing `their_file` and the checkout's branch `own_file`, and a stand-in `gh` that lists the open
    /// requests `listed`, tells [`URL`] as `state` and keeps the text of each it edits.
    fn of(
        their_file: &str,
        own_file: &str,
        listed: &[Listed<'_>],
        state: &str,
    ) -> Joining {
        let case = Case::new();
        let origin = TempDir::new().expect("an origin");
        origin.path().run(&["init", "--quiet", "--bare"]);
        let checkout = Checkout::on("main");
        let folder = checkout.path();
        checkout.commit("a.txt", "one\n");
        folder.run(&[
            "remote",
            "add",
            "origin",
            &origin.path().display().to_string(),
        ]);
        folder.run(&["checkout", "--quiet", "-b", Self::THEIRS]);
        checkout.commit(their_file, "theirs\n");
        folder.run(&["checkout", "--quiet", "-b", BRANCH, "main"]);
        checkout.commit(own_file, "own\n");
        folder.run(&["push", "--quiet", "origin", "main", Self::THEIRS]);
        Listed::told_by_gh(
            case.tools.path(),
            &case.calls(),
            listed,
            (&folder.head(), state),
        );
        Joining {
            case,
            origin,
            checkout,
        }
    }

    /// GitHub's answer that lists the open requests `listed`.
    fn answer(listed: &[Listed<'_>]) -> String {
        let nodes = serde_json::to_string(listed).expect("the requests");
        format!(r#"{{"data":{{"repository":{{"pullRequests":{{"nodes":{nodes}}}}}}}}}"#)
    }

    /// After each edit of the text of [`URL`] it reads as the next of `texts`.
    fn others_write(&self, texts: &[&str]) {
        let after = self.case.tools.path().join(Self::AFTER);
        fs::create_dir(&after).expect("a folder");
        for (at, body) in texts.iter().enumerate() {
            let theirs = Listed {
                body,
                ..Listed::of(9, Self::THEIRS, "b.txt")
            };
            fs::write(after.join(at.to_string()), Self::answer(&[theirs]))
                .expect("their text");
        }
    }

    /// How often a join edited a text.
    fn edits(&self) -> usize {
        let calls = self.case.gh_calls();
        let edits = calls.iter().filter(|call| call.starts_with("pr edit"));
        edits.count()
    }

    /// The team lead linked `url` for the row `Bread`.
    fn links_for_a_row(&self, url: &str) {
        let (lead, task) = (session("local_team-lead"), &self.case.task);
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        let row = PrRow {
            url: pull(url).into(),
            row: "Bread".to_owned(),
            beside: Vec::new(),
        };
        for body in [Body::from(linked), row.into()] {
            self.case
                .folder
                .append(task, &lead, body, None)
                .expect("the link");
        }
    }

    /// The request [`URL`] is for the row `Butter`.
    fn theirs_goes_on(&self) {
        let theirs = PrRow {
            url: pull(URL).into(),
            row: "Butter".to_owned(),
            beside: Vec::new(),
        };
        let (author, task) = (session("local_developer"), &self.case.task);
        self.case
            .folder
            .append(task, &author, theirs.into(), None)
            .expect("the request's own row");
    }

    /// A plan whose row `Bread` the team lead took, and whose row `Butter` the developer took.
    fn plans(&self) {
        let plan = "| task | owner | files it owns | after | state |\n|---|---|---|---|---|\n\
                    | Bread. bake | dry-team-lead (took; was free (developer)) | a.rs | | open |\n\
                    | Butter. churn | dry-developer (took; was free (developer)) | b.rs | | open |\n";
        fs::write(
            self.case
                .folder
                .root()
                .join(&self.case.task)
                .join("plan.md"),
            plan,
        )
        .expect("the plan");
    }

    /// Has `git push` say what its checks ended with, and `change` the list of open requests right after it.
    fn once_pushed(&self, change: &str) {
        let tools = self.case.tools.path();
        let path = std::env::var("PATH").expect("a PATH");
        let script = format!(
            "#!/bin/sh\nPATH='{path}' git \"$@\" || exit\nif [ \"$1\" = push ]; then echo '**Pushed: all of it**' >&2; {change} \
             '{open}'; fi\n",
            open = tools.join("open.json").display()
        );
        let git = tools.join("git");
        git.script(&script).expect("the stand-in git");
    }

    /// A run that has a commit checked for a push of ada to `branch`.
    fn pushes_to(&self, branch: &str) -> Place {
        self.case.pushes_to(self.checkout.path(), branch)
    }

    fn joins(&self) -> Ran {
        self.joins_with(&[])
    }

    fn joins_with(&self, more: &[&str]) -> Ran {
        let call = [&["pr", "join", URL], more].concat();
        self.case.co("team-lead", &call, &self.checkout.path())
    }

    /// The subjects of the branch of [`URL`] at origin.
    fn theirs(&self) -> String {
        self.origin
            .path()
            .run(&["log", "--no-merges", "--format=%s", Self::THEIRS])
    }
}

/// Breaks: leave the text as it was; write to a request that is open no more; or take a call that gives no reason.
#[test]
fn a_request_says_by_a_command_why_it_keeps_apart() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    let says = |more: &[&str]| {
        let call = [&["pr", "says"], more].concat();
        joining
            .case
            .co("team-lead", &call, &joining.checkout.path())
    };
    let body = joining.case.tools.path().join("body");
    assert_ne!(says(&[URL]).code, Some(0));
    let gone = says(&["https://github.com/ada/engine/pull/99", "--waits", "a gap"]);
    assert!(gone.err.contains("is not open"), "{}", gone.err);
    assert!(!body.exists(), "nothing is written");

    let ran = says(&[URL, "--waits", "none is near"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let text = fs::read_to_string(&body).expect("the text");
    assert_eq!(text, "Why it is.\n\nWaits: none is near\n");
}

/// The base moved after the other branch began, and the own branch began from there.
/// Breaks: count the base's commits as the piece's own.
#[test]
fn a_join_names_no_commit_that_the_base_brought() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    joining.links_for_a_row(URL);
    let folder = joining.checkout.path();
    folder.run(&["checkout", "--quiet", "main"]);
    joining.checkout.commit("m.txt", "main\n");
    folder.run(&["push", "--quiet", "origin", "main"]);
    folder.run(&["checkout", "--quiet", BRANCH]);
    folder.run(&["rebase", "--quiet", "main"]);
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(
        ran.out.starts_with("1 commit put onto the branch of"),
        "{}",
        ran.out
    );
    let body =
        fs::read_to_string(joining.case.tools.path().join("body")).expect("the text");
    let line = format!("**Joined**\n\n- c.txt, from the branch `{BRANCH}`\n");
    assert!(body.ends_with(&line), "{body}");
}

/// Breaks: push to a request that merges within minutes; leave out what starts anew; refuse with `--anew` too; or refuse
/// a join whose commits stand there already, which starts nothing.
#[test]
fn a_join_into_a_request_that_merges_within_minutes_asks_once_more() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let mut joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    joining.links_for_a_row(URL);
    joining.case.home = short_home();
    let stand_in = StandIn {
        home: joining.case.home.path(),
        tasks: joining.case.folder.root(),
    };
    stand_in.serve(|asked: Request<Box<RawValue>>| match asked.route.as_str() {
        OpenRoute::NAME => Answer::of(&Vec::<Item>::new()),
        ThroughRoute::NAME => {
            assert_eq!(asked.ask.get(), format!("\"{URL}\""));
            Answer::of(&Some("its reviews (1 given)"))
        }
        other => Answer::refused(other),
    });
    let before = joining.theirs();
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert!(
        ran.err.contains("starts its reviews (1 given) anew")
            && ran.err.contains("--anew"),
        "{}",
        ran.err
    );
    assert_eq!(joining.theirs(), before);
    let ran = joining.joins_with(&["--row", "Bread", "--anew"]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let after = joining.theirs();
    assert_ne!(after, before);
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(ran.out.starts_with("nothing new put onto"), "{}", ran.out);
    assert_eq!(joining.theirs(), after);
}

/// What the daemon answers a message that rang nobody.
fn sent_to_nobody() -> SentTo {
    SentTo {
        action: None,
        id: "M-0001".parse().expect("an id"),
        to: Vec::new(),
        unopened: Vec::new(),
        passed_over: Vec::new(),
        comes: Vec::new(),
        draft: None,
        question: None,
        line: None,
    }
}

/// Breaks: push what does not go together; ask of another branch, of no row or of nothing that it changes; or leave out the
/// lead's reason, there or for the author.
#[test]
fn a_join_asks_whether_both_go_together() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let mut joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    joining.case.home = short_home();
    let row = format!("{}/Bread", joining.case.task);
    let fits = FitsAsk {
        into: pull(URL),
        branch: BRANCH.to_owned(),
        own: None,
        files: vec!["c.txt".to_owned()],
        lines: Some(1),
        rows: vec![row.parse().expect("a row")],
        because: None,
    };
    let stand_in = StandIn {
        home: joining.case.home.path(),
        tasks: joining.case.folder.root(),
    };
    let sent = Arc::clone(&joining.case.sent);
    stand_in.serve(
        move |asked: Request<Box<RawValue>>| match asked.route.as_str() {
            OpenRoute::NAME => Answer::of(&Vec::<Item>::new()),
            ThroughRoute::NAME => Answer::of(&None::<String>),
            FitsRoute::NAME => {
                let ask: FitsAsk = serde_json::from_str(asked.ask.get()).expect("an ask");
                let why = ask.because.is_none().then_some("both are too large");
                let because = None;
                assert_eq!(FitsAsk { because, ..ask }, fits);
                Answer::of(&why)
            }
            SendRoute::NAME => {
                let one = serde_json::from_str(asked.ask.get()).expect("a message");
                sent.lock().expect("the messages").push(one);
                Answer::of(&sent_to_nobody())
            }
            other => Answer::refused(other),
        },
    );
    let before = joining.theirs();
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert!(
        ran.err.contains("nothing is joined: both are too large")
            && ran.err.contains("--because"),
        "{}",
        ran.err
    );
    assert_eq!(joining.theirs(), before);
    let because = "each build waits for it";
    let ran = joining.joins_with(&["--row", "Bread", "--because", because]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(!ran.out.contains("not checked"), "{}", ran.out);
    assert_ne!(joining.theirs(), before);
    assert!(ran.out.contains(because), "{} {}", ran.out, ran.err);
}

/// Breaks: refuse a large one; push nothing; leave out the piece in the text; tell the author nothing, or by a notice that
/// wakes nobody; leave the row behind; or leave the own request open.
#[test]
fn a_join_puts_the_commits_onto_the_other_branch_and_closes_the_own_request() {
    let why = format!("Why it is. Follows {NEW}\nand {NEW}5");
    let theirs = Listed {
        body: &why,
        additions: 900,
        ..Listed::of(9, Joining::THEIRS, "b.txt")
    };
    let listed = [theirs, Listed::of(31, BRANCH, "c.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.links_for_a_row(NEW);
    let ran = joining.joins();
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(
        ran.out
            .starts_with(&format!("1 commit put onto the branch of {URL}")),
        "{}",
        ran.out
    );
    assert!(ran.out.contains("was not checked"), "{}", ran.out);
    let mut theirs: Vec<String> = joining.theirs().lines().map(str::to_owned).collect();
    theirs.sort();
    assert_eq!(theirs, ["a.txt", "b.txt", "c.txt"]);
    let body =
        fs::read_to_string(joining.case.tools.path().join("body")).expect("the text");
    assert_eq!(
        body,
        format!("{why}\n\n**Joined**\n\n- Keep the order, from {NEW}\n")
    );
    // The request is for no row, and who joins leads the task: they read here what is told of it.
    assert!(
        ran.out.contains("- c.txt") && ran.out.contains(NEW),
        "{}",
        ran.out
    );
    assert_eq!(joining.case.inbox("developer"), [""; 0]);
    assert!(
        ran.out.contains(&format!("{URL} is for Bread too now")),
        "{}",
        ran.out
    );
    let task = joining.case.task();
    assert_eq!(task.rows_of(&pull(URL), Of::Any), ["Bread"]);
    let went = task.went_into.get(&pull(NEW));
    assert_eq!(went, Some(&pull(URL).into()));
    let closed = format!("pr close {NEW} --comment Joined into {URL}.");
    assert!(
        joining.case.gh_calls().contains(&closed),
        "{:?}",
        joining.case.gh_calls()
    );
    let trees = joining.checkout.path().run(&["worktree", "list"]);
    assert_eq!(trees.lines().count(), 1, "{trees}");
}

/// Break: let an author bring commits there from the conversation that was begun for the review of their own request.
#[test]
fn a_join_from_the_conversation_of_its_review_is_refused() -> Result<(), Box<dyn Error>> {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    let case = &joining.case;
    case.hires(&["developer"])?;
    let at: At = "2026-12-17T10:00:00+00:00".parse()?;
    let (session, conversation) = ("local_developer", "claude-developer");
    let began = Change::Began(Began {
        at,
        session: session.to_owned(),
        conversation: conversation.to_owned(),
        empty: true,
    });
    let holds = Change::Holds(Holds {
        at,
        session: session.to_owned(),
        conversation: conversation.to_owned(),
        actions: vec![Action::review("developer", pull(URL).into())],
        begun: true,
        given: Vec::new(),
    });
    let lines = [began.line()?, holds.line()?];
    case.folder
        .store()
        .log(FOLDER, "staff", |_| Ok::<_, StoreError>(lines.to_vec()))?;
    let before = joining.theirs();
    let call = ["pr", "join", URL];
    let ran = case.co("developer", &call, &joining.checkout.path());
    let why = format!("this conversation was begun for the review of {URL}");
    assert!(ran.err.contains(&why), "{}{}", ran.out, ran.err);
    assert_eq!(ran.code, Some(1));
    assert_eq!(joining.theirs(), before);
    Ok(())
}

/// Somebody writes into the text while the join pushes. Breaks: write the line into the text that was read before the push;
/// or write once more while GitHub answers with the text from before the write.
#[test]
fn a_join_keeps_what_others_wrote_into_the_text_while_it_pushed() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    joining.links_for_a_row(URL);
    let tools = joining.case.tools.path();
    let theirs = Listed {
        body: "Why it is.\n\nWords of another part.",
        ..Listed::of(9, Joining::THEIRS, "b.txt")
    };
    let meanwhile = tools.join("meanwhile.json");
    fs::write(&meanwhile, Joining::answer(&[theirs])).expect("their words");
    let path = std::env::var("PATH").expect("a PATH");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = push ]; then mv '{}' '{}'; fi\nPATH='{path}' exec git \"$@\"\n",
        meanwhile.display(),
        tools.join("open.json").display()
    );
    tools.join("git").script(&script).expect("the stand-in git");
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(!meanwhile.exists(), "their words came while it pushed");
    let body = fs::read_to_string(tools.join("body")).expect("the text");
    assert_eq!(
        body,
        format!(
            "Why it is.\n\nWords of another part.\n\n**Joined**\n\n- c.txt, from the branch `{BRANCH}`\n"
        )
    );
    assert_eq!(joining.edits(), 1);
}

/// Another join read the text before this one wrote, and wrote after it. Breaks: write once and look no more; write the
/// line into the text that this one had read; or write again where the line stands.
#[test]
fn a_join_whose_line_another_one_wrote_over_writes_it_beside_theirs() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    joining.links_for_a_row(URL);
    let tools = joining.case.tools.path();
    let other = "Why it is.\n\n**Joined**\n\n- d.txt, from the branch `other`";
    let both = format!("{other}\n- c.txt, from the branch `{BRANCH}`\n");
    joining.others_write(&[other, &both]);
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let body = fs::read_to_string(tools.join("body")).expect("the text");
    assert_eq!(body, both);
    assert_eq!(joining.edits(), 2);
}

/// Breaks: write for as long as others do; or say nothing of a line that is not there.
#[test]
fn a_join_whose_line_is_written_over_each_time_says_so() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    joining.links_for_a_row(URL);
    joining.others_write(&["One.", "Two.", "Three.", "Four."]);
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!(ran.code, Some(0), "the commits stand there: {}", ran.err);
    assert!(
        ran.err.contains("others wrote over it 3 times"),
        "{}",
        ran.err
    );
    assert_eq!(joining.edits(), 3);
}

/// Break: start the gh that edits or closes a request without the empty settings.
#[test]
fn a_join_ends_the_own_request_while_gh_s_login_is_closed() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.case.login_closes();
    let ran = joining.joins();
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let calls = joining.case.gh_calls();
    assert!(
        calls.iter().any(|call| call.starts_with("pr close")),
        "{calls:?}"
    );
}

/// Break: bring the row of a request alone, and the work of a branch without one is told of nowhere.
#[test]
fn a_branch_without_a_request_brings_its_row_along() {
    let joining = Joining::of(
        "b.txt",
        "c.txt",
        &[Listed::of(9, Joining::THEIRS, "b.txt")],
        "OPEN",
    );
    let case = &joining.case;
    joining.plans();
    let ran = joining.joins();
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert!(
        ran.out.contains(&format!("{URL} is for Bread too now")),
        "{}",
        ran.out
    );
    let calls = case.gh_calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("pr close")),
        "{calls:?}"
    );
}

/// Breaks: write the row into the request's own task, or nowhere; move the request's link; or leave a merged one open in
/// the row's task.
#[test]
fn a_row_of_another_task_keeps_the_request_it_went_into() {
    for (state, open) in [("OPEN", true), ("MERGED", false)] {
        let listed = open.then(|| Listed::of(9, Joining::THEIRS, "b.txt"));
        let joining = Joining::of("b.txt", "c.txt", &Vec::from_iter(listed), state);
        let case = &joining.case;
        let other = case.unrouted();
        fs::write(
            case.folder.root().join(&other).join("plan.md"),
            "| task | owner | files it owns | after | state |\n|---|---|---|---|---|\n\
             | Crumb. sweep | dry-team-lead (took; was free (developer)) | c.rs | | open |\n",
        )
        .expect("the plan");
        let ran = joining.joins_with(&["--row", "Crumb"]);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
        assert!(ran.out.contains("is for Crumb too now"), "{}", ran.out);

        let store = case.folder.store();
        let row_s = store.load(&other).expect("the row's task");
        let into: ChangeName = pull(URL).into();
        assert!(row_s.requests_of("Crumb", Of::Work).eq([&into]));
        assert!(row_s.prs.is_empty(), "the request stays with its own task");
        assert_eq!(row_s.merged(&into), !open);
        assert_eq!(
            case.task().rows_of(&into, Of::Any),
            <[String; 0]>::default()
        );
    }
}

/// Breaks: join the change of a row that the owner's stop holds, with a request or without, and it merges with another's;
/// or refuse one that goes on.
#[test]
fn a_change_of_a_held_row_joins_nothing() {
    for own in [true, false] {
        let mut listed = vec![Listed::of(9, Joining::THEIRS, "b.txt")];
        listed.extend(own.then(|| Listed::of(31, BRANCH, "c.txt")));
        let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
        joining.plans();
        if own {
            joining.links_for_a_row(NEW);
        }
        let task = &joining.case.task;
        joining.theirs_goes_on();
        joining.case.holds_but(&["Butter"]);
        let ran = joining.joins();
        assert_ne!(ran.code, Some(0), "{}", ran.out);
        let says =
            format!("row Bread of {task} does not go into {URL}, since all work is held");
        assert!(ran.err.contains(&says), "{}", ran.err);
        assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());

        joining.case.holds_but(&["Butter", "Bread"]);
        let ran = joining.joins();
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    }
}

/// A request that names no row merges by itself in no stop, so it goes into no other one either. Breaks: let a change
/// through whose request is for no row, or one that has neither a request nor a row.
#[test]
fn a_change_for_no_row_joins_nothing_while_work_is_held() {
    for own in [true, false] {
        let mut listed = vec![Listed::of(9, Joining::THEIRS, "b.txt")];
        listed.extend(own.then(|| Listed::of(31, BRANCH, "c.txt")));
        let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
        let task = &joining.case.task;
        if own {
            let linked = PrLinked {
                url: pull(NEW).into(),
                author: String::new(),
            };
            joining
                .case
                .folder
                .append(task, &session("local_team-lead"), linked.into(), None)
                .expect("the link");
        }
        joining.theirs_goes_on();
        joining.case.holds_but(&["Butter"]);
        let ran = joining.joins();
        assert_ne!(ran.code, Some(0), "{}", ran.out);
        let who = match own {
            true => format!("{NEW} is for no row that goes on"),
            false => "this branch is for no open row of yours".to_owned(),
        };
        let says = format!("{who}, so it does not go into {URL}, since all work is held");
        assert!(ran.err.contains(&says), "{}", ran.err);
        assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());
    }
}

/// Break: pass over `--row` where the branch has a request, and its caller believes that the row went along.
#[test]
fn a_row_named_beside_a_request_is_refused_with_the_rows_it_brings() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.links_for_a_row(NEW);
    let ran = joining.joins_with(&["--row", "Butter"]);
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    assert!(
        ran.err
            .contains(&format!("this one has {NEW}: it brings Bread.")),
        "{}",
        ran.err
    );
    assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());
}

/// Break: join a request that mends a red run.
#[test]
fn a_request_that_mends_a_red_run_takes_nothing_in() {
    let theirs = Listed {
        body: "Mends: https://github.com/ada/company/actions/runs/7",
        ..Listed::of(9, Joining::THEIRS, "b.txt")
    };
    let joining = Joining::of("b.txt", "c.txt", &[theirs], "OPEN");
    let ran = joining.joins();
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    assert!(ran.err.contains("takes nothing in"), "{}", ran.err);
    assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());
}

/// Break: join a request with a grave finding open, which no reader of the other one would see.
#[test]
fn a_request_with_a_grave_finding_open_is_not_joined() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.links_for_a_row(NEW);
    let judged = Verdict {
        subject: subject(NEW).into(),
        findings: vec![Tags {
            place: "c.txt:1".into(),
            severity: Some(Severity::Medium),
            mend: None,
            goes_out: None,
            trigger: Trigger::Realistic,
            fix: Fix::Small,
            rule: "none".into(),
            text: "The oven stays on.".to_owned(),
        }],
        ..verdict_of("developer", co_core::Decision::Approve)
    };
    let (peer, task) = (session("local_peer"), &joining.case.task);
    joining
        .case
        .folder
        .append(task, &peer, judged.into(), None)
        .expect("the verdict");
    let ran = joining.joins();
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    let says = format!("nothing is joined: {NEW} has 1 open finding");
    assert!(ran.err.contains(&says), "{}", ran.err);
    assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());
}

/// The team lead, and then the request's author, bring the branch of the other one. Breaks: refuse their row; or let a member
/// who is neither name it.
#[test]
fn a_join_is_for_the_row_of_the_member_whose_branch_goes_in() {
    for (key, row, goes) in [
        ("team-lead", "Butter", true),
        ("developer", "Bread", true),
        ("peer", "Bread", false),
    ] {
        let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
        let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
        joining.plans();
        let call = ["pr", "join", URL, "--row", row];
        let ran = joining.case.co(key, &call, &joining.checkout.path());
        assert_eq!(ran.code == Some(0), goes, "{key}: {}{}", ran.out, ran.err);
        let into: ChangeName = pull(URL).into();
        let task = joining.case.task();
        let rows = task.rows_of(&into, Of::Any);
        assert_eq!(rows.contains(&row.to_owned()), goes, "{key}: {rows:?}");
    }
}

/// Break: take the caller's own row for a branch that stands in the clone of another member.
#[test]
fn a_join_from_another_member_s_clone_asks_for_its_row() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    let work = Home::at(joining.case.home.path()).work();
    let clone = work.join("dry-developer/co");
    let parent = clone.parent().expect("a folder");
    fs::create_dir_all(parent).expect("the member's folder");
    fs::rename(joining.checkout.path(), &clone).expect("their clone");
    let ran = joining.case.co("team-lead", &["pr", "join", URL], &clone);
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    let says = "this folder is dry-developer's: run it again with `--row` for each row that the branch is for, of Butter";
    assert!(ran.err.contains(says), "{}", ran.err);
    assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());
}

/// Breaks: take the caller's only row for the branch of a member whose rows are all done, or who is on no task; or ask for one
/// in a folder that is no member's, or in the clone of the caller, who is on no task.
#[test]
fn a_join_from_the_clone_of_a_member_without_a_row_asks_for_one() {
    for (key, folder, asks, rows) in [
        ("team-lead", "dry-developer", true, &[][..]),
        ("team-lead", "dry-baker", true, &[]),
        ("team-lead", "tries", false, &["Bread"]),
        ("baker", "dry-baker", false, &[]),
    ] {
        let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
        let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
        joining.plans();
        joining
            .case
            .hires(&["developer", "baker"])
            .expect("the staff");
        let plan = joining.case.folder.root().join(&joining.case.task);
        let plan = plan.join("plan.md");
        let text = fs::read_to_string(&plan).expect("the plan");
        let done = text.replace("b.rs | | open", "b.rs | | done");
        assert_ne!(done, text);
        fs::write(&plan, done).expect("the plan");
        let work = Home::at(joining.case.home.path()).work().join(folder);
        fs::create_dir_all(&work).expect("the folder");
        let clone = work.join("co");
        fs::rename(joining.checkout.path(), &clone).expect("the clone");
        let ran = joining.case.co(key, &["pr", "join", URL], &clone);
        let says = format!("this folder is {folder}'s, who has no open row in");
        assert_eq!(
            ran.err.contains(&says),
            asks,
            "{key}, {folder}: {}",
            ran.err
        );
        assert_eq!(ran.code != Some(0), asks, "{key}, {folder}: {}", ran.err);
        let into: ChangeName = pull(URL).into();
        let is_for = joining.case.task().rows_of(&into, Of::Any).to_vec();
        assert_eq!(is_for, rows, "{key}, {folder}");
    }
}

/// Break: join a request that no open task of ours links, such as a person's, and it holds commits nobody asked for.
#[test]
fn a_request_no_member_goes_on_with_takes_nothing_in() {
    let joining = Joining::of(
        "b.txt",
        "c.txt",
        &[Listed::of(31, "stranger", "b.txt")],
        "OPEN",
    );
    let ran =
        joining
            .case
            .co("team-lead", &["pr", "join", NEW], &joining.checkout.path());
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    assert!(ran.err.contains("takes nothing in"), "{}", ran.err);
    assert_eq!(joining.theirs().lines().count(), 2);
}

/// Break: close the own request without a look whether the other still takes commits in.
#[test]
fn a_join_into_a_request_that_merged_meanwhile_leaves_the_own_one_open() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "MERGED");
    let ran = joining.joins();
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    assert!(
        ran.err.contains("your own request stays as it was"),
        "{}",
        ran.err
    );
    let calls = joining.case.gh_calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("pr close")),
        "{calls:?}"
    );
}

/// Breaks: refuse a merged request, or record nothing, and the row's owner stays at work on it for good; or push or write
/// to GitHub.
#[test]
fn a_merged_request_is_for_the_rows_named_too_and_nothing_else_moves() {
    let joining = Joining::of("b.txt", "c.txt", &[], "MERGED");
    joining.plans();
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert_eq!(ran.out, format!("{URL} merged and is for Bread too now\n"));
    assert_eq!(joining.case.task().rows_of(&pull(URL), Of::Any), ["Bread"]);
    assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());
    let calls = joining.case.gh_calls();
    let writes =
        |call: &String| call.starts_with("pr edit") || call.starts_with("pr close");
    assert!(!calls.iter().any(writes), "{calls:?}");
}

/// Breaks: record the row of somebody else, a row of a request that did not merge, or one of a request that no task links; or refuse one without `--row` and leave out what to run.
#[test]
fn a_request_that_is_not_open_is_for_no_row_but_an_own_one_of_a_linked_merge() {
    let cases = [
        (
            "MERGED",
            URL,
            &["--row", "Butter"][..],
            "Butter is no open row of yours",
        ),
        ("CLOSED", URL, &["--row", "Bread"], "is not open"),
        ("MERGED", NEW, &["--row", "Bread"], "no task links"),
        ("MERGED", URL, &[], "--row <row>"),
    ];
    for (state, url, more, says) in cases {
        let joining = Joining::of("b.txt", "c.txt", &[], state);
        joining.plans();
        let before = joining.case.task().rows_of(&pull(url), Of::Any).to_vec();
        let call = [&["pr", "join", url], more].concat();
        let ran = joining
            .case
            .co("team-lead", &call, &joining.checkout.path());
        assert_ne!(ran.code, Some(0), "{state} {more:?}: {}", ran.out);
        assert!(ran.err.contains(says), "{state} {more:?}: {}", ran.err);
        assert_eq!(
            joining.case.task().rows_of(&pull(url), Of::Any),
            before,
            "{state} {more:?}"
        );
    }
}

/// Break: say GitHub's error alone, and nobody knows that the commits are there and what is left to do.
#[test]
fn a_join_whose_last_look_fails_says_what_stands_and_what_is_left() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "NO SUCH STATE");
    let ran = joining.joins();
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    assert!(joining.theirs().contains("c.txt"), "{}", joining.theirs());
    let says = [
        format!("your commits stand on the branch of {URL}"),
        format!("the notice and the end of {NEW}"),
    ];
    assert!(
        says.iter().all(|part| ran.err.contains(part)),
        "{}",
        ran.err
    );
    let calls = joining.case.gh_calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("pr close")),
        "{calls:?}"
    );
}

/// A push is checked first, by a run that reads the folder it came from. Breaks: push from the folder that goes with the
/// join; write the text before the commits stand there; name none of them in the text once they do; or leave a row that it
/// found by itself out of the call that ends it.
#[test]
fn a_join_whose_push_is_checked_first_is_ended_by_the_next_one() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    joining.links_for_a_row(URL);
    let tools = joining.case.tools.path();
    let (git, asked) = (tools.join("git"), tools.join("asked"));
    let path = std::env::var("PATH").expect("a PATH");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = push ]; then pwd -P > '{asked}'; echo \"$4\" >> '{asked}'; echo 'co: not pushed yet: \
         run 7 checks it' >&2; exit 75; fi\nPATH='{path}' exec git \"$@\"\n",
        asked = asked.display()
    );
    git.script(&script).expect("the stand-in git");
    let ran = joining.joins_with(&["--because", "both are small"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(75), ""), "{}", ran.out);
    for part in ["run 7 checks it", "1 commit for the branch"] {
        assert!(ran.out.contains(part), "{part}: {}", ran.out);
    }
    let call = ran.out.lines().last().expect("the call that ends it");
    let more = call.strip_prefix(&format!("co pr join {URL} "));
    let more = shlex::split(more.expect(call)).expect("words");
    assert_eq!(more, ["--row", "Bread", "--because", "both are small"]);
    let body = tools.join("body");
    assert!(!body.exists(), "nothing is written yet");
    let asked = fs::read_to_string(&asked).expect("the push");
    let (from, sends) = asked.trim().split_once('\n').expect("its folder and words");
    let folder = joining.checkout.path();
    let own = folder.canonicalize().expect("the clone");
    assert_eq!(Path::new(from), own);

    fs::remove_file(&git).expect("the own git again");
    folder.run(&["push", "--quiet", "origin", sends]);
    let ran = joining.joins_with(&Vec::from_iter(more.iter().map(String::as_str)));
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let line = format!("**Joined**\n\n- c.txt, from the branch `{BRANCH}`\n");
    let body = fs::read_to_string(&body).expect("the text");
    assert!(body.ends_with(&line), "{body}");
}

/// Breaks: hide what the push said of its checks; leave out how a call that is cut off is ended; or write over what the author
/// wrote in the text during the checks.
#[test]
fn a_join_waits_for_the_checks_of_its_push_and_ends_in_the_same_call() {
    let listed = [Listed {
        body: "An old text",
        ..Listed::of(9, Joining::THEIRS, "b.txt")
    }];
    let joining = Joining::of("b.txt", "Cargo.toml", &listed, "OPEN");
    joining.plans();
    joining.once_pushed("sed -i.old 's/An old text/A newer text/'");
    let ran = joining.joins_with(&["--row", "Bread"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let again = format!("co pr join {URL} --row Bread");
    let parts = [
        &again,
        "**Pushed: all of it**",
        "1 commit put onto the branch of",
    ];
    let places = parts.map(|part| ran.out.find(part));
    assert!(places.is_sorted() && places[0].is_some(), "{}", ran.out);
    let body = fs::read_to_string(joining.case.tools.path().join("body"));
    let body = body.expect("the text");
    assert!(body.starts_with("A newer text\n"), "{body}");
    assert_eq!(joining.theirs().lines().count(), 3, "{}", joining.theirs());
}

/// Break: remove the branch of a join whose push still waits for its checks, which read the commit from there.
#[test]
fn a_join_whose_push_waits_keeps_its_branch() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    let path = std::env::var("PATH").expect("a PATH");
    let git = format!(
        "#!/bin/sh\n[ \"$1\" = push ] && exit {QUEUED}\nPATH='{path}' exec git \"$@\"\n"
    );
    let stands_in = joining.case.tools.path().join("git");
    stands_in.script(&git).expect("the stand-in git");
    let ran = joining.joins();
    assert_eq!(ran.code, Some(QUEUED.into()), "{}", ran.err);
    let held = format!("refs/heads/co-join/{}", pull(URL).number);
    let head = joining.checkout.path().run(&["rev-parse", &held]);
    assert!(ran.out.contains(head.trim()), "{}", ran.out);
}

/// Breaks: leave the branch of a join whose push is over; or remove that of another join whose push goes on.
#[test]
fn a_join_that_goes_on_removes_the_branch_of_what_was_pushed() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    let folder = joining.checkout.path();
    let held = format!("refs/heads/co-join/{}", pull(URL).number);
    let goes_on_with = |commit: &str| {
        folder.run(&["update-ref", &held, commit]);
        let ran = joining.joins();
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
        folder.run(&["for-each-ref", "--format=%(refname)", &held])
    };
    goes_on_with("main");
    let pushed = joining.origin.path().run(&["rev-parse", Joining::THEIRS]);
    assert_eq!(goes_on_with(pushed.trim()).trim(), "");
    folder.run(&["checkout", "--quiet", "-b", "other"]);
    joining.checkout.commit("d.txt", "other\n");
    let other = folder.head();
    folder.run(&["checkout", "--quiet", BRANCH]);
    assert_eq!(goes_on_with(&other).trim(), held);
}

/// Break: end a join with an error of git while the checks of its push go on, or wait for a message about one without checks.
#[test]
fn a_join_that_waited_too_long_for_checks_is_ended_by_the_next_one() {
    let late = || {
        Err(RunError::Timeout {
            program: "git".to_owned(),
            deadline: Duration::from_secs(9),
        })
    };
    let waits = Reached::of(late(), true).expect("the checks go on");
    let Reached::Waits(said) = waits else {
        panic!("{waits:?}");
    };
    assert!(said.contains("waited 9s"), "{said}");
    Reached::of(late(), false).expect_err("nothing goes on");
}

/// Break: write the text as it was read before the checks into a request that the list has no more.
#[test]
fn a_join_whose_request_left_the_list_during_the_checks_writes_nothing() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "Cargo.toml"),
    ];
    let joining = Joining::of("b.txt", "Cargo.toml", &listed, "OPEN");
    joining
        .once_pushed(r#"echo '{"data":{"repository":{"pullRequests":{"nodes":[]}}}}' >"#);
    let ran = joining.joins();
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    assert!(ran.err.contains("is open no more"), "{}", ran.err);
    let calls = joining.case.gh_calls();
    let writes =
        |call: &String| call.starts_with("pr edit") || call.starts_with("pr close");
    assert!(!calls.iter().any(writes), "{calls:?}");
}

/// Breaks: open a request to its reviewers while the commits of a push to its branch are checked, or let one to another branch
/// hold it.
#[test]
fn a_request_stays_a_draft_while_a_push_to_its_branch_is_checked() {
    let joining = Joining::of("b.txt", "c.txt", &[], "OPEN");
    let _other = joining.pushes_to("another");
    let theirs = joining.pushes_to(Joining::THEIRS);
    let ready = || {
        let call = ["gh-app", "gh", "pr", "ready", URL];
        joining
            .case
            .co("developer", &call, &joining.checkout.path())
    };
    let said = ready().err;
    let id = theirs.id();
    let says =
        format!("{URL} stays a draft: run {id} of ada still checks a push to its branch");
    assert!(said.contains(&says), "{said}");
    drop(theirs);
    let said = ready().err;
    assert!(!said.contains("still checks a push"), "{said}");
}

/// Breaks: put a join in the place of a push to that branch which is still being checked; refuse it in place of waiting;
/// join into the branch as it was before that push; or let one to another branch hold it.
#[test]
fn a_join_waits_for_the_push_to_that_branch_that_is_being_checked() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    joining.plans();
    let _other = joining.pushes_to("another");
    let theirs = joining.pushes_to(Joining::THEIRS);
    let before = joining.theirs();
    let folder = joining.checkout.path();
    let call = ["pr", "join", URL, "--row", "Bread"];
    let call = joining.case.call("team-lead", &call, &folder);
    let ran = joining.case.waited(call, theirs, || {
        assert_eq!(joining.theirs(), before);
        let pushed = Checkout::on("main");
        let other = pushed.path();
        let origin = joining.origin.path().display().to_string();
        other.run(&["fetch", "--quiet", &origin, Joining::THEIRS]);
        other.run(&["checkout", "--quiet", "-B", "main", "FETCH_HEAD"]);
        pushed.commit("d.txt", "later\n");
        let to = format!("main:{}", Joining::THEIRS);
        other.run(&["push", "--quiet", &origin, &to]);
    });
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let theirs = joining.theirs();
    for subject in ["c.txt", "d.txt"] {
        assert!(theirs.lines().any(|line| line == subject), "{theirs}");
    }
}

/// Breaks: refuse a caller without a row once the commits stand there, or go on where the branch brought nothing.
#[test]
fn a_join_for_no_row_goes_on_with_what_its_branch_brought() {
    let listed = [Listed::of(9, Joining::THEIRS, "b.txt")];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    let folder = joining.checkout.path();
    folder.run(&[
        "push",
        "--quiet",
        "origin",
        &format!("+{BRANCH}:{}", Joining::THEIRS),
    ]);
    let ran = joining.joins();
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let body = joining.case.tools.path().join("body");
    let text = fs::read_to_string(&body).expect("the text");
    assert!(text.contains("- c.txt, from the branch"), "{text}");
    fs::remove_file(&body).expect("the text goes");
    folder.run(&["checkout", "--quiet", "-b", "empty", "main"]);
    let ran = joining.joins();
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert!(
        ran.err.contains("has every commit of this folder's branch"),
        "{}",
        ran.err
    );
    assert!(!body.exists(), "nothing is written");
}

/// Break: refuse the second run, as the other branch has the commits by then, and the own request stays open for good.
#[test]
fn a_join_that_broke_off_after_its_push_is_ended_by_the_next_one() {
    let listed = [
        Listed::of(9, Joining::THEIRS, "b.txt"),
        Listed::of(31, BRANCH, "c.txt"),
    ];
    let joining = Joining::of("b.txt", "c.txt", &listed, "OPEN");
    let gh = joining.case.tools.path().join("gh");
    let script = gh.text().expect("the stand-in gh");
    let broken = script.replace("\"pr view \"*) echo", "\"pr view \"*) exit 1; echo");
    assert_ne!(script, broken);
    gh.stand_in(&broken).expect("one that does not answer");
    assert_ne!(joining.joins().code, Some(0));
    assert_eq!(joining.theirs().lines().count(), 3, "the push went through");
    gh.stand_in(&script).expect("one that answers");
    let ran = joining.joins();
    let calls = joining.case.gh_calls();
    assert!(
        calls.iter().any(|call| call.starts_with("pr close")),
        "{} {calls:?}",
        ran.err
    );
}

/// Breaks: push what conflicts, leave the folder it was tried in behind, or name a file as git puts it in quotes.
#[test]
fn a_join_that_conflicts_pushes_nothing_and_names_the_files() {
    let joining = Joining::of(
        "clé.txt",
        "clé.txt",
        &[Listed::of(9, Joining::THEIRS, "clé.txt")],
        "OPEN",
    );
    let ran = joining.joins();
    assert_ne!(ran.code, Some(0), "{}", ran.out);
    assert!(ran.err.contains("the same lines of clé.txt"), "{}", ran.err);
    assert_eq!(joining.theirs().lines().count(), 2, "{}", joining.theirs());
    assert!(joining.case.inbox("team-lead").is_empty());
    let trees = joining.checkout.path().run(&["worktree", "list"]);
    assert_eq!(trees.lines().count(), 1, "{trees}");
}

/// Break: hand `gh pr ready --undo` to gh where the daemon has no place for one more draft.
#[test]
fn a_ready_request_goes_back_to_a_draft_only_where_one_more_may_be() {
    let joining = Joining::of("b.txt", "c.txt", &[], "OPEN");
    let home = short_home();
    let stand_in = StandIn {
        home: home.path(),
        tasks: joining.case.folder.root(),
    };
    let asks = Arc::new(AtomicUsize::new(0));
    let asked_before = Arc::clone(&asks);
    stand_in.serve(move |asked: Request<NewDraft>| {
        assert_eq!(asked.route, NoDraftRoute::NAME);
        assert_eq!(asked.ask, NewDraft::Back(pull(URL)));
        let first = asked_before.fetch_add(1, Ordering::Relaxed) == 0;
        Answer::of(&first.then(|| "There are three.".to_owned()))
    });
    let case = Case {
        home,
        ..joining.case
    };
    let undo = ["gh-app", "gh", "pr", "ready", "--undo=1", URL];
    let ran = case.co("developer", &undo, &joining.checkout.path());
    assert!(ran.err.contains("There are three."), "{}", ran.err);
    assert_ne!(ran.code, Some(0));
    // gh itself is not run: the stand-in's home has no key of an App, which is asked for once a call may pass.
    let ran = case.co("developer", &undo, &joining.checkout.path());
    assert!(ran.err.contains("no App token"), "{}", ran.err);
    assert_eq!(asks.load(Ordering::Relaxed), 2);
}

/// The stand-in for `gh` asks the daemon before it opens one. Breaks: ask about a draft not at all; leave out the text; or
/// read the changed files or the branch from another folder than the call's; name a file as git quotes it, or a renamed one by its
/// old name; or count the lines of some files alone.
#[test]
fn a_further_request_is_opened_once_the_daemon_finds_no_crowd() {
    let joining = Joining::of("b.txt", "c.txt", &[], "OPEN");
    joining.checkout.path().run(&["fetch", "--quiet", "origin"]);
    joining.checkout.path().holds_origins("main", "main");
    let odd = "gr\u{fc}n \"1\".txt";
    joining.checkout.commit(odd, "one\ntwo\n");
    for renames in [
        &["mv", "a.txt", "moved.txt"][..],
        &["commit", "--quiet", "-m", "a name"],
    ] {
        joining.checkout.path().run(renames);
    }
    let at = |name: &str| {
        joining
            .checkout
            .path()
            .run(&["rev-parse", name])
            .trim()
            .to_owned()
    };
    let branch = joining.checkout.path().run(&["branch", "--show-current"]);
    let stands = (branch.trim().to_owned(), at("HEAD"));
    let home = short_home();
    let stand_in = StandIn {
        home: home.path(),
        tasks: joining.case.folder.root(),
    };
    stand_in.serve(move |asked: Request<CrowdAsk>| {
        assert_eq!(asked.route, CrowdRoute::NAME);
        let CrowdAsk {
            own,
            files,
            lines,
            text,
            tip,
            draft,
            ..
        } = asked.ask;
        let changed = ["c.txt", odd, "moved.txt"].map(str::to_owned);
        assert_eq!((own, files), (None, changed.to_vec()));
        assert_eq!(lines, Some(3));
        assert_eq!(
            tip.map(|tip| (tip.branch, tip.head.to_string())),
            Some(stands.clone())
        );
        let refused = format!("There are five. A draft: {draft}.");
        Answer::of(&(!text.contains("Mends:")).then_some(refused))
    });
    let case = Case {
        home,
        ..joining.case
    };
    let opens = |more: &[&str]| {
        let call = [
            "gh-app", "gh", "pr", "create", "--title", "x", "-R", REPO, "--body",
        ];
        let call = [&call, more].concat();
        case.co("developer", &call, &joining.checkout.path())
    };
    for (more, says) in [
        (&["Why it is."][..], "A draft: false."),
        (&["Why it is.", "--draft"], "A draft: true."),
    ] {
        let ran = opens(more);
        assert!(ran.err.contains(says), "{}", ran.err);
    }
    // gh itself is not run: the stand-in's home has no key of an App, which is asked for once a call may pass.
    let ran = opens(&["Mends: main is red"]);
    assert!(
        ran.err.contains("no App token") && !ran.err.contains("not looked at"),
        "{}",
        ran.err
    );
}

/// The open requests are counted from any folder, and a closed one that is opened again is one more. Breaks: let a call go on
/// from a folder that is no clone; let `gh pr reopen` or `gh pr revert` go on; or count what was closed as a draft for one that is ready, or
/// leave out its text or its branch.
#[test]
fn one_more_is_counted_outside_a_clone_and_when_it_is_opened_again() {
    let joining = Joining::of("b.txt", "c.txt", &[], "CLOSED");
    let gh = joining.case.tools.path().join("gh");
    let script = gh.text().expect("the stand-in gh");
    let text = r#"{"created_at":"2026-12-17T09:00:00Z","body":"Why it was closed"}"#;
    let told = format!("in\n*/issues/*) echo '{text}' ;;\n\"pr view");
    let with_text = script.replacen("in\n\"pr view", &told, 1);
    assert_ne!(with_text, script);
    gh.stand_in(&with_text).expect("the stand-in gh");
    let home = short_home();
    let stand_in = StandIn {
        home: home.path(),
        tasks: joining.case.folder.root(),
    };
    stand_in.serve(|asked: Request<CrowdAsk>| {
        let ask = asked.ask;
        assert_eq!((ask.own, ask.files), (None, Vec::new()));
        let branch = ask.tip.map(|tip| tip.branch);
        let (draft, text) = (ask.draft, ask.text);
        Answer::of(&Some(format!(
            "There are three. A draft: {draft}. On {branch:?}: {text}."
        )))
    });
    let case = Case {
        home,
        ..joining.case
    };
    let nowhere = TempDir::new().expect("a folder that is no clone");
    let create = [
        "gh-app",
        "gh",
        "pr",
        "create",
        "--draft",
        "--title",
        "x",
        "-R",
        REPO,
        "--body",
        "Why it is",
    ];
    let reopen = ["gh-app", "gh", "pr", "reopen", URL, "-R", REPO];
    let revert = ["gh-app", "gh", "pr", "revert", URL, "--draft", "-R", REPO];
    for (call, says) in [
        (
            &create[..],
            "There are three. A draft: true. On None: Why it is.",
        ),
        (
            &reopen,
            "There are three. A draft: false. On Some(\"theirs\"): Why it was closed.",
        ),
        (&revert, "There are three. A draft: true. On None: ."),
    ] {
        let ran = case.co("developer", call, nowhere.path());
        assert!(ran.err.contains(says), "{call:?}: {}", ran.err);
    }

    let closed_draft = with_text.replacen(r#""isDraft":false"#, r#""isDraft":true"#, 1);
    assert_ne!(closed_draft, with_text);
    gh.stand_in(&closed_draft).expect("the stand-in gh");
    let ran = case.co("developer", &reopen, nowhere.path());
    assert!(ran.err.contains("A draft: true. On Some"), "{}", ran.err);
}

/// What the shim asks the daemon at `gh pr ready`.
#[derive(Deserialize)]
#[serde(untagged)]
enum ReadyAsk {
    Lint(LintAsk),
    Turn(turns::Head),
    Crowd(Box<CrowdAsk>),
}

/// What the lint of a function's place says of a change whose `a/c.rs` it did not read, for `gap`.
fn missed(gap: Gap) -> Linted {
    let mut linted = Linted::default();
    let lint = "free-function".parse().expect("a lint's name");
    linted.miss(lint, "a/c.rs", gap);
    linted
}

/// Breaks: refuse a draft that is not built before the daemon hears of it, so that its author asks again; or leave out
/// that its build is what it waits for.
#[test]
fn a_draft_that_is_not_built_is_put_in_line() {
    let joining = Joining::of("b.txt", "c.txt", &[], "OPEN");
    let home = short_home();
    let stand_in = StandIn {
        home: home.path(),
        tasks: joining.case.folder.root(),
    };
    stand_in.serve(move |asked: Request<ReadyAsk>| match asked.ask {
        ReadyAsk::Lint(ask) => {
            assert!(URL.contains(ask.repo.as_str()), "{}", ask.repo);
            Answer::of(&missed(Gap::NotYet("its build has not come".to_owned())))
        }
        ReadyAsk::Turn(of) => {
            assert_eq!(of.name.to_string(), URL);
            Answer::of(&Some(Wait {
                begun: false,
                before: 0,
                takes: Some(SignedDuration::ZERO),
                own: None,
            }))
        }
        ReadyAsk::Crowd(ask) => {
            assert!(ask.unbuilt);
            assert_eq!(ask.own.map(|own| own.to_string()), Some(URL.to_owned()));
            Answer::of(&Some("It waits in line"))
        }
    });
    let case = Case {
        home,
        ..joining.case
    };
    let (case, _company) = case.refusing();
    let call = ["gh-app", "gh", "pr", "ready", URL];
    let said = case.co("developer", &call, &joining.checkout.path()).err;
    assert!(
        said.contains(
            "stays a draft: the lints did not read `a/c.rs`: its build has not come; its build is next. It waits in line"
        ),
        "{said}"
    );
}

/// Breaks: pass the lint by at `gh pr ready`; pass a head whose build is on its way, or keep how long it takes to itself; let one through whose file
/// a lint can't read, or name the way past it where the change is why; or refuse where the daemon has
/// no word of it.
#[test]
fn a_request_that_adds_a_free_function_for_a_type_stays_a_draft() {
    let joining = Joining::of("b.txt", "c.txt", &[], "OPEN");
    let head = joining.checkout.path().head();
    let home = short_home();
    let stand_in = StandIn {
        home: home.path(),
        tasks: joining.case.folder.root(),
    };
    let lint: LintName = "free-function".parse().expect("a lint's name");
    let mut answers = vec![
        Linted {
            looks: [(lint.clone(), BTreeMap::new())].into(),
            finds: vec![Found {
                lint,
                file: "a/b.rs".to_owned(),
                find: Find {
                    line: 2,
                    key: "fn next".to_owned(),
                    says: "fn next belongs on Row".to_owned(),
                },
            }],
            ..Linted::default()
        },
        missed(Gap::NotYet("its build has not come".to_owned())),
        missed(Gap::Tool("a crate can't be fetched".to_owned())),
        missed(Gap::Base("a type is missing there".to_owned())),
        missed(Gap::Author("it does not read".to_owned())),
    ]
    .into_iter();
    let wait = Wait {
        begun: false,
        before: 2,
        takes: Some(SignedDuration::from_secs(8 * 60)),
        own: None,
    };
    stand_in.serve(move |asked: Request<Box<RawValue>>| {
        let ask = asked.ask.get();
        if asked.route == TurnRoute::NAME {
            let of: turns::Head = serde_json::from_str(ask).expect("a head");
            assert_eq!(
                (of.name.to_string().as_str(), of.sha.as_str()),
                (URL, &*head)
            );
            return Answer::of(&Some(&wait));
        }
        if asked.route != LintRoute::NAME {
            return Answer::refused("no word");
        }
        let change: LintAsk = serde_json::from_str(ask).expect("a change");
        assert_eq!(change.head.as_str(), head);
        answers
            .next()
            .map_or_else(|| Answer::refused("no word"), |answer| Answer::of(&answer))
    });
    let case = Case {
        home,
        ..joining.case
    };
    let (case, _company) = case.refusing();
    let ready = || {
        let call = ["gh-app", "gh", "pr", "ready", URL];
        case.co("developer", &call, &joining.checkout.path()).err
    };
    let held = "stays a draft: the lints refuse:\n- free-function, a/b.rs:2: fn next belongs on Row\n\
                Where a lint is wrong,";
    let said = ready();
    assert!(said.contains(held), "{said}");
    let said = ready();
    assert!(
        said.contains("stays a draft: the lints did not read `a/c.rs`")
            && said.contains("not come; 2 builds stand before its own and take about 8 minutes. Send the command again once"),
        "{said}"
    );
    for why in ["a crate can't be fetched", "a type is missing there"] {
        let said = ready();
        assert!(
            said.contains("stays a draft: the lints did not read `a/c.rs`: ")
                && said.contains(why)
                && said.contains("`co pr pass")
                && said.contains("Then run `gh pr ready"),
            "{said}"
        );
    }
    let said = ready();
    assert!(
        said.contains("the lints did not read `a/c.rs`: it does not read")
            && !said.contains("co pr pass"),
        "{said}"
    );
    let said = ready();
    assert!(
        said.contains("did not look at it") && said.contains("no App token"),
        "{said}"
    );
}

/// Break: refuse a draft for a file that its team lead let pass.
#[test]
fn a_file_let_pass_keeps_no_draft() {
    let joining = Joining::of("b.txt", "c.txt", &[], "OPEN");
    joining.links_for_a_row(URL);
    let home = short_home();
    let stand_in = StandIn {
        home: home.path(),
        tasks: joining.case.folder.root(),
    };
    stand_in.serve(|asked: Request<Box<RawValue>>| {
        match asked.route == LintRoute::NAME {
            true => Answer::of(&missed(Gap::Tool("a crate can't be fetched".to_owned()))),
            false => Answer::refused("no word"),
        }
    });
    let case = Case {
        home,
        ..joining.case
    };
    let (case, _company) = case.refusing();
    let is_kept = || {
        let call = ["gh-app", "gh", "pr", "ready", URL];
        let said = case.co("developer", &call, &joining.checkout.path()).err;
        said.contains("the lints did not read `a/c.rs`")
    };
    assert!(is_kept());
    let lints = ["free-function".to_owned()].into();
    let passed = LintsPassed {
        url: pull(URL).into(),
        sha: None,
        files: UnreadFiles([("a/c.rs".to_owned(), lints)].into()),
        because: "the crate comes tomorrow".to_owned(),
    };
    let lead = session("local_team-lead");
    case.folder
        .append(&case.task, &lead, passed.into(), None)
        .expect("a pass");
    assert!(!is_kept());
}

/// Breaks: say that the tool keeps no file of a request from outside, so that its team lead can let none pass; or let it pass
/// at each later push too.
#[test]
fn a_team_lead_lets_a_file_of_a_stranger_s_request_pass() {
    let (case, _company) = Case::alone().refusing();
    case.linked(NEW);
    let stranger = Author {
        login: "stranger",
        is_bot: false,
    };
    case.gh_by(&"a".repeat(40), &"b".repeat(40), &stranger);
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(|asked: Request<Box<RawValue>>| {
        match asked.route == LintRoute::NAME {
            true => Answer::of(&Linted {
                origin: Origin::Outside,
                ..missed(Gap::Tool("a crate can't be fetched".to_owned()))
            }),
            false => Answer::of(&Vec::<Item>::new()),
        }
    });
    let why = "the crate comes tomorrow";
    let call = ["pr", "pass", NEW, "--file", "a/c.rs", "--because", why];
    let ran = case.co("team-lead", &call, case.home.path());
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let waits = format!("{NEW} waits no longer for a/c.rs by free-function\n");
    assert_eq!(ran.out, waits);
    let tasks = case.folder.store().tasks().expect("the tasks");
    let passes = |head: &str| {
        let head = head.repeat(40).parse().expect("a commit");
        let passed = tasks.lints_passed(&pull(NEW), &head);
        passed.0.contains_key("a/c.rs")
    };
    assert!(passes("a") && !passes("c"), "at this commit alone");
}

/// A change of `developer` that no pull request shows, and the review that approves it.
struct Unshown<'c> {
    case: &'c Case,
    checkout: Checkout,
    head: String,
    review: String,
}

impl Case {
    fn unshown(&self) -> Unshown<'_> {
        let checkout = Checkout::on("main");
        checkout.commit("a.txt", "one\n");
        let origin = format!("https://github.com/{REPO}");
        checkout.path().run(&["remote", "add", "origin", &origin]);
        self.unshown_in(checkout)
    }

    /// It in `checkout`, which stands on the main branch of its origin.
    fn unshown_in(&self, checkout: Checkout) -> Unshown<'_> {
        let at = checkout.path();
        at.run(&["switch", "-q", "-c", BRANCH]);
        at.holds_origins("main", "main");
        let head = checkout.commit("b.txt", "two\n");
        self.gh(&head, &"b".repeat(40));
        let said = self.tools.path().join("text.md");
        fs::write(&said, "The brakes hold on a wet road.\n").expect("the text");
        let said = said.display().to_string();
        let words = ["change", "open", &self.task, "--body-file", &said];
        let ran = self.co("developer", &words, &at);
        assert!(
            ran.out
                .contains("It needs the approve of: developer, team-lead."),
            "{}{}",
            ran.out,
            ran.err
        );
        let review = self.tools.path().join("review.json");
        let held = r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "the brakes", "held": true, "why": "tried", "shown": ["a.rs:1"]}]}"#;
        fs::write(&review, held).expect("a review");
        Unshown {
            case: self,
            checkout,
            head,
            review: review.display().to_string(),
        }
    }
}

impl Unshown<'_> {
    /// Who was told so far that every review is in, once `key` approved.
    fn heard_after(&self, key: &str) -> Vec<String> {
        let task = &self.case.task;
        let words = [
            "verdict",
            task,
            "C-0001",
            "--sha",
            &self.head,
            "--findings",
            &self.review,
        ];
        let ran = self.case.co(key, &words, &self.checkout.path());
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.out, ran.err);
        let in_now = format!("{task}: every review of C-0001 is in.");
        let sent = self.case.sent.lock().expect("the messages");
        let told = sent.iter().filter(|outgoing| outgoing.text == in_now);
        told.map(|outgoing| outgoing.address.clone()).collect()
    }
}

/// Breaks: end the turn with a verdict that was refused, or let it go on after one that was recorded; or end it without the
/// option.
#[test]
fn a_verdict_that_is_recorded_can_end_the_turn() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    let change = case.unshown();
    let conversation: Conversation = "claude-developer".parse()?;
    let lines = Lines::of(&Home::at(case.home.path()));
    let is_last = || lines.take_last(&conversation, Timestamp::UNIX_EPOCH);
    let at = change.checkout.path();
    let verdict = |sha: &str, more: &[&str]| {
        let review = ["--findings", &change.review];
        let words = ["verdict", &case.task, "C-0001", "--sha", sha];
        case.co("developer", &[&words, &review[..], more].concat(), &at)
    };
    let refused = verdict(&"b".repeat(40), &["--last"]);
    assert_ne!(refused.code, Some(0), "{}", refused.out);
    assert!(!is_last()?, "it was refused");
    let recorded = verdict(&change.head, &["--last"]);
    assert_eq!(recorded.code, Some(0), "{}{}", recorded.out, recorded.err);
    assert!(is_last()?, "it is recorded: {}", recorded.out);
    let recorded = verdict(&change.head, &[]);
    assert!(!is_last()?, "{}{}", recorded.out, recorded.err);
    Ok(())
}

/// Breaks: keep the option to the commands of a request; or end the turn with a command that failed.
#[test]
fn any_command_that_went_through_can_end_the_turn() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    let conversation: Conversation = "claude-developer".parse()?;
    let lines = Lines::of(&Home::at(case.home.path()));
    let is_last = || lines.take_last(&conversation, Timestamp::UNIX_EPOCH);
    let at = case.home.path();
    let listed = |more: &[&str]| {
        case.co(
            "developer",
            &[&["decision", "list", &case.task], more].concat(),
            at,
        )
    };
    let plain = listed(&[]);
    assert_eq!(plain.code, Some(0), "{}{}", plain.out, plain.err);
    assert!(!is_last()?, "nobody called it the last act");
    let last = listed(&["--last"]);
    assert_eq!(last.code, Some(0), "{}{}", last.out, last.err);
    assert!(is_last()?, "the turn goes on");
    let failed = case.co("developer", &["decision", "list", "T-9999", "--last"], at);
    assert_ne!(failed.code, Some(0), "{}", failed.out);
    assert!(!is_last()?, "it failed");
    Ok(())
}

/// A shell goes on past a command that failed and ends with the code of the last one. Breaks: end the turn over a refusal, a
/// command line that does not read, or an answer that asks for more, and nobody reads it.
#[test]
fn a_last_act_behind_a_command_that_asks_for_more_ends_no_turn()
-> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.linked(NEW);
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let conversation: Conversation = "claude-developer".parse()?;
    let lines = Lines::of(&Home::at(case.home.path()));
    let co = |words: &[&str]| case.co("developer", words, &checkout.path());
    let ends = || -> Result<bool, Box<dyn Error>> {
        let last = co(&["decision", "list", &case.task, "--last"]);
        assert_eq!(last.code, Some(0), "{}{}", last.out, last.err);
        Ok(lines.take_last(&conversation, Timestamp::UNIX_EPOCH)?)
    };
    for (first, passes) in [
        (&["decision", "list", "T-9999"][..], false),
        (&["decision", "lst"], false),
        (&["pr", "link", &case.task, NEW], true),
    ] {
        let ran = co(first);
        assert_eq!(ran.code == Some(0), passes, "{}{}", ran.out, ran.err);
        assert!(!ends()?, "{first:?}");
        assert!(ends()?, "a later call is held by nothing of it");
    }
    Ok(())
}

/// Breaks: end the turn behind messages that the call marked read, or behind the questions on a request, and nobody reads them.
#[test]
fn no_turn_ends_with_what_its_member_has_yet_to_act_on() -> Result<(), Box<dyn Error>> {
    let read_on = |line: &str| -> Result<bool, clap::Error> {
        Ok(Cli::try_parse_from(line.split(' '))?.is_read_on())
    };
    assert!(read_on("co msg inbox --last")?);
    assert!(!read_on("co msg taken M-74001 --last")?);
    assert!(!read_on(&format!("co pr hand {NEW} --last"))?);
    let case = Case::new();
    case.linked(NEW);
    let checkout = Checkout::on(BRANCH);
    let head = checkout.commit("a.txt", "one\n");
    case.gh(&head, &"b".repeat(40));
    let words = ["pr", "link", &case.task, NEW, "--last"];
    let ran = case.co("developer", &words, &checkout.path());
    assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
    let conversation: Conversation = "claude-developer".parse()?;
    let lines = Lines::of(&Home::at(case.home.path()));
    assert!(!lines.take_last(&conversation, Timestamp::UNIX_EPOCH)?);
    Ok(())
}

/// Breaks: tell at each approve, complete or not; or write to the author by name where the change is for no row.
#[test]
fn the_lead_hears_once_when_the_last_review_of_a_branch_is_in() {
    let case = Case::new();
    let change = case.unshown();
    assert_eq!(change.heard_after("developer"), [""; 0]);
    assert_eq!(change.heard_after("team-lead"), [""; 0]);
    assert_eq!(change.heard_after("peer"), ["local_team-lead"]);
}

/// Breaks: go by the merge gate alone, and the lead is sent to a command that refuses them; look for the changed files at a pull
/// request, which a branch has none of; name a member to ask where the owner did not say yes; or tell the lead, who reads it, to
/// ask themselves, as the author would have to.
#[test]
fn the_word_that_every_review_is_in_says_who_merges_by_the_table()
-> Result<(), Box<dyn Error>> {
    let table = Build::compiled().text("approvals.toml")?;
    let merger = "[gate.merge.merger]\n";
    assert!(table.contains(merger), "{table}");
    for (by, ending) in [
        ("company", "merges it."),
        ("manager", "merges it, for a manager of {id} alone. "),
        ("owner", "merges it once "),
    ] {
        let row = format!("{merger}\"this.computer/shop\" = \"{by}\"\n");
        let (case, company) =
            Case::new().set("approvals.toml", &table.replacen(merger, &row, 1))?;
        let place = "[[repository]]\nname = \"this.computer/shop\"\ncheckout = \"shop\"\nmain = \"main\"\n\n[owner]";
        let settings = settings("company").replacen("[owner]", place, 1);
        fs::write(company.path().join("bin/co-test.toml"), settings)?;
        let shop = case.home.path().join("shop");
        fs::create_dir(&shop)?;
        shop.init("main");
        fs::write(shop.join("a.txt"), "one\n")?;
        shop.commit_paths(&["a.txt"], "a.txt");
        let adds = ["task", "repos", &case.task, "add", "this.computer/shop"];
        let ran = case.co("manager", &adds, &shop);
        assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
        let clone = Checkout::on("main");
        let origin = shop.display().to_string();
        clone.path().run(&["remote", "add", "origin", &origin]);
        clone.path().run(&["pull", "-q", "origin", "main"]);
        let change = case.unshown_in(clone);
        for key in ["developer", "team-lead", "peer"] {
            change.heard_after(key);
        }
        let id = &case.task;
        let begins = format!(
            "{id}: every review of C-0001 is in. `co change merge C-0001` {}",
            ending.replace("{id}", id)
        );
        let sent = case.sent.lock().expect("the messages");
        let texts: Vec<&str> = sent.iter().map(|one| one.text.as_str()).collect();
        let word = texts.iter().find(|text| text.starts_with(&begins));
        let word = word.ok_or_else(|| format!("{by}: {texts:#?}"))?;
        assert_eq!(by == "manager", word.contains("for a manager"), "{word}");
        assert!(by != "owner" || !word.contains("ask "), "{word}");
    }
    Ok(())
}

/// Break: tell nobody where the author left while the task's lead and manager rest.
#[test]
fn the_managers_hear_of_the_last_review_while_nobody_of_the_task_is_at_work()
-> Result<(), Box<dyn Error>> {
    let case = Case::new();
    let change = case.unshown();
    change.heard_after("developer");
    change.heard_after("team-lead");
    case.folder.store().log(
        FOLDER,
        "staff",
        |_| Ok::<_, StoreError>(nobody_at_work()),
    )?;
    assert_eq!(change.heard_after("peer"), [MANAGER]);
    Ok(())
}

/// Breaks: tell a manager outside the task of the command alone, which refuses them; name one who left the staff, or a role that
/// does not merge; or send them to one at rest while another who merges is at work.
#[test]
fn a_manager_outside_the_task_reads_who_merges_its_change() -> Result<(), Box<dyn Error>>
{
    let case = Case::new();
    let id = &case.task;
    let store = case.folder.store();
    let staff = [
        hired(NOON, "local_manager", "dry-manager", "manager"),
        fired(NOON, "dry-manager"),
        hired(NOON, "local_team-lead", "dry-team-lead", "team-lead"),
        Change::Rest(rest("dry-team-lead", NOON)).line()?,
        hired(NOON, "local_developer", "dry-dev", "developer"),
    ];
    store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(staff.to_vec()))?;
    let (task, roster) = (store.load(id)?, Roster::of(store)?);
    let gone = roster.gone(&Build::compiled().limits()?);
    let change = "C-0001".parse()?;
    let told = |to, owners: &[&'static str]| {
        let told = ReviewsIn {
            task: &task,
            change: &change,
            to,
            owners: owners.to_vec(),
            whose: Some(Ruling::Company),
            merges_here: true,
            roster: &roster,
            gone: &gone,
        };
        told.to_string()
    };
    let merges =
        format!("{id}: every review of C-0001 is in. `co change merge C-0001` merges it");
    let owners = ["team-lead", "manager"];
    let author = told("local_developer", &owners);
    let refused = format!("{merges}, for a team-lead or manager of {id} alone. ");
    assert!(author.starts_with(&refused), "{author}");
    let may = told("local_developer", &["developer"]);
    assert_eq!(may, format!("{merges}."));
    assert_eq!(
        told(MANAGER, &owners),
        format!(
            "{merges}, for a team-lead or manager of {id} alone, and nobody who leads {id} is at work. `co staff rest dry-team-lead --end` \
             brings dry-team-lead back: then ask dry-team-lead to merge it. A manager joins {id} by taking a row that is \
             free for one: `co take {id} <row>`."
        )
    );
    let at_work = told(MANAGER, &["team-lead", "developer"]);
    assert!(
        at_work.ends_with(" dry-dev may and is at work: ask dry-dev to merge it."),
        "{at_work}"
    );
    Ok(())
}

/// A change starts where its branch left the main branch that `origin` names, so commits that a local `main` holds alone are
/// read with it. Breaks: look for the local one first; or for `origin/main` before the one that `origin` names.
#[test]
fn a_change_holds_the_commits_that_origin_lacks() {
    let case = Case::new();
    let checkout = Checkout::on("main");
    let at = checkout.path();
    checkout.commit("a.txt", "one\n");
    at.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let base = checkout.commit("a.txt", "two\n");
    at.run(&["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    let trunk = "refs/remotes/origin/trunk";
    at.run(&["symbolic-ref", "refs/remotes/origin/HEAD", trunk]);
    checkout.commit("own.txt", "mine\n");
    at.run(&["switch", "-q", "-c", BRANCH]);
    let origin = format!("https://github.com/{REPO}");
    at.run(&["remote", "add", "origin", &origin]);
    checkout.commit("b.txt", "two\n");
    let said = case.tools.path().join("text.md");
    fs::write(&said, "The brakes hold on a wet road.\n").expect("the text");
    let said = said.display().to_string();
    let words = ["change", "open", &case.task, "--body-file", &said];
    let ran = case.co("developer", &words, &at);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let read = case.co("team-lead", &["pr", "diff", "C-0001"], &at).out;
    let sides = format!("merge base: {base}\nfiles:\nb.txt\nown.txt\n");
    assert!(read.contains(&sides), "{read}");
}

/// A change is opened, judged and approved with no request and no question to GitHub, and a link takes its verdicts over.
/// Breaks: take an approve at another commit than its head; ask GitHub for a number; print all of it, or nothing of what it
/// is for, to who read it before; or link the request beside the change.
#[test]
fn a_branch_is_reviewed_as_a_change_before_a_request_shows_it() {
    let case = Case::new();
    let checkout = Checkout::on("main");
    checkout.commit("a.txt", "one\n");
    let at = checkout.path();
    at.run(&["switch", "-q", "-c", BRANCH]);
    let origin = format!("https://github.com/{REPO}");
    at.run(&["remote", "add", "origin", &origin]);
    at.holds_origins("main", "main");
    // Longer than what is added to it later, so that this is read alone.
    let text = "two\n".repeat(400);
    let first = checkout.commit("b.txt", &text);
    case.gh(&first, &"b".repeat(40));
    let said = case.tools.path().join("text.md");
    fs::write(&said, "The brakes hold on a wet road.\n").expect("the text");
    let said = said.display().to_string();
    let open = || {
        let words = ["change", "open", &case.task, "--body-file", &said];
        case.co("developer", &words, &at)
    };

    let ran = open();
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let named = format!("C-0001 is branch {BRANCH} at {}.\n", &first[..7]);
    assert!(ran.out.starts_with(&named), "{}", ran.out);
    assert!(ran.out.contains("It needs the approve of: "), "{}", ran.out);

    let review = case.tools.path().join("review.json");
    let held = r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "the brakes", "held": true, "why": "tried", "shown": ["a.rs:1"]}]}"#;
    fs::write(&review, held).expect("a review");
    let review = review.display().to_string();
    let judge = |sha: &str, given: &[&str]| {
        let words = ["verdict", &case.task, "C-0001", "--sha", sha];
        case.co("team-lead", &[&words[..], given].concat(), &at)
    };
    let approve = |sha: &str| judge(sha, &["--findings", &review]);
    let untyped = judge(&first, &["approve"]);
    let shows = "(`co pr diff C-0001` prints the change)";
    assert!(untyped.err.contains(shows), "{}", untyped.err);
    let read = |given: &[&str]| {
        let words = [&["pr", "diff", "C-0001"], given].concat();
        let ran = case.co("team-lead", &words, &at);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
        ran.out
    };
    let whole = read(&[]);
    let from = at.run(&["rev-parse", "main"]);
    let from = from.trim();
    let sides = format!(
        "base: the main branch {from}\nhead: {first}\nmerge base: {from}\nfiles:\nb.txt\n"
    );
    assert!(whole.contains(&sides), "{whole}");
    assert!(whole.contains("\n+two\n"), "{whole}");
    assert!(
        whole.starts_with("you read it as team-lead; files: 1, "),
        "{whole}"
    );
    let ran = approve(&first);
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.out, ran.err);
    let second = checkout.commit("b.txt", &format!("{text}three\n"));
    let ran = open();
    let moved = format!(
        "C-0001, branch {BRANCH}, stands at {} now, no longer at {}: it is read again there.\n",
        &second[..7],
        &first[..7]
    );
    assert!(ran.out.starts_with(&moved), "{}\n{}", ran.out, ran.err);
    let old = approve(&first);
    assert_eq!(old.code, Some(1), "{}", old.out);
    assert!(old.err.contains(&second[..7]), "{}", old.err);
    let since = read(&["--since"]);
    assert!(since.contains(&format!("since: {first}, ")), "{since}");
    assert!(
        since.contains(" two\n+three\n") && !since.contains("+two"),
        "{since}"
    );
    let ran = approve(&second);
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.out, ran.err);
    let ran = case.co("team-lead", &["pr", "diff", "C-0002"], &at);
    assert!(
        ran.err.contains("C-0002 is no change of any task."),
        "{}",
        ran.err
    );
    assert_eq!(case.gh_calls(), Vec::<String>::new());

    let ours = Author {
        login: APP_LOGIN,
        is_bot: true,
    };
    case.gh_by(&second, &"b".repeat(40), &ours);
    let ran = case.co("developer", &["pr", "link", &case.task, NEW], &at);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let shown = format!("{NEW} shows C-0001 from now on: ");
    assert!(ran.out.starts_with(&shown), "{}", ran.out);
    let task = case.task();
    let decided = task.thread(&pull(NEW).subject());
    let decided: Vec<_> = decided.iter().filter_map(|entry| entry.verdict()).collect();
    assert_eq!(decided.len(), 2);
}
