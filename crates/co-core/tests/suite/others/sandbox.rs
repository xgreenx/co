//! What the sandbox of git refuses.

use super::*;

/// Breaks: run git without its sandbox; or take a git that failed for one that found nothing.
#[test]
fn a_filter_of_the_clone_s_own_attributes_is_refused_and_a_required_one_ends_git()
-> Outcome {
    let bench = Bench::open()?;
    bench.sets("filter.mark.clean");
    let info = bench.clone().join(".git/info");
    fs::create_dir_all(&info)?;
    fs::write(info.join("attributes"), "* filter=mark\n")?;
    assert_eq!(bench.changed()?, " M engine\n");
    bench
        .clone()
        .run(&["config", "filter.mark.required", "true"]);
    assert!(bench.changed().is_err());
    assert!(!bench.mark().exists());
    Ok(())
}
