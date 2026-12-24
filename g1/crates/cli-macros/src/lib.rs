//! The derives of `g1-cli`: parse an item, check it, and write the trait impl.

mod generate;
mod model;
mod parse;
mod text;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

/// Implements `g1_cli::Args` for a struct with named fields, or a unit struct.
#[proc_macro_derive(Args, attributes(cli, arg, command))]
pub fn derive_args(input: TokenStream) -> TokenStream {
    parse::args(input)
        .map(|item| generate::args(&item))
        .unwrap_or_else(compile_error)
}

/// Implements `g1_cli::Commands` for an enum of subcommands.
#[proc_macro_derive(Commands, attributes(cli, arg, command))]
pub fn derive_commands(input: TokenStream) -> TokenStream {
    parse::commands(input)
        .map(|item| generate::commands(&item))
        .unwrap_or_else(compile_error)
}

fn compile_error(error: parse::Error) -> TokenStream {
    let span: Span = error.span;
    let spanned = |mut tree: TokenTree| {
        tree.set_span(span);
        tree
    };
    let mut message = Literal::string(&error.message);
    message.set_span(span);
    let path = [
        TokenTree::Punct(Punct::new(':', Spacing::Joint)),
        TokenTree::Punct(Punct::new(':', Spacing::Alone)),
        TokenTree::Ident(Ident::new("core", span)),
        TokenTree::Punct(Punct::new(':', Spacing::Joint)),
        TokenTree::Punct(Punct::new(':', Spacing::Alone)),
        TokenTree::Ident(Ident::new("compile_error", span)),
        TokenTree::Punct(Punct::new('!', Spacing::Alone)),
        TokenTree::Group(Group::new(
            Delimiter::Brace,
            TokenStream::from(TokenTree::Literal(message)),
        )),
    ];
    path.into_iter().map(spanned).collect()
}
