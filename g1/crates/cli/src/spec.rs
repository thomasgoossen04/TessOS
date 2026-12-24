//! The static description of a command line that the derives write and the parser reads.

/// One program or subcommand.
pub struct Spec {
    /// The program name shown in help; empty to use the name the program was started with.
    pub name: &'static str,
    pub about: &'static str,
    pub args: &'static [Arg],
    pub subcommands: &'static [Sub],
    pub command_required: bool,
}

pub struct Arg {
    /// The long name of an option, or the name of a positional.
    pub name: &'static str,
    pub short: Option<char>,
    pub positional: bool,
    pub kind: Kind,
    pub value_name: &'static str,
    pub help: &'static str,
    pub default: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Required,
    Optional,
    Repeated,
}

pub struct Sub {
    pub name: &'static str,
    /// Empty to use the `about` of `spec`.
    pub about: &'static str,
    pub spec: &'static Spec,
}

impl Arg {
    /// How help and errors write the argument.
    pub(crate) fn label(&self) -> String {
        if self.positional {
            format!("<{}>", self.value_name)
        } else {
            format!("--{}", self.name)
        }
    }
}
