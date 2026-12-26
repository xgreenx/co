//! The look-ups as a tool server: the Model Context Protocol over standard input and output, one message a line.

use std::io::{
    self,
    BufRead,
    Write,
};

use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;

use crate::look::LookError;

/// Look-ups that a session may ask.
pub trait Looks {
    /// Each one's name, description and arguments, as a tool list holds them.
    fn list(&self) -> String;

    /// The answer to the call that `params`, a tool call's parameters, name.
    fn called(&self, params: &str) -> Result<String, LookError>;
}

/// The server of one reading. Each answer starts with its number, `#12`, which the reader cites as proof.
pub struct Server<'w> {
    looks: &'w dyn Looks,
    answered: u32,
}

/// A message of the client; one without an id wants no answer.
#[derive(Deserialize)]
struct Request<'r> {
    #[serde(borrow, default)]
    id: Option<&'r RawValue>,
    method: String,
    #[serde(borrow, default)]
    params: Option<&'r RawValue>,
}

/// `initialize`'s parameters, of which the version is answered back.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hello {
    protocol_version: String,
}

#[derive(Serialize)]
struct Response<'r> {
    jsonrpc: &'static str,
    id: &'r RawValue,
    #[serde(flatten)]
    said: Said<'r>,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Said<'r> {
    Result(Outcome<'r>),
    Error { code: i32, message: &'static str },
}

#[derive(Serialize)]
#[serde(untagged)]
enum Outcome<'r> {
    #[serde(rename_all = "camelCase")]
    Hello {
        protocol_version: String,
        capabilities: Capabilities,
        server_info: Info,
    },
    Tools {
        tools: &'r RawValue,
    },
    #[serde(rename_all = "camelCase")]
    Called {
        content: [Part; 1],
        is_error: bool,
    },
    Empty {},
}

#[derive(Serialize)]
struct Capabilities {
    tools: Empty,
}

#[derive(Serialize)]
struct Empty {}

#[derive(Serialize)]
struct Info {
    name: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct Part {
    r#type: &'static str,
    text: String,
}

impl<'w> Server<'w> {
    /// A server of `looks`.
    pub fn new(looks: &'w dyn Looks) -> Server<'w> {
        Server { looks, answered: 0 }
    }

    /// Answers each message of `input` on `out`, until it ends.
    pub fn serve(&mut self, input: impl BufRead, mut out: impl Write) -> io::Result<()> {
        // A message is one line, and JSON holds a line break only between its tokens.
        let looks = self.looks.list().replace('\n', "");
        let looks: &RawValue = serde_json::from_str(&looks)?;
        for line in input.lines() {
            let line = line?;
            let request: Request<'_> = serde_json::from_str(&line)?;
            let Some(id) = request.id else { continue };
            let said = match request.method.as_str() {
                "initialize" => {
                    let hello: Hello = serde_json::from_str(
                        request.params.map_or("null", RawValue::get),
                    )?;
                    Said::Result(Outcome::Hello {
                        protocol_version: hello.protocol_version,
                        capabilities: Capabilities { tools: Empty {} },
                        server_info: Info {
                            name: "look",
                            version: env!("CARGO_PKG_VERSION"),
                        },
                    })
                }
                "tools/list" => Said::Result(Outcome::Tools { tools: looks }),
                "tools/call" => Said::Result(
                    self.called(request.params.map_or("null", RawValue::get)),
                ),
                "ping" => Said::Result(Outcome::Empty {}),
                _ => Said::Error {
                    code: -32601,
                    message: "no such method",
                },
            };
            let answer = Response {
                jsonrpc: "2.0",
                id,
                said,
            };
            serde_json::to_writer(&mut out, &answer)?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
        Ok(())
    }

    /// The answer to the call `params` names; one that is no look-up, or that a look-up refuses, is an error.
    fn called(&mut self, params: &str) -> Outcome<'static> {
        self.answered += 1;
        let answer = self.looks.called(params).map_err(|e| e.to_string());
        let is_error = answer.is_err();
        let (Ok(text) | Err(text)) = answer;
        Outcome::Called {
            content: [Part {
                r#type: "text",
                text: format!("#{}\n{text}", self.answered),
            }],
            is_error,
        }
    }
}
