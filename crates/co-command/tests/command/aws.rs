//! Sessions of AWS accounts: how the daemon signs in, what cuts a session, and which are kept.

use std::fs;
use std::sync::{Arc, Mutex};

use co_command::aws::{AwsAccounts, AwsError, Format, Session, Sessions};
use co_command::ghapp::handed::Secret;
use co_core::{Build, Clock as _, Command, CommandRunner, Done, Env, RunError};
use co_fixtures::clock::Hands;
use jiff::{SignedDuration, Timestamp};
use tempfile::TempDir;

const SIGNED_IN: &str = r#"{"Version":1,"AccessKeyId":"OWN","SecretAccessKey":"own-key","SessionToken":"own-token","Expiration":"2026-01-31T13:00:00Z"}"#;

const TABLE: &str = r#"
region = "us-east-1"
closed_actions = ["lambda:ListFunctions", "ecs:DescribeTaskDefinition"]

[sign_in]
company = ["/bin/signs-in", "--certificate", "/keys/aws.pem"]

[profile.test]
sign_in = "company"
role = "arn:aws:iam::123456789012:role/company"
policies = ["arn:aws:iam::aws:policy/job-function/ViewOnlyAccess"]
closed_buckets = ["acme-state"]

[refused]
billing = "a team lead looks there"
"#;

/// What cuts the profile in [`TABLE`].
const POLICIES: &str = r#"policies = ["arn:aws:iam::aws:policy/job-function/ViewOnlyAccess"]"#;

/// What curl reads for dev-1's session of `test`.
const ASKED: &str = r#"url = "https://sts.us-east-1.amazonaws.com/"
silent
show-error
fail-with-body
max-time = 20
aws-sigv4 = "aws:amz:us-east-1:sts"
user = "OWN:own-key"
header = "X-Amz-Security-Token: own-token"
header = "Accept: application/json"
data-urlencode = "Action=AssumeRole"
data-urlencode = "Version=2011-06-15"
data-urlencode = "RoleArn=arn:aws:iam::123456789012:role/company"
data-urlencode = "RoleSessionName=dev-1"
data-urlencode = "DurationSeconds=3600"
data-urlencode = "PolicyArns.member.1.arn=arn:aws:iam::aws:policy/job-function/ViewOnlyAccess"
data-urlencode = "Policy={\"Version\":\"2012-10-17\",\"Statement\":[{\"Effect\":\"Deny\",\"Action\":[\"s3:GetObject*\"],\"Resource\":[\"arn:aws:s3:::acme-state/*\"]},{\"Effect\":\"Deny\",\"Action\":[\"lambda:ListFunctions\",\"ecs:DescribeTaskDefinition\"],\"Resource\":[\"*\"]}]}"
"#;

fn noon() -> Timestamp {
    "2026-01-31T12:00:00Z".parse().expect("a time")
}

/// The sign-in program and curl, in memory.
#[derive(Clone)]
struct Programs {
    /// The program of each call, in order.
    started: Arc<Mutex<Vec<String>>>,
    /// Whether curl was started with `asked` and no more in its environment than a PATH, at each of its calls.
    as_asked: Arc<Mutex<Vec<bool>>>,
    /// What curl is to read.
    asked: String,
    signs_in: &'static str,
    /// AWS's refusal, else it gives a session that ends an hour after the clock's time.
    refusal: Option<&'static str>,
    /// How many programs start before AWS refuses.
    after: usize,
    clock: Hands,
}

impl CommandRunner for Programs {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let program = command.argv()[0].clone();
        let before = {
            let mut started = self.started.lock().expect("the calls");
            started.push(program.clone());
            started.len() - 1
        };
        let refusal = self
            .refusal
            .filter(|_| self.after <= before && before <= self.after + 1);
        let (code, stdout) = match (program.as_str(), refusal) {
            ("curl", refusal) => {
                let expected = Command::new(["curl", "-q", "--config", "-"].map(str::to_owned), command.deadline())
                    .env(Env([("PATH".into(), "/bin:/usr/bin".into())].into()))
                    .input(self.asked.clone());
                self.as_asked.lock().expect("the calls").push(*command == expected);
                refusal.map_or_else(|| (0, self.gives()), |refusal| (22, refusal.to_owned()))
            }
            _ => (0, self.signs_in.to_owned()),
        };
        Ok(Done {
            program,
            code: Some(code),
            signal: None,
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
        })
    }
}

impl Programs {
    /// AWS's answer: a session named for how many programs were started before.
    fn gives(&self) -> String {
        let ends = (self.clock.now() + SignedDuration::from_hours(1)).as_second();
        let n = self.started.lock().expect("the calls").len();
        format!(
            r#"{{"AssumeRoleResponse":{{"AssumeRoleResult":{{"Credentials":{{"AccessKeyId":"HANDED-{n}","SecretAccessKey":"key","SessionToken":"token","Expiration":{ends}.0}}}}}}}}"#
        )
    }
}

/// The daemon's side, over a company's table.
struct Desk {
    build: TempDir,
    programs: Programs,
    sessions: Sessions<Programs, Hands>,
}

impl Desk {
    fn new() -> Desk {
        Desk::of(SIGNED_IN, None)
    }

    fn of(signs_in: &'static str, refusal: Option<&'static str>) -> Desk {
        let programs = Programs {
            started: Arc::default(),
            as_asked: Arc::default(),
            asked: ASKED.to_owned(),
            signs_in,
            refusal,
            after: 0,
            clock: Hands::at(noon()),
        };
        let desk = Desk {
            build: tempfile::tempdir().expect("a build folder"),
            sessions: Sessions::of(programs.clone(), programs.clock.clone()),
            programs,
        };
        desk.lay(TABLE);
        desk
    }

    fn lay(&self, table: &str) {
        fs::write(self.build.path().join("aws.toml"), table).expect("the table");
    }

    fn accounts(&self) -> Result<Option<AwsAccounts>, AwsError> {
        AwsAccounts::of(&Build::at(self.build.path()))
    }

    fn session(&self, member: &str, profile: &str) -> Result<Session, AwsError> {
        let accounts = self.accounts()?.expect("the table");
        self.sessions.session(&accounts, member, profile)
    }

    fn started(&self) -> Vec<String> {
        self.programs.started.lock().expect("the calls").clone()
    }
}

/// Break: leave out the policy, the closed bucket or the member's name, or put a key where `ps` shows it.
#[test]
fn a_session_is_the_cut_role_s_in_the_member_s_name() {
    let desk = Desk::new();
    let session = desk.session("dev-1", "test").expect("a session");
    let handed = Session {
        version: Format,
        access_key_id: "HANDED-2".to_owned(),
        secret_access_key: Secret("key".to_owned()),
        session_token: Secret("token".to_owned()),
        expiration: noon() + SignedDuration::from_hours(1),
    };
    assert_eq!(session, handed);
    assert_eq!(desk.started(), ["/bin/signs-in", "curl"]);
    assert_eq!(*desk.programs.as_asked.lock().expect("the calls"), [true]);
}

/// Break: send a managed policy beside the calls, or let a named call pass where it is closed.
#[test]
fn a_session_may_do_what_its_profile_names_and_no_more() {
    let mut desk = Desk::new();
    desk.lay(&TABLE.replace(
        POLICIES,
        r#"actions = ["rds:DescribeDBInstances", "lambda:ListFunctions"]"#,
    ));
    let managed = "data-urlencode = \"PolicyArns.member.1.arn=arn:aws:iam::aws:policy/job-function/ViewOnlyAccess\"\n";
    let allowed = r#"\"Statement\":[{\"Effect\":\"Allow\",\"Action\":[\"rds:DescribeDBInstances\",\"lambda:ListFunctions\"],\"Resource\":[\"*\"]},"#;
    desk.programs.asked = ASKED.replace(managed, "").replace(r#"\"Statement\":["#, allowed);
    desk.sessions = Sessions::of(desk.programs.clone(), desk.programs.clock.clone());
    desk.session("dev-1", "test").expect("a session");
    assert_eq!(*desk.programs.as_asked.lock().expect("the calls"), [true]);
}

/// Break: print another form than `aws` reads from a `credential_process`.
#[test]
fn a_session_prints_as_aws_reads_it() {
    let session = Desk::new().session("dev-1", "test").expect("a session");
    let printed = serde_json::to_string(&session).expect("it prints");
    let read = r#"{"Version":1,"AccessKeyId":"HANDED-2","SecretAccessKey":"key","SessionToken":"token","Expiration":"2026-01-31T13:00:00Z"}"#;
    assert_eq!(printed, read);
    assert!(!format!("{session:?}").contains("token\""), "{session:?}");
}

/// Break: ask AWS at each call, hand one member's session to another, or one that `aws` would ask again for at once.
#[test]
fn a_session_serves_its_own_member_until_twenty_minutes_before_its_end() {
    let desk = Desk::new();
    let id = |member: &str| desk.session(member, "test").expect("a session").access_key_id;
    assert_eq!(id("dev-1"), "HANDED-2");
    assert_eq!(id("dev-1"), "HANDED-2");
    assert_eq!(id("dev-2"), "HANDED-3");
    desk.programs.clock.pass(SignedDuration::from_mins(40));
    assert_eq!(id("dev-1"), "HANDED-2");
    desk.programs.clock.pass(SignedDuration::from_secs(1));
    assert_eq!(id("dev-1"), "HANDED-4");
    assert_eq!(desk.started(), ["/bin/signs-in", "curl", "curl", "curl"]);
}

/// Break: keep the daemon's own session past its end.
#[test]
fn the_daemon_signs_in_again_before_its_own_session_ends() {
    let desk = Desk::new();
    desk.session("dev-1", "test").expect("a session");
    desk.programs.clock.pass(SignedDuration::from_mins(56));
    desk.session("dev-1", "test").expect("a session");
    assert_eq!(desk.started(), ["/bin/signs-in", "curl", "/bin/signs-in", "curl"]);
}

/// Break: key a kept session by the profile's name alone.
#[test]
fn a_changed_table_hands_out_a_new_session() {
    for (was, now) in [("acme-state", "acme-other"), ("lambda:ListFunctions", "lambda:List*")] {
        let desk = Desk::new();
        desk.session("dev-1", "test").expect("a session");
        desk.lay(&TABLE.replace(was, now));
        let session = desk.session("dev-1", "test").expect("a session");
        assert_eq!(session.access_key_id, "HANDED-3", "{now}");
    }
}

/// Break: sign in before the name is looked up.
#[test]
fn a_refused_or_unknown_profile_starts_no_program() {
    let desk = Desk::new();
    let why = |profile: &str| desk.session("dev-1", profile).expect_err("a refusal").to_string();
    assert_eq!(
        why("billing"),
        "no session of \"billing\" is handed out: a team lead looks there"
    );
    assert_eq!(why("prod"), "no profile \"prod\"; there is test");
    assert!(desk.started().is_empty());
}

/// Break: read a profile that nothing cuts, or a role that is none.
#[test]
fn a_table_that_would_give_too_much_does_not_read() {
    let desk = Desk::new();
    for (from, to, why) in [
        (POLICIES, "policies = []", "names neither"),
        (POLICIES, "", "names neither"),
        (
            "closed_buckets",
            "actions = [\"rds:DescribeEvents\"]\nclosed_buckets",
            "names both",
        ),
        (POLICIES, "actions = [\"rds:*\"]", "no single call"),
        (POLICIES, "actions = [\"*\"]", "no single call"),
        (POLICIES, "actions = [\"DescribeEvents\"]", "no single call"),
        ("billing =", "test =", "under both"),
        ("sign_in = \"company\"", "sign_in = \"other\"", "no program \"other\""),
        ("role/company", "user/company", "is no role"),
        ("arn:aws:iam::1", "arn:aws-us-gov:iam::1", "is no role"),
        ("closed_buckets", "closed_bucket", "unknown field"),
    ] {
        desk.lay(&TABLE.replace(from, to));
        let said = desk.accounts().expect_err(why).to_string();
        assert!(said.contains(why), "{said}");
    }
}

/// Break: leave a policy to AWS that it refuses, or count one character less than it does.
#[test]
fn a_policy_longer_than_aws_takes_does_not_read() {
    let desk = Desk::new();
    let read = |call: usize| {
        let actions = format!("actions = [\"rds:D{}\"]", "x".repeat(call));
        desk.lay(&TABLE.replace(POLICIES, &actions));
        desk.accounts()
    };
    // What the rest of the policy takes.
    let rest = 277;
    read(2048 - rest).expect("the longest that AWS takes");
    let why = read(2049 - rest).expect_err("one too long").to_string();
    assert_eq!(
        why,
        "aws.toml: the policy of \"test\" is 2049 characters long, and AWS takes 2048: name less"
    );
}

/// Break: need the file.
#[test]
fn a_company_without_the_file_has_no_accounts() {
    let desk = Desk::new();
    fs::remove_file(desk.build.path().join("aws.toml")).expect("no table");
    assert_eq!(desk.accounts().expect("nothing to read"), None);
}

/// Break: tell the sign-in program's words, which can hold a key.
#[test]
fn what_the_sign_in_program_printed_is_not_told() {
    let desk = Desk::of(r#"{"SecretAccessKey":"own-key"}"#, None);
    let why = desk.session("dev-1", "test").expect_err("no session").to_string();
    assert_eq!(why, "/bin/signs-in printed no session");
}

/// Break: keep AWS's reason from the member.
#[test]
fn a_refusal_of_aws_is_told_in_its_words() {
    let refusal = r#"{"Error":{"Code":"AccessDenied","Message":"not yours","Type":"Sender"},"RequestId":"1"}"#;
    let desk = Desk::of(SIGNED_IN, Some(refusal));
    let why = desk.session("dev-1", "test").expect_err("a refusal").to_string();
    assert_eq!(
        why,
        "AWS refused a session of arn:aws:iam::123456789012:role/company: AccessDenied: not yours"
    );
}

/// The key was replaced, or somebody ended the session. Breaks: keep the daemon's own session after AWS refused it; or sign
/// in anew for a refusal of the role.
#[test]
fn the_daemon_signs_in_again_where_aws_refuses_its_own_session() {
    let refuses = |code: &str| format!(r#"{{"Error":{{"Code":"{code}","Message":"no","Type":"Sender"}}}}"#);
    for (code, again) in [
        ("InvalidClientTokenId", true),
        ("ExpiredToken", true),
        ("AccessDenied", false),
    ] {
        let mut desk = Desk::of(SIGNED_IN, Some(Box::leak(refuses(code).into_boxed_str())));
        desk.programs.after = 2;
        desk.sessions = Sessions::of(desk.programs.clone(), desk.programs.clock.clone());
        desk.session("dev-1", "test").expect("a session");
        let second = desk.session("dev-2", "test");
        assert_eq!(second.is_ok(), again, "{code}: {second:?}");
        let started = if again {
            vec!["/bin/signs-in", "curl", "curl", "/bin/signs-in", "curl"]
        } else {
            vec!["/bin/signs-in", "curl", "curl"]
        };
        assert_eq!(desk.started(), started, "{code}");
    }
}
