use co_session::session::SessionId;

#[test]
fn a_uuid_parses_and_prints_back() {
    let id: SessionId = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2".parse().unwrap();
    assert_eq!(id.to_string(), "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2");
    assert_eq!(id.file_name(), "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2.jsonl");
}

#[test]
fn a_path_a_parent_or_a_glob_is_refused() {
    for text in [
        "../0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc",
        "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc/",
        "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc*",
        "*",
        "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cC2",
        "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2.jsonl",
        "",
    ] {
        assert!(text.parse::<SessionId>().is_err(), "{text}");
    }
}

/// The watcher's `ring.json` keeps a session id as its JSON string.
#[test]
fn an_id_reads_and_writes_as_its_json_string() {
    let id: SessionId =
        serde_json::from_str(r#""0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2""#).unwrap();
    assert_eq!(id.to_string(), "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2");
    assert_eq!(
        serde_json::to_string(&id).unwrap(),
        r#""0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2""#
    );
}

#[test]
fn a_json_string_that_is_no_id_is_refused() {
    for json in [
        r#""../0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc""#,
        r#""""#,
        "7",
        "null",
    ] {
        assert!(serde_json::from_str::<SessionId>(json).is_err(), "{json}");
    }
}
