//! Matches arguments against a [`Spec`], then converts the matched text into field types.

use std::any::Any;
use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::spec::{Arg, Kind, Spec};
use crate::{Commands, Error, help};

/// The text given to each argument of one command and to the subcommand that follows it.
pub struct Matches {
    spec: &'static Spec,
    /// The words that select the command, such as `tool remote add`.
    path: String,
    values: Vec<Vec<OsString>>,
    command: Option<(usize, Box<Matches>)>,
}

/// An error and the command it belongs to.
pub struct Failure {
    pub(crate) error: Error,
    spec: &'static Spec,
    path: String,
}

impl Failure {
    fn new(error: Error, spec: &'static Spec, path: &str) -> Self {
        Self {
            error,
            spec,
            path: path.to_owned(),
        }
    }

    pub(crate) fn exit(self) -> ! {
        if let Error::Help { text } = &self.error {
            let _ = std::io::stdout().write_all(text.as_bytes());
            std::process::exit(0);
        }
        let _ = writeln!(
            std::io::stderr(),
            "error: {}\n\n{}\n\nfor more information, try `{} --help`",
            self.error,
            help::usage(self.spec, &self.path),
            self.path,
        );
        std::process::exit(2);
    }
}

pub(crate) fn program_name(spec: &Spec, argv0: Option<OsString>) -> String {
    if !spec.name.is_empty() {
        return spec.name.to_owned();
    }
    let file = argv0.as_deref().map(Path::new).and_then(Path::file_name);
    match file.and_then(OsStr::to_str) {
        Some(name) => name.strip_suffix(".exe").unwrap_or(name).to_owned(),
        None => "program".to_owned(),
    }
}

pub(crate) fn match_args(
    spec: &'static Spec,
    program: String,
    args: Vec<OsString>,
) -> Result<Matches, Failure> {
    match_command(spec, program, &mut args.into_iter())
}

fn match_command(
    spec: &'static Spec,
    path: String,
    args: &mut std::vec::IntoIter<OsString>,
) -> Result<Matches, Failure> {
    let mut matches = Matches {
        spec,
        path,
        values: spec.args.iter().map(|_| Vec::new()).collect(),
        command: None,
    };
    let mut positional = 0;
    let mut options_ended = false;
    while let Some(arg) = args.next() {
        let bytes = arg.as_encoded_bytes();
        if !options_ended && bytes == b"--" {
            options_ended = true;
        } else if !options_ended && is_option(spec, bytes) {
            match bytes.strip_prefix(b"--") {
                Some(_) => matches.long(&arg, args)?,
                None => matches.short(&arg, args)?,
            }
        } else if !options_ended && !spec.subcommands.is_empty() {
            let Some(index) = spec.subcommands.iter().position(|sub| arg == sub.name) else {
                return Err(matches.fail(Error::UnknownCommand { name: lossy(&arg) }));
            };
            let sub = &spec.subcommands[index];
            let path = format!("{} {}", matches.path, sub.name);
            let child = match_command(sub.spec, path, args)?;
            matches.command = Some((index, Box::new(child)));
        } else {
            let mut positionals = spec.args.iter().enumerate().filter(|(_, a)| a.positional);
            let Some((index, found)) = positionals.nth(positional) else {
                return Err(matches.fail(Error::UnexpectedArgument { value: lossy(&arg) }));
            };
            if found.kind != Kind::Repeated {
                positional += 1;
            }
            matches.values[index].push(arg);
        }
    }
    matches.check_required()?;
    Ok(matches)
}

/// `-` alone is a value, and so is a negative number unless its first digit is a short option.
fn is_option(spec: &Spec, bytes: &[u8]) -> bool {
    match bytes {
        [b'-', next, ..] if next.is_ascii_digit() || *next == b'.' => {
            spec.args.iter().any(|a| a.short == Some(char::from(*next)))
        }
        [b'-', _, ..] => true,
        _ => false,
    }
}

impl Matches {
    fn fail(&self, error: Error) -> Failure {
        Failure::new(error, self.spec, &self.path)
    }

    fn help(&self) -> Failure {
        self.fail(Error::Help {
            text: help::help(self.spec, &self.path),
        })
    }

    fn long(
        &mut self,
        arg: &OsStr,
        rest: &mut std::vec::IntoIter<OsString>,
    ) -> Result<(), Failure> {
        let body = &arg.as_encoded_bytes()[2..];
        let equals = body.iter().position(|&b| b == b'=');
        let name = &body[..equals.unwrap_or(body.len())];
        let attached = equals.map(|at| suffix(arg, 2 + at + 1));
        let found = self
            .spec
            .args
            .iter()
            .position(|a| !a.positional && a.name.as_bytes() == name);
        let Some(index) = found else {
            if name == b"help" && attached.is_none() {
                return Err(self.help());
            }
            let name = format!("--{}", String::from_utf8_lossy(name));
            return Err(self.fail(Error::UnknownOption { name }));
        };
        if self.spec.args[index].kind != Kind::Switch {
            return self.value(index, attached, rest);
        }
        if attached.is_some() {
            let name = self.spec.args[index].label();
            return Err(self.fail(Error::UnexpectedValue { name }));
        }
        self.values[index].push(OsString::new());
        Ok(())
    }

    /// Handles `-v`, bundled switches `-abc` and attached values `-p80` and `-p=80`.
    fn short(
        &mut self,
        arg: &OsStr,
        rest: &mut std::vec::IntoIter<OsString>,
    ) -> Result<(), Failure> {
        let bytes = arg.as_encoded_bytes();
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => std::str::from_utf8(&bytes[..e.valid_up_to()]).expect("valid up to here"),
        };
        for (at, short) in text.char_indices().skip(1) {
            let Some(index) = self.spec.args.iter().position(|a| a.short == Some(short)) else {
                if short == 'h' {
                    return Err(self.help());
                }
                return Err(self.fail(Error::UnknownOption {
                    name: format!("-{short}"),
                }));
            };
            if self.spec.args[index].kind == Kind::Switch {
                self.values[index].push(OsString::new());
                continue;
            }
            let mut after = at + short.len_utf8();
            let attached = (after < bytes.len()).then(|| {
                after += usize::from(bytes[after] == b'=');
                suffix(arg, after)
            });
            return self.value(index, attached, rest);
        }
        if text.len() < bytes.len() {
            return Err(self.fail(Error::UnknownOption { name: lossy(arg) }));
        }
        Ok(())
    }

    fn value(
        &mut self,
        index: usize,
        attached: Option<OsString>,
        rest: &mut std::vec::IntoIter<OsString>,
    ) -> Result<(), Failure> {
        let spec: &'static Spec = self.spec;
        let arg: &Arg = &spec.args[index];
        let next = || {
            rest.next()
                .filter(|next| !is_option(spec, next.as_encoded_bytes()))
        };
        let Some(value) = attached.or_else(next) else {
            return Err(self.fail(Error::MissingValue { name: arg.label() }));
        };
        if arg.kind != Kind::Repeated && !self.values[index].is_empty() {
            return Err(self.fail(Error::Repeated { name: arg.label() }));
        }
        self.values[index].push(value);
        Ok(())
    }

    fn check_required(&self) -> Result<(), Failure> {
        for (arg, values) in self.spec.args.iter().zip(&self.values) {
            if arg.kind == Kind::Required && arg.default.is_none() && values.is_empty() {
                return Err(self.fail(Error::MissingArgument { name: arg.label() }));
            }
        }
        if self.spec.command_required && self.command.is_none() {
            return Err(self.fail(Error::MissingCommand));
        }
        Ok(())
    }

    pub fn switch(&self, index: usize) -> bool {
        !self.values[index].is_empty()
    }

    pub fn required<T>(&mut self, index: usize) -> Result<T, Failure>
    where
        T: FromStr + 'static,
        T::Err: Display,
    {
        match self.optional(index)? {
            Some(value) => Ok(value),
            None => {
                let default = self.spec.args[index]
                    .default
                    .expect("checked by check_required");
                self.convert(index, default.into())
            }
        }
    }

    pub fn optional<T>(&mut self, index: usize) -> Result<Option<T>, Failure>
    where
        T: FromStr + 'static,
        T::Err: Display,
    {
        let value = self.values[index].pop();
        value.map(|value| self.convert(index, value)).transpose()
    }

    pub fn repeated<T>(&mut self, index: usize) -> Result<Vec<T>, Failure>
    where
        T: FromStr + 'static,
        T::Err: Display,
    {
        let values = std::mem::take(&mut self.values[index]);
        values
            .into_iter()
            .map(|value| self.convert(index, value))
            .collect()
    }

    pub fn command<C: Commands>(&mut self) -> Result<C, Failure> {
        let command = self.optional_command()?;
        Ok(command.expect("checked by check_required"))
    }

    pub fn optional_command<C: Commands>(&mut self) -> Result<Option<C>, Failure> {
        match self.command.take() {
            Some((index, mut child)) => C::from_matches(index, &mut child).map(Some),
            None => Ok(None),
        }
    }

    /// `OsString` and `PathBuf` take the argument as it is, so it need not be Unicode.
    fn convert<T>(&self, index: usize, value: OsString) -> Result<T, Failure>
    where
        T: FromStr + 'static,
        T::Err: Display,
    {
        let mut slot: Option<T> = None;
        if let Some(slot) = (&mut slot as &mut dyn Any).downcast_mut::<Option<OsString>>() {
            *slot = Some(value.clone());
        } else if let Some(slot) = (&mut slot as &mut dyn Any).downcast_mut::<Option<PathBuf>>()
            && !value.is_empty()
        {
            *slot = Some(PathBuf::from(&value));
        }
        if let Some(value) = slot {
            return Ok(value);
        }
        let parsed = match value.to_str() {
            Some(text) => text.parse::<T>().map_err(|e| e.to_string()),
            None => Err("not valid Unicode".to_owned()),
        };
        parsed.map_err(|reason| {
            self.fail(Error::InvalidValue {
                name: self.spec.args[index].label(),
                value: lossy(&value),
                reason,
            })
        })
    }
}

fn lossy(text: &OsStr) -> String {
    text.to_string_lossy().into_owned()
}

/// The argument from byte `at` on, where `at` directly follows a UTF-8 prefix.
fn suffix(arg: &OsStr, at: usize) -> OsString {
    let bytes = &arg.as_encoded_bytes()[at..];
    // SAFETY: the bytes come from `as_encoded_bytes`, and every caller splits right after a
    // non-empty valid UTF-8 substring, which `from_encoded_bytes_unchecked` permits.
    unsafe { OsStr::from_encoded_bytes_unchecked(bytes) }.to_owned()
}
