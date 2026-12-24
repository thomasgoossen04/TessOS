//! Command line parsing derived from a struct, with subcommands and generated help.
//!
//! Derive [`Args`] for the struct that holds the arguments and [`Commands`] for an enum of
//! subcommands, then call [`Args::parse`]. See `docs/cli/index.md`.

mod help;
mod parse;
mod spec;

use std::ffi::OsString;

pub use g1_cli_macros::{Args, Commands};

#[doc(hidden)]
pub mod __private {
    pub use crate::parse::{Failure, Matches};
    pub use crate::spec::{Arg, Kind, Spec, Sub};
}

use __private::{Failure, Matches, Spec, Sub};

g1_core::error! {
    /// Why [`Args::try_parse`] returned no value. Argument names are written as in the help:
    /// `--port` for an option, `<input>` for a positional.
    #[derive(PartialEq, Eq)]
    pub enum Error {
        /// `--help` or `-h` was given; `text` is the help of the command it was given to.
        Help { text: String } => "{text}",
        UnknownOption { name: String } => "unknown option `{name}`",
        UnknownCommand { name: String } => "unknown command `{name}`",
        UnexpectedArgument { value: String } => "unexpected argument `{value}`",
        MissingArgument { name: String } => "missing required argument `{name}`",
        MissingCommand => "missing command",
        MissingValue { name: String } => "`{name}` needs a value",
        /// A switch was written as `--name=value`.
        UnexpectedValue { name: String } => "`{name}` takes no value",
        Repeated { name: String } => "`{name}` is given more than once",
        InvalidValue { name: String, value: String, reason: String }
            => "invalid value `{value}` for `{name}`: {reason}",
    }
}

/// The arguments of a program or of one subcommand, implemented with `#[derive(Args)]`.
///
/// The derive rejects declarations that could not be parsed unambiguously:
///
/// ```compile_fail
/// #[derive(g1_cli::Args)]
/// #[cli(crate = g1_cli)]
/// struct Twice {
///     #[arg(short = 'a')]
///     all: bool,
///     #[arg(short = 'a')]
///     any: bool,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(g1_cli::Args)]
/// #[cli(crate = g1_cli)]
/// struct Order {
///     #[arg(positional)]
///     first: Option<String>,
///     #[arg(positional)]
///     second: String,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(g1_cli::Commands)]
/// #[cli(crate = g1_cli)]
/// enum Command {
///     Run,
/// }
///
/// #[derive(g1_cli::Args)]
/// #[cli(crate = g1_cli)]
/// struct Mixed {
///     #[arg(positional)]
///     file: String,
///     #[command]
///     command: Command,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(g1_cli::Args)]
/// #[cli(crate = g1_cli)]
/// struct SwitchDefault {
///     #[arg(default = "true")]
///     on: bool,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(g1_cli::Args)]
/// #[cli(crate = g1_cli)]
/// struct Reserved {
///     help: bool,
/// }
/// ```
pub trait Args: Sized {
    #[doc(hidden)]
    const SPEC: &'static Spec;

    #[doc(hidden)]
    fn from_matches(matches: &mut Matches) -> Result<Self, Failure>;

    /// Parses the process's arguments. Prints the help and exits with code 0 when asked for it;
    /// prints the error and the usage and exits with code 2 when the arguments are wrong.
    fn parse() -> Self {
        let mut args = std::env::args_os();
        let program = args.next();
        match run::<Self>(program, args.collect()) {
            Ok(value) => value,
            Err(failure) => failure.exit(),
        }
    }

    /// Parses `args`, which do not start with the program's name.
    fn try_parse<I>(args: I) -> Result<Self, Error>
    where
        I: IntoIterator,
        I::Item: Into<OsString>,
    {
        let args = args.into_iter().map(Into::into).collect();
        run::<Self>(std::env::args_os().next(), args).map_err(|failure| failure.error)
    }

    /// The text `--help` prints.
    fn help() -> String {
        let program = std::env::args_os().next();
        help::help(Self::SPEC, &parse::program_name(Self::SPEC, program))
    }
}

/// A set of subcommands, implemented with `#[derive(Commands)]` on an enum.
pub trait Commands: Sized {
    #[doc(hidden)]
    const SUBS: &'static [Sub];

    #[doc(hidden)]
    fn from_matches(index: usize, matches: &mut Matches) -> Result<Self, Failure>;
}

fn run<T: Args>(program: Option<OsString>, args: Vec<OsString>) -> Result<T, Failure> {
    let program = parse::program_name(T::SPEC, program);
    let mut matches = parse::match_args(T::SPEC, program, args)?;
    T::from_matches(&mut matches)
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/cli/index.md")]
struct DocsCli;
