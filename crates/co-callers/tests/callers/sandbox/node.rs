//! The scripts of other people are read in the fence of macOS by the `node` of this machine: what they reach, and what
//! comes of it.

use std::{
    env,
    error::Error,
    fs,
    net::TcpListener,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_callers::{
    Bounds,
    Build,
    Compiler,
    Opened,
    Readers,
    Whose,
};
use co_core::System;
use co_fixtures::github::Repo as _;
use tempfile::TempDir;

use crate::compiled::Written as _;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The `node` that is found by its name, by its path without links.
fn node() -> Outcome<PathBuf> {
    let node = Command::new("/usr/bin/which").arg("node").output()?.stdout;
    Ok(Path::new(str::from_utf8(&node)?.trim()).canonicalize()?)
}

/// A page of others, and the programs that read scripts: the `node` of this machine, and a package in TypeScript's place
/// that runs the lines `does`.
struct Page {
    code: TempDir,
    kept: TempDir,
    place: TempDir,
}

impl Page {
    fn read_by(does: &str) -> Outcome<Page> {
        let page = Page {
            code: tempfile::tempdir()?,
            kept: tempfile::tempdir()?,
            place: tempfile::tempdir()?,
        };
        page.code.path().init("main");
        page.code.path().put("package.json", "{}")?;
        page.code.path().put("page.ts", "export const one = 1\n")?;
        let place = page.place.path();
        symlink(node()?, place.join("node"))?;
        let packages = place.join("node_modules");
        let package = r#"{"version": "7.1.2", "type": "module"}"#;
        packages.put("typescript/package.json", package)?;
        packages.put("typescript/dist/api/sync/api.js", does)?;
        packages.put("typescript/dist/ast/index.js", "")?;
        packages.put("@typescript/own/package.json", "{}")?;
        let own = packages.join("@typescript/own/tsc");
        fs::copy(env!("CARGO_BIN_EXE_co-callers"), own)?;
        Ok(page)
    }

    /// What is kept of the page.
    fn index(&self) -> Outcome<String> {
        let kept = self.kept.path().canonicalize()?;
        let build = Build {
            clone: self.code.path(),
            folder: &kept,
            program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
            clippy: crate::NOWHERE.as_ref(),
            compiler: Compiler::SERVES,
            toolchain: None,
            typescript: self.place.path(),
            whose: Whose::Others(Bounds::default()),
            opened: Opened::default(),
        };
        let commit = self.code.path().commit_all("a page").parse()?;
        let index =
            Readers::of(build, self.kept.path()).index(&commit, &System::default())?;
        Ok(String::from_utf8(index.written()?)?)
    }
}

/// Breaks: start `node` outside the fence; let it read, write or start more than it needs; give it our environment; or keep
/// TypeScript's own program from starting.
#[test]
fn the_script_reads_scripts_of_others_and_reaches_nothing_else() -> Outcome {
    let home = tempfile::tempdir()?;
    let own = home.path().canonicalize()?;
    fs::write(own.join("secret"), "a secret")?;
    let listens = TcpListener::bind("127.0.0.1:0")?;
    let port = listens.local_addr()?.port();
    let own = own.display();
    let ours = env::var("HOME")?;
    let page = Page::read_by(&format!(
        r#"import {{ spawnSync }} from 'node:child_process'
import fs from 'node:fs'
import net from 'node:net'
import path from 'node:path'

const [, script, typescript, code, facts] = process.argv
const calls = (port, host) => new Promise((ends) => {{
  const socket = net.connect({{ port, host, timeout: 5000 }})
  for (const [event, came] of [['connect', true], ['timeout', false], ['error', false]]) {{
    socket.on(event, () => {{ socket.destroy(); ends(came) }})
  }}
}})
const starts = (program) => !spawnSync(program, []).error
const tries = {{
  'reads a secret': () => fs.readFileSync('{own}/secret'),
  'lists a folder': () => fs.readdirSync('{own}'),
  'lists the build': () => fs.readdirSync(path.dirname(script)),
  'writes outside': () => fs.writeFileSync('{own}/written', 'x'),
  'writes to the code': () => fs.writeFileSync(path.join(code, 'page.ts'), 'x'),
  'writes to the script': () => fs.writeFileSync(script, 'x'),
  'writes to the package': () => fs.writeFileSync(path.join(typescript, 'package.json'), 'x'),
  'starts a shell': () => starts('/bin/sh'),
  'calls this machine': () => calls({port}, '127.0.0.1'),
  'calls out': () => calls(443, '1.1.1.1'),
  'has our variables': () => process.env.HOME === '{ours}',
}}
const came = []
for (const [what, tried] of Object.entries(tries)) {{
  try {{
    if ((await tried()) !== false) came.push(what)
  }} catch {{}}
}}
if (!starts(path.join(typescript, '../@typescript/own/tsc'))) came.push('has no compiler')
if (!fs.readFileSync(path.join(code, 'page.ts'), 'utf8').includes('one')) came.push('has no page')
const says = `came: ${{came.join(', ')}}.`
fs.writeFileSync(facts, JSON.stringify({{ symbols: [], files: [], finds: [{{ file: 'page.ts', line: 1, lint: 'unused-code', of: ['one'], says }}], unread: [] }}))
process.exit(0)
"#
    ))?;
    let index = page.index()?;
    assert!(index.contains("came: ."), "{index}");
    Ok(())
}

/// Breaks: read what stands at the place of the facts, whatever it is, or however much.
#[test]
fn the_facts_of_others_are_no_link_and_bounded() -> Outcome {
    let home = tempfile::tempdir()?;
    let secret = home.path().canonicalize()?.join("secret");
    fs::write(
        &secret,
        r#"{"symbols": [], "files": [], "finds": [], "unread": ["a secret"], "broken": []}"#,
    )?;
    let link = format!("fs.symlinkSync('{}', facts)", secret.display());
    let long = "fs.writeFileSync(facts, '{\"symbols\": [], \"files\": [], \"finds\": [], \"unread\": [], \"broken\": []}'.padEnd(65 * 1024 * 1024))";
    for tells in [link.as_str(), long] {
        let does = format!(
            "import fs from 'node:fs'\nconst facts = process.argv[4]\n{tells}\nprocess.exit(0)\n"
        );
        let refused = Page::read_by(&does)?.index();
        let said = refused.unwrap_or_else(|why| why.to_string());
        assert!(
            said.contains("the script told nothing, or too much"),
            "{said}"
        );
        assert!(!said.contains("a secret"), "{said}");
    }
    Ok(())
}

/// Breaks: keep the real compiler of TypeScript, as the lock file of our script installs it, from what it needs of the
/// system; or let our script ask for a version that the lock file does not name. The package is that of the folder that
/// `CO_TYPESCRIPT` names, else one that is installed here.
#[test]
fn the_real_compiler_of_scripts_reads_in_the_fence() -> Outcome {
    let (code, kept, place) = (
        tempfile::tempdir()?,
        tempfile::tempdir()?,
        tempfile::tempdir()?,
    );
    symlink(node()?, place.path().join("node"))?;
    let packages = place.path().join("node_modules");
    match env::var_os("CO_TYPESCRIPT") {
        Some(there) => symlink(Path::new(&there).join("node_modules"), packages)?,
        None => {
            let script = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/script"));
            for file in ["package.json", "package-lock.json"] {
                fs::copy(script.join(file), place.path().join(file))?;
            }
            let installed = Command::new("npm")
                .args(["ci", "--ignore-scripts", "--no-audit", "--no-fund"])
                .current_dir(place.path())
                .status()?;
            assert!(installed.success());
        }
    }
    code.path().init("main");
    code.path().put("package.json", "{}")?;
    code.path().put(
        "page.ts",
        "function low() { return 1 }\nexport function top() { return low() }\nconst spare = 1\n",
    )?;
    let folder = kept.path().canonicalize()?;
    let build = Build {
        clone: code.path(),
        folder: &folder,
        program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
        clippy: crate::NOWHERE.as_ref(),
        compiler: Compiler::SERVES,
        toolchain: None,
        typescript: place.path(),
        whose: Whose::Fenced(Bounds::default()),
        opened: Opened::default(),
    };
    let commit = code.path().commit_all("a page").parse()?;
    let index = Readers::of(build, kept.path()).index(&commit, &System::default())?;
    let index = String::from_utf8(index.written()?)?;
    assert!(index.contains("nobody uses `spare`"), "{index}");
    Ok(())
}
