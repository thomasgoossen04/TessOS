//! Writes the trait impls as source text, then puts the user's types back in as tokens.

use std::fmt::Write;

use proc_macro::{Delimiter, Group, TokenStream, TokenTree};

use crate::model::{Body, Enum, Fields, Kind, Slot, Struct};

const PLACEHOLDER: &str = "__g1_type";

pub(crate) fn args(item: &Struct) -> TokenStream {
    let Struct {
        ident,
        crate_path: krate,
        name,
        about,
        fields,
    } = item;
    let mut types = Vec::new();
    let spec = spec(krate, name, about, fields, &mut types);
    let value = construct(ident, fields, &mut types);
    let code = format!(
        "#[automatically_derived] impl {krate}::Args for {ident} {{ \
            const SPEC: &'static {krate}::__private::Spec = {spec}; \
            fn from_matches(__g1_m: &mut {krate}::__private::Matches) \
                -> ::core::result::Result<Self, {krate}::__private::Failure> {{ \
                let _ = &__g1_m; \
                ::core::result::Result::Ok({value}) \
            }} \
        }}"
    );
    finish(&code, &types)
}

pub(crate) fn commands(item: &Enum) -> TokenStream {
    let Enum {
        ident,
        crate_path: krate,
        variants,
    } = item;
    let mut types = Vec::new();
    let mut subs = String::new();
    let mut arms = String::new();
    for (index, variant) in variants.iter().enumerate() {
        let path = format!("{ident}::{}", variant.ident);
        let (spec, value) = match &variant.body {
            Body::Unit => (spec(krate, "", "", &Fields::default(), &mut types), path),
            Body::Wraps(ty) => {
                let ty = placeholder(&mut types, ty);
                let args = format!("<{ty} as {krate}::Args>");
                (
                    format!("{args}::SPEC"),
                    format!("{path}({args}::from_matches(__g1_m)?)"),
                )
            }
            Body::Fields(fields) => (
                spec(krate, "", &variant.about, fields, &mut types),
                construct(&path, fields, &mut types),
            ),
        };
        let _ = write!(
            subs,
            "{krate}::__private::Sub {{ name: {:?}, about: {:?}, spec: {spec} }},",
            variant.name, variant.about
        );
        let _ = write!(arms, "{index} => ::core::result::Result::Ok({value}),");
    }
    let code = format!(
        "#[automatically_derived] impl {krate}::Commands for {ident} {{ \
            const SUBS: &'static [{krate}::__private::Sub] = &[{subs}]; \
            fn from_matches(__g1_index: usize, __g1_m: &mut {krate}::__private::Matches) \
                -> ::core::result::Result<Self, {krate}::__private::Failure> {{ \
                let _ = &__g1_m; \
                match __g1_index {{ {arms} _ => ::core::unreachable!() }} \
            }} \
        }}"
    );
    finish(&code, &types)
}

fn spec(
    krate: &str,
    name: &str,
    about: &str,
    fields: &Fields,
    types: &mut Vec<TokenStream>,
) -> String {
    let mut args = String::new();
    for arg in &fields.args {
        let _ = write!(
            args,
            "{krate}::__private::Arg {{ name: {:?}, short: {}, positional: {}, \
             kind: {krate}::__private::Kind::{:?}, value_name: {:?}, help: {:?}, \
             default: {} }},",
            arg.name,
            option(arg.short),
            arg.positional,
            arg.kind,
            arg.value_name,
            arg.help,
            option(arg.default.as_ref()),
        );
    }
    let (subcommands, required) = match &fields.command {
        Some(command) => {
            let ty = placeholder(types, &command.ty);
            (
                format!("<{ty} as {krate}::Commands>::SUBS"),
                !command.optional,
            )
        }
        None => ("&[]".to_owned(), false),
    };
    format!(
        "&{krate}::__private::Spec {{ name: {name:?}, about: {about:?}, args: &[{args}], \
         subcommands: {subcommands}, command_required: {required} }}"
    )
}

/// A struct literal of `path` that reads each field from the matches.
fn construct(path: &str, fields: &Fields, types: &mut Vec<TokenStream>) -> String {
    let mut body = String::new();
    for slot in &fields.order {
        let (ident, value) = match slot {
            Slot::Command => {
                let command = fields.command.as_ref().expect("has a command slot");
                let method = if command.optional {
                    "optional_command"
                } else {
                    "command"
                };
                let ty = placeholder(types, &command.ty);
                (&command.ident, format!("__g1_m.{method}::<{ty}>()?"))
            }
            &Slot::Arg(index) => {
                let arg = &fields.args[index];
                let method = match arg.kind {
                    Kind::Switch => {
                        let _ = write!(body, "{}: __g1_m.switch({index}),", arg.ident);
                        continue;
                    }
                    Kind::Required => "required",
                    Kind::Optional => "optional",
                    Kind::Repeated => "repeated",
                };
                let ty = placeholder(types, &arg.ty);
                (&arg.ident, format!("__g1_m.{method}::<{ty}>({index})?"))
            }
        };
        let _ = write!(body, "{ident}: {value},");
    }
    format!("{path} {{ {body} }}")
}

fn option<T: std::fmt::Debug>(value: Option<T>) -> String {
    match value {
        Some(value) => format!("::core::option::Option::Some({value:?})"),
        None => "::core::option::Option::None".to_owned(),
    }
}

fn placeholder(types: &mut Vec<TokenStream>, ty: &TokenStream) -> String {
    types.push(ty.clone());
    format!("{PLACEHOLDER}{}", types.len() - 1)
}

fn finish(code: &str, types: &[TokenStream]) -> TokenStream {
    let stream = code.parse().expect("the generated code is valid tokens");
    splice(stream, types)
}

fn splice(stream: TokenStream, types: &[TokenStream]) -> TokenStream {
    stream
        .into_iter()
        .map(|token| match token {
            TokenTree::Ident(ident) => match ident.to_string().strip_prefix(PLACEHOLDER) {
                Some(index) => {
                    let index: usize = index.parse().expect("placeholders are numbered");
                    TokenTree::Group(Group::new(Delimiter::None, types[index].clone()))
                }
                None => TokenTree::Ident(ident),
            },
            TokenTree::Group(group) => {
                let inner = splice(group.stream(), types);
                let mut spliced = Group::new(group.delimiter(), inner);
                spliced.set_span(group.span());
                TokenTree::Group(spliced)
            }
            other => other,
        })
        .collect()
}
