//! The form of an index's file.

use co_callers::{
    Index,
    Note,
};

/// An index with each of its fields, but the tests, which have a file and a number of their own.
pub(crate) const WRITTEN: &str = r#"
{
    "commit":"1111111111111111111111111111111111111111",
    "items":[
        {
            "name":"lamp::on",
            "at":{"file":"src/lamp.rs","line":3},
            "first":2,
            "last":5,
            "what":"value",
            "test":false,
            "entry":["command","lamp on"],
            "off":true,
            "tested":true,
            "callers":[
                {"by":0,"line":4,"how":"Named"},
                {"by":0,"line":4,"how":"Trait"},
                {"by":0,"line":4,"how":"Type"},
                {"by":0,"line":4,"how":"Picked"}
            ],
            "parts":[
                {"name":"Lit","line":4,"kind":"variant","users":[[0,4]]},
                {"name":"Lit::watts","line":4,"kind":"field","users":[]}
            ]
        }
    ],
    "files":["src/lamp.rs"],
    "gaps":["no calls of pages"],
    "unread":{"the page":"no compiler"},
    "ignored":{"the tool":"no such folder"},
    "outside":{"tool/":"tool"},
    "test_files":{"more":["checks/**"]},
    "lints":{
        "finds":[{"file":"src/lamp.rs","line":3,"lint":"loop","key":"on","says":"a loop"}],
        "copies":[
            {
                "mark":11,
                "words":64,
                "stands":[{"file":"src/lamp.rs","line":3},{"file":"src/lantern.rs","line":7}],
                "blocks":[{"file":"src/lamp.rs","first":3,"lines":9}]
            }
        ],
        "doubles":[
            {"file":"src/lamp.rs","line":3,"name":"Lamp::OIL","mark":12,"begins":"\"rape/seed\"","speaks":true}
        ],
        "uncalled":[{"at":{"file":"src/lamp.rs","line":3},"name":"lamp::off"}],
        "scripts":{
            "read":["page.ts"],
            "places":[
                {"file":"page.ts","line":1,"lint":"loop","of":["lamp"],"size":2,"says":"a loop"}
            ]
        },
        "contracts":{"read":["Lamp.sol"],"places":[]},
        "built":["build.rs"],
        "parsed":["fuzz/lamp.rs"],
        "guards":[
            {
                "folder":"contracts/",
                "file":"Lamp.sol",
                "line":8,
                "within":"Lamp.on",
                "words":"require(paid)",
                "decides":"if(lit)",
                "off":{"Statement":90},
                "word":"OldName"
            },
            {
                "folder":"contracts/",
                "file":"Lamp.sol",
                "line":9,
                "within":"Lamp.on",
                "words":"onlyOwner",
                "decides":"require(mine);",
                "off":{
                    "Modifier":{
                        "named":70,
                        "twin":{"name":"onlyOwner","takes":"()","checks":"require(mine);"},
                        "into":["Lamp.sol",90]
                    }
                },
                "word":"Random"
            }
        ],
        "read_word":["Lamp.sol"]
    },
    "shapes":[
        {
            "file":"src/lamp.rs",
            "line":3,
            "name":"Lamp",
            "path":"lamp::Lamp",
            "derives":["Parser"],
            "is_enum":true,
            "given":[
                {
                    "word":"command",
                    "text":"name = \"lamp\"",
                    "texts":["lamp"],
                    "within":[{"word":"name","text":"\"lamp\"","texts":["lamp"],"within":[]}]
                }
            ],
            "fields":[{"name":"on","line":4,"of":"bool","holds":["bool"],"given":[]}],
            "variants":[
                {
                    "name":"Lit",
                    "line":4,
                    "given":[],
                    "fields":[{"name":null,"line":4,"of":"u8","holds":[],"given":[]}]
                }
            ]
        }
    ]
}
"#;

/// Break: rename, add or take away a field of what an index holds.
#[test]
fn an_index_of_the_version_before_reads_whole() {
    let written: String = WRITTEN.lines().map(str::trim).collect();
    let read = Index::read(written.as_bytes()).expect("an index");
    let again = String::from_utf8(read.written().expect("written")).expect("text");
    assert_eq!(
        again, written,
        "the form changed: raise `FORM` beside `Index`, then put the new form here"
    );
}

/// The first lines of files, with each field of a note and each thing that a commit may give.
const NOTES: [&str; 5] = [
    concat!(
        r#"{"v1":{"base":"1111111111111111111111111111111111111111","into":null,"tries":1,"#,
        r#""limits":{"part":{"secs":60,"nanos":0},"facts_mb":9},"#,
        r#""reading":{"index":{"unread":{"the page":"no compiler"},"ignored":{"the tool":"no such folder"},"#,
        r#""again":"2026-01-02T03:04:05Z","absent":["/opt/solc"],"lacks":["No page."],"bare":true}}}}"#,
    ),
    r#"{"v1":{"base":null,"into":"main","also_into":["next"],"tries":0,"reading":{"none":{"never":"untouched"}}}}"#,
    r#"{"v1":{"base":null,"into":null,"tries":0,"reading":{"none":{"never":"no-code"}}}}"#,
    r#"{"v1":{"base":null,"into":null,"tries":0,"reading":{"none":{"never":{"hindered":"a fault"}}}}}"#,
    r#"{"v1":{"base":null,"into":null,"tries":2,"reading":{"none":{"not-now":{"why":"no room","again":"2026-01-02T03:04:05Z"}}}}}"#,
];

/// Break: rename, add or take away a field of a note, by which a program would read another file of its own maker as damaged.
#[test]
fn a_note_of_the_version_before_reads_whole() {
    for written in NOTES {
        let read = Note::read(written.as_bytes()).expect("a note");
        let again = String::from_utf8(read.written().expect("written")).expect("text");
        assert_eq!(
            again.trim_end(),
            written,
            "the form changed: raise `FORM` beside `Index`, then put the new line here"
        );
    }
}
