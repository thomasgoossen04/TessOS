//! Hand-written `#[derive(Model)]` macro for `g1-store` without `syn`, `quote`, or `proc-macro2`.

extern crate proc_macro;

use std::fmt::Write as _;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

#[derive(Clone, Copy, PartialEq, Eq)]
enum IndexKind {
    None,
    Index,
    Unique,
}

struct ParsedField {
    name: String,
    ty: String,
    is_id: bool,
    index: IndexKind,
    has_default: bool,
}

struct ParsedModel {
    vis: String,
    name: String,
    table: String,
    crate_path: String,
    fields: Vec<ParsedField>,
}

/// Derives `Model`, `Codec`, and typed `Field` constants for a named-field struct.
#[proc_macro_derive(Model, attributes(store))]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = input.into_iter().collect();
    match parse_model(&tokens) {
        Ok(model) => emit_model(&model).parse().unwrap_or_else(|err| {
            compile_error(Span::call_site(), &format!("codegen error: {err}"))
        }),
        Err((span, msg)) => compile_error(span, &msg),
    }
}

fn parse_model(tokens: &[TokenTree]) -> Result<ParsedModel, (Span, String)> {
    let mut i = 0;
    let mut table: Option<String> = None;
    let mut crate_path = String::from("::g1::store");

    while i < tokens.len() {
        if is_punct(&tokens[i], '#') {
            let (attr_table, attr_crate) = parse_struct_attr(tokens, &mut i)?;
            if let Some(t) = attr_table {
                table = Some(t);
            }
            if let Some(c) = attr_crate {
                crate_path = c;
            }
        } else {
            break;
        }
    }

    let vis = parse_visibility(tokens, &mut i);

    match tokens.get(i) {
        Some(TokenTree::Ident(id)) if id.to_string() == "struct" => {
            i += 1;
        }
        Some(tt) => {
            return Err((tt.span(), "Model can only be derived for structs".into()));
        }
        None => {
            return Err((Span::call_site(), "expected `struct`".into()));
        }
    }

    let (name, name_span) = match tokens.get(i) {
        Some(TokenTree::Ident(id)) => {
            i += 1;
            (id.to_string(), id.span())
        }
        Some(tt) => return Err((tt.span(), "expected struct name".into())),
        None => return Err((Span::call_site(), "expected struct name".into())),
    };

    if tokens.get(i).is_some_and(|tt| is_punct(tt, '<')) {
        return Err((
            tokens[i].span(),
            "Model cannot be derived for generic structs".into(),
        ));
    }

    let body = match tokens.get(i) {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            g.stream().into_iter().collect::<Vec<_>>()
        }
        Some(tt) => {
            return Err((
                tt.span(),
                "Model requires a struct with named fields".into(),
            ));
        }
        None => {
            return Err((name_span, "expected struct fields in `{ ... }`".into()));
        }
    };

    let fields = parse_fields(&body)?;
    let id_count = fields.iter().filter(|f| f.is_id).count();
    if id_count != 1 {
        return Err((
            name_span,
            format!("Model requires exactly one `#[store(id)]` field, found {id_count}"),
        ));
    }

    Ok(ParsedModel {
        vis,
        table: table.unwrap_or_else(|| to_snake_case(&name)),
        name,
        crate_path,
        fields,
    })
}

fn parse_struct_attr(
    tokens: &[TokenTree],
    i: &mut usize,
) -> Result<(Option<String>, Option<String>), (Span, String)> {
    *i += 1;
    let Some(TokenTree::Group(group)) = tokens.get(*i) else {
        return Err((Span::call_site(), "expected `[...]` after `#`".into()));
    };
    *i += 1;
    if group.delimiter() != Delimiter::Bracket {
        return Err((group.span(), "expected `[...]` attribute".into()));
    }
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    if !inner
        .first()
        .is_some_and(|tt| matches!(tt, TokenTree::Ident(id) if id.to_string() == "store"))
    {
        return Ok((None, None));
    }
    let Some(TokenTree::Group(args)) = inner.get(1) else {
        return Err((group.span(), "expected `#[store(...)]`".into()));
    };
    let arg_tokens: Vec<TokenTree> = args.stream().into_iter().collect();
    let mut table = None;
    let mut crate_path = None;
    let mut j = 0;
    while j < arg_tokens.len() {
        let (key, span) = expect_ident(&arg_tokens, &mut j)?;
        match key.as_str() {
            "table" => {
                expect_punct(&arg_tokens, &mut j, '=')?;
                table = Some(expect_string(&arg_tokens, &mut j)?);
            }
            "crate" => {
                expect_punct(&arg_tokens, &mut j, '=')?;
                let mut path = String::new();
                while j < arg_tokens.len() && !is_punct(&arg_tokens[j], ',') {
                    path.push_str(&arg_tokens[j].to_string());
                    j += 1;
                }
                if path.is_empty() {
                    return Err((span, "expected crate path after `crate =`".into()));
                }
                crate_path = Some(path);
            }
            other => {
                return Err((span, format!("unknown struct attribute `store({other})`")));
            }
        }
        if arg_tokens.get(j).is_some_and(|tt| is_punct(tt, ',')) {
            j += 1;
        }
    }
    Ok((table, crate_path))
}

fn parse_fields(tokens: &[TokenTree]) -> Result<Vec<ParsedField>, (Span, String)> {
    let mut fields = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let mut is_id = false;
        let mut index = IndexKind::None;
        let mut has_default = false;

        while i < tokens.len() && is_punct(&tokens[i], '#') {
            parse_field_attr(tokens, &mut i, &mut is_id, &mut index, &mut has_default)?;
        }
        if i >= tokens.len() {
            break;
        }
        let _vis = parse_visibility(tokens, &mut i);
        let (name, name_span) = expect_ident(tokens, &mut i)?;
        expect_punct(tokens, &mut i, ':')?;

        let ty = collect_type(tokens, &mut i);
        if ty.is_empty() {
            return Err((name_span, format!("missing type for field `{name}`")));
        }
        if tokens.get(i).is_some_and(|tt| is_punct(tt, ',')) {
            i += 1;
        }
        fields.push(ParsedField {
            name,
            ty,
            is_id,
            index,
            has_default,
        });
    }
    Ok(fields)
}

fn parse_field_attr(
    tokens: &[TokenTree],
    i: &mut usize,
    is_id: &mut bool,
    index: &mut IndexKind,
    has_default: &mut bool,
) -> Result<(), (Span, String)> {
    *i += 1;
    let Some(TokenTree::Group(group)) = tokens.get(*i) else {
        return Err((Span::call_site(), "expected `[...]` after `#`".into()));
    };
    *i += 1;
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    if !inner
        .first()
        .is_some_and(|tt| matches!(tt, TokenTree::Ident(id) if id.to_string() == "store"))
    {
        return Ok(());
    }
    let Some(TokenTree::Group(args)) = inner.get(1) else {
        return Err((group.span(), "expected `#[store(...)]`".into()));
    };
    let arg_tokens: Vec<TokenTree> = args.stream().into_iter().collect();
    let mut j = 0;
    while j < arg_tokens.len() {
        let (key, span) = expect_ident(&arg_tokens, &mut j)?;
        match key.as_str() {
            "id" => *is_id = true,
            "index" => *index = IndexKind::Index,
            "unique" => *index = IndexKind::Unique,
            "default" => *has_default = true,
            other => {
                return Err((span, format!("unknown field attribute `store({other})`")));
            }
        }
        if arg_tokens.get(j).is_some_and(|tt| is_punct(tt, ',')) {
            j += 1;
        }
    }
    Ok(())
}

fn parse_visibility(tokens: &[TokenTree], i: &mut usize) -> String {
    if !tokens
        .get(*i)
        .is_some_and(|tt| matches!(tt, TokenTree::Ident(id) if id.to_string() == "pub"))
    {
        return String::new();
    }
    let mut vis = String::from("pub");
    *i += 1;
    if let Some(TokenTree::Group(g)) = tokens.get(*i)
        && g.delimiter() == Delimiter::Parenthesis
    {
        vis.push_str(&g.to_string());
        *i += 1;
    }
    vis.push(' ');
    vis
}

fn collect_type(tokens: &[TokenTree], i: &mut usize) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    while *i < tokens.len() {
        let tt = &tokens[*i];
        if depth == 0 && is_punct(tt, ',') {
            break;
        }
        if is_punct(tt, '<') {
            depth += 1;
        } else if is_punct(tt, '>') {
            depth = depth.saturating_sub(1);
        }
        out.push_str(&tt.to_string());
        *i += 1;
    }
    out
}

fn emit_model(m: &ParsedModel) -> String {
    let id_field = m.fields.iter().find(|f| f.is_id).expect("validated id");
    let cp = &m.crate_path;
    let mut out = String::new();

    let _ = writeln!(out, "#[allow(dead_code)]\nimpl {} {{", m.name);
    for f in &m.fields {
        let const_name = f.name.to_ascii_uppercase();
        let _ = writeln!(
            out,
            "    {vis}const {const_name}: {cp}::Field<Self, {ty}> = {cp}::Field::new(\"{name}\");",
            vis = m.vis,
            ty = f.ty,
            name = f.name,
        );
    }
    let _ = writeln!(out, "}}");

    let _ = writeln!(out, "impl {cp}::Model for {} {{", m.name);
    let _ = writeln!(out, "    type Id = {};", id_field.ty);

    let _ = writeln!(out, "    fn schema() -> {cp}::TableSchema {{");
    let _ = writeln!(
        out,
        "        static __G1_FIELDS: ::std::sync::OnceLock<&'static [{cp}::FieldDef]> = ::std::sync::OnceLock::new();"
    );
    let _ = writeln!(out, "        let fields = *__G1_FIELDS.get_or_init(|| {{");
    let _ = writeln!(out, "            ::std::boxed::Box::leak(::std::vec![");
    for f in &m.fields {
        let idx_str = match f.index {
            IndexKind::None => "None",
            IndexKind::Index => "Index",
            IndexKind::Unique => "Unique",
        };
        let _ = writeln!(
            out,
            "                {cp}::FieldDef {{ name: \"{name}\", kind: <{ty} as {cp}::FieldValue>::field_kind(), nullable: <{ty} as {cp}::FieldValue>::nullable(), index: {cp}::IndexKind::{idx_str}, is_id: {is_id} }},",
            name = f.name,
            ty = f.ty,
            is_id = f.is_id,
        );
    }
    let _ = writeln!(out, "            ].into_boxed_slice())");
    let _ = writeln!(out, "        }});");
    let _ = writeln!(
        out,
        "        {cp}::TableSchema {{ table: \"{}\", fields }}",
        m.table
    );
    let _ = writeln!(out, "    }}");

    let _ = writeln!(
        out,
        "    fn id(&self) -> Self::Id {{ ::core::clone::Clone::clone(&self.{}) }}",
        id_field.name
    );
    let _ = writeln!(
        out,
        "    fn set_id(&mut self, id: Self::Id) {{ self.{} = id; }}",
        id_field.name
    );

    let _ = writeln!(
        out,
        "    fn to_fields(&self) -> ::std::vec::Vec<(&'static str, {cp}::Value)> {{"
    );
    let _ = writeln!(out, "        ::std::vec![");
    for f in &m.fields {
        let _ = writeln!(
            out,
            "            (\"{name}\", <{ty} as {cp}::FieldValue>::to_value(&self.{name})),",
            name = f.name,
            ty = f.ty,
        );
    }
    let _ = writeln!(out, "        ]");
    let _ = writeln!(out, "    }}");

    let _ = writeln!(
        out,
        "    fn field_value(&self, name: &str) -> ::core::option::Option<{cp}::Value> {{"
    );
    let _ = writeln!(out, "        match name {{");
    for f in &m.fields {
        let _ = writeln!(
            out,
            "            \"{name}\" => ::core::option::Option::Some(<{ty} as {cp}::FieldValue>::to_value(&self.{name})),",
            name = f.name,
            ty = f.ty,
        );
    }
    let _ = writeln!(out, "            _ => ::core::option::Option::None,");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");

    let _ = writeln!(
        out,
        "    fn from_fields(fields: &[(::std::string::String, {cp}::Value)]) -> ::core::result::Result<Self, {cp}::Error> {{"
    );
    let _ = writeln!(out, "        ::core::result::Result::Ok(Self {{");
    for f in &m.fields {
        let _ = writeln!(
            out,
            "            {name}: match {cp}::__find_field(fields, \"{name}\") {{",
            name = f.name,
        );
        let _ = writeln!(
            out,
            "                ::core::option::Option::Some(__v) => <{ty} as {cp}::FieldValue>::from_value(::core::clone::Clone::clone(__v))?,",
            ty = f.ty,
        );
        if f.has_default {
            let _ = writeln!(
                out,
                "                ::core::option::Option::None => ::core::default::Default::default(),",
            );
        } else {
            let _ = writeln!(
                out,
                "                ::core::option::Option::None if <{ty} as {cp}::FieldValue>::nullable() => <{ty} as {cp}::FieldValue>::from_value({cp}::Value::Null)?,",
                ty = f.ty,
            );
            let _ = writeln!(
                out,
                "                ::core::option::Option::None => return ::core::result::Result::Err({cp}::Error::Codec {{ detail: ::std::string::String::from(\"missing field `{name}`\") }}),",
                name = f.name,
            );
        }
        let _ = writeln!(out, "            }},");
    }
    let _ = writeln!(out, "        }})");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    let _ = writeln!(out, "impl {cp}::Codec for {} {{", m.name);
    let _ = writeln!(
        out,
        "    fn encode(&self, out: &mut ::std::vec::Vec<u8>) -> ::core::result::Result<(), {cp}::Error> {{"
    );
    let _ = writeln!(
        out,
        "        out.extend_from_slice(&<Self as {cp}::Model>::encode_model(self));"
    );
    let _ = writeln!(out, "        ::core::result::Result::Ok(())");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(
        out,
        "    fn decode(bytes: &[u8]) -> ::core::result::Result<Self, {cp}::Error> {{"
    );
    let _ = writeln!(out, "        <Self as {cp}::Model>::decode_model(bytes)");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    out
}

fn to_snake_case(name: &str) -> String {
    let mut out = String::new();
    for (idx, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if idx > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_punct(tt: &TokenTree, ch: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == ch)
}

fn expect_ident(tokens: &[TokenTree], i: &mut usize) -> Result<(String, Span), (Span, String)> {
    match tokens.get(*i) {
        Some(TokenTree::Ident(id)) => {
            *i += 1;
            Ok((id.to_string(), id.span()))
        }
        Some(tt) => Err((tt.span(), format!("expected identifier, found `{tt}`"))),
        None => Err((Span::call_site(), "expected identifier".into())),
    }
}

fn expect_punct(tokens: &[TokenTree], i: &mut usize, ch: char) -> Result<(), (Span, String)> {
    match tokens.get(*i) {
        Some(TokenTree::Punct(p)) if p.as_char() == ch => {
            *i += 1;
            Ok(())
        }
        Some(tt) => Err((tt.span(), format!("expected `{ch}`, found `{tt}`"))),
        None => Err((Span::call_site(), format!("expected `{ch}`"))),
    }
}

fn expect_string(tokens: &[TokenTree], i: &mut usize) -> Result<String, (Span, String)> {
    match tokens.get(*i) {
        Some(TokenTree::Literal(lit)) => {
            let raw = lit.to_string();
            let span = lit.span();
            *i += 1;
            let Some(stripped) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
                return Err((span, format!("expected string literal, found `{raw}`")));
            };
            Ok(stripped.replace("\\\"", "\"").replace("\\\\", "\\"))
        }
        Some(tt) => Err((tt.span(), format!("expected string literal, found `{tt}`"))),
        None => Err((Span::call_site(), "expected string literal".into())),
    }
}

fn compile_error(span: Span, msg: &str) -> TokenStream {
    let mut c1 = Punct::new(':', Spacing::Joint);
    c1.set_span(span);
    let mut c2 = Punct::new(':', Spacing::Alone);
    c2.set_span(span);
    let mut c3 = Punct::new(':', Spacing::Joint);
    c3.set_span(span);
    let mut c4 = Punct::new(':', Spacing::Alone);
    c4.set_span(span);
    let mut bang = Punct::new('!', Spacing::Alone);
    bang.set_span(span);
    let mut lit = Literal::string(msg);
    lit.set_span(span);
    let mut group = Group::new(
        Delimiter::Parenthesis,
        TokenStream::from(TokenTree::Literal(lit)),
    );
    group.set_span(span);
    [
        TokenTree::Punct(c1),
        TokenTree::Punct(c2),
        TokenTree::Ident(Ident::new("core", span)),
        TokenTree::Punct(c3),
        TokenTree::Punct(c4),
        TokenTree::Ident(Ident::new("compile_error", span)),
        TokenTree::Punct(bang),
        TokenTree::Group(group),
    ]
    .into_iter()
    .collect()
}
