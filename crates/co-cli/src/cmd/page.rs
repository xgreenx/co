//! `co page`: the server of the owner's page, and what a manager does at its door: who gets in, who is signed in, which
//! proofs are on the owner's list, and closing the page.

use std::{
    env,
    fmt,
    fs,
    io::Write,
    process::ExitCode,
    sync::{
        Arc,
        mpsc,
    },
    thread,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Refusal,
    System,
    Way,
    daemon::{
        Daemon,
        ask,
    },
};
use co_messages::{
    door::{
        BrowserHere,
        CloseRoute,
        EnrollRoute,
        Enrolled,
        EntryCode,
        ReopenRoute,
        SignedIn,
        SignedInRoute,
        TakeNewRoute,
        TakeOffRoute,
    },
    queue::QueueCheck,
};
use co_shown::{
    Line,
    ProxyHeaders,
    Site,
    Speech,
};
use co_web::{
    PageAddress,
    PageSocket,
    Server,
    Tried,
    WebPage,
};

use secret::PageSecretAt;

use super::{
    listening::Listening,
    msg::{
        ANSWER,
        Print as _,
    },
    update::live::LiveArgs,
};
use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::update::Job,
};

pub mod secret;

/// `co page`.
#[derive(Debug, Args)]
pub struct PageArgs {
    /// What a manager does at its door; without one, it serves the page.
    #[command(subcommand)]
    act: Option<PageAct>,
}

/// What stands beside the server.
#[derive(Debug, Subcommand)]
pub enum PageAct {
    /// What a manager asks the daemon.
    #[command(flatten)]
    Door(PageCommand),
    /// Take the page's secret at a provider from the owner, who types it in a terminal; nothing shows it.
    Secret(PageSecretAt),
    /// Ask the page as its owner, a stranger and the open internet would, and print who got in. It exits 0 where only
    /// the owner did, and no data came out.
    #[command(name = "door")]
    Entries(PageEntries),
    /// Bring the page's newest checked commit live, as far as its approvals allow; run it again to go on.
    Live(LiveArgs),
}

/// `co page door`.
#[derive(Debug, Args)]
pub struct PageEntries {
    /// Ask at the page's address too, through the proxy.
    #[arg(long)]
    address: bool,
}

/// `co page`'s subcommands at the page's door.
#[derive(Debug, Subcommand)]
pub enum PageCommand {
    /// Print the owner's proofs and the browsers that signed in with them.
    List,
    /// Open the page for new proofs for ten minutes; the owner asked you to.
    TakeNew,
    /// Put the proofs behind a code on the owner's list; the owner typed the code into your session.
    Add(PageAdd),
    /// Take a proof off the list; each browser that showed it is signed out.
    TakeOff(PageTakeOff),
    /// End every sign-in, and answer nobody on the internet until the owner opens the page again.
    Close,
    /// Open the page again; the owner typed the code of the closing into your session.
    Reopen,
}

/// `co page add`.
#[derive(Debug, Args)]
pub struct PageAdd {
    /// The code the page shows, as `K7P4-Q2MX`.
    pub code: EntryCode,
}

/// `co page take-off`.
#[derive(Debug, Args)]
pub struct PageTakeOff {
    /// The proof's number on the list.
    pub number: u32,
}

impl Command for PageArgs {
    /// The server waits on no one's queue: launchd starts it.
    fn queue(&self) -> QueueCheck {
        match self.act {
            None
            | Some(
                PageAct::Door(PageCommand::List)
                | PageAct::Secret(_)
                | PageAct::Entries(_),
            ) => QueueCheck::Read,
            Some(PageAct::Live(_)) => QueueCheck::Forward,
            Some(_) => QueueCheck::Resolve,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self.act {
            None => ctx.company.page(),
            Some(PageAct::Secret(at)) => at.keep(ctx.company.home()?, ctx.out),
            Some(PageAct::Live(live)) => live.run(ctx),
            Some(PageAct::Entries(entries)) => entries.look(ctx),
            Some(PageAct::Door(act)) => act.answer(ctx.company.daemon()?, ctx.out),
        }
    }
}

impl PageEntries {
    /// Asks the page and prints what each got.
    fn look(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let refused =
            |why: &dyn fmt::Display| Refusal::new(format!("co page door: {why}"));
        let build = ctx.company.build();
        let site = Site::of(build).map_err(|e| refused(&e))?.ok_or_else(|| {
            refused(&"page.toml has no [site], so the page has no owner")
        })?;
        let proxy = ProxyHeaders::of(build).map_err(|e| refused(&e))?.ok_or_else(|| {
            refused(&"page.toml has no [proxy]: name there the headers that the proxy before the page writes")
        })?;
        let sockets = ctx.company.page_sockets()?;
        let mut tried = Vec::new();
        for way in [Way::Inside, Way::Internet] {
            if let Some(socket) = sockets.at(way) {
                tried.extend(PageSocket(socket.clone()).entries(way, &site, &proxy));
            }
        }
        if self.address {
            let runner = &System::default();
            let (site, proxy) = (&site, &proxy);
            tried.extend(
                PageAddress {
                    site,
                    proxy,
                    runner,
                }
                .entries(),
            );
        }
        for one in &tried {
            ctx.out.print(format_args!("{one}\n"))?;
        }
        Ok(if tried.iter().all(Tried::is_right) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        })
    }
}

impl PageCommand {
    /// Asks `daemon` and prints what it answers on `out`.
    pub fn answer(
        self,
        daemon: &dyn Daemon,
        out: &mut dyn Write,
    ) -> Result<ExitCode, Refusal> {
        match self {
            PageCommand::List => {
                out.print(List(&ask::<SignedInRoute>(daemon, &(), ANSWER)?))?
            }
            PageCommand::TakeNew => {
                let until = ask::<TakeNewRoute>(daemon, &(), ANSWER)?;
                out.print(format_args!(
                    "the page takes new proofs at /door/new until {until}\n"
                ))?;
            }
            PageCommand::Add(PageAdd { code }) => {
                out.print(Added(&ask::<EnrollRoute>(daemon, &code, ANSWER)?))?
            }
            PageCommand::TakeOff(PageTakeOff { number }) => {
                let off = ask::<TakeOffRoute>(daemon, &number, ANSWER)?;
                out.print(format_args!("off the list: {off}\n"))?;
            }
            PageCommand::Close => {
                let closed = ask::<CloseRoute>(daemon, &(), ANSWER)?;
                out.print(format_args!(
                    "closed to the internet since {}, and every sign-in ended\nit opens once the owner types {} into \
                     your session and you run co page reopen\n",
                    closed.since, closed.code
                ))?;
            }
            PageCommand::Reopen => {
                ask::<ReopenRoute>(daemon, &(), ANSWER)?;
                out.print("open to the internet again\n")?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// The list and the browsers as `co page list` prints them.
struct List<'a>(&'a SignedIn);

impl fmt::Display for List<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let SignedIn {
            proofs,
            browsers,
            closed,
        } = self.0;
        if let Some(closed) = closed {
            writeln!(
                f,
                "closed to the internet since {}: it opens once the owner types {}",
                closed.since, closed.code
            )?;
        }
        if proofs.is_empty() {
            writeln!(f, "no proof is on the owner's list")?;
        }
        for proof in proofs {
            writeln!(f, "- {proof}, since {}", proof.since)?;
        }
        for BrowserHere {
            browser,
            knock,
            way,
            showed,
            used,
            is_in,
        } in browsers
        {
            let stands = if *is_in { "signed in" } else { "known" };
            let showed: Vec<String> = showed.iter().map(ToString::to_string).collect();
            let here = format!(
                "{stands}: {knock}, since {}, last used {used}, with {}",
                browser.since,
                showed.join(" and ")
            );
            writeln!(f, "- {}", way.tell(&here))?;
        }
        Ok(())
    }
}

/// What `co page add` prints: each new proof, with what its account is called.
struct Added<'a>(&'a Enrolled);

impl fmt::Display for Added<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Enrolled { added, knock } = self.0;
        if added.is_empty() {
            writeln!(f, "nothing new: all of it was on the list")?;
        }
        for (listed, called) in added {
            let called = called.as_ref().map(Line::to_string);
            writeln!(
                f,
                "on the list: {listed}{}",
                called
                    .map(|called| format!(", {called}"))
                    .unwrap_or_default()
            )?;
        }
        writeln!(
            f,
            "brought by {knock}\ntell the owner all of it now: what is not theirs comes off with co page take-off"
        )
    }
}

impl Company<'_> {
    /// Serves the owner's page until accepting fails, on a socket beside the daemon's, and on another for whoever comes over
    /// the internet where the settings name an address there.
    fn page(&self) -> Result<ExitCode, Refusal> {
        let refused = |why: &dyn fmt::Display| Refusal::new(format!("co page: {why}"));
        Job::Page.begin(self.build());
        let site = Site::of(self.build())
            .map_err(|e| refused(&e))?
            .ok_or_else(|| {
                refused(&"page.toml has no [site], so nobody is the page's owner")
            })?;
        let (hosts, sockets) = (site.hosts(), self.page_sockets()?);
        let program = env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(|e| refused(&e))?;
        let page = WebPage::of_program(&program).map_err(|e| refused(&e))?;
        if page.is_none() {
            let beside = WebPage::beside(&program);
            tracing::warn!(beside = %beside.display(), "co page: no page stands there, so a browser gets answers alone");
        }
        let mut doors = Vec::new();
        for way in [Way::Inside, Way::Internet] {
            let Some((host, socket)) = hosts.at(way).zip(sockets.at(way)) else {
                continue;
            };
            let listening = Listening {
                command: "co page",
                another: "another server",
                socket: socket.clone(),
            };
            doors.push((way, listening.bind_private()?));
            tracing::info!(%host, socket = %socket.display(), "co page: listening");
        }
        let speech = Speech::of(self.build()).map_err(|e| refused(&e))?;
        let server = Arc::new(Server::new(
            site,
            page,
            self.socket()?.clone(),
            self.owners_files()?,
            speech,
        ));
        let (ends, ended) = mpsc::channel();
        for (way, listener) in doors {
            let (server, ends) = (Arc::clone(&server), ends.clone());
            let serve = move || drop(ends.send(server.serve(way, &listener)));
            let serves = thread::Builder::new().name("page".to_owned()).spawn(serve);
            serves.map_err(|e| refused(&e))?;
        }
        // Where one door ends, so does the command: launchd starts both anew.
        drop(ends);
        let stopped = ended.recv().map_err(|e| refused(&e))?;
        Err(refused(&stopped))
    }
}
