//! Hand-written `#[derive(Schema)]` for `g1-llm`, without `syn`, `quote` or `proc-macro2`. The
//! input is parsed into a list of fields (doc text, JSON name, type tokens) or of enum variant
//! names, and the impl calls `object_schema` or `enum_schema`. Field types are passed through as
//! the user's own tokens so that a missing `Schema` impl is reported at the field.

extern crate proc_macro;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

struct Field {
    json_name: String,
    doc: String,
    ty: Vec<TokenTree>,
}

enum Body {
    Struct(Vec<Field>),
    Enum(Vec<String>),
}

struct Input {
    name: String,
    crate_path: String,
    doc: String,
    body: Body,
}

#[derive(Default)]
struct Attrs {
    docs: Vec<String>,
    rename: Option<String>,
    skip: bool,
    crate_path: Option<String>,
}

type ParseError = (Span, String);

/// Derives `Schema` (a JSON schema) for a struct with named fields or an enum of unit variants.
/// Doc comments become descriptions; `#[nserde(rename = "..")]` and `#[nserde(skip)]` are
/// followed so the schema matches what `DeJson` reads.
#[proc_macro_derive(Schema, attributes(llm, nserde))]
pub fn derive_schema(input: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = input.into_iter().collect();
    match parse_input(&tokens) {
        Ok(input) => emit(&input),
        Err((span, msg)) => compile_error(span, &msg),
    }
}

fn parse_input(tokens: &[TokenTree]) -> Result<Input, ParseError> {
    let mut i = 0;
    let attrs = parse_attrs(tokens, &mut i)?;
    skip_visibility(tokens, &mut i);
    let (keyword, keyword_span) = expect_ident(tokens, &mut i)?;
    let (name, name_span) = expect_ident(tokens, &mut i)?;
    match tokens.get(i) {
        Some(tt) if is_punct(tt, '<') => {
            return Err((
                tt.span(),
                "Schema cannot be derived for generic types".into(),
            ));
        }
        Some(TokenTree::Ident(id)) if id.to_string() == "where" => {
            return Err((
                id.span(),
                "Schema cannot be derived with a where clause".into(),
            ));
        }
        _ => {}
    }
    let group = match tokens.get(i) {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => g,
        Some(tt) => {
            return Err((
                tt.span(),
                "Schema needs a struct with named fields `{ ... }` or an enum".into(),
            ));
        }
        None => return Err((name_span, "expected `{ ... }` after the name".into())),
    };
    let body = match keyword.as_str() {
        "struct" => Body::Struct(parse_fields(group)?),
        "enum" => Body::Enum(parse_variants(group)?),
        _ => {
            return Err((
                keyword_span,
                "Schema can only be derived for structs and enums".into(),
            ));
        }
    };
    Ok(Input {
        name,
        crate_path: attrs.crate_path.unwrap_or_else(|| "::g1::llm".into()),
        doc: join_docs(&attrs.docs),
        body,
    })
}

fn parse_fields(group: &Group) -> Result<Vec<Field>, ParseError> {
    let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
    let mut fields = Vec::new();
    for part in split_top_level(&tokens) {
        let mut i = 0;
        let attrs = parse_attrs(part, &mut i)?;
        skip_visibility(part, &mut i);
        let (name, _) = expect_ident(part, &mut i)?;
        expect_punct(part, &mut i, ':')?;
        if attrs.skip {
            continue;
        }
        let name = name.strip_prefix("r#").unwrap_or(&name).to_string();
        fields.push(Field {
            json_name: attrs.rename.unwrap_or_else(|| format!("{name:?}")),
            doc: join_docs(&attrs.docs),
            ty: part[i..].to_vec(),
        });
    }
    Ok(fields)
}

fn parse_variants(group: &Group) -> Result<Vec<String>, ParseError> {
    let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
    let mut variants = Vec::new();
    for part in split_top_level(&tokens) {
        let mut i = 0;
        let attrs = parse_attrs(part, &mut i)?;
        let (name, _) = expect_ident(part, &mut i)?;
        if let Some(TokenTree::Group(g)) = part.get(i) {
            return Err((
                g.span(),
                "Schema can only be derived for enums whose variants have no fields".into(),
            ));
        }
        if attrs.skip {
            continue;
        }
        variants.push(attrs.rename.unwrap_or_else(|| format!("{name:?}")));
    }
    Ok(variants)
}

fn parse_attrs(tokens: &[TokenTree], i: &mut usize) -> Result<Attrs, ParseError> {
    let mut attrs = Attrs::default();
    while tokens.get(*i).is_some_and(|tt| is_punct(tt, '#')) {
        let Some(TokenTree::Group(group)) = tokens.get(*i + 1) else {
            return Err((tokens[*i].span(), "expected `[...]` after `#`".into()));
        };
        *i += 2;
        let inner: Vec<TokenTree> = group.stream().into_iter().collect();
        let Some(TokenTree::Ident(kind)) = inner.first() else {
            continue;
        };
        match kind.to_string().as_str() {
            "doc" => {
                if let (Some(eq), Some(TokenTree::Literal(lit)), None) =
                    (inner.get(1), inner.get(2), inner.get(3))
                    && is_punct(eq, '=')
                {
                    attrs.docs.push(lit.to_string());
                }
            }
            "nserde" => parse_nserde(&inner, &mut attrs),
            "llm" => attrs.crate_path = Some(parse_crate_path(group, &inner)?),
            _ => {}
        }
    }
    Ok(attrs)
}

fn parse_nserde(inner: &[TokenTree], attrs: &mut Attrs) {
    let Some(TokenTree::Group(args)) = inner.get(1) else {
        return;
    };
    let args: Vec<TokenTree> = args.stream().into_iter().collect();
    for arg in split_top_level(&args) {
        match arg {
            [TokenTree::Ident(id)] if id.to_string() == "skip" => attrs.skip = true,
            [TokenTree::Ident(id), eq, TokenTree::Literal(lit)]
                if id.to_string() == "rename" && is_punct(eq, '=') =>
            {
                attrs.rename = Some(lit.to_string());
            }
            _ => {}
        }
    }
}

fn parse_crate_path(group: &Group, inner: &[TokenTree]) -> Result<String, ParseError> {
    let Some(TokenTree::Group(args)) = inner.get(1) else {
        return Err((group.span(), "expected `#[llm(crate = path)]`".into()));
    };
    let args: Vec<TokenTree> = args.stream().into_iter().collect();
    let mut j = 0;
    let (key, span) = expect_ident(&args, &mut j)?;
    if key != "crate" {
        return Err((span, format!("unknown attribute `llm({key})`")));
    }
    expect_punct(&args, &mut j, '=')?;
    let path: String = args[j..].iter().map(ToString::to_string).collect();
    if path.is_empty() {
        return Err((span, "expected a path after `crate =`".into()));
    }
    Ok(path)
}

fn join_docs(docs: &[String]) -> String {
    if docs.is_empty() {
        return "\"\"".into();
    }
    format!("::core::concat!({})", docs.join(", \"\\n\", "))
}

fn emit(input: &Input) -> TokenStream {
    let cp = &input.crate_path;
    let body = match &input.body {
        Body::Struct(fields) => {
            let mut items = TokenStream::new();
            for field in fields {
                let mut item = code(&format!("{}, {}, <", field.json_name, field.doc));
                item.extend(field.ty.iter().cloned());
                item.extend(code(&format!(" as {cp}::Schema>::schema()")));
                items.extend([TokenTree::Group(Group::new(Delimiter::Parenthesis, item))]);
                items.extend(code(","));
            }
            let mut args = code(&format!("{}, ::std::vec!", input.doc));
            args.extend([TokenTree::Group(Group::new(Delimiter::Bracket, items))]);
            let mut call = code(&format!("{cp}::object_schema"));
            call.extend([TokenTree::Group(Group::new(Delimiter::Parenthesis, args))]);
            call
        }
        Body::Enum(variants) => code(&format!(
            "{cp}::enum_schema({}, &[{}])",
            input.doc,
            variants.join(", ")
        )),
    };
    let mut function = code(&format!("fn schema() -> {cp}::JsonValue"));
    function.extend([TokenTree::Group(Group::new(Delimiter::Brace, body))]);
    let mut out = code(&format!(
        "#[automatically_derived] impl {cp}::Schema for {}",
        input.name
    ));
    out.extend([TokenTree::Group(Group::new(Delimiter::Brace, function))]);
    out
}

fn code(text: &str) -> TokenStream {
    text.parse().unwrap_or_else(|err| {
        compile_error(
            Span::call_site(),
            &format!("g1-llm-macros codegen error: {err}"),
        )
    })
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
