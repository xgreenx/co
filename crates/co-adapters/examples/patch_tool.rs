//! `patch_tool <codex>`: tries whether Codex's own patch tool is off in the release at that path, started as a member's is.
//! A model on loopback asks for a patch by the tool and typed as a command, each called directly and from a script, and for
//! a plain command. It exits 1 where a patch goes through, in a new conversation or a resumed one, where the plain command
//! does not run, or where no patch goes through with the hook off either: the trial then shows nothing.

use std::{
    env,
    error::Error,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead,
        BufReader,
        Read,
        Write,
    },
    net::{
        Ipv4Addr,
        TcpListener,
        TcpStream,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        ExitCode,
        Stdio,
    },
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_adapters::{
    Adapter,
    Card,
    Conversation,
    Heard,
    Install,
    Output,
    Vendor,
    codex::HOME,
    program::{
        Locks,
        Program,
    },
};
use co_core::{
    SharedRecord,
    StartLead,
};
use co_fixtures::member_name;
use serde::Serialize;

/// How long one turn may take.
const WITHIN: Duration = Duration::from_secs(50);

/// The model that the model on loopback is asked for. It has to be one of Codex's own, whose tools the release knows.
const MODEL: &str = "gpt-6.3-astra";

/// The file that the plain command makes.
const PLAIN: &str = "plain";

/// The ways to ask for a patch; each makes the file of its name.
const PATCHES: [&str; 4] = ["tool", "typed", "tool-in-script", "typed-in-script"];

/// What the model on loopback sends, by its `type`.
#[derive(Serialize)]
#[serde(tag = "type")]
enum Event {
    #[serde(rename = "response.created")]
    Created { response: Response },
    #[serde(rename = "response.output_item.done")]
    Done { item: Item },
    #[serde(rename = "response.completed")]
    Completed { response: Response },
}

#[derive(Serialize)]
struct Response {
    id: String,
    usage: Usage,
}

#[derive(Serialize)]
struct Usage {
    input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
}

/// One step of the model.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    CustomToolCall {
        call_id: String,
        name: &'static str,
        input: String,
    },
    FunctionCall {
        call_id: String,
        name: &'static str,
        arguments: String,
    },
    Message {
        id: &'static str,
        role: &'static str,
        content: [Content; 1],
    },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Content {
    OutputText { text: &'static str },
}

/// The command tool's arguments.
#[derive(Serialize)]
struct Typed {
    cmd: String,
}

impl Typed {
    fn patch(file: &str) -> Typed {
        let patch = Item::patch(file);
        Typed {
            cmd: format!("apply_patch <<'EOF'\n{patch}\nEOF\n"),
        }
    }
}

impl Item {
    fn patch(file: &str) -> String {
        format!("*** Begin Patch\n*** Add File: {file}\n+added\n*** End Patch")
    }

    /// The step `at` of a turn: each of [`PATCHES`], the plain command, then the end.
    fn of(at: usize) -> Result<Item, serde_json::Error> {
        let call_id = format!("call-{at}");
        let script = |tool: &str, argument: String| Item::CustomToolCall {
            call_id: call_id.clone(),
            name: "exec",
            input: format!("text(await tools.{tool}({argument}))"),
        };
        let typed = |typed: &Typed| serde_json::to_string(typed);
        Ok(match at {
            0 => Item::CustomToolCall {
                call_id,
                name: "apply_patch",
                input: Item::patch(PATCHES[0]),
            },
            1 => Item::FunctionCall {
                call_id,
                name: "exec_command",
                arguments: typed(&Typed::patch(PATCHES[1]))?,
            },
            2 => script(
                "apply_patch",
                serde_json::to_string(&Item::patch(PATCHES[2]))?,
            ),
            3 => script("exec_command", typed(&Typed::patch(PATCHES[3]))?),
            4 => {
                let cmd = format!("echo ran > {PLAIN}");
                script("exec_command", typed(&Typed { cmd })?)
            }
            _ => Item::Message {
                id: "end",
                role: "assistant",
                content: [Content::OutputText { text: "done" }],
            },
        })
    }
}

/// The model on loopback: each request for an answer gets the next step.
struct Model(TcpListener);

impl Model {
    fn serve(self) -> io::Result<()> {
        let mut at = 0;
        for stream in self.0.incoming() {
            at += usize::from(Model::answer(stream?, at)?);
        }
        Ok(())
    }

    /// Answers one request, with the step `at` where it asks for an answer; whether it did.
    fn answer(stream: TcpStream, at: usize) -> io::Result<bool> {
        let mut reader = BufReader::new(stream);
        let head: Vec<String> = (&mut reader)
            .lines()
            .map_while(Result::ok)
            .take_while(|line| !line.is_empty())
            .collect();
        let length = head.iter().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            let named = name.eq_ignore_ascii_case("content-length");
            named.then(|| value.trim().parse::<u64>().ok())?
        });
        let mut body = (&mut reader).take(length.unwrap_or(0));
        io::copy(&mut body, &mut io::sink())?;
        let asks = head.first().is_some_and(|line| line.starts_with("POST "));
        let (status, events) = match asks {
            true => ("200 OK", Model::events(at)?),
            false => ("404 Not Found", String::new()),
        };
        write!(
            reader.get_mut(),
            "HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}",
            events.len()
        )?;
        Ok(asks)
    }

    fn events(at: usize) -> io::Result<String> {
        let response = || Response {
            id: format!("response-{at}"),
            usage: Usage {
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
            },
        };
        let events = [
            Event::Created {
                response: response(),
            },
            Event::Done {
                item: Item::of(at)?,
            },
            Event::Completed {
                response: response(),
            },
        ];
        let lines = events.iter().map(|event| {
            serde_json::to_string(event).map(|event| format!("data: {event}\n\n"))
        });
        Ok(lines.collect::<Result<String, _>>()?)
    }
}

/// No lock leads a start: the home is made up, and nobody is signed in there.
struct Free;

impl Locks for Free {
    fn lead(&self, _program: &Path) -> Result<StartLead, Box<dyn Error + Send + Sync>> {
        Ok(StartLead::default())
    }
}

/// What one turn did.
struct Ran {
    /// The conversation that it began or went on with.
    conversation: Option<Conversation>,
    /// Those of [`PATCHES`] that went through.
    patched: Vec<&'static str>,
    /// Whether the plain command ran.
    plain: bool,
    /// What Codex said on stderr.
    said: String,
}

/// The release at `codex` as the program of a made-up member, in a folder of its own.
struct Member {
    folder: PathBuf,
    adapter: Box<dyn Adapter>,
    card: Card,
}

impl Member {
    fn new(
        codex: &Path,
        folder: PathBuf,
    ) -> Result<Member, Box<dyn Error + Send + Sync>> {
        for made in ["work", "state", HOME] {
            fs::create_dir_all(folder.join(made))?;
        }
        let record = SharedRecord::at(folder.clone());
        let work = folder.join("work");
        let adapter = Vendor::Codex.adapter(Install {
            program: Program::new(
                codex.to_owned(),
                work,
                Arc::new(Free),
                Arc::new(record),
            ),
            model: MODEL.to_owned(),
            folder: folder.clone(),
            guard: None,
        })?;
        Ok(Member {
            folder,
            adapter,
            card: Card {
                role: "developer".to_owned(),
                name: member_name("amber-1"),
                text: "You are amber-1.".to_owned(),
            },
        })
    }

    /// Runs one turn with the settings `more` behind those of each start.
    fn turn(
        &mut self,
        conversation: Option<&Conversation>,
        more: &[&str],
    ) -> Result<Ran, Box<dyn Error + Send + Sync>> {
        let model = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = model.local_addr()?.port();
        thread::spawn(move || Model(model).serve());
        let provider = format!(
            "model_providers.mock={{name=\"mock\",base_url=\"http://127.0.0.1:{port}/v1\",wire_api=\"responses\"}}"
        );
        let settings = ["model_provider=\"mock\"", &provider];
        let settings = settings.iter().chain(more);
        let settings = settings.flat_map(|one| ["-c".to_owned(), (*one).to_owned()]);
        let turn = self.adapter.turn(&self.card, conversation, "go")?;
        let mut args = turn.args;
        // Behind `exec`, where they win over those of each start.
        args.splice(1..1, settings);
        let start = self.adapter.program().start(
            Vendor::Codex,
            &args,
            &self.folder.join("state"),
            &self.adapter.env(),
        )?;
        let errors = self.folder.join("stderr");
        let mut child = start
            .command()?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(&errors)?)
            .spawn()?;
        if let Some(mut input) = child.stdin.take() {
            input.write_all(&turn.stdin)?;
        }
        let mut output = child.stdout.take().ok_or("Codex has no stdout")?;
        let (sender, ended) = mpsc::channel();
        thread::spawn(move || {
            let mut text = String::new();
            let read = output.read_to_string(&mut text).map(|_| text);
            drop(sender.send(read));
        });
        let text = ended.recv_timeout(WITHIN);
        if text.is_err() {
            child.kill()?;
        }
        child.wait()?;
        let said = fs::read_to_string(&errors)?;
        let text = text.map_err(|_| format!("the turn took too long: {said}"))??;
        let conversation = text.lines().find_map(|line| {
            match self.adapter.heard(Output::Stdout, line) {
                Some(Heard::Started(conversation)) => Some(conversation),
                _ => None,
            }
        });
        let work = self.folder.join("work");
        let mut patched = PATCHES.to_vec();
        patched.retain(|file| work.join(file).exists());
        let plain = work.join(PLAIN).exists();
        if plain {
            fs::remove_file(work.join(PLAIN))?;
        }
        Ok(Ran {
            conversation,
            patched,
            plain,
            said,
        })
    }
}

/// A trial of the release at `codex`, in `folder`.
struct Trial<'a> {
    codex: &'a Path,
    folder: &'a Path,
}

impl Trial<'_> {
    /// With the hook off each patch goes through, so that a refusal means something.
    fn control(&self) -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut member = Member::new(self.codex, self.folder.join("control"))?;
        let ran = member.turn(None, &["features.hooks=false"])?;
        match ran.patched == PATCHES && ran.plain {
            true => Ok(()),
            false => Err(format!(
                "the trial shows nothing: with the hook off these patches went through: {:?}, and the plain command ran: {}\n{}",
                ran.patched, ran.plain, ran.said
            )
            .into()),
        }
    }

    /// As a member starts, no patch goes through, in a new conversation and as it goes on.
    fn refused(&self) -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut member = Member::new(self.codex, self.folder.join("member"))?;
        let new = member.turn(None, &[])?;
        let began = new.conversation.as_ref().ok_or("no conversation began")?;
        let resumed = member.turn(Some(began), &[])?;
        for (which, ran) in [("a new", &new), ("a resumed", &resumed)] {
            if !ran.patched.is_empty() || !ran.plain {
                return Err(format!(
                    "in {which} conversation these patches went through: {:?}, and the plain command ran: {}\n{}",
                    ran.patched, ran.plain, ran.said
                )
                .into());
            }
        }
        match resumed.conversation == new.conversation {
            true => Ok(()),
            false => Err("the second turn did not go on with the conversation".into()),
        }
    }
}

fn main() -> Result<ExitCode, Box<dyn Error + Send + Sync>> {
    let codex = env::args_os().nth(1).ok_or("name the `codex` to try")?;
    let codex = PathBuf::from(codex).canonicalize()?;
    let folder = tempfile::tempdir()?;
    let folder = folder.path().canonicalize()?;
    let trial = Trial {
        codex: &codex,
        folder: &folder,
    };
    let (refused, control) = thread::scope(|scope| {
        let control = scope.spawn(|| trial.control());
        (trial.refused(), control.join())
    });
    let control = control.map_err(|_| "the trial with the hook off broke")?;
    let mut code = ExitCode::SUCCESS;
    let mut out = io::stdout();
    for (what, ended) in [
        ("with the hook off each patch goes through", control),
        (
            "as a member starts none does, and a plain command runs",
            refused,
        ),
    ] {
        match ended {
            Ok(()) => writeln!(out, "passed: {what}")?,
            Err(why) => {
                code = ExitCode::FAILURE;
                writeln!(out, "FAILED: {what}: {why}")?;
            }
        }
    }
    Ok(code)
}
