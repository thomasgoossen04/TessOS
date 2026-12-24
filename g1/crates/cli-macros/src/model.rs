//! What the parser reads out of a derive input and the generator writes code from.

use proc_macro::TokenStream;

/// A struct deriving `Args`, or the fields of one enum variant.
pub(crate) struct Struct {
    pub ident: String,
    pub crate_path: String,
    /// The `#[cli(name = "..")]` of the item; empty when it has none.
    pub name: String,
    pub about: String,
    pub fields: Fields,
}

#[derive(Default)]
pub(crate) struct Fields {
    pub args: Vec<Arg>,
    pub command: Option<Command>,
    /// Every field in declaration order.
    pub order: Vec<Slot>,
}

pub(crate) enum Slot {
    Arg(usize),
    Command,
}

pub(crate) struct Arg {
    pub ident: String,
    pub name: String,
    pub short: Option<char>,
    pub positional: bool,
    pub kind: Kind,
    pub value_name: String,
    pub help: String,
    pub default: Option<String>,
    /// The field's type with `Option` or `Vec` removed.
    pub ty: TokenStream,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Switch,
    Required,
    Optional,
    Repeated,
}

pub(crate) struct Command {
    pub ident: String,
    pub optional: bool,
    pub ty: TokenStream,
}

pub(crate) struct Enum {
    pub ident: String,
    pub crate_path: String,
    pub variants: Vec<Variant>,
}

pub(crate) struct Variant {
    pub ident: String,
    pub name: String,
    pub about: String,
    pub body: Body,
}

pub(crate) enum Body {
    Unit,
    /// A tuple variant holding one type that implements `Args`.
    Wraps(TokenStream),
    Fields(Fields),
}
