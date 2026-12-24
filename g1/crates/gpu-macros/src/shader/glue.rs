//! The only file that touches `proc_macro`: converts the macro input to the compiler's tokens,
//! maps compiler errors back to the user's spans and turns the generated source into tokens.

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

use super::compile::compile_tokens;
use super::lex::{Tok, Token, number, split_operators};
use super::rustgen;

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    match try_expand(input) {
        Ok(tokens) => tokens,
        Err((span, message)) => compile_error(span, &message),
    }
}

fn try_expand(input: TokenStream) -> Result<TokenStream, (Span, String)> {
    let mut crate_path = Vec::new();
    let mut rest = Vec::new();
    let mut in_path = true;
    for tree in input {
        if in_path && matches!(&tree, TokenTree::Punct(p) if p.as_char() == ';') {
            in_path = false;
        } else if in_path {
            crate_path.push(tree);
        } else {
            rest.push(tree);
        }
    }
    let mut tokens = Vec::new();
    let mut spans = Vec::new();
    flatten(rest.into_iter().collect(), &mut tokens, &mut spans)?;
    let end = spans.last().copied().unwrap_or_else(Span::call_site);
    spans.push(end);
    tokens.push(Token {
        tok: Tok::Eof,
        span: spans.len() - 1,
    });
    let span_of_token: Vec<usize> = tokens.iter().map(|t| t.span).collect();
    let compiled = compile_tokens(tokens).map_err(|e| {
        let span = span_of_token
            .get(e.span)
            .and_then(|index| spans.get(*index))
            .copied()
            .unwrap_or_else(Span::call_site);
        (span, e.message)
    })?;
    let source = rustgen::generate(&compiled.program, &compiled.spirv, &compiled.glsl);
    let generated: TokenStream = source.parse().map_err(|e| {
        (
            Span::call_site(),
            format!("the shader compiler produced invalid Rust: {e}"),
        )
    })?;
    Ok(substitute(generated, &crate_path))
}

fn flatten(
    stream: TokenStream,
    tokens: &mut Vec<Token>,
    spans: &mut Vec<Span>,
) -> Result<(), (Span, String)> {
    let mut iter = stream.into_iter().peekable();
    while let Some(tree) = iter.next() {
        match tree {
            TokenTree::Ident(ident) => {
                push(tokens, spans, ident.span(), Tok::Ident(ident.to_string()))
            }
            TokenTree::Literal(literal) => {
                let text = literal.to_string();
                let index = spans.len();
                let tok = if text.starts_with('"') {
                    Tok::Str(text.trim_matches('"').to_string())
                } else {
                    number(&text, index).map_err(|e| (literal.span(), e.message))?
                };
                push(tokens, spans, literal.span(), tok);
            }
            TokenTree::Punct(punct) => {
                let first = punct.span();
                let mut run = String::from(punct.as_char());
                let mut joint = punct.spacing() == Spacing::Joint;
                while joint {
                    match iter.peek() {
                        Some(TokenTree::Punct(next)) => {
                            run.push(next.as_char());
                            joint = next.spacing() == Spacing::Joint;
                            iter.next();
                        }
                        _ => break,
                    }
                }
                for op in split_operators(&run) {
                    push(tokens, spans, first, Tok::Punct(op));
                }
            }
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ('(', ')'),
                    Delimiter::Brace => ('{', '}'),
                    Delimiter::Bracket => ('[', ']'),
                    Delimiter::None => {
                        flatten(group.stream(), tokens, spans)?;
                        continue;
                    }
                };
                push(tokens, spans, group.span_open(), Tok::Open(open));
                flatten(group.stream(), tokens, spans)?;
                push(tokens, spans, group.span_close(), Tok::Close(close));
            }
        }
    }
    Ok(())
}

fn push(tokens: &mut Vec<Token>, spans: &mut Vec<Span>, span: Span, tok: Tok) {
    tokens.push(Token {
        tok,
        span: spans.len(),
    });
    spans.push(span);
}

fn substitute(stream: TokenStream, crate_path: &[TokenTree]) -> TokenStream {
    let mut out = TokenStream::new();
    for tree in stream {
        match tree {
            TokenTree::Ident(ident) if ident.to_string() == rustgen::CRATE => {
                out.extend(crate_path.iter().cloned());
            }
            TokenTree::Group(group) => {
                let mut replaced =
                    Group::new(group.delimiter(), substitute(group.stream(), crate_path));
                replaced.set_span(group.span());
                out.extend([TokenTree::Group(replaced)]);
            }
            other => out.extend([other]),
        }
    }
    out
}

fn compile_error(span: Span, message: &str) -> TokenStream {
    let mut tokens = Vec::new();
    for (index, name) in ["", "core", "compile_error"].iter().enumerate() {
        if index == 0 {
            tokens.push(TokenTree::Punct(Punct::new(':', Spacing::Joint)));
            tokens.push(TokenTree::Punct(Punct::new(':', Spacing::Alone)));
        } else {
            tokens.push(TokenTree::Ident(Ident::new(name, span)));
            if index == 1 {
                tokens.push(TokenTree::Punct(Punct::new(':', Spacing::Joint)));
                tokens.push(TokenTree::Punct(Punct::new(':', Spacing::Alone)));
            }
        }
    }
    tokens.push(TokenTree::Punct(Punct::new('!', Spacing::Alone)));
    let literal = TokenTree::Literal(Literal::string(message));
    tokens.push(TokenTree::Group(Group::new(
        Delimiter::Parenthesis,
        TokenStream::from_iter([literal]),
    )));
    tokens.push(TokenTree::Punct(Punct::new(';', Spacing::Alone)));
    let mut stream: TokenStream = tokens.into_iter().collect();
    stream = stream
        .into_iter()
        .map(|mut tree| {
            tree.set_span(span);
            tree
        })
        .collect();
    stream
}
