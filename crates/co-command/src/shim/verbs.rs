//! gh's own commands and verbs at 2.87.

/// gh's commands and help topics, as `gh help` lists them; any other first word is an alias or an extension.
pub const GH_COMMANDS: [&str; 43] = [
    "accessibility",
    "actions",
    "agent-task",
    "alias",
    "api",
    "attestation",
    "auth",
    "browse",
    "cache",
    "codespace",
    "completion",
    "config",
    "copilot",
    "environment",
    "exit-codes",
    "extension",
    "formatting",
    "gist",
    "gpg-key",
    "help",
    "issue",
    "label",
    "licenses",
    "mintty",
    "org",
    "pr",
    "preview",
    "project",
    "reference",
    "release",
    "repo",
    "ruleset",
    "run",
    "search",
    "secret",
    "ssh-key",
    "status",
    "variable",
    "version",
    "workflow",
    "cs",
    "ext",
    "rs",
];

/// The verbs of each command that takes one, its short names included, and of each verb that takes another, as their
/// `--help` lists them; any other word there is an alias, or a verb of another gh. A command without a row takes no
/// verb: the words and flags after it are its own.
const VERBS: [(&str, &[&str]); 32] = [
    ("agent-task", &["create", "list", "view"]),
    ("alias", &["delete", "import", "list", "ls", "set"]),
    ("attestation", &["download", "trusted-root", "verify"]),
    (
        "auth",
        &[
            "login",
            "logout",
            "refresh",
            "setup-git",
            "status",
            "switch",
            "token",
        ],
    ),
    ("cache", &["delete", "list", "ls"]),
    ("codespace", CODESPACE),
    ("config", &["clear-cache", "get", "list", "ls", "set"]),
    ("cs", CODESPACE),
    ("ext", EXTENSION),
    ("extension", EXTENSION),
    (
        "gist",
        &[
            "clone", "create", "delete", "edit", "list", "ls", "new", "rename", "view",
        ],
    ),
    ("gpg-key", &["add", "delete", "list", "ls"]),
    (
        "issue",
        &[
            "close", "comment", "create", "delete", "develop", "edit", "list", "lock",
            "ls", "new", "pin", "reopen", "status", "transfer", "unlock", "unpin",
            "view",
        ],
    ),
    (
        "label",
        &["clone", "create", "delete", "edit", "list", "ls"],
    ),
    ("org", &["list", "ls"]),
    (
        "pr",
        &[
            "checkout",
            "checks",
            "close",
            "co",
            "comment",
            "create",
            "diff",
            "edit",
            "list",
            "lock",
            "ls",
            "merge",
            "new",
            "ready",
            "reopen",
            "revert",
            "review",
            "status",
            "unlock",
            "update-branch",
            "view",
        ],
    ),
    ("preview", &["prompter"]),
    (
        "project",
        &[
            "close",
            "copy",
            "create",
            "delete",
            "edit",
            "field-create",
            "field-delete",
            "field-list",
            "item-add",
            "item-archive",
            "item-create",
            "item-delete",
            "item-edit",
            "item-list",
            "link",
            "list",
            "ls",
            "mark-template",
            "unlink",
            "view",
        ],
    ),
    (
        "release",
        &[
            "create",
            "delete",
            "delete-asset",
            "download",
            "edit",
            "list",
            "ls",
            "new",
            "upload",
            "verify",
            "verify-asset",
            "view",
        ],
    ),
    (
        "repo",
        &[
            "archive",
            "autolink",
            "clone",
            "create",
            "delete",
            "deploy-key",
            "edit",
            "fork",
            "gitignore",
            "license",
            "list",
            "ls",
            "new",
            "rename",
            "set-default",
            "sync",
            "unarchive",
            "view",
        ],
    ),
    (
        "repo autolink",
        &["create", "delete", "list", "ls", "new", "view"],
    ),
    ("repo deploy-key", &["add", "delete", "list", "ls"]),
    ("repo gitignore", &["list", "ls", "view"]),
    ("repo license", &["list", "ls", "view"]),
    ("rs", RULESET),
    ("ruleset", RULESET),
    (
        "run",
        &[
            "cancel", "delete", "download", "list", "ls", "rerun", "view", "watch",
        ],
    ),
    ("search", &["code", "commits", "issues", "prs", "repos"]),
    ("secret", &["delete", "list", "ls", "remove", "set"]),
    ("ssh-key", &["add", "delete", "list", "ls"]),
    (
        "variable",
        &["delete", "get", "list", "ls", "remove", "set"],
    ),
    (
        "workflow",
        &["disable", "enable", "list", "ls", "run", "view"],
    ),
];

/// The verbs of `codespace` and `cs`.
const CODESPACE: &[&str] = &[
    "code", "cp", "create", "delete", "edit", "jupyter", "list", "logs", "ls", "ports",
    "rebuild", "ssh", "stop", "view",
];

/// The verbs of `extension` and `ext`.
const EXTENSION: &[&str] = &[
    "browse", "create", "exec", "install", "list", "ls", "remove", "search", "upgrade",
];

/// The verbs of `ruleset` and `rs`.
const RULESET: &[&str] = &["check", "list", "ls", "view"];

/// The verbs `command`, or a command and its verb, takes; None where it takes none.
pub(crate) fn verbs(command: &str) -> Option<&'static [&'static str]> {
    VERBS
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, verbs)| *verbs)
}
