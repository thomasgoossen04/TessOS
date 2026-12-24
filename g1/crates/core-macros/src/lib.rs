//! The proc macros behind `g1-core`. Users reach them through the `macro_rules!` front-ends in
//! `g1-core`, which pass `$crate` as the first tokens, followed by `;`. Written against the
//! compiler's `proc_macro` API only (see the writing-macros skill).

use proc_macro::{Delimiter, Group, Span, TokenStream, TokenTree};

mod parallel_for;

/// See `g1_core::parallel_for!`.
#[proc_macro]
pub fn parallel_for(input: TokenStream) -> TokenStream {
    match parallel_for::expand(input) {
        Ok(tokens) => tokens,
        Err(error) => error.into_tokens(),
    }
}

struct Error {
    span: Span,
    message: String,
}

impl Error {
    fn new(span: Span, message: impl Into<String>) -> Error {
        Error {
            span,
            message: message.into(),
        }
    }

    fn into_tokens(self) -> TokenStream {
        let tokens: TokenStream = format!("{{ ::core::compile_error!({:?}) }}", self.message)
            .parse()
            .unwrap_or_default();
        respan(tokens, self.span)
    }
}

fn respan(stream: TokenStream, span: Span) -> TokenStream {
    stream
        .into_iter()
        .map(|mut tree| {
            if let TokenTree::Group(group) = &tree {
                let mut new = Group::new(group.delimiter(), respan(group.stream(), span));
                new.set_span(span);
                tree = TokenTree::Group(new);
            }
            tree.set_span(span);
            tree
        })
        .collect()
}

/// Replaces every identifier named in `map` by its tokens, at any depth.
fn substitute(stream: TokenStream, map: &[(&str, &TokenStream)]) -> TokenStream {
    let mut out = TokenStream::new();
    for tree in stream {
        match tree {
            TokenTree::Ident(ident) => {
                let name = ident.to_string();
                match map.iter().find(|(placeholder, _)| *placeholder == name) {
                    Some((_, tokens)) => out.extend((*tokens).clone()),
                    None => out.extend([TokenTree::Ident(ident)]),
                }
            }
            TokenTree::Group(group) => {
                let mut new = Group::new(group.delimiter(), substitute(group.stream(), map));
                new.set_span(group.span());
                out.extend([TokenTree::Group(new)]);
            }
            other => out.extend([other]),
        }
    }
    out
}

/// Splits `$crate ; rest` into the crate path and the rest.
fn split_crate(input: TokenStream) -> Result<(TokenStream, Vec<TokenTree>), Error> {
    let mut tokens = input.into_iter();
    let mut krate = TokenStream::new();
    for tree in tokens.by_ref() {
        if is_punct(&tree, ';') {
            return Ok((krate, tokens.collect()));
        }
        krate.extend([tree]);
    }
    Err(Error::new(
        Span::call_site(),
        "use this macro through g1 or g1-core, not g1-core-macros",
    ))
}

fn is_punct(tree: &TokenTree, c: char) -> bool {
    matches!(tree, TokenTree::Punct(p) if p.as_char() == c)
}

fn is_ident(tree: &TokenTree, name: &str) -> bool {
    matches!(tree, TokenTree::Ident(i) if i.to_string() == name)
}

fn stream(tokens: &[TokenTree]) -> TokenStream {
    tokens.iter().cloned().collect()
}

fn none_group(tokens: &[TokenTree]) -> TokenStream {
    TokenStream::from(TokenTree::Group(Group::new(
        Delimiter::None,
        stream(tokens),
    )))
}
