//! The launcher's check that a vendor CLI's on-machine service refuses a call that carries no token. Every port the
//! running CLI listens on is asked once, without a token, by the path and headers its settings give; only a refusal
//! (`401`) passes. Any other answer, or none, ends the member. The path, body, headers and how many ports to expect
//! all come from the settings, so this code names no service of its own.
//!
//! The ports are found by `/usr/sbin/lsof` of the one pid, behind [`ServiceCheck`] so the finder and the probe can be
//! driven in a test. A port is asked over plain HTTP, or over TLS with the certificate unchecked where the port
//! speaks TLS: the request carries no secret and reads only a status code, so the unchecked certificate vouches for
//! nothing that matters.

use std::{
    io::{
        self,
        Read,
        Write,
    },
    net::{
        SocketAddr,
        TcpStream,
    },
    sync::Arc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_adapters::Ask;
use co_core::{
    Command,
    CommandRunner as _,
    Env,
    Pid,
    RunError,
    System,
};
use co_sys::LSOF;
use rustls::{
    ClientConfig,
    ClientConnection,
    DigitallySignedStruct,
    Error as TlsError,
    SignatureScheme,
    StreamOwned,
    client::danger::{
        HandshakeSignatureValid,
        ServerCertVerified,
        ServerCertVerifier,
    },
    crypto::{
        CryptoProvider,
        ring,
        verify_tls12_signature,
        verify_tls13_signature,
    },
    pki_types::{
        CertificateDer,
        ServerName,
        UnixTime,
    },
};

/// How long one probe waits to connect, write and read in all: the service is on this machine, so a reply is
/// immediate, and a slow trickle past this ends the probe rather than holding the check.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// How much of [`PROBE_TIMEOUT`] the attempt over TLS may take. The rest is the plain request's: a port that speaks no TLS may
/// stay silent on its greeting.
const TLS_TIMEOUT: Duration = Duration::from_millis(1500);

/// How long the finder waits for `lsof` of one pid, which answers at once; past it that look is given up on.
const FINDER_DEADLINE: Duration = Duration::from_secs(5);

/// How long a check goes on at the most once its process ended: the look in hand, the probe in hand, and the last look.
pub(crate) const CHECK_REST: Duration = FINDER_DEADLINE
    .saturating_add(PROBE_TIMEOUT)
    .saturating_add(EXIT_GRACE)
    .saturating_add(FINDER_DEADLINE);

/// How long the check waits between two looks at the ports.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// How long the check waits for a process that is closing its ports to finish exiting before a refused probe or a
/// lost address counts as a fault: a short usage read exits a moment after its last port closes.
const EXIT_GRACE: Duration = Duration::from_millis(500);

/// The most bytes of an answer's head that a probe reads: the status line is the first of them.
const HEAD: usize = 4096;

/// The status an asked service gives when it wants a token, as it must.
const REFUSES: u16 = 401;

/// The socket addresses a process listens on, found by `lsof` of its one pid. The finder the service check uses,
/// behind this one method so it can change later.
pub trait ListeningPorts {
    /// The listening addresses, by `lsof` of this pid. An `lsof` that cannot be started, is given up on, or exits
    /// with something on its error stream is an error, [`io::ErrorKind::TimedOut`] where it was given up on; the caller never
    /// takes one for a pass. A pid with
    /// no such socket yields an empty list.
    fn listening_ports(&self) -> io::Result<Vec<SocketAddr>>;
}

impl ListeningPorts for Pid {
    fn listening_ports(&self) -> io::Result<Vec<SocketAddr>> {
        let argv = [
            LSOF,
            // No warning of something else, such as a mount it can't read, stands on its error stream.
            "-w",
            "-nP",
            "-a",
            "-p",
            &self.0.to_string(),
            "-iTCP",
            "-sTCP:LISTEN",
            "-Fn",
        ]
        .map(str::to_owned);
        let done = System::default()
            .run(&Command::new(argv, FINDER_DEADLINE).env(Env::current()))
            .map_err(|error| match error {
                RunError::Timeout { .. } => {
                    io::Error::new(io::ErrorKind::TimedOut, error)
                }
                other => io::Error::other(other),
            })?;
        // lsof exits non-zero and says nothing where the pid has no listening socket: an empty list, not a failure.
        // Anything on its error stream, or an end by a signal, is the failure itself, which the caller faults.
        let quiet_nothing =
            done.code.is_some_and(|code| code != 0) && done.stderr.is_empty();
        if done.code != Some(0) && !quiet_nothing {
            return Err(io::Error::other(format!(
                "lsof exited {:?}: {}",
                done.code,
                String::from_utf8_lossy(&done.stderr).trim()
            )));
        }
        let text = String::from_utf8_lossy(&done.stdout);
        let mut addrs = Vec::new();
        for name in text.lines().filter_map(|line| line.strip_prefix('n')) {
            let addr = listening_address(name)?;
            if !addrs.contains(&addr) {
                addrs.push(addr);
            }
        }
        Ok(addrs)
    }
}

/// The socket address of an `lsof` `-Fn` name field. A `*` host, which stands for every interface, becomes the
/// unspecified address, so the check faults it as one beyond loopback rather than passing it by.
fn listening_address(name: &str) -> io::Result<SocketAddr> {
    name.replacen("*:", "0.0.0.0:", 1).parse().map_err(|error| {
        io::Error::other(format!(
            "lsof named a listener {name:?} that is no address: {error}"
        ))
    })
}

/// What a port answered a tokenless request.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// It wants a token, as it must.
    Refused,
    /// Any other status: it answered a request that held no token.
    Open(u16),
    /// It could not be reached or read as HTTP or HTTPS; the check is then blind to it.
    Blind(String),
}

/// Finds a running CLI's service ports and asks one without a token. Behind this so the launcher's check can be
/// driven in a test; on this machine it is [`Lsof`].
pub trait ServiceCheck: Send + Sync {
    /// The socket addresses `pid` listens on.
    fn ports(&self, pid: Pid) -> io::Result<Vec<SocketAddr>>;
    /// Asks one of them for `ask` with no token.
    fn probe(&self, address: SocketAddr, ask: &Ask) -> Answer;
}

/// The check as it runs on this machine: the addresses by `lsof`, each asked over the loopback.
#[derive(Debug)]
pub struct Lsof;

impl ServiceCheck for Lsof {
    fn ports(&self, pid: Pid) -> io::Result<Vec<SocketAddr>> {
        pid.listening_ports()
    }

    fn probe(&self, address: SocketAddr, ask: &Ask) -> Answer {
        probe(address, ask)
    }
}

/// How the member's service check ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Guard {
    /// Every port the process opened wanted a token, so the turn may go on.
    Sound,
    /// A port answered without a token, too few ports opened, a port listened beyond loopback, the set of ports
    /// changed after the check, or the finder failed: the reason says which.
    Open(String),
    /// The process ended before its ports showed: no command ran, so there was nothing to check. The launcher's own
    /// exit handling takes it from here.
    Gone,
}

impl Guard {
    /// Asks each of a process's listening addresses for its token. It waits up to `window` for the declared
    /// `expected` number of addresses to open, since a service opens them a moment apart; fewer than that while the
    /// process runs on is a fault, and a process that exits first ran no command and is [`Guard::Gone`]. An address
    /// beyond loopback is a fault, since a command of another machine could reach it. After the last is asked it looks
    /// once more, and is sound only if the addresses it sees are exactly those it asked: a finder that fails, or a new
    /// address a later release adds, is a fault. A short read closes its ports a moment before it exits, so a refused
    /// probe or a lost address during a bounded wait for the process's end is its end, not a fault; an address that
    /// answered stays a fault. A finder that only ran out of time is asked again while `window` lasts, and for as long at the
    /// last look. `ports` lists the process's addresses, `alive` says whether it still runs, and `probe`
    /// asks one address.
    pub fn of(
        expected: usize,
        window: Duration,
        ports: impl Fn() -> io::Result<Vec<SocketAddr>>,
        alive: impl Fn() -> bool,
        probe: impl Fn(SocketAddr) -> Answer,
    ) -> Guard {
        let deadline = Instant::now() + window;
        let open = loop {
            let open = match look(&ports, &alive, deadline) {
                Ok(open) => open,
                Err(error) => {
                    return Guard::Open(format!("the port finder failed: {error}"))
                }
            };
            if open.len() >= expected {
                break open;
            }
            if !alive() {
                return Guard::Gone;
            }
            if Instant::now() >= deadline {
                return Guard::Open(format!(
                    "only {} of {expected} ports opened within {window:?} while the process ran",
                    open.len()
                ));
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "nothing announces a port opening: an outside CLI opens it, and the finder is the only window onto it, so the look is a bounded poll"
            )]
            thread::sleep(LOOK_AGAIN);
        };
        if let Some(beyond) = open.iter().find(|address| !address.ip().is_loopback()) {
            return Guard::Open(format!("a port listens beyond loopback: {beyond}"));
        }
        for address in &open {
            match probe(*address) {
                Answer::Refused => {}
                Answer::Open(status) => {
                    return Guard::Open(format!(
                        "a port answered a request with no token: {status}"
                    ));
                }
                // A refused connect can mean the process is closing its ports as it exits: wait its bounded end.
                Answer::Blind(why) => {
                    return match ended_within(&alive, EXIT_GRACE) {
                        true => Guard::Gone,
                        false => {
                            Guard::Open(format!("a port could not be checked: {why}"))
                        }
                    };
                }
            }
        }
        // Sound only if the addresses now are exactly those just asked; a finder that fails is a fault, never a pass.
        // A set that only lost addresses while the process is on its way out is its end, not a fault.
        match look(&ports, &alive, Instant::now() + window) {
            Err(error) => {
                Guard::Open(format!("the port finder failed on the last look: {error}"))
            }
            Ok(after) if same_addrs(&after, &open) => Guard::Sound,
            Ok(after) => {
                let only_lost = after.iter().all(|address| open.contains(address));
                match only_lost && ended_within(&alive, EXIT_GRACE) {
                    true => Guard::Gone,
                    false if !alive() => Guard::Gone,
                    false => Guard::Open(format!(
                        "the ports changed after the check: asked {}, now {}",
                        open.len(),
                        after.len()
                    )),
                }
            }
        }
    }
}

/// What `ports` finds. One that runs out of time says nothing of the service: it is asked again until `deadline`, and a process
/// that has ended meanwhile listens nowhere.
fn look(
    ports: &impl Fn() -> io::Result<Vec<SocketAddr>>,
    alive: &impl Fn() -> bool,
    deadline: Instant,
) -> io::Result<Vec<SocketAddr>> {
    loop {
        match ports() {
            Err(error)
                if error.kind() == io::ErrorKind::TimedOut
                    && Instant::now() < deadline =>
            {
                if !alive() {
                    return Ok(Vec::new());
                }
            }
            found => return found,
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "nothing announces that the machine is less busy; the look is a bounded poll"
        )]
        thread::sleep(LOOK_AGAIN);
    }
}

/// Whether the process ends within `grace`. A service closes its ports a moment before it exits, so a probe refused
/// or an address lost during a normal exit is its end, not a fault; nothing announces the exit here, so the look is
/// a bounded poll.
fn ended_within(alive: &impl Fn() -> bool, grace: Duration) -> bool {
    let deadline = Instant::now() + grace;
    loop {
        if !alive() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "nothing announces the process's exit; the look is a bounded poll"
        )]
        thread::sleep(Duration::from_millis(20));
    }
}

/// Whether two lists hold the same addresses, each list without repeats.
fn same_addrs(a: &[SocketAddr], b: &[SocketAddr]) -> bool {
    a.len() == b.len() && a.iter().all(|address| b.contains(address))
}

/// Asks one loopback address for `ask` with no token. An address that completes a TLS handshake is asked over TLS;
/// one that does not is asked over plain HTTP. The whole probe — connect, write and every read — is bounded by one
/// [`PROBE_TIMEOUT`], the part over TLS by [`TLS_TIMEOUT`], so a service that answers a byte at a time cannot hold the caller.
/// Only [`REFUSES`] is
/// [`Answer::Refused`].
pub fn probe(address: SocketAddr, ask: &Ask) -> Answer {
    let begun = Instant::now();
    let deadline = begun + PROBE_TIMEOUT;
    match tls_status(address, ask, begun + TLS_TIMEOUT) {
        Ok(status) => answer(status),
        // The address does not speak TLS: ask it over plain HTTP.
        Err(_) => match plain_status(address, ask, deadline) {
            Ok(status) => answer(status),
            Err(error) => Answer::Blind(error.to_string()),
        },
    }
}

/// The time left until `deadline`, or a timeout error once it has passed; never zero, since a zero socket timeout
/// means no timeout at all.
fn left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    match left.is_zero() {
        true => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the probe ran out of time",
        )),
        false => Ok(left),
    }
}

/// The status of a tokenless request: [`REFUSES`] wants a token, anything else answered without one.
fn answer(status: u16) -> Answer {
    match status {
        REFUSES => Answer::Refused,
        other => Answer::Open(other),
    }
}

/// The bytes of a tokenless request.
trait Request {
    /// The HTTP request a probe sends: the framing a bare request needs, then the headers the settings add, then the body. The
    /// framing names nothing of the service.
    fn request(&self) -> Vec<u8>;
}

impl Request for Ask {
    fn request(&self) -> Vec<u8> {
        let mut head = format!(
            "POST {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.path,
            self.body.len(),
        );
        for (name, value) in &self.headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        head.push_str(&self.body);
        head.into_bytes()
    }
}

/// The status code of a plain-HTTP request to `address`, bounded by `deadline`.
fn plain_status(address: SocketAddr, ask: &Ask, deadline: Instant) -> io::Result<u16> {
    let mut stream = TcpStream::connect_timeout(&address, left(deadline)?)?;
    stream.set_write_timeout(Some(left(deadline)?))?;
    stream.write_all(&ask.request())?;
    stream.flush()?;
    let mut head = Vec::new();
    read_head(&mut stream, deadline, &mut head)?;
    status_line(&head)
}

/// The status code of a request to `address` over TLS, the certificate unchecked, bounded by `deadline`. An error
/// where the address does not complete a TLS handshake, so the caller falls back to plain HTTP.
fn tls_status(address: SocketAddr, ask: &Ask, deadline: Instant) -> io::Result<u16> {
    let stream = TcpStream::connect_timeout(&address, left(deadline)?)?;
    stream.set_read_timeout(Some(left(deadline)?))?;
    stream.set_write_timeout(Some(left(deadline)?))?;
    let name = ServerName::IpAddress(address.ip().into());
    let connection =
        ClientConnection::new(tls_config(), name).map_err(io::Error::other)?;
    let mut tls = StreamOwned::new(connection, stream);
    tls.write_all(&ask.request())?;
    tls.flush()?;
    let mut head = Vec::new();
    read_head(&mut tls, deadline, &mut head)?;
    status_line(&head)
}

/// A reader whose per-read timeout the probe refreshes to the time it has left, so a slow trickle cannot outlast the
/// one probe deadline.
trait Probed: Read {
    /// Sets how long the next read may take.
    fn deadline(&self, left: Duration) -> io::Result<()>;
}

impl Probed for TcpStream {
    fn deadline(&self, left: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(left))
    }
}

impl Probed for StreamOwned<ClientConnection, TcpStream> {
    fn deadline(&self, left: Duration) -> io::Result<()> {
        self.sock.set_read_timeout(Some(left))
    }
}

/// Reads up to [`HEAD`] bytes, enough for the status line to have arrived, each read bounded by the time left to
/// `deadline`.
fn read_head(
    reader: &mut impl Probed,
    deadline: Instant,
    head: &mut Vec<u8>,
) -> io::Result<()> {
    let mut buffer = [0_u8; 512];
    while head.len() < HEAD {
        reader.deadline(left(deadline)?)?;
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                head.extend_from_slice(&buffer[..read]);
                if head.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// The status code of an HTTP answer's head (`HTTP/1.1 401 ...`).
fn status_line(head: &[u8]) -> io::Result<u16> {
    let line = head.split(|byte| *byte == b'\n').next().unwrap_or(head);
    let text = String::from_utf8_lossy(line);
    text.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("no status line in {text:?}"),
            )
        })
}

/// The TLS client settings: the certificate is not checked, since the probe sends only a request that carries no
/// secret and reads only a status code, and the service proves itself by asking for a token, not by its certificate.
fn tls_config() -> Arc<ClientConfig> {
    #[expect(
        deprecated,
        reason = "ring has no post-quantum key exchange, and is the only cryptography built in"
    )]
    let provider = Arc::new(ring::default_provider());
    #[expect(
        clippy::expect_used,
        reason = "the default protocol versions are always valid for the ring provider"
    )]
    let config = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Unchecked(provider)))
        .with_no_client_auth();
    Arc::new(config)
}

/// A TLS verifier that accepts any certificate: see [`tls_config`] for why the probe needs none.
#[derive(Debug)]
struct Unchecked(Arc<CryptoProvider>);

impl ServerCertVerifier for Unchecked {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
