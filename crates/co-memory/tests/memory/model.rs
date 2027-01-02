//! The model of the search by meaning, as `memory.toml` names it.

use std::{
    error::Error,
    fs,
    path::Path,
};

use candle_core::{
    Device,
    Tensor,
};
use co_core::{
    AsksBy,
    Build,
    Home,
    RowEnd,
};
use co_memory::{
    Backend,
    MemoryToml,
    Model,
    Pooling,
    SearchFiles,
};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// Breaks: let a company without the table search by nothing; keep its vectors in another place than before; or fetch another
/// revision than the one that is named.
#[test]
fn a_company_names_the_model_that_finds_its_notes() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let build = Build::at(folder.path());
    let usual = "curl -fL --create-dirs --remote-name-all --output-dir ~/.cache/co/memory/models/bge-small-en-v1.5-5c38ec7c \
                 'https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/{config.json,tokenizer.json,model.safetensors}'";
    assert_eq!(Model::of(&build)?.fetch(), usual);
    let written = |table: &str| {
        fs::write(
            folder.path().join("memory.toml"),
            format!("only_way = true\n{table}"),
        )?;
        Ok::<_, Box<dyn Error>>((MemoryToml::of(&build).map(|_| ()), Model::of(&build)))
    };
    assert_eq!(written("")?.1?, Model::default());

    let (_, own) = written(&format!(
        "[model]\nrepository = \"acme/small\"\nrevision = \"{SHA}\"\npooling = \"mean\"\n"
    ))?;
    let own = own?;
    assert_eq!(own.to_string(), "small-01234567");
    assert!(own.fetch().contains(&format!("/acme/small/resolve/{SHA}/")));
    let kept = |model: Model| {
        let files = SearchFiles::of(model, &Home::at("home"), Path::new("notes"));
        files.vectors(Backend::Cpu)
    };
    let usual = Path::new("notes/bge-small-en-v1.5-5c38ec7c-cpu.vectors");
    assert_eq!(kept(Model::default()), usual);
    assert_eq!(
        kept(own),
        Path::new("notes/small-01234567-mean-cpu.vectors")
    );

    for (name, revision) in [
        ("small", SHA),
        ("acme/../small", SHA),
        ("acme/-small", SHA),
        ("acme/small'; true '", SHA),
        ("acme/small", "main"),
    ] {
        let table = format!(
            "[model]\nrepository = \"{name}\"\nrevision = \"{revision}\"\npooling = \"first\"\n"
        );
        let (file, model) = written(&table)?;
        assert!(file.is_err() && model.is_err(), "{name} {revision}");
    }
    let unsaid = written(&format!(
        "[model]\nrepository = \"acme/small\"\nrevision = \"{SHA}\"\n"
    ))?;
    let refused = unsaid.1.expect_err("no word on the pooling").to_string();
    assert!(refused.contains("pooling"), "{refused}");
    Ok(())
}

/// Breaks: ask somebody where the file says nothing; let `all` win over a name; or ask one member in both ways.
#[test]
fn the_end_of_a_row_asks_each_member_in_one_way() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let build = Build::at(folder.path());
    let ways = |table: &str| -> Result<[Option<AsksBy>; 3], Box<dyn Error>> {
        let text = format!("only_way = true\n{table}");
        fs::write(folder.path().join("memory.toml"), text)?;
        MemoryToml::of(&build)?;
        let asks = RowEnd::of(&build)?;
        Ok(["ada", "bo", "cy"].map(|name| asks.way(name)))
    };
    let (sentence, drafts) = (Some(AsksBy::Sentence), Some(AsksBy::Drafts));
    assert_eq!(RowEnd::of(&build)?, RowEnd::default(), "no file");
    assert_eq!(ways("")?, [None; 3]);
    assert_eq!(ways("[row_end]\nasks = \"nobody\"\n")?, [None; 3]);
    assert_eq!(
        ways("[row_end]\nasks = [\"ada\"]\ndrafts = [\"bo\"]\n")?,
        [sentence, drafts, None]
    );
    assert_eq!(
        ways("[row_end]\nasks = \"all\"\ndrafts = [\"bo\"]\n")?,
        [sentence, drafts, sentence]
    );
    for wrong in [
        "[row_end]\nasks = [\"ada\"]\ndrafts = [\"ada\"]\n",
        "[row_end]\nasks = \"all\"\ndrafts = \"all\"\n",
        "[row_end]\nasks = \"some\"\n",
        "[row_end]\nask = \"all\"\n",
    ] {
        assert!(ways(wrong).is_err(), "{wrong}");
    }
    Ok(())
}

/// Break: run a model of another kind as if it were one of this.
#[test]
fn a_model_of_another_kind_is_refused_by_its_own_words() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let home = Home::at(folder.path());
    let model = Model::default();
    let at = folder
        .path()
        .join(".cache/co/memory/models")
        .join(model.to_string());
    fs::create_dir_all(&at)?;
    let files = SearchFiles::of(model, &home, folder.path());
    assert!(!files.stands());
    for file in ["config.json", "tokenizer.json", "model.safetensors"] {
        fs::write(at.join(file), "{\"model_type\": \"xlm-roberta\"}")?;
    }
    assert!(files.stands());
    let refused = files.check().expect_err("another kind").to_string();
    assert!(refused.contains("of the kind \"xlm-roberta\""), "{refused}");
    Ok(())
}

/// Breaks: take the first piece for the mean; or count the places behind a short text's end.
#[test]
fn a_text_s_vector_is_of_its_first_piece_or_of_all() -> Result<(), Box<dyn Error>> {
    let pieces = Tensor::new(
        &[
            [[1.0_f32, 0.0], [0.0, 2.0], [3.0, 3.0]],
            [[0.0, 1.0], [4.0, 0.0], [9.0, 9.0]],
        ],
        &Device::Cpu,
    )?;
    let mask = Tensor::new(&[[1_u32, 1, 1], [1, 1, 0]], &Device::Cpu)?;
    let of = |pooling: Pooling| pooling.of(&pieces, &mask)?.to_vec2::<f32>();
    assert_eq!(of(Pooling::First)?, [[1.0, 0.0], [0.0, 1.0]]);
    assert_eq!(of(Pooling::Mean)?, [[4.0, 5.0], [4.0, 1.0]]);
    Ok(())
}
