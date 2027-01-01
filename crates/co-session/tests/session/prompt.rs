//! A transcript's prompts and cut markers, read line by line as Claude Code writes them, and read again from a place.

use std::{
    fs,
    sync::atomic::{
        AtomicBool,
        Ordering,
    },
    thread,
    time::Duration,
};

use co_session::{
    prompt::Why,
    summon::Summon,
};

use crate::asked::{
    AT,
    Asked,
    CO,
    Fields,
    Seen,
    Shape,
    UUID,
};

const MARKER: &str = "[Request interrupted by user]";

#[test]
fn a_persons_words_fold_and_lose_the_apps_notes() {
    let typed = |text: &str| Asked::one(&Fields::person(Shape::text(text)));
    assert_eq!(
        typed("hello   world\n\tagain"),
        Seen::typed("hello world again")
    );
    assert_eq!(
        typed(
            "before <system-reminder>a</system-reminder> mid <system-reminder>b</system-reminder> end"
        ),
        Seen::typed("before end")
    );
    assert_eq!(
        typed("before <system-reminder>never closed"),
        Seen::typed("before")
    );
    assert_eq!(
        typed("a\u{1c}b\u{1f}c\u{a0}d\u{2028}e\u{200b}f"),
        Seen::typed("a b c d e\u{200b}f")
    );
}

#[test]
fn a_persons_text_blocks_join_and_other_blocks_are_passed_over() {
    let blocks = Shape::List(vec![
        Shape::block("text", Shape::text("one")),
        Shape::block("image", Shape::Absent),
        Shape::block("text", Shape::text("two <system-reminder>r")),
    ]);
    assert_eq!(Asked::one(&Fields::person(blocks)), Seen::typed("one two"));
}

/// What of `text`, a prompt that a person sent, is their own.
fn own(text: &str) -> String {
    match Asked::one(&Fields::person(Shape::text(text))) {
        Seen::Prompt { own, .. } => own,
        other => panic!("{text}: {other:?}"),
    }
}

#[test]
fn pasted_blocks_are_in_the_words_and_not_the_persons_own() {
    let text = "mine <pasted_content id=\"b1c4\">pasted</pasted_content id=\"b1c4\"> more \
                <pasted_content id=\"07fe\">never closed";
    let seen = Asked::one(&Fields::person(Shape::text(text)));
    let expected = Seen::Prompt {
        person: true,
        words: text.to_owned(),
        own: "mine more".to_owned(),
        cwd: String::new(),
    };
    assert_eq!(seen, expected);
}

/// Breaks: drop what a person wrote between two pasted blocks or after the last.
#[test]
fn words_around_pasted_blocks_are_the_persons_own() {
    let text = "before\n<pasted_content id=\"b1c4\">\none\n</pasted_content id=\"b1c4\">\nbetween\n\
                <pasted_content id=\"07fe\">\ntwo\n</pasted_content id=\"07fe\">\nafter";
    assert_eq!(own(text), "before between after");
}

/// Breaks: end a block at a mark that is not its own.
#[test]
fn a_pasted_block_ends_only_at_the_mark_with_its_id() {
    for inside in [
        "</pasted_content>",
        "</pasted_content id=\"07fe\">",
        "<pasted_content id=\"07fe\">x</pasted_content id=\"07fe\">",
        "<pasted_content>x</pasted_content>",
    ] {
        let open = format!("mine <pasted_content id=\"b1c4\">\n{inside}\npasted");
        assert_eq!(own(&open), "mine", "{inside}");
        let closed = format!("{open}\n</pasted_content id=\"b1c4\"> more");
        assert_eq!(own(&closed), "mine more", "{inside}");
    }
    let twice = "mine <pasted_content id=\"b1c4\">a</pasted_content id=\"b1c4\"> pasted \
                 </pasted_content id=\"b1c4\"> more";
    assert_eq!(own(twice), "mine more");
}

/// Claude Code gives all blocks of a message one id, and what was pasted may hold the same marks as what stands between
/// two blocks.
#[test]
fn words_between_pasted_blocks_of_one_id_count_as_pasted() {
    let text = "before <pasted_content id=\"b1c4\">one</pasted_content id=\"b1c4\"> between \
                <pasted_content id=\"b1c4\">two</pasted_content id=\"b1c4\"> after";
    assert_eq!(own(text), "before after");
}

#[test]
fn a_pasted_block_without_an_id_ends_at_a_mark_without_one() {
    assert_eq!(
        own(
            "mine <pasted_content>pasted</pasted_content> more <pasted_content>never closed"
        ),
        "mine more"
    );
    assert_eq!(
        own("mine <pasted_content>a</pasted_content id=\"b1c4\">b</pasted_content> more"),
        "mine more"
    );
}

#[test]
fn the_company_and_the_apps_prompts_are_no_prompts() {
    for origin in ["peer", "plugin", "task-notification"] {
        let line = Fields::user(Shape::text("from elsewhere")).from(origin);
        assert_eq!(Asked::one(&line), Seen::Nothing, "{origin}");
    }
}

#[test]
fn a_prompt_of_no_known_origin_is_nobodys() {
    assert_eq!(
        Asked::one(&Fields::user(Shape::text("who knows"))),
        Seen::nobodys()
    );
}

#[test]
fn the_watchers_summons_is_no_prompt_unless_a_person_typed_it() {
    let summons = Summon {
        ids: vec!["M-1", "M-22"],
        co: CO,
    }
    .to_string();
    assert_eq!(
        Asked::one(&Fields::user(Shape::text(&summons))),
        Seen::Nothing
    );
    assert_eq!(
        Asked::one(&Fields::user(Shape::blocks(&summons))),
        Seen::Nothing
    );
    assert_eq!(
        Asked::one(&Fields::person(Shape::text(&summons))),
        Seen::typed(&summons)
    );
    let elsewhere = summons.replace(CO, "/elsewhere/bin/co");
    assert_eq!(
        Asked::one(&Fields::user(Shape::text(&elsewhere))),
        Seen::nobodys()
    );
}

/// Transcripts hold summonses co wrote before an answer named its ask, and while it served meetings, with a clause naming
/// `co meet say`.
#[test]
fn a_summons_of_earlier_builds_is_no_prompt() {
    let meeting = format!(
        "; a meeting's message in its meeting, `{CO} meet say <G-…> --body-file -`"
    );
    for clause in ["", &meeting] {
        let earlier = format!(
            "2 unread company messages (M-1, M-22). Run `{CO} msg inbox`, act on them, and answer with `{CO} msg send \
             <sender> --body-file -`{clause}; a notice needs no answer."
        );
        assert_eq!(
            Asked::one(&Fields::user(Shape::text(&earlier))),
            Seen::Nothing,
            "{earlier}"
        );
    }
    assert!(
        !Summon {
            ids: vec!["M-1"],
            co: CO
        }
        .to_string()
        .contains("meet")
    );
}

#[test]
fn a_marker_block_is_a_cut() {
    assert_eq!(Asked::one(&Fields::user(Shape::blocks(MARKER))), Seen::Cut);
    let tool_use = "[Request interrupted by user for tool use]";
    assert_eq!(
        Asked::one(&Fields::user(Shape::blocks(tool_use))),
        Seen::Cut
    );
    let spaced = format!(" \u{1c}{MARKER}\u{3000}");
    assert_eq!(Asked::one(&Fields::user(Shape::blocks(&spaced))), Seen::Cut);
}

#[test]
fn a_marker_with_a_prompt_source_or_as_plain_text_is_a_prompt() {
    let sourced = |source| Fields {
        prompt_source: source,
        ..Fields::user(Shape::blocks(MARKER))
    };
    assert_eq!(Asked::one(&sourced(Shape::text("x"))), Seen::nobodys());
    assert_eq!(
        Asked::one(&Fields::user(Shape::text(MARKER))),
        Seen::nobodys()
    );
    assert_eq!(
        Asked::one(&Fields::person(Shape::blocks(MARKER))),
        Seen::typed(MARKER)
    );
}

#[test]
fn a_queued_command_is_a_prompt() {
    assert_eq!(
        Asked::one(&Fields::queued("queued words", "human")),
        Seen::typed("queued words")
    );
    assert_eq!(
        Asked::one(&Fields::queued("from a peer", "peer")),
        Seen::Nothing
    );
    let listed = Fields {
        attachment: Shape::List(vec![Shape::text("queued_command")]),
        ..Fields::queued("", "human")
    };
    assert_eq!(Asked::one(&listed), Seen::Unparsed(Why::NoEntry));
}

#[test]
fn tool_results_subagents_meta_and_compactions_are_no_prompts() {
    let result = Shape::List(vec![Shape::block("tool_result", Shape::Absent)]);
    assert_eq!(Asked::one(&Fields::person(result)), Seen::Nothing);
    let side = Fields {
        is_sidechain: Shape::Flag(true),
        ..Fields::person(Shape::text("side"))
    };
    assert_eq!(Asked::one(&side), Seen::Nothing);
    let main = Fields {
        is_sidechain: Shape::Flag(false),
        ..Fields::person(Shape::text("main"))
    };
    assert_eq!(Asked::one(&main), Seen::typed("main"));
    let meta = Fields {
        is_meta: Shape::Flag(true),
        ..Fields::person(Shape::text("meta"))
    };
    assert_eq!(Asked::one(&meta), Seen::Nothing);
    let compact = Fields {
        is_compact_summary: Shape::Flag(true),
        ..Fields::person(Shape::text("compact"))
    };
    assert_eq!(Asked::one(&compact), Seen::Nothing);
}

#[test]
fn an_apps_command_has_no_words() {
    let command = Fields::person(Shape::text("<command-name>/clear</command-name>"));
    assert_eq!(Asked::one(&command), Seen::typed(""));
}

#[test]
fn a_prompt_keeps_its_sessions_directory() {
    let line = Fields {
        cwd: Shape::text("/work"),
        ..Fields::person(Shape::text("here"))
    };
    let expected = Seen::Prompt {
        person: true,
        words: "here".to_owned(),
        own: "here".to_owned(),
        cwd: "/work".to_owned(),
    };
    assert_eq!(Asked::one(&line), expected);
}

#[test]
fn a_line_that_is_no_json_or_no_object_is_unparsed() {
    let cut_short = format!(
        r#"{{"type":"user","uuid":"{UUID}","timestamp":"{AT}","message":{{"content":"cut sh"#
    );
    assert_eq!(Asked::raw(&cut_short), Seen::Unparsed(Why::NoJson));
    assert_eq!(
        Asked::raw(r#"[{"type":"user"}]"#),
        Seen::Unparsed(Why::NoEntry)
    );
}

#[test]
fn a_flag_written_as_text_or_a_number_is_unparsed() {
    let no_entry = Seen::Unparsed(Why::NoEntry);
    let meta = Fields {
        is_meta: Shape::text("yes"),
        ..Fields::person(Shape::text("meta"))
    };
    assert_eq!(Asked::one(&meta), no_entry);
    let side = Fields {
        is_sidechain: Shape::Number(1),
        ..Fields::person(Shape::text("side"))
    };
    assert_eq!(Asked::one(&side), no_entry);
    let compact = Fields {
        is_compact_summary: Shape::Number(0),
        ..Fields::person(Shape::text("compact"))
    };
    assert_eq!(Asked::one(&compact), no_entry);
}

#[test]
fn a_field_of_a_shape_claude_code_never_writes_is_unparsed() {
    let no_entry = Seen::Unparsed(Why::NoEntry);
    let origin_text = Fields {
        origin: Shape::text("human"),
        ..Fields::user(Shape::text("origin text"))
    };
    assert_eq!(Asked::one(&origin_text), no_entry);
    let kind_list = Fields {
        origin: Shape::origin(Shape::List(vec![Shape::text("human")])),
        ..Fields::user(Shape::text("kind list"))
    };
    assert_eq!(Asked::one(&kind_list), no_entry);
    let kind_number = Fields {
        origin: Shape::origin(Shape::Number(5)),
        ..Fields::user(Shape::text("kind number"))
    };
    assert_eq!(Asked::one(&kind_number), no_entry);
    let message_list = Fields {
        message: Shape::List(Vec::new()),
        ..Fields::person(Shape::Absent)
    };
    assert_eq!(Asked::one(&message_list), no_entry);
    let message_text = Fields {
        message: Shape::text("hi"),
        ..Fields::user(Shape::Absent)
    };
    assert_eq!(Asked::one(&message_text), no_entry);
    for content in [
        Shape::Number(5),
        Shape::object(Fields::default()),
        Shape::object(Fields {
            text: Shape::text("a"),
            ..Fields::default()
        }),
        Shape::List(vec![Shape::object(Fields {
            text: Shape::text("no type"),
            ..Fields::default()
        })]),
        Shape::List(vec![Shape::block("text", Shape::Absent)]),
        Shape::List(vec![Shape::block("text", Shape::Null)]),
    ] {
        assert_eq!(Asked::one(&Fields::person(content)), no_entry);
    }
    assert_eq!(
        Asked::one(&Fields::user(Shape::List(vec![Shape::block(
            "text",
            Shape::Null
        )]))),
        no_entry
    );
    let textless = Shape::List(vec![
        Shape::block("text", Shape::Absent),
        Shape::block("image", Shape::Absent),
    ]);
    assert_eq!(Asked::one(&Fields::user(textless)), no_entry);
}

#[test]
fn empty_content_is_a_prompt_with_no_words() {
    for content in [Shape::List(Vec::new()), Shape::Absent] {
        assert_eq!(Asked::one(&Fields::person(content)), Seen::typed(""));
    }
    assert_eq!(
        Asked::one(&Fields::user(Shape::List(vec![Shape::block(
            "image",
            Shape::Absent
        )]))),
        Seen::nobodys()
    );
}

#[test]
fn a_prompt_without_its_id_or_time_is_unparsed() {
    let no_entry = Seen::Unparsed(Why::NoEntry);
    let timeless = Fields {
        timestamp: Shape::Absent,
        ..Fields::person(Shape::text("no time"))
    };
    assert_eq!(Asked::one(&timeless), no_entry);
    let undated = Fields {
        timestamp: Shape::text("yesterday"),
        ..Fields::person(Shape::text("bad time"))
    };
    assert_eq!(Asked::one(&undated), no_entry);
    let unnamed = Fields {
        uuid: Shape::Absent,
        ..Fields::person(Shape::text("no uuid"))
    };
    assert_eq!(Asked::one(&unnamed), no_entry);
}

#[test]
fn a_lone_surrogate_a_cut_text_leaves_is_read() {
    let line = String::from(&Fields::person(Shape::text("lone XX surrogate")))
        .replace("XX", r"\ud83d");
    assert_eq!(Asked::raw(&line), Seen::typed("lone \u{fffd} surrogate"));
    let paired =
        String::from(&Fields::person(Shape::text("pair XX"))).replace("XX", r"😀");
    assert_eq!(Asked::raw(&paired), Seen::typed("pair \u{1f600}"));
}

#[test]
fn an_unparsed_line_keeps_its_own_time_and_not_a_nested_one() {
    let line = format!(
        r#"{{"type":"user","message":{{"x":{{"uuid":"{UUID}","timestamp":"2026-11-20T00:00:00Z"}}}},"uuid":"{UUID}","timestamp":"2026-11-27T00:00:00Z","cut"#
    );
    let asked = Asked::new();
    asked.write(&[&line], "");
    let read = asked.read(None);
    let [unparsed] = read.unparsed.as_slice() else {
        panic!("one line not read");
    };
    let own =
        jiff::Timestamp::try_from(unparsed.own.expect("its own time")).expect("a time");
    assert_eq!(own.to_string(), "2026-11-27T00:00:00Z");
    assert_eq!(unparsed.offset, 0);
    assert_eq!(unparsed.to_string(), "a line of asked.jsonl does not parse");
}

#[test]
fn a_read_from_its_place_takes_only_the_lines_appended_since() {
    let asked = Asked::new();
    let first = String::from(&Fields::person(Shape::text("first")));
    asked.write(&[&first], "");
    let read = asked.read(None);
    assert_eq!(Asked::seen(&read), [Seen::typed("first")]);
    let place = read.place.expect("a place");
    asked.append(&[&String::from(&Fields::person(Shape::text("second")))]);
    assert_eq!(
        Asked::seen(&asked.read(Some(&place))),
        [Seen::typed("second")]
    );
}

#[test]
fn an_unfinished_last_line_is_read_and_the_place_stays_before_it() {
    let asked = Asked::new();
    let first = String::from(&Fields::person(Shape::text("first")));
    asked.write(
        &[&first],
        &String::from(&Fields::person(Shape::text("unfinished"))),
    );
    let read = asked.read(None);
    assert_eq!(
        Asked::seen(&read),
        [Seen::typed("first"), Seen::typed("unfinished")]
    );
    let place = read.place.expect("a place");
    assert_eq!(place.offset, first.len() as u64 + 1);
    assert_eq!(
        Asked::seen(&asked.read(Some(&place))),
        [Seen::typed("unfinished")]
    );
}

#[test]
fn a_transcript_written_anew_is_read_from_its_start() {
    let asked = Asked::new();
    let line = |text| String::from(&Fields::person(Shape::text(text)));
    asked.write(&[&line("first"), &line("second")], "");
    let place = asked.read(None).place.expect("a place");
    // The same length, other bytes before the place.
    asked.write(&[&line("FIRST"), &line("third!")], "");
    assert_eq!(
        Asked::seen(&asked.read(Some(&place))),
        [Seen::typed("FIRST"), Seen::typed("third!")]
    );
    // Shorter than the place.
    asked.write(&[&line("short")], "");
    assert_eq!(
        Asked::seen(&asked.read(Some(&place))),
        [Seen::typed("short")]
    );
}

#[test]
fn a_replaced_transcript_is_read_from_its_start() {
    let asked = Asked::new();
    let first = String::from(&Fields::person(Shape::text("first")));
    asked.write(&[&first], "");
    let place = asked.read(None).place.expect("a place");
    let moved = asked.transcript_path().with_extension("old");
    fs::rename(asked.transcript_path(), &moved).expect("a rename");
    asked.write(&[&first], "");
    fs::remove_file(moved).expect("a removal");
    assert_eq!(
        Asked::seen(&asked.read(Some(&place))),
        [Seen::typed("first")]
    );
}

#[test]
fn a_removed_transcript_holds_nothing_and_keeps_its_place() {
    let asked = Asked::new();
    asked.write(&[&String::from(&Fields::person(Shape::text("first")))], "");
    let place = asked.read(None).place.expect("a place");
    fs::remove_file(asked.transcript_path()).expect("a removal");
    let read = asked.read(Some(&place));
    assert!(read.said.is_empty() && read.unparsed.is_empty());
    assert!(read.place == Some(place));
}

/// A read that ends inside a line may say it does not parse, or read it when only its newline is missing; its place
/// stays before the line, so the next read takes it whole. Break: a place past the unfinished line.
#[test]
fn a_line_cut_anywhere_is_read_whole_once_finished() {
    let first = String::from(&Fields::person(Shape::text("first")));
    let line = String::from(&Fields::person(Shape::text("second")));
    for cut in 1..=line.len() {
        let asked = Asked::new();
        asked.write(&[&first], &line[..cut]);
        let place = asked.read(None).place.expect("a place");
        asked.append(&[&line[cut..]]);
        let read = asked.read(Some(&place));
        assert_eq!(Asked::seen(&read), [Seen::typed("second")], "cut at {cut}");
    }
}

#[test]
fn a_transcript_removed_during_a_read_reads_without_an_error() {
    let asked = Asked::new();
    let path = asked.transcript_path();
    // Many lines that hold no prompt, so a read spends its time before the unparsed line it dates.
    let quiet = format!(r#"{{"type":"assistant","timestamp":"{AT}"}}"#);
    let mut text = format!("{quiet}\n").repeat(20_000);
    text.push_str("{\"type\":\"user\",\"origin\":{\"kind\":\"human\"}\n");
    let removed = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            // Whole files only, each removed while reads that opened it may still be going.
            let whole = path.with_extension("whole");
            while !removed.load(Ordering::Relaxed) {
                fs::write(&whole, &text).unwrap();
                fs::rename(&whole, &path).unwrap();
                #[expect(
                    clippy::disallowed_methods,
                    reason = "reads race the file's removal"
                )]
                thread::sleep(Duration::from_micros(100));
                fs::remove_file(&path).unwrap();
            }
        });
        // Nothing announces the moment between the read's open and its dating, so a bounded number of reads that
        // opened the file race it; a read of a removed file holds no place.
        let (mut opened, mut failed) = (0, 0);
        while opened < 50 {
            match asked.transcript().prompted(CO, None) {
                Ok(read) if read.place.is_none() => continue,
                Ok(_) => {}
                Err(_) => failed += 1,
            }
            opened += 1;
        }
        removed.store(true, Ordering::Relaxed);
        assert_eq!(
            failed, 0,
            "reads that failed on a transcript removed after they opened it"
        );
    });
}
