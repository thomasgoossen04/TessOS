//! Rocket-style route attribute macros for `g1-http` (`#[get]`, `#[post]`, ...).
//!
//! Written directly against the compiler's `proc_macro` crate without `syn`, `quote`, or
//! `proc-macro2`. Each macro keeps the original function untouched and emits a hidden sibling
//! struct with the same name and visibility so `routes![handler]` can construct a `Vec<Route>`.

use proc_macro::{Delimiter, Group, Span, TokenStream, TokenTree};
use std::fmt::Write as _;

#[proc_macro_attribute]
pub fn get(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand("Get", attr, item)
}

#[proc_macro_attribute]
pub fn post(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand("Post", attr, item)
}

#[proc_macro_attribute]
pub fn put(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand("Put", attr, item)
}

#[proc_macro_attribute]
pub fn patch(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand("Patch", attr, item)
}

#[proc_macro_attribute]
pub fn delete(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand("Delete", attr, item)
}

#[proc_macro_attribute]
pub fn head(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand("Head", attr, item)
}

#[proc_macro_attribute]
pub fn options(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand("Options", attr, item)
}

struct Error {
    span: Span,
    message: String,
}

impl Error {
    fn new(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }

    fn into_tokens(self) -> TokenStream {
        let tokens: TokenStream = format!("::core::compile_error!({:?});", self.message)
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

struct RouteAttr {
    path: String,
    krate: String,
}

struct FnSig {
    vis: String,
    name: String,
    params: Vec<String>,
}

fn expand(method: &str, attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand_inner(method, attr, item) {
        Ok(tokens) => tokens,
        Err(err) => err.into_tokens(),
    }
}

fn expand_inner(method: &str, attr: TokenStream, item: TokenStream) -> Result<TokenStream, Error> {
    let parsed_attr = parse_attr(attr)?;
    let route_params =
        parse_route_params(&parsed_attr.path).map_err(|msg| Error::new(Span::call_site(), msg))?;
    let sig = parse_fn_sig(item.clone())?;

    for rp in &route_params {
        if !sig.params.iter().any(|p| p == rp) {
            return Err(Error::new(
                Span::call_site(),
                format!(
                    "route parameter `<{rp}>` has no matching argument on `fn {}`",
                    sig.name
                ),
            ));
        }
    }

    let glue_src = generate_route_struct(
        method,
        &parsed_attr.path,
        &parsed_attr.krate,
        &sig.vis,
        &sig.name,
        &sig.params,
        &route_params,
    );
    let glue: TokenStream = glue_src.parse().map_err(|e| {
        Error::new(
            Span::call_site(),
            format!("internal error generating route glue: {e}"),
        )
    })?;

    let mut out = item;
    out.extend(glue);
    Ok(out)
}

fn parse_attr(attr: TokenStream) -> Result<RouteAttr, Error> {
    let tokens: Vec<TokenTree> = attr.into_iter().collect();
    if tokens.is_empty() {
        return Err(Error::new(
            Span::call_site(),
            "expected a route path string literal, e.g. `#[get(\"/\")]`",
        ));
    }
    let path = parse_string_literal(&tokens[0])?;
    let mut krate = "::g1::http".to_string();
    let mut idx = 1;
    if idx < tokens.len() {
        if !is_punct(&tokens[idx], ',') {
            return Err(Error::new(
                tokens[idx].span(),
                "expected `,` after route path",
            ));
        }
        idx += 1;
        if idx < tokens.len() {
            let ident = match &tokens[idx] {
                TokenTree::Ident(i) => i.to_string(),
                other => {
                    return Err(Error::new(other.span(), "expected `crate` option"));
                }
            };
            if ident != "crate" {
                return Err(Error::new(
                    tokens[idx].span(),
                    format!("unknown route option `{ident}`; only `crate = <path>` is supported"),
                ));
            }
            idx += 1;
            if !tokens.get(idx).is_some_and(|t| is_punct(t, '=')) {
                let span = tokens
                    .get(idx)
                    .map_or_else(Span::call_site, TokenTree::span);
                return Err(Error::new(span, "expected `=` after `crate`"));
            }
            idx += 1;
            let mut path_tokens = String::new();
            while idx < tokens.len() && !is_punct(&tokens[idx], ',') {
                match &tokens[idx] {
                    TokenTree::Ident(i) => path_tokens.push_str(&i.to_string()),
                    TokenTree::Punct(p) if p.as_char() == ':' => path_tokens.push(':'),
                    other => {
                        return Err(Error::new(
                            other.span(),
                            "expected module path after `crate =`",
                        ));
                    }
                }
                idx += 1;
            }
            if path_tokens.is_empty() {
                return Err(Error::new(
                    Span::call_site(),
                    "expected module path after `crate =`",
                ));
            }
            krate = path_tokens;
            if idx < tokens.len() && is_punct(&tokens[idx], ',') {
                idx += 1;
            }
            if idx < tokens.len() {
                return Err(Error::new(
                    tokens[idx].span(),
                    "unexpected trailing tokens in route attribute",
                ));
            }
        }
    }
    Ok(RouteAttr { path, krate })
}

fn parse_string_literal(tree: &TokenTree) -> Result<String, Error> {
    let TokenTree::Literal(lit) = tree else {
        return Err(Error::new(
            tree.span(),
            "expected a string literal route path",
        ));
    };
    let raw = lit.to_string();
    let Some(inner) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Err(Error::new(
            tree.span(),
            "expected a double-quoted string literal route path",
        ));
    };
    Ok(inner.to_string())
}

fn parse_fn_sig(item: TokenStream) -> Result<FnSig, Error> {
    let tokens: Vec<TokenTree> = item.into_iter().collect();
    let mut i = 0;
    while i < tokens.len() && is_punct(&tokens[i], '#') {
        i += 1;
        if matches!(tokens.get(i), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
        {
            i += 1;
        }
    }

    let mut vis = String::new();
    if is_ident_at(&tokens, i, "pub") {
        vis.push_str("pub");
        i += 1;
        if let Some(TokenTree::Group(g)) = tokens.get(i)
            && g.delimiter() == Delimiter::Parenthesis
        {
            let _ = write!(vis, "({})", g.stream());
            i += 1;
        }
        vis.push(' ');
    }

    for forbidden in ["async", "const", "unsafe", "extern"] {
        if is_ident_at(&tokens, i, forbidden) {
            let msg = if forbidden == "async" {
                "g1-http handlers are synchronous; remove `async`"
            } else {
                "g1-http route handlers must be plain `fn` items"
            };
            return Err(Error::new(tokens[i].span(), msg));
        }
    }

    if !is_ident_at(&tokens, i, "fn") {
        let span = tokens.get(i).map_or_else(Span::call_site, TokenTree::span);
        return Err(Error::new(
            span,
            "route attribute can only be applied to a `fn`",
        ));
    }
    i += 1;

    let name = match tokens.get(i) {
        Some(TokenTree::Ident(ident)) => ident.to_string(),
        other => {
            let span = other.map_or_else(Span::call_site, TokenTree::span);
            return Err(Error::new(span, "expected function name after `fn`"));
        }
    };
    i += 1;

    if tokens.get(i).is_some_and(|t| is_punct(t, '<')) {
        return Err(Error::new(
            tokens[i].span(),
            "g1-http route handlers cannot be generic",
        ));
    }

    let params_group = match tokens.get(i) {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => g,
        other => {
            let span = other.map_or_else(Span::call_site, TokenTree::span);
            return Err(Error::new(
                span,
                "expected parameter list after function name",
            ));
        }
    };

    let params = parse_params(params_group.stream())?;
    Ok(FnSig { vis, name, params })
}

fn parse_params(stream: TokenStream) -> Result<Vec<String>, Error> {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut params = Vec::new();
    let mut i = 0;
    let mut angle_depth = 0usize;

    while i < tokens.len() {
        while i < tokens.len() && is_punct(&tokens[i], '#') {
            i += 1;
            if matches!(tokens.get(i), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
            {
                i += 1;
            }
        }
        if i >= tokens.len() {
            break;
        }
        if is_ident_at(&tokens, i, "mut") {
            i += 1;
        }
        let Some(TokenTree::Ident(ident)) = tokens.get(i) else {
            let span = tokens.get(i).map_or_else(Span::call_site, TokenTree::span);
            return Err(Error::new(
                span,
                "route handler arguments must be simple identifiers",
            ));
        };
        let name_str = ident.to_string();
        if name_str == "self" {
            return Err(Error::new(
                ident.span(),
                "route handlers cannot take `self`",
            ));
        }
        params.push(name_str.strip_prefix("r#").unwrap_or(&name_str).to_string());
        i += 1;

        while i < tokens.len() {
            match &tokens[i] {
                TokenTree::Punct(p) if p.as_char() == '<' => angle_depth += 1,
                TokenTree::Punct(p) if p.as_char() == '>' => {
                    angle_depth = angle_depth.saturating_sub(1);
                }
                TokenTree::Punct(p) if p.as_char() == ',' && angle_depth == 0 => {
                    i += 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
    }
    Ok(params)
}

fn parse_route_params(path: &str) -> Result<Vec<String>, String> {
    if !path.starts_with('/') {
        return Err(format!("route path `{path}` must start with `/`"));
    }
    let mut params = Vec::new();
    let trimmed = path.trim_start_matches('/');
    if trimmed.is_empty() {
        return Ok(params);
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    for (idx, part) in parts.iter().enumerate() {
        if let Some(inner) = part.strip_prefix('<') {
            let Some(name) = inner.strip_suffix('>') else {
                return Err(format!("unclosed parameter in route path `{path}`"));
            };
            let clean = if let Some(tail) = name.strip_suffix("..") {
                if idx + 1 != parts.len() {
                    return Err(format!(
                        "tail parameter `<{name}>` must be the last segment in `{path}`"
                    ));
                }
                tail
            } else {
                name
            };
            if clean.is_empty() {
                return Err(format!("empty parameter name in route path `{path}`"));
            }
            if params.iter().any(|p| p == clean) {
                return Err(format!("duplicate route parameter `<{clean}>` in `{path}`"));
            }
            params.push(clean.to_string());
        }
    }
    Ok(params)
}

fn generate_route_struct(
    method: &str,
    path: &str,
    krate: &str,
    vis: &str,
    name: &str,
    params: &[String],
    route_params: &[String],
) -> String {
    let mut body = String::new();
    let mut call_args = Vec::with_capacity(params.len());
    for (idx, param) in params.iter().enumerate() {
        let var = format!("__g1_arg_{idx}");
        if route_params.iter().any(|rp| rp == param) {
            let _ = writeln!(
                body,
                "let {var} = match __g1_req.param({param:?}) {{\
                    ::core::option::Option::Some(__g1_raw) => match {krate}::FromParam::from_param(__g1_raw) {{\
                        ::core::result::Result::Ok(__g1_val) => __g1_val,\
                        ::core::result::Result::Err(__g1_err) => return {krate}::Response::text({krate}::Status::BAD_REQUEST, __g1_err),\
                    }},\
                    ::core::option::Option::None => return {krate}::Response::text({krate}::Status::BAD_REQUEST, \"missing route parameter\"),\
                }};"
            );
        } else {
            let _ = writeln!(
                body,
                "let {var} = match {krate}::FromRequest::from_request(__g1_req, __g1_state) {{\
                    ::core::result::Result::Ok(__g1_val) => __g1_val,\
                    ::core::result::Result::Err(__g1_resp) => return __g1_resp,\
                }};"
            );
        }
        call_args.push(var);
    }
    let args_joined = call_args.join(", ");
    format!(
        "#[doc(hidden)] #[allow(non_camel_case_types, dead_code)] {vis}struct {name} {{}} \
         impl {name} {{ \
             #[doc(hidden)] #[allow(dead_code)] {vis}fn __g1_route() -> {krate}::Route {{ \
                 {krate}::Route::new({krate}::Method::{method}, {path:?}, |__g1_req, __g1_state| {{ \
                     let _ = (__g1_req, __g1_state); \
                     {body}\
                     {krate}::IntoResponse::into_response({name}({args_joined})) \
                 }}) \
             }} \
         }}"
    )
}

fn is_punct(tree: &TokenTree, c: char) -> bool {
    matches!(tree, TokenTree::Punct(p) if p.as_char() == c)
}

fn is_ident_at(tokens: &[TokenTree], idx: usize, name: &str) -> bool {
    matches!(tokens.get(idx), Some(TokenTree::Ident(i)) if i.to_string() == name)
}

#[cfg(test)]
mod tests {
    use super::{generate_route_struct, parse_route_params};

    #[test]
    fn parses_valid_and_invalid_route_params() {
        assert_eq!(parse_route_params("/").expect("root"), Vec::<String>::new());
        assert_eq!(
            parse_route_params("/users/<id>/files/<path..>").expect("params"),
            vec!["id", "path"]
        );
        assert!(parse_route_params("no-slash").is_err());
        assert!(parse_route_params("/users/<id").is_err());
        assert!(parse_route_params("/<a..>/b").is_err());
        assert!(parse_route_params("/<a>/<a>").is_err());
    }

    #[test]
    fn generates_route_glue() {
        let out = generate_route_struct(
            "Post",
            "/users/<id>",
            "::g1::http",
            "pub ",
            "update_user",
            &["id".into(), "body".into()],
            &["id".into()],
        );
        assert!(out.contains("pub struct update_user {}"));
        assert!(out.contains("::g1::http::Method::Post"));
        assert!(out.contains("FromParam::from_param"));
        assert!(out.contains("FromRequest::from_request"));
        assert!(out.contains("update_user(__g1_arg_0, __g1_arg_1)"));
    }
}
