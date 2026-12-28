//! The export of the personality pin and of each kept task pin, the hook that serves them, and the links a serve
//! replaces and never follows.
//!
//! A pin is a commit, so a serve writes each folder once and serves it from its stamp after; the hook's pass is that
//! one. Where Python's hook replaced an edited or linked file in a folder already written, the verifying pass,
//! `co roles sync` with no pin, does here.

use co_fixtures::tasks::commit_id;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
};

use co_core::Sha;
use co_fixtures::github::Repo;
use co_roles::roles::{
    Committed,
    EXPORT,
    KEEP,
    PROMPTS,
    PersonalityError,
    Pins,
    Roles,
    TaskPin,
    Version,
};
use co_store::{
    called::called,
    task::Task,
};
use regex::Regex;

use super::{
    fixture::Outcome,
    pinned::{
        CORE,
        Files,
        Pinned,
        merged,
    },
};

/// A task that recorded `pin`.
fn recorded(pin: &str) -> Task {
    Task {
        id: "T-0009".into(),
        pin: Some(commit_id(pin)),
        ..Task::default()
    }
}

#[test]
fn sync_exports_the_working_set_read_only() -> Outcome {
    let company = Pinned::open()?;
    let personality = company.personality(&company.catalog()?);
    assert!(personality.sync()?);
    let export = company.root.join(EXPORT).join(&company.commit);
    assert_eq!(fs::read_to_string(export.join("agents/CORE.md"))?, CORE);
    assert!(!export.join("raw").exists());
    assert_eq!(
        fs::metadata(export.join("agents/CORE.md"))?
            .permissions()
            .mode()
            & 0o222,
        0
    );
    assert!(!personality.sync()?);
    assert_eq!(personality.drift()?, Vec::<String>::new());
    Ok(())
}

/// A sync leaves a stamped export as it is, the drift names the
/// edit, and the repair replaces it.
#[test]
fn repair_replaces_an_export_with_an_edited_file() -> Outcome {
    let company = Pinned::open()?;
    let personality = company.personality(&company.catalog()?);
    personality.sync()?;
    let core = company
        .root
        .join(EXPORT)
        .join(&company.commit)
        .join("agents/CORE.md");
    fs::set_permissions(&core, fs::Permissions::from_mode(0o644))?;
    fs::write(&core, "# Core, edited\n")?;
    let edited = vec![format!(
        "{EXPORT}/{}/agents/CORE.md differs from the pin",
        company.commit
    )];
    assert!(!personality.sync()?);
    assert_eq!(personality.drift()?, edited);
    assert!(personality.repair()?);
    assert_eq!(fs::read_to_string(&core)?, CORE);
    assert_eq!(personality.drift()?, Vec::<String>::new());
    Ok(())
}

/// Break: tell of an export that is not there, and a fresh worktree's first `co roles check` says so.
#[test]
fn check_passes_on_its_first_run_with_no_export_and_still_reports_an_edited_one()
-> Outcome {
    let company = Pinned::open()?;
    company.commit_company("cards")?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.remove()?;
    let roles = Roles {
        root: &company.root,
        personality: &personality,
        pin_state: &merged,
    };
    assert_eq!(roles.check(&catalog)?, Vec::<String>::new());
    assert!(!personality.export.exists(), "a check lays no card");
    personality.sync()?;
    let core = company
        .root
        .join(EXPORT)
        .join(&company.commit)
        .join("agents/CORE.md");
    fs::set_permissions(&core, fs::Permissions::from_mode(0o644))?;
    fs::write(&core, "# Core, edited\n")?;
    assert_eq!(
        roles.check(&catalog)?,
        [format!(
            "{EXPORT}/{}/agents/CORE.md differs from the pin",
            company.commit
        )]
    );
    Ok(())
}

#[test]
fn hook_tells_the_session_and_removes_a_stale_export_when_the_pin_cannot_be_fetched()
-> Outcome {
    let mut company = Pinned::open()?;
    let out = company.hook();
    assert!(
        out.contains(&format!("{EXPORT}/{}/ synced", company.commit)),
        "{out}"
    );
    assert!(
        out.contains(".claude/agents/developer.md is missing"),
        "{out}"
    );
    company.set_pin(&"d".repeat(40))?;
    let out = company.hook();
    let stale = Regex::new(&format!(
        r"^co roles check: {EXPORT}/d{{40}}/ is not at its pin and was removed: .*Stop and tell the {}\.\n$",
        called("manager")
    ))?;
    assert!(stale.is_match(&out), "{out}");
    assert_eq!(company.exports()?, Vec::<String>::new());
    Ok(())
}

#[test]
fn an_open_task_keeps_its_pin_after_a_bump_until_it_is_released() -> Outcome {
    let mut company = Pinned::open()?;
    let old_personality = company.commit.clone();
    let old = company.commit_company("cards one")?;
    company.checkout().keep(&commit_id(&old), "T-0001")?;
    let new_personality = company.bump("# Core, revised\n")?;
    company.commit_company("cards two")?;
    company.hook();
    let folder = company.root.join(EXPORT);
    assert_eq!(
        fs::read_to_string(folder.join(&old_personality).join("agents/CORE.md"))?,
        CORE
    );
    assert_eq!(
        fs::read_to_string(folder.join(&new_personality).join("agents/CORE.md"))?,
        "# Core, revised\n"
    );
    let prompts = folder.join(format!("{old}{PROMPTS}"));
    assert!(
        fs::read_to_string(prompts.join("developer.md"))?
            .contains("**LN-59** Answer first.")
    );
    let agent = fs::read_to_string(company.root.join(".claude/agents/developer.md"))?;
    assert!(agent.contains("# Core, revised"));
    company.checkout().release("T-0001")?;
    company.hook();
    assert_eq!(company.exports()?, [KEEP.to_owned(), new_personality]);
    Ok(())
}

/// Break: start git in the cache without the switches of the store's, and its folder names a program that each fetch runs.
#[test]
fn a_hook_in_the_cache_runs_at_no_fetch() -> Outcome {
    let mut company = Pinned::open()?;
    company.hook();
    let cache = company.root.join(".git/personality.git");
    let ran = company.tmp().join("ran");
    let hook = cache.join("hooks/pre-auto-gc");
    fs::create_dir_all(cache.join("hooks"))?;
    fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", ran.display()))?;
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
    // Each fetch leaves a pack, and git tidies up from the first one on, before it ends.
    let mut config = fs::read_to_string(cache.join("config"))?;
    config += "[fetch]\n\tunpackLimit = 1\n[gc]\n\tautoPackLimit = 1\n\tautoDetach = false\n\
               [maintenance]\n\tautoDetach = false\n";
    fs::write(cache.join("config"), config)?;

    for core in ["# Core, revised\n", "# Core, revised again\n"] {
        let pin = company.bump(core)?;
        company.hook();
        assert!(company.exports()?.contains(&pin), "{pin} is fetched");
    }

    assert!(!ran.exists());
    Ok(())
}

#[test]
fn a_task_pin_serves_the_prompts_committed_at_it_byte_for_byte() -> Outcome {
    let company = Pinned::open()?;
    let pinned = company.commit_company("cards")?;
    company.checkout().keep(&commit_id(&pinned), "T-0001")?;
    company.edit_roles(
        "read = []",
        r#"read = [["each review", "roles/HABITS.md"]]"#,
    )?;
    company.commit_company("a new read row on main")?;
    company.hook();
    let prompts = company.root.join(EXPORT).join(format!("{pinned}{PROMPTS}"));
    for name in ["developer.md", "reviewer.md"] {
        let committed = company
            .root
            .run(&["show", &format!("{pinned}:.claude/agents/{name}")])
            + "\n";
        assert_eq!(fs::read_to_string(prompts.join(name))?, committed, "{name}");
    }
    assert!(
        !fs::read_to_string(prompts.join("developer.md"))?.contains("roles/HABITS.md")
    );
    assert_eq!(
        TaskPin::new(&company.root, &commit_id(&pinned)).drift()?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn a_kept_personality_sha_from_before_task_pins_is_dropped_with_a_note() -> Outcome {
    let company = Pinned::open()?;
    company.commit_company("cards")?;
    company
        .checkout()
        .keep(&commit_id(&company.commit), "T-0003")?;
    let out = company.hook();
    let short = &company.commit[..7];
    assert!(
        out.contains(&format!(
            "dropped pin {short} of T-0003: not a company commit"
        )),
        "{out}"
    );
    assert!(company.checkout().kept()?.is_empty());
    Ok(())
}

#[test]
fn a_brief_for_a_role_the_task_pin_has_no_prompt_for_is_refused_with_the_reason()
-> Outcome {
    let company = Pinned::open()?;
    let pin = TaskPin::resolve(
        &company.root,
        &commit_id(&company.commit_company("cards")?),
        &merged,
    )?;
    pin.require(&["developer", "reviewer"])?;
    let refused = pin
        .require(&["architect"])
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    let reason = format!(
        "the task's pin {} has no .claude/agents/architect.md",
        pin.short()
    );
    assert!(refused.contains(&reason), "{refused}");
    let unknown = TaskPin::resolve(&company.root, &commit_id(&"e".repeat(40)), &merged);
    let unknown = unknown.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        unknown.contains("not a commit of this repository"),
        "{unknown}"
    );
    Ok(())
}

#[test]
fn a_pin_off_origins_main_is_refused() -> Outcome {
    let company = Pinned::open()?;
    company.commit_company("cards")?;
    company.root.run(&["checkout", "-q", "-b", "side"]);
    company
        .root
        .run(&["commit", "-q", "--allow-empty", "-m", "unreviewed"]);
    let side = company.root.head();
    company.root.run(&["checkout", "-q", "main"]);
    match TaskPin::resolve(&company.root, &commit_id(&side), &merged) {
        Err(e @ PersonalityError::NotMerged(_)) => {
            assert!(
                e.to_string()
                    .contains(&format!("{side} is not on origin's main")),
                "{e}"
            );
        }
        other => panic!("{side} was not refused as unmerged: {other:?}"),
    }
    Ok(())
}

#[test]
fn a_pin_this_clone_lacks_is_fetched_from_origin_before_it_counts_as_unknown() -> Outcome
{
    let company = Pinned::open()?;
    company.commit_company("cards")?;
    let upstream = company.tmp().join("upstream");
    company.root.copy_to(&upstream);
    upstream.run(&["commit", "-q", "--allow-empty", "-m", "merged later"]);
    let later = upstream.head();
    company.root.run(&[
        "remote",
        "set-url",
        "origin",
        &upstream.display().to_string(),
    ]);
    assert_eq!(
        TaskPin::resolve(&company.root, &commit_id(&later), &merged)?.commit,
        commit_id(&later)
    );
    Ok(())
}

#[test]
fn a_brief_or_sync_naming_another_pin_than_the_task_recorded_is_refused() -> Outcome {
    let company = Pinned::open()?;
    let pinned = company.commit_company("cards")?;
    let other = "f".repeat(40);
    let pins = Pins {
        root: &company.root,
        pin_state: &merged,
    };
    let refused = pins.of(&commit_id(&pinned), Some(&recorded(&other)));
    let refused = refused.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        refused.contains(&format!("T-0009 is pinned at {other}, not {pinned}")),
        "{refused}"
    );
    let task = recorded(&pinned);
    assert_eq!(
        pins.of(&commit_id(&pinned), Some(&task))?.commit,
        commit_id(&pinned)
    );
    assert_eq!(
        pins.of(&commit_id(&pinned), None)?.commit,
        commit_id(&pinned)
    );
    Ok(())
}

/// Break: name the pin's folder by the commit as it was typed.
#[test]
fn a_pin_typed_in_capitals_is_the_same_pin() -> Outcome {
    let company = Pinned::open()?;
    let pinned = company.commit_company("cards")?;
    let typed =
        TaskPin::resolve(&company.root, &commit_id(&pinned.to_uppercase()), &merged)?;
    assert_eq!(typed, TaskPin::new(&company.root, &commit_id(&pinned)));
    Ok(())
}

/// Break: take any text as the personality's commit.
#[test]
fn a_personality_pinned_by_a_short_commit_is_refused_at_its_line() -> Outcome {
    let mut company = Pinned::open()?;
    let short = company.commit[..7].to_owned();
    company.set_pin(&short)?;
    let refused = company
        .catalog()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        refused.contains(&format!("commit = \"{short}\"")),
        "{refused}"
    );
    assert!(refused.contains("not a sha: 40 hex digits"), "{refused}");
    Ok(())
}

#[test]
fn sync_keeps_a_pin_only_when_it_is_the_one_the_task_recorded() -> Outcome {
    let company = Pinned::open()?;
    let pinned = company.commit_company("cards")?;
    let other = "f".repeat(40);
    let pins = Pins {
        root: &company.root,
        pin_state: &merged,
    };
    let refused = pins.keep(&commit_id(&pinned), "T-0009", Some(&recorded(&other)));
    let refused = refused.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        refused.contains(&format!("T-0009 is pinned at {other}")),
        "{refused}"
    );
    assert!(company.checkout().kept()?.is_empty());
    pins.keep(&commit_id(&pinned), "T-0009", Some(&recorded(&pinned)))?;
    let kept: Vec<(Sha, Vec<String>)> = company.checkout().kept()?.into_iter().collect();
    assert_eq!(kept, [(pinned.parse()?, vec!["T-0009".to_owned()])]);
    Ok(())
}

#[test]
fn a_symlinked_export_folder_is_refused_and_its_target_untouched() -> Outcome {
    let company = Pinned::open()?;
    let victim = company.tmp().join("victim");
    fs::create_dir_all(victim.join("work"))?;
    fs::write(victim.join("precious.txt"), "keep me\n")?;
    company.root.join(EXPORT).link_to(&victim)?;
    let out = company.hook();
    let refused = Regex::new(&format!(
        r"^co roles hook: .*is a symlink or a file.*Stop and tell the {}\.\n$",
        called("manager")
    ))?;
    assert!(refused.is_match(&out), "{out}");
    assert_eq!(victim.names()?, ["precious.txt", "work"]);
    Ok(())
}

/// The hook replaces a linked prompts folder,
/// which it has to write; the verifying sync replaces a link inside a written folder. Neither writes through one.
#[test]
fn symlinks_inside_the_export_folder_are_replaced_never_followed() -> Outcome {
    let company = Pinned::open()?;
    let pinned = company.commit_company("cards")?;
    company.checkout().keep(&commit_id(&pinned), "T-0001")?;
    company.hook();
    let victim = company.victim()?;
    let folder = company.root.join(EXPORT);
    let (prompts, export) = (
        folder.join(format!("{pinned}{PROMPTS}")),
        folder.join(&company.commit),
    );
    fs::remove_dir_all(&prompts)?;
    prompts.link_to(&victim)?;
    export
        .join("agents/zz.md")
        .link_to(&victim.join("secret"))?;
    company.hook();
    victim.untouched()?;
    assert!(!prompts.is_symlink());
    assert_eq!(prompts.names()?, [".pin", "developer.md", "reviewer.md"]);
    company.verify()?;
    assert!(!export.join("agents/zz.md").exists());
    prompts.join("zz.md").link_to(&victim.join("secret"))?;
    let stray = format!(
        "{EXPORT}/{pinned}{PROMPTS}/zz.md is not a role prompt at {}",
        &pinned[..7]
    );
    assert_eq!(
        TaskPin::new(&company.root, &commit_id(&pinned)).drift()?,
        [stray]
    );
    company.verify()?;
    assert!(!prompts.join("zz.md").is_symlink());
    victim.untouched()
}

#[test]
fn a_symlinked_folder_inside_an_export_is_replaced_not_followed() -> Outcome {
    let company = Pinned::open()?;
    company.hook();
    let victim = company.victim()?;
    let agents = company
        .root
        .join(EXPORT)
        .join(&company.commit)
        .join("agents");
    fs::remove_dir_all(&agents)?;
    agents.link_to(&victim)?;
    company.hook();
    victim.untouched()?;
    company.verify()?;
    assert!(!agents.is_symlink());
    assert_eq!(fs::read_to_string(agents.join("CORE.md"))?, CORE);
    victim.untouched()
}

#[test]
fn a_symlinked_keep_list_is_refused_and_its_target_untouched() -> Outcome {
    let company = Pinned::open()?;
    let victim = company.victim()?;
    fs::create_dir(company.root.join(EXPORT))?;
    company
        .root
        .join(EXPORT)
        .join(KEEP)
        .link_to(&victim.join("developer.md"))?;
    let refused = company
        .checkout()
        .release("T-x")
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        refused.contains("is a symlink, not the keep list"),
        "{refused}"
    );
    let out = company.hook();
    assert!(out.contains("is a symlink, not the keep list"), "{out}");
    victim.untouched()
}

#[test]
fn prune_removes_a_symlinked_entry_without_following_it() -> Outcome {
    let company = Pinned::open()?;
    company.hook();
    let victim = company.tmp().join("victim");
    fs::create_dir(&victim)?;
    fs::write(victim.join("precious.txt"), "keep me\n")?;
    company.root.join(EXPORT).join("link").link_to(&victim)?;
    let exports = BTreeSet::from([company.commit.parse()?]);
    assert_eq!(
        company.checkout().prune(&exports, &BTreeSet::new())?,
        ["link"]
    );
    assert!(victim.join("precious.txt").exists());
    Ok(())
}

#[test]
fn section_stops_at_the_next_heading_of_its_level_or_a_rule() -> Outcome {
    let company = Pinned::open()?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    personality.sync()?;
    let [one_page, combine] = [&catalog.texts.start[0], &catalog.texts.start[1]]
        .map(|s| personality.section(s));
    assert_eq!(
        one_page?,
        "## The kitchen, on one page\n\nCount the plates before you cook.\n"
    );
    let combine = combine?;
    assert!(combine.starts_with("### Which pan first"), "{combine}");
    assert!(!combine.contains("Traces"), "{combine}");
    Ok(())
}

#[test]
fn committed_reads_every_pin_in_one_batch_and_fails_only_the_pin_without_its_files()
-> Outcome {
    let company = Pinned::open()?;
    let first = company.commit_company("cards")?;
    company.edit_roles(
        "read = []",
        r#"read = [["each review", "roles/HABITS.md"]]"#,
    )?;
    let second = company.commit_company("a new read row on main")?;
    let unknown = "e".repeat(40);
    let pins = [&first, &unknown, &second]
        .map(|commit| TaskPin::new(&company.root, &commit_id(commit)));
    let committed = TaskPin::committed(&company.root, &pins)?;
    assert_eq!(committed.len(), 3);
    for (commit, read) in [(&first, &committed[0]), (&second, &committed[2])] {
        let prompts: BTreeMap<String, String> = ["developer.md", "reviewer.md"]
            .map(|name| {
                let id = company
                    .root
                    .run(&["rev-parse", &format!("{commit}:.claude/agents/{name}")]);
                (name.to_owned(), id)
            })
            .into();
        let want = Committed {
            prompts,
            personality: Version::pinned(commit_id(&company.commit)),
        };
        assert_eq!(read.as_ref().map_err(ToString::to_string)?, &want);
    }
    let missing = format!(
        ".claude/agents is missing at {}: `co roles gen` writes it, and it belongs in a commit on main",
        &unknown[..7]
    );
    assert!(
        matches!(&committed[1], Err(PersonalityError::Pin(why)) if *why == missing),
        "{:?}",
        committed[1]
    );
    Ok(())
}

/// Two task pins on one personality, its
/// export edited and one byte added to a served prompt; the check names the export once and the one prompt.
#[test]
fn check_names_each_drift_once_however_many_pins_share_a_personality() -> Outcome {
    let company = Pinned::open()?;
    let first = company.commit_company("cards")?;
    company.edit_roles(
        "read = []",
        r#"read = [["each review", "roles/HABITS.md"]]"#,
    )?;
    let second = company.commit_company("a new read row on main")?;
    company.checkout().keep(&commit_id(&first), "T-0001")?;
    company.checkout().keep(&commit_id(&second), "T-0002")?;
    company.hook();
    let core = company
        .root
        .join(EXPORT)
        .join(&company.commit)
        .join("agents/CORE.md");
    fs::set_permissions(&core, fs::Permissions::from_mode(0o644))?;
    fs::write(&core, "# Core, edited\n")?;
    let prompt = company
        .root
        .join(EXPORT)
        .join(format!("{second}{PROMPTS}"))
        .join("developer.md");
    let text = fs::read_to_string(&prompt)? + " ";
    fs::set_permissions(&prompt, fs::Permissions::from_mode(0o644))?;
    fs::write(&prompt, text)?;
    let catalog = company.catalog()?;
    let personality = company.personality(&catalog);
    let roles = Roles {
        root: &company.root,
        personality: &personality,
        pin_state: &merged,
    };
    let problems = roles.check(&catalog)?;
    let core = format!(
        "{EXPORT}/{}/agents/CORE.md differs from the pin",
        company.commit
    );
    let prompt = format!(
        "{EXPORT}/{second}{PROMPTS}/developer.md is missing or differs from {}",
        &second[..7]
    );
    assert_eq!(
        problems.iter().filter(|p| **p == core).count(),
        1,
        "{problems:#?}"
    );
    assert!(problems.contains(&prompt), "{problems:#?}");
    let first_prompts = format!("{first}{PROMPTS}");
    assert!(
        !problems.iter().any(|p| p.contains(&first_prompts)),
        "{problems:#?}"
    );
    Ok(())
}

/// Break: leave the pattern out, and the export lacks the files it names while the drift check passes.
#[test]
fn a_pattern_it_cannot_read_is_refused() -> Outcome {
    let company = Pinned::open()?;
    let mut catalog = company.catalog()?;
    catalog.texts.paths.push("roles/*.{md".to_owned());
    let refused = company
        .personality(&catalog)
        .sync()
        .map_err(|e| e.to_string());
    assert!(
        refused
            .as_ref()
            .is_err_and(|why| why.contains("roles/*.{md")),
        "{refused:?}"
    );
    Ok(())
}

/// Breaks: name the texts by the commit that holds them, and no prompt can stand in one commit with its texts; or leave the
/// path, the mode or the bytes of a file out of the name.
#[test]
fn the_company_s_own_texts_and_their_prompts_land_in_one_commit() -> Outcome {
    let company = Pinned::unpinned()?;
    company.commit_company("cards")?;
    company.hook();
    let (name, core) = company.exported("agents/CORE.md")?;
    assert_eq!(core, CORE);
    let prompt = company.root.join(".claude/agents/developer.md");
    assert!(fs::read_to_string(&prompt)?.contains(&name[..7]));
    assert_eq!(company.hook(), "", "nothing new, nothing wrong");

    company.root.join("docs/other.md").write("another file\n")?;
    company.root.commit_paths(&["docs"], "a file beside them");
    assert_eq!(company.hook(), "", "the name holds");

    let agents = company.root.join("agents");
    let mut names = BTreeSet::from([name]);
    let texts: [&dyn Fn() -> Outcome; 3] = [
        &|| agents.join("CORE.md").write("# Core, revised\n"),
        &|| {
            Ok(fs::rename(
                agents.join("reviewer.md"),
                agents.join("another.md"),
            )?)
        },
        &|| {
            let script = fs::Permissions::from_mode(0o755);
            Ok(fs::set_permissions(agents.join("another.md"), script)?)
        },
    ];
    for (at, change) in texts.iter().enumerate() {
        change()?;
        company.root.run(&["add", "-A", "agents"]);
        company.root.run(&["commit", "-q", "-m", "texts"]);
        let personality = company.personality(&company.catalog()?);
        assert!(names.insert(personality.version.name.to_string()), "{at}");
    }
    Ok(())
}

/// Breaks: read a task's texts at the checkout's commit in place of the task's own; take an export for whole by its folder
/// alone; or look for a pinned cache.
#[test]
fn a_task_keeps_the_company_s_texts_of_its_own_commit() -> Outcome {
    let company = Pinned::unpinned()?;
    let old = company.commit_company("cards one")?;
    company.checkout().keep(&commit_id(&old), "T-0001")?;
    let first = company.personality(&company.catalog()?).version;
    company
        .root
        .join("agents/CORE.md")
        .write("# Core, revised\n")?;
    company.root.commit_paths(&["agents"], "texts");
    company.commit_company("cards two")?;
    company.hook();
    let now = company.personality(&company.catalog()?).version;

    let folder = company.root.join(EXPORT);
    let core = |name: &Sha| {
        fs::read_to_string(folder.join(name.as_str()).join("agents/CORE.md"))
    };
    assert_eq!(core(&first.name)?, CORE);
    assert_eq!(core(&now.name)?, "# Core, revised\n");
    let prompts = folder.join(format!("{old}{PROMPTS}/developer.md"));
    assert!(fs::read_to_string(prompts)?.contains(&format!("{EXPORT}/{}/", first.name)));
    assert_eq!(company.hook(), "", "nothing new, nothing wrong");
    let verified = company.verify()?;
    assert_eq!((verified.changed, verified.problems), (vec![], vec![]));

    fs::remove_dir_all(folder.join(first.name.as_str()))?;
    company.hook();
    assert_eq!(
        core(&first.name)?,
        CORE,
        "laid again from the task's commit"
    );
    assert!(!company.root.join(".git/personality.git").exists());
    company.checkout().release("T-0001")?;
    company.hook();
    assert_eq!(company.exports()?, [KEEP.to_owned(), now.name.to_string()]);
    Ok(())
}

/// The name of the company's own texts is no commit. Break: hand it to git.
#[test]
fn an_export_named_by_its_texts_reads_what_it_lacks_at_the_commit_of_its_stamp() -> Outcome
{
    let company = Pinned::unpinned()?;
    company.commit_company("cards")?;
    company.hook();
    let (name, _) = company.exported("agents/CORE.md")?;
    let here = company.personality(&company.catalog()?);
    let named = here.of_commit(commit_id(&name))?;
    assert_eq!(named.version.name, commit_id(&name));
    assert!(
        !company
            .root
            .join(EXPORT)
            .join(&name)
            .join("docs/org.md")
            .exists()
    );
    assert!(named.read("docs/org.md")?.contains("**Developer**"));
    let at = here.of_commit(commit_id(&company.root.head()))?;
    assert_eq!(at.version.name, commit_id(&name));
    Ok(())
}

/// Break: take them, and each prompt that is made changes the name that stands in it.
#[test]
fn texts_that_take_in_the_prompts_or_name_half_a_pin_are_refused() -> Outcome {
    let paths = r#"paths = ["*.md", "agents", "roles"]"#;
    for wrong in [".claude", ".claude/agents", ".claude/agents/*.md"] {
        let company = Pinned::unpinned()?;
        company.edit_roles(paths, &format!(r#"paths = ["agents", "{wrong}"]"#))?;
        let refused = company.catalog().err().map(|e| e.to_string());
        let refused = refused.unwrap_or_default();
        assert!(refused.contains(".claude/agents/developer.md"), "{refused}");
    }
    for half in [r#"repo = "ada/personality""#, "commit = "] {
        let company = Pinned::open()?;
        let roles = company.root.join("build/roles.toml");
        let text = fs::read_to_string(&roles)?;
        let kept: Vec<&str> = text
            .lines()
            .filter(|line| !line.starts_with(half))
            .collect();
        fs::write(&roles, kept.join("\n"))?;
        let refused = company.catalog().err().map(|e| e.to_string());
        let refused = refused.unwrap_or_default();
        assert!(refused.contains("both `repo` and `commit`"), "{refused}");
    }
    Ok(())
}

/// Break: fetch whenever an export is laid.
#[test]
fn a_pinned_commit_that_is_there_is_not_fetched_again() -> Outcome {
    let company = Pinned::open()?;
    let personality = company.personality(&company.catalog()?);
    personality.sync()?;
    fs::remove_dir_all(&company.remote)?;
    personality.remove()?;
    assert!(company.personality(&company.catalog()?).sync()?);
    let core = Path::new("agents/CORE.md");
    assert_eq!(fs::read_to_string(personality.export.join(core))?, CORE);
    Ok(())
}
