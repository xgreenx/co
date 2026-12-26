//! Short sessions of AWS accounts, cut to what `aws.toml` allows. The daemon signs in and hands each to a member's `aws`;
//! the session it signs in with, and the key behind that, stay with it.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fmt;
use std::str::FromStr;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use co_core::daemon::Route;
use co_core::{Build, Clock, Command, CommandRunner, ConfigError, Env, Refuses, RunError, Whole as _};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::ghapp::CurlQuoted;
use crate::ghapp::handed::Secret;

/// The file's name in the build folder.
pub const FILE: &str = "aws.toml";
/// How long a session lasts: the longest that AWS gives for one role taken by another.
const LASTS: Duration = Duration::from_secs(3600);
/// A session is handed out while it lasts at least this much longer: with 15 minutes left, `aws` asks for another one at each
/// of its requests.
const LEFT: SignedDuration = SignedDuration::from_mins(20);
/// The daemon signs in with its own while that lasts at least this much longer.
const OWN_LEFT: SignedDuration = SignedDuration::from_mins(5);
/// How long the sign-in program may take.
const SIGN_IN: Duration = Duration::from_secs(20);
/// How long AWS may take to answer.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How long curl may take to end past its own `max-time`.
const CURL_ENDS: Duration = Duration::from_secs(5);
/// How long the programs that sign in take at most: both again where AWS refuses the daemon's own session.
pub const SIGNED_IN: Duration = SIGN_IN
    .saturating_add(TIMEOUT)
    .saturating_add(CURL_ENDS)
    .saturating_mul(2);
/// Where the system's own programs are.
const SYSTEM_PATH: &str = "/bin:/usr/bin";
/// The partition whose sign-in service and buckets this knows.
const PARTITION: &str = "aws";
/// The version of AWS's sign-in API.
const API_VERSION: &str = "2011-06-15";
/// The version of AWS's policy language.
const POLICY_VERSION: &str = "2012-10-17";
/// How many characters of a policy AWS takes with a call.
const POLICY_MOST: usize = 2048;

/// The accounts a member gets sessions of, and how the daemon signs in.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwsAccounts {
    /// The region whose sign-in service is asked.
    pub region: String,
    /// The programs that sign in, by name: each prints a session as a `credential_process` of `aws` does.
    pub sign_in: BTreeMap<String, SignIn>,
    /// What no session does, whatever a policy allows, such as `lambda:ListFunctions`, which prints each function's variables.
    #[serde(default)]
    pub closed_actions: Vec<String>,
    /// What a member gets under each profile's name.
    #[serde(default)]
    pub profile: BTreeMap<String, Profile>,
    /// The profiles nobody gets a session of, each with what to do instead.
    #[serde(default)]
    pub refused: BTreeMap<String, String>,
}

/// A program with its arguments, a `~/` at the start of one read as the user's home.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct SignIn(pub Vec<String>);

impl SignIn {
    /// Its command line.
    fn argv(&self) -> Result<Vec<String>, AwsError> {
        let words = self.0.iter().map(|word| {
            let path = Build::expanded(word.clone())?;
            Ok(path.to_string_lossy().into_owned())
        });
        words.collect()
    }
}

/// A role, and what is left of its rights in a session.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Which of the programs signs in.
    pub sign_in: String,
    /// The role.
    pub role: Role,
    /// The managed policies that cut its rights: a session may do what the role and one of them allow.
    #[serde(default)]
    pub policies: Vec<String>,
    /// The calls that cut its rights, in place of `policies`: a session may do what the role allows and these name.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// The buckets whose objects a session never reads.
    #[serde(default)]
    pub closed_buckets: Vec<String>,
    /// What no session does, as [`AwsAccounts::closed_actions`] names it.
    #[serde(skip)]
    closed_actions: Vec<String>,
}

/// A role's ARN.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Role(String);

/// A text that names no role.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no role, such as arn:aws:iam::123456789012:role/reads")]
pub struct NoRole(String);

impl FromStr for Role {
    type Err = NoRole;

    fn from_str(text: &str) -> Result<Role, NoRole> {
        let parts: Vec<&str> = text.splitn(6, ':').collect();
        match parts[..] {
            ["arn", PARTITION, "iam", "", account, role]
                if account.len() == 12
                    && account.bytes().all(|digit| digit.is_ascii_digit())
                    && role.strip_prefix("role/").is_some_and(|name| !name.is_empty()) =>
            {
                Ok(Role(text.to_owned()))
            }
            _ => Err(NoRole(text.to_owned())),
        }
    }
}

impl TryFrom<String> for Role {
    type Error = NoRole;

    fn try_from(text: String) -> Result<Role, NoRole> {
        text.parse()
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One call of AWS, as a policy names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Action(String);

/// A text that names no call, or more than one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} names no single call, such as ec2:DescribeVpcs")]
pub struct NoAction(String);

impl FromStr for Action {
    type Err = NoAction;

    fn from_str(text: &str) -> Result<Action, NoAction> {
        let service = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        let one = text.split_once(':').is_some_and(|(of, call)| {
            !of.is_empty()
                && of.chars().all(service)
                && call.starts_with(|c: char| c.is_ascii_uppercase())
                && call.chars().all(|c| c.is_ascii_alphanumeric())
        });
        one.then(|| Action(text.to_owned()))
            .ok_or_else(|| NoAction(text.to_owned()))
    }
}

impl TryFrom<String> for Action {
    type Error = NoAction;

    fn try_from(text: String) -> Result<Action, NoAction> {
        text.parse()
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AwsAccounts {
    /// The accounts in the folder `build`; none without the file. It says whether the file reads: what a session may do is
    /// what main holds.
    pub fn of(build: &Build) -> Result<Option<AwsAccounts>, AwsError> {
        let accounts = build.read_if_there::<AwsAccounts>(FILE)?;
        accounts.map(AwsAccounts::checked).transpose()
    }

    /// The accounts in `text`, the file as a commit holds it.
    pub fn read(text: &str) -> Result<AwsAccounts, AwsError> {
        Build::parse::<AwsAccounts>(FILE, text)?.checked()
    }

    /// Itself, each profile with what no session does, unless one is not cut in one way, or no program signs in for it.
    fn checked(mut self) -> Result<AwsAccounts, AwsError> {
        for profile in self.profile.values_mut() {
            profile.closed_actions.clone_from(&self.closed_actions);
        }
        for (name, profile) in &self.profile {
            match (profile.policies.is_empty(), profile.actions.is_empty()) {
                (true, true) => return Err(AwsError::Uncut(name.clone())),
                (false, false) => return Err(AwsError::CutTwice(name.clone())),
                _ => {}
            }
            let length = Policy::of(profile).to_string().chars().count();
            if length > POLICY_MOST {
                return Err(AwsError::Long {
                    profile: name.clone(),
                    length,
                });
            }
            if self.refused.contains_key(name) {
                return Err(AwsError::Both(name.clone()));
            }
            self.signs_in(profile)?;
        }
        Ok(self)
    }

    /// The program that signs in for `profile`.
    fn signs_in(&self, profile: &Profile) -> Result<&SignIn, AwsError> {
        let program = self
            .sign_in
            .get(&profile.sign_in)
            .filter(|program| !program.0.is_empty());
        program.ok_or_else(|| AwsError::NoSignIn(profile.sign_in.clone()))
    }

    /// What a member gets under the name `profile`.
    fn profile(&self, profile: &str) -> Result<&Profile, AwsError> {
        if let Some(instead) = self.refused.get(profile) {
            return Err(AwsError::Refused {
                profile: profile.to_owned(),
                instead: instead.clone(),
            });
        }
        self.profile.get(profile).ok_or_else(|| AwsError::Unknown {
            profile: profile.to_owned(),
            known: self.profile.keys().cloned().collect(),
        })
    }
}

/// Why there is no session.
#[derive(Debug, thiserror::Error)]
pub enum AwsError {
    /// The file does not read.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The company hands out none.
    #[error("the company has no {FILE}, so `co` hands out no session of AWS")]
    NoAccounts,
    /// A profile without a policy or a call would give all that its role may.
    #[error("{FILE}: {0:?} names neither `policies` nor `actions`, so nothing would cut its role")]
    Uncut(String),
    /// AWS lets a session do what either allows.
    #[error("{FILE}: {0:?} names both `policies` and `actions`, and a session could do what either allows: keep one")]
    CutTwice(String),
    /// AWS refuses the policy that the table makes of a profile.
    #[error("{FILE}: the policy of {profile:?} is {length} characters long, and AWS takes {POLICY_MOST}: name less")]
    Long {
        /// The profile.
        profile: String,
        /// The policy's length in characters.
        length: usize,
    },
    /// A profile both given and refused.
    #[error("{FILE}: {0:?} stands under both `profile` and `refused`")]
    Both(String),
    /// No program signs in.
    #[error("{FILE}: `sign_in` has no program {0:?}")]
    NoSignIn(String),
    /// Nobody gets a session of this profile.
    #[error("no session of {profile:?} is handed out: {instead}")]
    Refused {
        /// The profile.
        profile: String,
        /// What to do instead.
        instead: String,
    },
    /// The file has no such profile.
    #[error("no profile {profile:?}; there is {}", .known.join(", "))]
    Unknown {
        /// The profile.
        profile: String,
        /// Those there are.
        known: Vec<String>,
    },
    /// The sign-in program or curl gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The sign-in program printed something else. Its words are not told, since they can hold a key.
    #[error("{0} printed no session")]
    NoSession(String),
    /// AWS refused.
    #[error("AWS refused a session of {role}: {code}: {message}")]
    Denied {
        /// The role.
        role: Role,
        /// AWS's code.
        code: String,
        /// AWS's words.
        message: String,
    },
    /// AWS's answer does not read.
    #[error("AWS's answer for {0} holds no session")]
    Answer(Role),
}

impl AwsError {
    /// Whether AWS refused the session that asked, not what it asked for: it ended before its time, or its key is gone.
    fn refuses_asker(&self) -> bool {
        matches!(self, AwsError::Denied { code, .. } if ["ExpiredToken", "InvalidClientTokenId"].contains(&code.as_str()))
    }
}

impl Refuses for AwsError {}

/// A session as a `credential_process` prints it for `aws`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Session {
    /// The version of this format.
    pub version: Format,
    /// The key's id.
    pub access_key_id: String,
    /// The key.
    pub secret_access_key: Secret,
    /// The token that goes with it.
    pub session_token: Secret,
    /// When it ends.
    pub expiration: Timestamp,
}

impl Session {
    /// Whether it lasts at least `left` from `now` on.
    fn lasts(&self, left: SignedDuration, now: Timestamp) -> bool {
        self.expiration.duration_since(now) >= left
    }
}

/// The one version of the format that `aws` reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Format;

/// The number of [`Format`].
const FORMAT: u8 = 1;

/// Another version of the format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("version {0} of a credential process's answer is unknown")]
pub struct OtherFormat(u8);

impl TryFrom<u8> for Format {
    type Error = OtherFormat;

    fn try_from(version: u8) -> Result<Format, OtherFormat> {
        match version {
            FORMAT => Ok(Format),
            other => Err(OtherFormat(other)),
        }
    }
}

impl From<Format> for u8 {
    fn from(_: Format) -> u8 {
        FORMAT
    }
}

/// `aws.session`: a session for a member's call of `aws`.
pub struct SessionRoute;

impl Route for SessionRoute {
    const NAME: &'static str = "aws.session";
    type Ask = Wanted;
    type Answer = Session;
    /// A second session does no harm.
    const WRITES: bool = false;
}

/// Which session a call wants: the profile's name is all that a caller says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// The profile.
    pub profile: String,
}

/// What signs in, and the sessions that still serve, in memory alone.
#[derive(Debug)]
pub struct Sessions<R, C> {
    /// What starts the sign-in program and curl.
    runner: R,
    /// What tells the time.
    clock: C,
    kept: Mutex<Kept>,
}

/// The sessions kept.
#[derive(Debug, Default)]
struct Kept {
    /// Those the daemon signs in with, which nobody is handed.
    own: HashMap<SignIn, Session>,
    /// Those handed out, by member and by what the profile gave: a changed table hands out new ones.
    handed: HashMap<(String, Profile), Session>,
}

impl<R: CommandRunner, C: Clock> Sessions<R, C> {
    /// What `runner` signs in by the time of `clock`.
    pub fn of(runner: R, clock: C) -> Sessions<R, C> {
        Sessions {
            runner,
            clock,
            kept: Mutex::default(),
        }
    }

    /// The session of `profile` that `member` got before and that still serves.
    pub fn handed(&self, accounts: &AwsAccounts, member: &str, profile: &str) -> Option<Session> {
        let key = (member.to_owned(), accounts.profile(profile).ok()?.clone());
        self.kept().handed.get(&key).cloned()
    }

    /// The session of `profile` for `member`, whose name AWS's own log then holds.
    pub fn session(&self, accounts: &AwsAccounts, member: &str, profile: &str) -> Result<Session, AwsError> {
        if let Some(session) = self.handed(accounts, member, profile) {
            return Ok(session);
        }
        let profile = accounts.profile(profile)?;
        let program = accounts.signs_in(profile)?;
        let assumed = |own: &Session| self.assumed(own, &accounts.region, member, profile);
        let own = self.kept().own.get(program).cloned();
        let session = match own.map(|own| assumed(&own)) {
            Some(Err(error)) if error.refuses_asker() => assumed(&self.sign_in(program)?)?,
            Some(answer) => answer?,
            None => assumed(&self.sign_in(program)?)?,
        };
        let key = (member.to_owned(), profile.clone());
        self.kept().handed.insert(key, session.clone());
        Ok(session)
    }

    /// The sessions that still serve.
    fn kept(&self) -> MutexGuard<'_, Kept> {
        let now = self.clock.now();
        let mut kept = self.kept.lock().whole();
        kept.own.retain(|_, session| session.lasts(OWN_LEFT, now));
        kept.handed.retain(|_, session| session.lasts(LEFT, now));
        kept
    }

    /// The session that `program` prints now, read from a pipe, which takes the place of the one before.
    fn sign_in(&self, program: &SignIn) -> Result<Session, AwsError> {
        let done = self.runner.run(&Command::new(program.argv()?, SIGN_IN))?.checked()?;
        let session: Session =
            serde_json::from_slice(&done.stdout).map_err(|_| AwsError::NoSession(done.program.clone()))?;
        self.kept().own.insert(program.clone(), session.clone());
        Ok(session)
    }

    /// A session of `profile`'s role, asked for with `own`.
    fn assumed(&self, own: &Session, region: &str, member: &str, profile: &Profile) -> Result<Session, AwsError> {
        let asked = AssumeRole {
            own,
            region,
            member,
            profile,
        };
        let done = self.runner.run(&asked.command())?;
        if done.succeeded() {
            let answer = serde_json::from_slice::<Assumed>(&done.stdout).ok();
            return answer
                .and_then(|answer| answer.response.result.credentials.session())
                .ok_or_else(|| AwsError::Answer(profile.role.clone()));
        }
        match serde_json::from_slice::<Denial>(&done.stdout) {
            Ok(Denial { error }) => Err(AwsError::Denied {
                role: profile.role.clone(),
                code: error.code,
                message: error.message,
            }),
            Err(_) => Err(done
                .checked()
                .map_or_else(AwsError::from, |_| AwsError::Answer(profile.role.clone()))),
        }
    }
}

/// One call of AWS's sign-in service.
struct AssumeRole<'a> {
    own: &'a Session,
    region: &'a str,
    member: &'a str,
    profile: &'a Profile,
}

impl AssumeRole<'_> {
    /// curl's command line. The keys go in on standard input: `ps` shows the arguments and the environment of a program to
    /// every other one of its user.
    fn command(&self) -> Command<'static> {
        // -q first: no ~/.curlrc, whose `verbose` or `trace` would write the keys out.
        let argv = ["curl", "-q", "--config", "-"].map(str::to_owned);
        let env = Env([(OsString::from("PATH"), OsString::from(SYSTEM_PATH))].into());
        Command::new(argv, TIMEOUT + CURL_ENDS)
            .env(env)
            .input(self.lines().join("\n") + "\n")
    }

    /// What curl reads.
    fn lines(&self) -> Vec<String> {
        let Session {
            access_key_id,
            secret_access_key: Secret(key),
            session_token: Secret(token),
            ..
        } = self.own;
        let region = self.region;
        let mut lines = vec![
            format!("url = {}", CurlQuoted(&format!("https://sts.{region}.amazonaws.com/"))),
            "silent".to_owned(),
            "show-error".to_owned(),
            "fail-with-body".to_owned(),
            format!("max-time = {}", TIMEOUT.as_secs()),
            format!("aws-sigv4 = {}", CurlQuoted(&format!("aws:amz:{region}:sts"))),
            format!("user = {}", CurlQuoted(&format!("{access_key_id}:{key}"))),
            format!("header = {}", CurlQuoted(&format!("X-Amz-Security-Token: {token}"))),
            format!("header = {}", CurlQuoted("Accept: application/json")),
        ];
        let fields = self.fields();
        lines.extend(
            fields
                .iter()
                .map(|(name, value)| format!("data-urlencode = {}", CurlQuoted(&format!("{name}={value}")))),
        );
        lines
    }

    /// The call's fields.
    fn fields(&self) -> Vec<(String, String)> {
        let Profile { role, policies, .. } = self.profile;
        let mut fields = vec![
            ("Action".to_owned(), "AssumeRole".to_owned()),
            ("Version".to_owned(), API_VERSION.to_owned()),
            ("RoleArn".to_owned(), role.to_string()),
            ("RoleSessionName".to_owned(), self.member.to_owned()),
            ("DurationSeconds".to_owned(), LASTS.as_secs().to_string()),
        ];
        let numbered = (1..).zip(policies);
        fields.extend(numbered.map(|(n, policy)| (format!("PolicyArns.member.{n}.arn"), policy.clone())));
        let policy = Policy::of(self.profile);
        if !policy.statement.is_empty() {
            fields.push(("Policy".to_owned(), policy.to_string()));
        }
        fields
    }
}

/// The policy written for a session.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Policy {
    version: &'static str,
    statement: Vec<Statement>,
}

/// What a policy allows or forbids.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Statement {
    effect: Effect,
    action: Vec<String>,
    resource: Vec<String>,
}

/// Whether a statement allows or forbids; what one forbids, none allows.
#[derive(Serialize)]
enum Effect {
    Allow,
    Deny,
}

impl Policy {
    /// What `profile` says itself: its calls are allowed, no object of its closed buckets is read, and none of the closed
    /// actions is done anywhere.
    fn of(profile: &Profile) -> Policy {
        let everywhere = || vec!["*".to_owned()];
        let buckets = profile.closed_buckets.iter();
        let objects = buckets.map(|bucket| format!("arn:{PARTITION}:s3:::{bucket}/*"));
        let statements = [
            Statement {
                effect: Effect::Allow,
                action: profile.actions.iter().map(Action::to_string).collect(),
                resource: everywhere(),
            },
            Statement {
                effect: Effect::Deny,
                action: vec!["s3:GetObject*".to_owned()],
                resource: objects.collect(),
            },
            Statement {
                effect: Effect::Deny,
                action: profile.closed_actions.clone(),
                resource: everywhere(),
            },
        ];
        // AWS refuses a statement without an action or a place.
        let whole = |statement: &Statement| !statement.action.is_empty() && !statement.resource.is_empty();
        Policy {
            version: POLICY_VERSION,
            statement: statements.into_iter().filter(whole).collect(),
        }
    }
}

impl fmt::Display for Policy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&serde_json::to_string(self).map_err(|_| fmt::Error)?)
    }
}

/// AWS's answer to a call that it grants.
#[derive(Deserialize)]
struct Assumed {
    #[serde(rename = "AssumeRoleResponse")]
    response: Response,
}

#[derive(Deserialize)]
struct Response {
    #[serde(rename = "AssumeRoleResult")]
    result: Granted,
}

#[derive(Deserialize)]
struct Granted {
    #[serde(rename = "Credentials")]
    credentials: Credentials,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Credentials {
    access_key_id: String,
    secret_access_key: Secret,
    session_token: Secret,
    /// In seconds since 1970, which AWS writes with a fraction or an exponent.
    expiration: f64,
}

impl Credentials {
    /// The session, where its end is a time.
    fn session(self) -> Option<Session> {
        let ends = SignedDuration::try_from_secs_f64(self.expiration).ok()?;
        Some(Session {
            version: Format,
            access_key_id: self.access_key_id,
            secret_access_key: self.secret_access_key,
            session_token: self.session_token,
            expiration: Timestamp::from_duration(ends).ok()?,
        })
    }
}

/// AWS's answer to a call that it refuses.
#[derive(Deserialize)]
struct Denial {
    #[serde(rename = "Error")]
    error: DenialError,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DenialError {
    code: String,
    message: String,
}
