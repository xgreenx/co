//! An enum of commands, one line each, that hands every call on to the command it names.

/// The enum with its commands: `clap` reads the text and the options of each from the type of its arguments, and each
/// question of [`crate::Command`] goes to them.
macro_rules! handed {
    ($(#[$enum:meta])* pub enum $args:ident { $($(#[$one:meta])* $command:ident($of:ty)),+ $(,)? }) => {
        $(#[$enum])*
        #[derive(Debug, Subcommand)]
        #[expect(missing_docs, reason = "the text of a command stands on its arguments, where `clap` reads it")]
        pub enum $args {
            $($(#[$one])* $command($of)),+
        }

        impl Command for $args {
            fn queue(&self) -> QueueCheck {
                match self {
                    $($args::$command(args) => args.queue()),+
                }
            }

            fn passes(&self, item: &Item) -> bool {
                match self {
                    $($args::$command(args) => args.passes(item)),+
                }
            }

            fn about(&self) -> Option<About> {
                match self {
                    $($args::$command(args) => args.about()),+
                }
            }

            fn acts_on(&self) -> Option<ActOn> {
                match self {
                    $($args::$command(args) => args.acts_on()),+
                }
            }

            fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
                match self {
                    $($args::$command(args) => checked.hand(ctx, args)),+
                }
            }
        }
    };
}
