//! What counts the programs that end, which the first command of a process settles for all of it: so this test has a process of its own.

use std::{
    ffi::OsString,
    process::ExitCode,
    time::Duration,
};

use co_cli::Cli;
use co_core::{
    Command,
    CommandRunner as _,
    System,
};
use co_github::{
    Part,
    Work,
};

/// The daemon is a command like any other, and a turn of it may go on for hours. Break: have the command count programs for its thread
/// alone, and what a part's programs cost stands in no part until its turn ends, or for good where no turn is told.
#[test]
fn a_command_counts_each_program_for_its_part_as_it_ends() {
    let words = ["co", "commands"].map(OsString::from).to_vec();
    let (cli, _) = Cli::of(words, None).expect("a command");
    assert_eq!(cli.run(), ExitCode::SUCCESS);
    Work::take();
    let programs = Part::route("kneads").does(|| {
        let argv = ["/usr/bin/true".to_owned()];
        let command = Command::new(argv, Duration::from_secs(20));
        System::default().run(&command).expect("it runs");
        let parts = Work::take().into_iter();
        let mut parts = parts.filter(|(part, _)| part.to_string() == "route kneads");
        parts.next().map(|(_, work)| work.used.programs)
    });
    assert_eq!(programs, Some(1));
}
