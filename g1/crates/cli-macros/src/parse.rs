//! Reads a derive input into the model and rejects what cannot be parsed unambiguously.

use proc_macro::{Delimiter, Span, TokenStream, TokenTree};

use crate::model::{Arg, Body, Command, Enum, Fields, Kind, Slot, Struct, Variant};
use crate::text;

pub(crate) struct Error {
    pub span: Span,
    pub message: String,
}

fn error<T>(span: Span, message: impl Into<String>) -> Result<T, Error> {
    Err(Error {
        span,
        message: message.into(),
    })
}

struct Cursor {
    tokens: std::vec::IntoIter<TokenTree>,
    peeked: Option<TokenTree>,
    /// Where to report that the input ended too early.
    end: Span,
}

impl Cursor {
    fn new(stream: TokenStream, end: Span) -> Self {
        let mut tokens = stream.into_iter().collect::<Vec<_>>().into_iter();
        let peeked = tokens.next();
        Self {
            tokens,
            peeked,
            end,
        }
    }

    fn peek(&self) -> Option<&TokenTree> {
        self.peeked.as_ref()
    }

    fn next(&mut self) -> Option<TokenTree> {
        std::mem::replace(&mut self.peeked, self.tokens.next())
    }

    fn span(&self) -> Span {
        self.peek().map_or(self.end, TokenTree::span)
    }

    fn eat_punct(&mut self, ch: char) -> bool {
        let found = matches!(self.peek(), Some(TokenTree::Punct(p)) if p.as_char() == ch);
        if found {
            self.next();
        }
        found
    }

    fn expect_punct(&mut self, ch: char) -> Result<(), Error> {
        if self.eat_punct(ch) {
            return Ok(());
        }
        error(self.span(), format!("expected `{ch}`"))
    }

    fn expect_ident(&mut self) -> Result<(String, Span), Error> {
        match self.next() {
            Some(TokenTree::Ident(ident)) => Ok((ident.to_string(), ident.span())),
            other => {
                let span = other.map_or(self.end, |t| t.span());
                error(span, "expected an identifier")
            }
        }
    }

    fn group(&mut self, delimiter: Delimiter) -> Option<(TokenStream, Span)> {
        match self.peek() {
            Some(TokenTree::Group(g)) if g.delimiter() == delimiter => {
                let found = (g.stream(), g.span());
                self.next();
                Some(found)
            }
            _ => None,
        }
    }

    fn skip_visibility(&mut self) {
        if matches!(self.peek(), Some(TokenTree::Ident(i)) if i.to_string() == "pub") {
            self.next();
            self.group(Delimiter::Parenthesis);
        }
    }

    /// The tokens up to the next comma outside angle brackets, which is consumed.
    fn until_comma(&mut self) -> Vec<TokenTree> {
        let mut tokens = Vec::new();
        let mut depth = 0usize;
        let mut after_dash = false;
        while let Some(token) = self.next() {
            let punct = match &token {
                TokenTree::Punct(p) => Some(p.as_char()),
                _ => None,
            };
            match punct {
                Some(',') if depth == 0 => break,
                Some('<') => depth += 1,
                Some('>') if !after_dash => depth = depth.saturating_sub(1),
                _ => {}
            }
            after_dash = punct == Some('-');
            tokens.push(token);
        }
        tokens
    }
}

/// The attributes in front of an item, field or variant that the derives read.
#[derive(Default)]
struct Attrs {
    doc: Vec<String>,
    /// The entries of every `#[cli(..)]` and `#[arg(..)]`.
    cli: Vec<Entry>,
    arg: Vec<Entry>,
    command: Option<Span>,
}

/// `key` or `key = value` inside an attribute.
struct Entry {
    key: String,
    value: Vec<TokenTree>,
    span: Span,
}

fn attributes(cursor: &mut Cursor) -> Result<Attrs, Error> {
    let mut attrs = Attrs::default();
    while cursor.eat_punct('#') {
        let Some((stream, span)) = cursor.group(Delimiter::Bracket) else {
            return error(cursor.span(), "expected `[` after `#`");
        };
        let mut inner = Cursor::new(stream, span);
        let Some(TokenTree::Ident(name)) = inner.next() else {
            continue;
        };
        match name.to_string().as_str() {
            "doc" if inner.eat_punct('=') => {
                if let Some(TokenTree::Literal(lit)) = inner.next()
                    && let Some(line) = text::unquote(&lit.to_string())
                {
                    attrs.doc.push(line);
                }
            }
            "cli" => entries(&mut inner, &mut attrs.cli)?,
            "arg" => entries(&mut inner, &mut attrs.arg)?,
            "command" => {
                if inner.peek().is_some() {
                    return error(inner.span(), "`#[command]` takes no arguments");
                }
                attrs.command = Some(name.span());
            }
            _ => {}
        }
    }
    Ok(attrs)
}

fn entries(attr: &mut Cursor, into: &mut Vec<Entry>) -> Result<(), Error> {
    let Some((stream, span)) = attr.group(Delimiter::Parenthesis) else {
        return error(attr.span(), "expected `(`");
    };
    let mut list = Cursor::new(stream, span);
    while list.peek().is_some() {
        let (key, span) = list.expect_ident()?;
        let mut value = Vec::new();
        if list.eat_punct('=') {
            value = list.until_comma();
            if value.is_empty() {
                return error(span, format!("expected a value after `{key} =`"));
            }
        } else if list.peek().is_some() {
            list.expect_punct(',')?;
        }
        into.push(Entry { key, value, span });
    }
    Ok(())
}

impl Entry {
    fn literal(&self) -> Option<String> {
        match self.value.as_slice() {
            [TokenTree::Literal(lit)] => Some(lit.to_string()),
            [TokenTree::Group(g)] if g.delimiter() == Delimiter::None => {
                Some(g.stream().to_string())
            }
            _ => None,
        }
    }

    fn string(&self) -> Result<String, Error> {
        let literal = self.literal().filter(|l| l.starts_with(['"', 'r']));
        match literal.and_then(|l| text::unquote(&l)) {
            Some(value) => Ok(value),
            None => error(self.span, format!("expected `{} = \"..\"`", self.key)),
        }
    }

    fn character(&self) -> Result<char, Error> {
        let literal = self.literal().filter(|l| l.starts_with('\''));
        let value = literal.and_then(|l| text::unquote(&l));
        match value.as_deref().and_then(|v| v.chars().next()) {
            Some(c) if c != '-' && c != '=' && !c.is_whitespace() => Ok(c),
            _ => error(
                self.span,
                "expected `short = 'x'`, with a character other than `-` or `=`",
            ),
        }
    }

    /// The text of a default value, as the user would type it on the command line.
    fn default_text(&self) -> Result<String, Error> {
        let (sign, rest) = match self.value.as_slice() {
            [TokenTree::Punct(p), rest @ ..] if p.as_char() == '-' => ("-", rest),
            rest => ("", rest),
        };
        if let [TokenTree::Literal(lit)] = rest {
            let lit = lit.to_string();
            if lit.starts_with(|c: char| c.is_ascii_digit()) {
                return Ok(format!("{sign}{}", lit.replace('_', "")));
            }
            if sign.is_empty()
                && let Some(value) = text::unquote(&lit)
            {
                return Ok(value);
            }
        }
        error(
            self.span,
            "expected a string, character or number after `default =`",
        )
    }
}

struct Header {
    attrs: Attrs,
    crate_path: String,
    name: String,
    keyword: String,
    ident: String,
    span: Span,
}

fn header(cursor: &mut Cursor) -> Result<Header, Error> {
    let attrs = attributes(cursor)?;
    cursor.skip_visibility();
    let (keyword, _) = cursor.expect_ident()?;
    let (ident, span) = cursor.expect_ident()?;
    if cursor.eat_punct('<') {
        return error(span, "the derive does not support generic types");
    }
    let mut crate_path = "::g1::cli".to_owned();
    let mut name = String::new();
    for entry in &attrs.cli {
        match entry.key.as_str() {
            "crate" if !entry.value.is_empty() => {
                crate_path = entry
                    .value
                    .iter()
                    .cloned()
                    .collect::<TokenStream>()
                    .to_string();
            }
            "name" => name = entry.string()?,
            _ => return error(entry.span, "expected `name = \"..\"` or `crate = path`"),
        }
    }
    Ok(Header {
        attrs,
        crate_path,
        name,
        keyword,
        ident,
        span,
    })
}

pub(crate) fn args(input: TokenStream) -> Result<Struct, Error> {
    let mut cursor = Cursor::new(input, Span::call_site());
    let header = header(&mut cursor)?;
    if header.keyword != "struct" {
        return error(
            header.span,
            "`Args` is derived on a struct; use `Commands` on an enum",
        );
    }
    let fields = if let Some((body, span)) = cursor.group(Delimiter::Brace) {
        fields(body, span)?
    } else if cursor.eat_punct(';') {
        Fields::default()
    } else {
        return error(header.span, "`Args` needs named fields");
    };
    Ok(Struct {
        ident: header.ident,
        crate_path: header.crate_path,
        name: header.name,
        about: text::paragraphs(&header.attrs.doc),
        fields,
    })
}

pub(crate) fn commands(input: TokenStream) -> Result<Enum, Error> {
    let mut cursor = Cursor::new(input, Span::call_site());
    let header = header(&mut cursor)?;
    if header.keyword != "enum" {
        return error(
            header.span,
            "`Commands` is derived on an enum; use `Args` on a struct",
        );
    }
    if !header.name.is_empty() {
        return error(
            header.span,
            "`#[cli(name)]` belongs on the `Args` struct or a variant",
        );
    }
    let Some((body, span)) = cursor.group(Delimiter::Brace) else {
        return error(header.span, "expected the variants");
    };
    let mut body = Cursor::new(body, span);
    let mut variants: Vec<Variant> = Vec::new();
    while body.peek().is_some() {
        let variant = variant(&mut body)?;
        if variants.iter().any(|v| v.name == variant.0.name) {
            return error(
                variant.1,
                format!("two commands are named `{}`", variant.0.name),
            );
        }
        variants.push(variant.0);
    }
    if variants.is_empty() {
        return error(header.span, "`Commands` needs at least one variant");
    }
    Ok(Enum {
        ident: header.ident,
        crate_path: header.crate_path,
        variants,
    })
}

fn variant(cursor: &mut Cursor) -> Result<(Variant, Span), Error> {
    let attrs = attributes(cursor)?;
    let (ident, span) = cursor.expect_ident()?;
    let mut name = text::kebab(&ident);
    for entry in &attrs.cli {
        if entry.key != "name" {
            return error(entry.span, "expected `name = \"..\"`");
        }
        name = entry.string()?;
    }
    let body = if let Some((stream, span)) = cursor.group(Delimiter::Brace) {
        Body::Fields(fields(stream, span)?)
    } else if let Some((stream, span)) = cursor.group(Delimiter::Parenthesis) {
        let mut inner = Cursor::new(stream, span);
        attributes(&mut inner)?;
        inner.skip_visibility();
        let ty = inner.until_comma();
        if ty.is_empty() || inner.peek().is_some() {
            return error(span, "a tuple variant holds exactly one `Args` type");
        }
        Body::Wraps(ty.into_iter().collect())
    } else {
        Body::Unit
    };
    if cursor.peek().is_some() {
        cursor.expect_punct(',')?;
    }
    let about = text::paragraphs(&attrs.doc);
    Ok((
        Variant {
            ident,
            name,
            about,
            body,
        },
        span,
    ))
}

fn fields(stream: TokenStream, span: Span) -> Result<Fields, Error> {
    let mut cursor = Cursor::new(stream, span);
    let mut fields = Fields::default();
    while cursor.peek().is_some() {
        field(&mut cursor, &mut fields)?;
    }
    Ok(fields)
}

fn field(cursor: &mut Cursor, fields: &mut Fields) -> Result<(), Error> {
    let attrs = attributes(cursor)?;
    cursor.skip_visibility();
    let (ident, span) = cursor.expect_ident()?;
    cursor.expect_punct(':')?;
    let (outer, inner) = split_type(cursor.until_comma());

    if let Some(attr) = attrs.command {
        if !attrs.arg.is_empty() {
            return error(attr, "a `#[command]` field takes no `#[arg]`");
        }
        if fields.command.is_some() {
            return error(attr, "only one field can be the `#[command]`");
        }
        if fields.args.iter().any(|a| a.positional) {
            return error(span, "a command with subcommands takes no positionals");
        }
        let optional = outer == "Option";
        let ty = if optional { inner.1 } else { inner.0 };
        fields.command = Some(Command {
            ident,
            optional,
            ty,
        });
        fields.order.push(Slot::Command);
        return Ok(());
    }

    let kind = match outer.as_str() {
        "bool" => Kind::Switch,
        "Option" => Kind::Optional,
        "Vec" => Kind::Repeated,
        _ => Kind::Required,
    };
    let ty = match kind {
        Kind::Optional | Kind::Repeated => inner.1,
        Kind::Switch | Kind::Required => inner.0,
    };
    let plain = ident.strip_prefix("r#").unwrap_or(&ident);
    let mut arg = Arg {
        name: plain.replace('_', "-").trim_matches('-').to_owned(),
        ident,
        short: None,
        positional: false,
        kind,
        value_name: String::new(),
        help: text::paragraphs(&attrs.doc),
        default: None,
        ty,
    };
    let mut long = false;
    for entry in &attrs.arg {
        match entry.key.as_str() {
            "positional" if entry.value.is_empty() => arg.positional = true,
            "short" => arg.short = Some(entry.character()?),
            "long" => {
                arg.name = entry.string()?;
                long = true;
            }
            "value_name" => arg.value_name = entry.string()?,
            "default" => arg.default = Some(entry.default_text()?),
            _ => {
                return error(
                    entry.span,
                    "expected `positional`, `short`, `long`, `value_name` or `default`",
                );
            }
        }
    }
    if arg.value_name.is_empty() {
        arg.value_name = arg.name.clone();
    }
    check(&arg, long, span, fields)?;
    fields.order.push(Slot::Arg(fields.args.len()));
    fields.args.push(arg);
    Ok(())
}

fn check(arg: &Arg, long: bool, span: Span, fields: &Fields) -> Result<(), Error> {
    if arg.default.is_some() && arg.kind != Kind::Required {
        return error(span, "only a plain `T` field can have a default");
    }
    if arg.name.is_empty() || arg.name.starts_with('-') || arg.name.contains(['=', ' ']) {
        return error(span, "a long name has no leading `-`, no `=` and no spaces");
    }
    if arg.positional {
        if arg.short.is_some() || long {
            return error(span, "a positional has no `short` or `long` name");
        }
        if arg.kind == Kind::Switch {
            return error(span, "a `bool` cannot be positional");
        }
        if fields.command.is_some() {
            return error(span, "a command with subcommands takes no positionals");
        }
        let earlier = || fields.args.iter().filter(|a| a.positional);
        if earlier().any(|a| a.kind == Kind::Repeated) {
            return error(span, "a `Vec` positional must be the last positional");
        }
        let needed = |a: &Arg| a.kind == Kind::Required && a.default.is_none();
        if needed(arg) && earlier().any(|a| !needed(a)) {
            return error(span, "a required positional cannot follow an optional one");
        }
        return Ok(());
    }
    if arg.name == "help" {
        return error(span, "`--help` is generated");
    }
    if fields
        .args
        .iter()
        .any(|a| !a.positional && a.name == arg.name)
    {
        return error(span, format!("two options are named `--{}`", arg.name));
    }
    if let Some(short) = arg.short
        && fields.args.iter().any(|a| a.short == Some(short))
    {
        return error(span, format!("two options use `-{short}`"));
    }
    Ok(())
}

/// The last name of a type's path, with the whole type and what is between its angle brackets.
fn split_type(mut tokens: Vec<TokenTree>) -> (String, (TokenStream, TokenStream)) {
    while let [TokenTree::Group(g)] = tokens.as_slice()
        && g.delimiter() == Delimiter::None
    {
        tokens = g.stream().into_iter().collect();
    }
    let open = tokens
        .iter()
        .position(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == '<'));
    let outer = match tokens[..open.unwrap_or(tokens.len())].last() {
        Some(TokenTree::Ident(ident)) => ident.to_string(),
        _ => String::new(),
    };
    let inner = match open {
        Some(at) if at + 1 < tokens.len() => {
            tokens[at + 1..tokens.len() - 1].iter().cloned().collect()
        }
        _ => TokenStream::new(),
    };
    (outer, (tokens.into_iter().collect(), inner))
}
