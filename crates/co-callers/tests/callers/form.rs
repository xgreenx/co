//! The form of an index's file.

use co_callers::Index;

/// An index with each of its fields, but the tests, which have a file and a number of their own.
const WRITTEN: &str = r#"
{
    "commit":"1111111111111111111111111111111111111111",
    "items":[
        {
            "name":"lamp::on",
            "at":{"file":"src/lamp.rs","line":3},
            "first":2,
            "last":5,
            "is_type":false,
            "test":false,
            "entry":["command","lamp on"],
            "off":true,
            "tested":true,
            "callers":[
                {"by":0,"line":4,"how":"Named"},
                {"by":0,"line":4,"how":"Trait"},
                {"by":0,"line":4,"how":"Type"},
                {"by":0,"line":4,"how":"Picked"}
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
        "stored":[
            {
                "file":"src/lamp.rs",
                "line":3,
                "path":"lamp::Lamp",
                "strict":true,
                "takes_any_kind":true,
                "told_by":["kind"],
                "fields":[
                    {
                        "name":{"writes":"on","reads":["on","lit"]},
                        "kind":"Lit",
                        "line":4,
                        "required":true,
                        "flat":"lamp::Rest",
                        "of":{"Own":{"path":"lamp::Rest","of":[]}},
                        "may_go":true
                    }
                ],
                "kinds":[{"writes":"Lit","reads":["Lit"]}],
                "reads_as":"Text",
                "writes_as":{"Maybe":{"Number":"u8"}},
                "is_half":true
            }
        ],
        "kept":{
            "marks":{
                "socket":[{"trait":"lamp::Asks"}],
                "named":[{"type":"lamp::Lamp","by":"lamp::FORM"}]
            },
            "holds":{"lamp::Lamp":["lamp::Rest"],"lamp::Rest":[]},
            "passed":[{"path":"lamp::Lamp","by":"lamp::Asks"}],
            "constants":{"lamp::FORM":{"value":"1","made_of":["src/lamp.rs"]}},
            "texts":{
                "lamp::Lamp":[
                    {
                        "file":"tests/stored/lamp.Lamp.json",
                        "values":["{}"],
                        "test":"lamp::reads"
                    }
                ]
            }
        },
        "copies":[
            {
                "mark":11,
                "stands":[{"file":"src/lamp.rs","line":3},{"file":"src/lantern.rs","line":7}],
                "blocks":[{"file":"src/lamp.rs","first":3,"lines":9}]
            }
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
