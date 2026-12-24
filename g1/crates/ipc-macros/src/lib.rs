//! Hand-written `#[derive(Message)]` for `g1-ipc`, without `syn`, `quote` or `proc-macro2`. The
//! input is parsed into a list of shapes (one for a struct, one per variant for an enum), each a
//! list of field types, and the impl is written as a string and parsed back into tokens.

extern crate proc_macro;

use std::fmt::Write as _;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

enum Fields {
    Unit,
    Tuple(usize),
    Named(Vec<String>),
}

struct Variant {
    name: String,
    fields: Fields,
}

enum Body {
    Struct(Fields),
    Enum(Vec<Variant>),
}

struct Input {
    name: String,
    crate_path: String,
    body: Body,
}

type ParseError = (Span, String);

/// Derives `Message` (binary encoding and decoding) for a struct or an enum.
#[proc_macro_derive(Message, attributes(ipc))]
pub fn derive_message(input: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = input.into_iter().collect();
    match parse_input(&tokens) {
        Ok(input) => emit(&input).parse().unwrap_or_else(|err| {
            compile_error(Span::call_site(), &format!("codegen error: {err}"))
        }),
        Err((span, msg)) => compile_error(span, &msg),
    }
}

fn parse_input(tokens: &[TokenTree]) -> Result<Input, ParseError> {
    let mut i = 0;
    let mut crate_path = String::from("::g1::ipc");
    while i < tokens.len() && is_punct(&tokens[i], '#') {
        if let Some(path) = parse_crate_attr(tokens, &mut i)? {
            crate_path = path;
        }
    }
    skip_visibility(tokens, &mut i);

    let (keyword, keyword_span) = expect_ident(tokens, &mut i)?;
    let (name, name_span) = expect_ident(tokens, &mut i)?;
    if tokens.get(i).is_some_and(|tt| is_punct(tt, '<')) {
        return Err((
            tokens[i].span(),
            "Message cannot be derived for generic types".into(),
        ));
    }
    if tokens
        .get(i)
        .is_some_and(|tt| matches!(tt, TokenTree::Ident(id) if id.to_string() == "where"))
    {
        return Err((
            tokens[i].span(),
            "Message cannot be derived with a where clause".into(),
        ));
    }

    let body = match keyword.as_str() {
        "struct" => Body::Struct(parse_struct_fields(tokens.get(i), name_span)?),
        "enum" => match tokens.get(i) {
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
                Body::Enum(parse_variants(g)?)
            }
            _ => return Err((name_span, "expected enum variants in `{ ... }`".into())),
        },
        _ => {
            return Err((
                keyword_span,
                "Message can only be derived for structs and enums".into(),
            ));
        }
    };
    Ok(Input {
        name,
        crate_path,
        body,
    })
}

fn parse_crate_attr(tokens: &[TokenTree], i: &mut usize) -> Result<Option<String>, ParseError> {
    *i += 1;
    let Some(TokenTree::Group(group)) = tokens.get(*i) else {
        return Err((Span::call_site(), "expected `[...]` after `#`".into()));
    };
    *i += 1;
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    if !inner
        .first()
        .is_some_and(|tt| matches!(tt, TokenTree::Ident(id) if id.to_string() == "ipc"))
    {
        return Ok(None);
    }
    let Some(TokenTree::Group(args)) = inner.get(1) else {
        return Err((group.span(), "expected `#[ipc(crate = path)]`".into()));
    };
    let args: Vec<TokenTree> = args.stream().into_iter().collect();
    let mut j = 0;
    let (key, span) = expect_ident(&args, &mut j)?;
    if key != "crate" {
        return Err((span, format!("unknown attribute `ipc({key})`")));
    }
    expect_punct(&args, &mut j, '=')?;
    let path: String = args[j..].iter().map(ToString::to_string).collect();
    if path.is_empty() {
        return Err((span, "expected a path after `crate =`".into()));
    }
    Ok(Some(path))
}

fn parse_struct_fields(tt: Option<&TokenTree>, name_span: Span) -> Result<Fields, ParseError> {
    match tt {
        Some(TokenTree::Group(g)) => parse_fields(g),
        Some(tt) if is_punct(tt, ';') => Ok(Fields::Unit),
        Some(tt) => Err((
            tt.span(),
            format!("unexpected `{tt}` after the struct name"),
        )),
        None => Err((name_span, "expected struct fields or `;`".into())),
    }
}

fn parse_fields(group: &Group) -> Result<Fields, ParseError> {
    let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
    match group.delimiter() {
        Delimiter::Brace => {
            let mut names = Vec::new();
            for field in split_top_level(&tokens) {
                let mut i = 0;
                skip_attributes(field, &mut i);
                skip_visibility(field, &mut i);
                let (name, _) = expect_ident(field, &mut i)?;
                expect_punct(field, &mut i, ':')?;
                names.push(name);
            }
            Ok(Fields::Named(names))
        }
        Delimiter::Parenthesis => Ok(Fields::Tuple(split_top_level(&tokens).len())),
        _ => Err((
            group.span(),
            "expected `{ ... }` or `( ... )` fields".into(),
        )),
    }
}

fn parse_variants(group: &Group) -> Result<Vec<Variant>, ParseError> {
    let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
    let mut variants = Vec::new();
    for variant in split_top_level(&tokens) {
        let mut i = 0;
        skip_attributes(variant, &mut i);
        let (name, _) = expect_ident(variant, &mut i)?;
        let fields = match variant.get(i) {
            Some(TokenTree::Group(g)) => parse_fields(g)?,
            _ => Fields::Unit,
        };
        variants.push(Variant { name, fields });
    }
    if variants.len() > u32::MAX as usize {
        return Err((group.span(), "too many variants".into()));
    }
    Ok(variants)
}

fn split_top_level(tokens: &[TokenTree]) -> Vec<&[TokenTree]> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, tt) in tokens.iter().enumerate() {
        if is_punct(tt, '<') {
            depth += 1;
        } else if is_punct(tt, '>') && !(i > 0 && is_punct(&tokens[i - 1], '-')) {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && is_punct(tt, ',') {
            parts.push(&tokens[start..i]);
            start = i + 1;
        }
    }
    if start < tokens.len() {
        parts.push(&tokens[start..]);
    }
    parts
}

fn skip_attributes(tokens: &[TokenTree], i: &mut usize) {
    while tokens.get(*i).is_some_and(|tt| is_punct(tt, '#')) {
        *i += 2;
    }
}

fn skip_visibility(tokens: &[TokenTree], i: &mut usize) {
    if !tokens
        .get(*i)
        .is_some_and(|tt| matches!(tt, TokenTree::Ident(id) if id.to_string() == "pub"))
    {
        return;
    }
    *i += 1;
    if let Some(TokenTree::Group(g)) = tokens.get(*i)
        && g.delimiter() == Delimiter::Parenthesis
    {
        *i += 1;
    }
}

fn emit(input: &Input) -> String {
    let cp = &input.crate_path;
    let mut encode = String::new();
    let mut decode = String::new();
    match &input.body {
        Body::Struct(fields) => {
            let (pattern, _) = bindings(fields);
            let _ = writeln!(encode, "let Self {pattern} = self;");
            emit_encode_fields(&mut encode, cp, fields);
            let _ = write!(
                decode,
                "::core::result::Result::Ok(Self {})",
                construct(cp, fields)
            );
        }
        Body::Enum(variants) => {
            let _ = writeln!(encode, "match self {{");
            let _ = writeln!(decode, "match input.tag()? {{");
            for (tag, v) in variants.iter().enumerate() {
                let (pattern, _) = bindings(&v.fields);
                let _ = writeln!(encode, "Self::{} {pattern} => {{", v.name);
                let _ = writeln!(encode, "{cp}::__encode_tag({tag}u32, out);");
                emit_encode_fields(&mut encode, cp, &v.fields);
                let _ = writeln!(encode, "}}");
                let _ = writeln!(
                    decode,
                    "{tag}u32 => ::core::result::Result::Ok(Self::{} {}),",
                    v.name,
                    construct(cp, &v.fields)
                );
            }
            let _ = writeln!(encode, "}}");
            let _ = writeln!(
                decode,
                "tag => ::core::result::Result::Err(input.unknown_variant(\"{}\", tag)),\n}}",
                input.name
            );
        }
    }
    format!(
        "#[automatically_derived]\n\
         impl {cp}::Message for {name} {{\n\
         #[allow(unused_variables)]\n\
         fn encode(&self, out: &mut ::std::vec::Vec<u8>) {{\n{encode}}}\n\
         #[allow(unused_variables)]\n\
         fn decode(input: &mut {cp}::Decoder<'_>) -> ::core::result::Result<Self, {cp}::Error> {{\n{decode}\n}}\n\
         }}",
        name = input.name
    )
}

fn bindings(fields: &Fields) -> (String, Vec<String>) {
    match fields {
        Fields::Unit => (String::new(), Vec::new()),
        Fields::Tuple(n) => {
            let names: Vec<String> = (0..*n).map(|i| format!("__f{i}")).collect();
            (format!("({})", names.join(", ")), names)
        }
        Fields::Named(names) => {
            let bound: Vec<String> = names.iter().map(|n| format!("__f_{n}")).collect();
            let pairs: Vec<String> = names
                .iter()
                .zip(&bound)
                .map(|(n, b)| format!("{n}: {b}"))
                .collect();
            (format!("{{ {} }}", pairs.join(", ")), bound)
        }
    }
}

fn emit_encode_fields(out: &mut String, cp: &str, fields: &Fields) {
    for name in bindings(fields).1 {
        let _ = writeln!(out, "{cp}::Message::encode({name}, out);");
    }
}

fn construct(cp: &str, fields: &Fields) -> String {
    let decode = format!("{cp}::Message::decode(input)?");
    match fields {
        Fields::Unit => String::new(),
        Fields::Tuple(n) => format!("({})", vec![decode; *n].join(", ")),
        Fields::Named(names) => {
            let pairs: Vec<String> = names.iter().map(|n| format!("{n}: {decode}")).collect();
            format!("{{ {} }}", pairs.join(", "))
        }
    }
}

fn is_punct(tt: &TokenTree, ch: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == ch)
}

fn expect_ident(tokens: &[TokenTree], i: &mut usize) -> Result<(String, Span), ParseError> {
    match tokens.get(*i) {
        Some(TokenTree::Ident(id)) => {
            *i += 1;
            Ok((id.to_string(), id.span()))
        }
        Some(tt) => Err((tt.span(), format!("expected an identifier, found `{tt}`"))),
        None => Err((Span::call_site(), "expected an identifier".into())),
    }
}

fn expect_punct(tokens: &[TokenTree], i: &mut usize, ch: char) -> Result<(), ParseError> {
    match tokens.get(*i) {
        Some(TokenTree::Punct(p)) if p.as_char() == ch => {
            *i += 1;
            Ok(())
        }
        Some(tt) => Err((tt.span(), format!("expected `{ch}`, found `{tt}`"))),
        None => Err((Span::call_site(), format!("expected `{ch}`"))),
    }
}

fn compile_error(span: Span, msg: &str) -> TokenStream {
    let punct = |ch, spacing| {
        let mut p = Punct::new(ch, spacing);
        p.set_span(span);
        TokenTree::Punct(p)
    };
    let mut lit = Literal::string(msg);
    lit.set_span(span);
    let mut group = Group::new(
        Delimiter::Parenthesis,
        TokenStream::from(TokenTree::Literal(lit)),
    );
    group.set_span(span);
    [
        punct(':', Spacing::Joint),
        punct(':', Spacing::Alone),
        TokenTree::Ident(Ident::new("core", span)),
        punct(':', Spacing::Joint),
        punct(':', Spacing::Alone),
        TokenTree::Ident(Ident::new("compile_error", span)),
        punct('!', Spacing::Alone),
        TokenTree::Group(group),
    ]
    .into_iter()
    .collect()
}
