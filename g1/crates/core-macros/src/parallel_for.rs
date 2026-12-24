//! `parallel_for!`: parses `[index,] pattern in source [reduce(op: var, ...)] { body }` and expands
//! it to a call of `parallel_chunks` (a source with a top-level `..` is a range, anything else but
//! `&mut ...` a shared slice) or `parallel_chunks_mut` (`&mut ...`)
//! whose chunks run the body as an ordinary `for` loop. Reductions get a private copy per chunk,
//! combined in chunk order afterwards.

use proc_macro::{Delimiter, Group, Span, TokenStream, TokenTree};

use crate::{Error, is_ident, is_punct, none_group, split_crate, stream, substitute};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Range,
    Slice,
    SliceMut,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Add,
    Mul,
    BitXor,
    BitAnd,
    BitOr,
    And,
    Or,
    Min,
    Max,
}

struct Reduction {
    op: Op,
    var: TokenTree,
}

struct Shape {
    has_index: bool,
    source: Source,
    reductions: Vec<Op>,
}

pub(crate) fn expand(input: TokenStream) -> Result<TokenStream, Error> {
    let (krate, tokens) = split_crate(input)?;
    let (body, head) = split_body(&tokens)?;
    check_body(body.stream(), false, false)?;
    let (reductions, head) = split_reductions(head)?;
    let Some(in_pos) = head.iter().position(|t| is_ident(t, "in")) else {
        let span = head.first().map_or(Span::call_site(), TokenTree::span);
        return Err(Error::new(
            span,
            "expected `in`: write `parallel_for!(x in &mut items { ... })`",
        ));
    };
    let (binding, expr) = (&head[..in_pos], &head[in_pos + 1..]);
    let in_span = head[in_pos].span();
    let (index, pattern) = split_index(binding, in_span)?;
    let source = parse_source(expr, in_span)?;
    if index.is_some() && source == Source::Range {
        return Err(Error::new(
            index.as_ref().map_or(in_span, TokenTree::span),
            "an index binding needs a slice (`i, x in &items`); over a range the loop variable is \
             already the index",
        ));
    }
    let shape = Shape {
        has_index: index.is_some(),
        source,
        reductions: reductions.iter().map(|r| r.op).collect(),
    };
    let code: TokenStream = generate(&shape).parse().map_err(|_| {
        Error::new(
            Span::call_site(),
            "g1-core-macros generated invalid code; please report this",
        )
    })?;
    let index = index.map(TokenStream::from).unwrap_or_default();
    let body = TokenStream::from(TokenTree::Group(body));
    let pattern = stream(pattern);
    let expr = none_group(expr);
    let names: Vec<String> = (0..reductions.len())
        .map(|i| format!("__g1_v{i}"))
        .collect();
    let vars: Vec<TokenStream> = reductions
        .iter()
        .map(|r| TokenStream::from(r.var.clone()))
        .collect();
    let mut map = vec![
        ("__g1_crate", &krate),
        ("__g1_index", &index),
        ("__g1_pat", &pattern),
        ("__g1_expr", &expr),
        ("__g1_body", &body),
    ];
    map.extend(names.iter().map(String::as_str).zip(&vars));
    Ok(substitute(code, &map))
}

fn split_body(tokens: &[TokenTree]) -> Result<(Group, &[TokenTree]), Error> {
    match tokens.split_last() {
        Some((TokenTree::Group(g), head)) if g.delimiter() == Delimiter::Brace => {
            Ok((g.clone(), head))
        }
        last => Err(Error::new(
            last.map_or(Span::call_site(), |(t, _)| t.span()),
            "expected the loop body `{ ... }` at the end",
        )),
    }
}

fn split_reductions(head: &[TokenTree]) -> Result<(Vec<Reduction>, &[TokenTree]), Error> {
    if let [rest @ .., keyword, TokenTree::Group(list)] = head
        && is_ident(keyword, "reduce")
        && list.delimiter() == Delimiter::Parenthesis
    {
        return Ok((parse_reductions(list)?, rest));
    }
    Ok((Vec::new(), head))
}

fn parse_reductions(list: &Group) -> Result<Vec<Reduction>, Error> {
    let tokens: Vec<TokenTree> = list.stream().into_iter().collect();
    let mut reductions = Vec::new();
    for item in tokens.split(|t| is_punct(t, ',')) {
        if item.is_empty() {
            continue;
        }
        let Some(colon) = item.iter().position(|t| is_punct(t, ':')) else {
            return Err(Error::new(
                item[0].span(),
                "expected `op: variable`, such as `+: total`",
            ));
        };
        let (op_tokens, var_tokens) = (&item[..colon], &item[colon + 1..]);
        let op_text: String = op_tokens.iter().map(ToString::to_string).collect();
        let op = parse_op(&op_text).ok_or_else(|| {
            Error::new(
                op_tokens
                    .first()
                    .map_or(item[colon].span(), TokenTree::span),
                format!("unknown reduction `{op_text}`: expected one of `+ * min max & | ^ && ||`"),
            )
        })?;
        let var = match var_tokens {
            [var @ TokenTree::Ident(_)] => var.clone(),
            _ => {
                return Err(Error::new(
                    var_tokens
                        .first()
                        .map_or(item[colon].span(), TokenTree::span),
                    "expected one `mut` variable declared before the loop",
                ));
            }
        };
        reductions.push(Reduction { op, var });
    }
    Ok(reductions)
}

fn parse_op(text: &str) -> Option<Op> {
    Some(match text {
        "+" => Op::Add,
        "*" => Op::Mul,
        "^" => Op::BitXor,
        "&" => Op::BitAnd,
        "|" => Op::BitOr,
        "&&" => Op::And,
        "||" => Op::Or,
        "min" => Op::Min,
        "max" => Op::Max,
        _ => return None,
    })
}

fn split_index(
    binding: &[TokenTree],
    in_span: Span,
) -> Result<(Option<TokenTree>, &[TokenTree]), Error> {
    let (index, pattern) = match binding.iter().position(|t| is_punct(t, ',')) {
        None => (None, binding),
        Some(1) if matches!(binding[0], TokenTree::Ident(_)) => {
            (Some(binding[0].clone()), &binding[2..])
        }
        Some(_) => {
            return Err(Error::new(
                binding[0].span(),
                "expected one name for the index before `,`, as in `i, x in &items`",
            ));
        }
    };
    if pattern.is_empty() {
        return Err(Error::new(
            in_span,
            "expected the loop variable before `in`",
        ));
    }
    Ok((index, pattern))
}

fn parse_source(expr: &[TokenTree], in_span: Span) -> Result<Source, Error> {
    match expr {
        [] => Err(Error::new(
            in_span,
            "expected a range or slice after `in`, such as `0..n`, `&items` or `&mut items`",
        )),
        _ if expr
            .windows(2)
            .any(|w| is_punct(&w[0], '.') && is_punct(&w[1], '.')) =>
        {
            Ok(Source::Range)
        }
        [amp, kw, _, ..] if is_punct(amp, '&') && is_ident(kw, "mut") => Ok(Source::SliceMut),
        _ => Ok(Source::Slice),
    }
}

/// Rejects `break` and `return` that would leave the body. Loops, closures and nested functions
/// inside the body may use them; labeled breaks are left to the compiler.
fn check_body(tokens: TokenStream, in_loop: bool, in_fn: bool) -> Result<(), Error> {
    let mut loop_next = false;
    let mut fn_next = false;
    let mut tokens = tokens.into_iter().peekable();
    while let Some(tree) = tokens.next() {
        match &tree {
            TokenTree::Ident(ident) => match ident.to_string().as_str() {
                "loop" | "while" | "for" => loop_next = true,
                "fn" | "move" | "async" => fn_next = true,
                "break" if !in_loop && !tokens.peek().is_some_and(|t| is_punct(t, '\'')) => {
                    return Err(Error::new(
                        ident.span(),
                        "`break` can't leave a `parallel_for!` body: every chunk runs as its own \
                         job. Use `continue` to skip an item",
                    ));
                }
                "return" if !in_fn && !fn_next => {
                    return Err(Error::new(
                        ident.span(),
                        "`return` can't leave a `parallel_for!` body: every chunk runs as its \
                         own job. Use `continue` to skip an item",
                    ));
                }
                _ => {}
            },
            TokenTree::Punct(p) if p.as_char() == '|' => fn_next = true,
            TokenTree::Punct(p) if p.as_char() == ';' => {
                loop_next = false;
                fn_next = false;
            }
            TokenTree::Group(group) => {
                let brace = group.delimiter() == Delimiter::Brace;
                check_body(
                    group.stream(),
                    in_loop || (brace && loop_next),
                    in_fn || fn_next,
                )?;
                if brace {
                    loop_next = false;
                    fn_next = false;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The expansion, with placeholders `__g1_crate`, `__g1_index`, `__g1_pat`, `__g1_expr`,
/// `__g1_body` and `__g1_v0`, `__g1_v1`, ... (the reduction variables) for the tokens `expand`
/// splices in. The user's own tokens keep their hygiene, so the body sees the user's variables.
fn generate(shape: &Shape) -> String {
    let mut init = String::new();
    let mut parts = String::from("__g1_crate::__reduce::ChunkEnd");
    let mut part_names = String::from("_");
    let mut combine = String::new();
    for (i, op) in shape.reductions.iter().enumerate() {
        let var = format!("__g1_v{i}");
        let start = match op {
            Op::Add | Op::BitXor => format!("__g1_crate::__reduce::zero_like(&{var})"),
            Op::Mul => format!("__g1_crate::__reduce::one_like(&{var})"),
            Op::BitAnd | Op::BitOr | Op::And | Op::Or | Op::Min | Op::Max => var.clone(),
        };
        init += &format!("let mut {var} = {start};\n");
        parts += &format!(", {var}");
        part_names += &format!(", __g1_r{i}");
        let r = format!("__g1_r{i}");
        combine += &match op {
            Op::Add => format!("{var} += {r};\n"),
            Op::Mul => format!("{var} *= {r};\n"),
            Op::BitXor => format!("{var} ^= {r};\n"),
            Op::BitAnd => format!("{var} &= {r};\n"),
            Op::BitOr => format!("{var} |= {r};\n"),
            Op::And => format!("{var} = {var} && {r};\n"),
            Op::Or => format!("{var} = {var} || {r};\n"),
            Op::Min => format!("if {r} < {var} {{ {var} = {r}; }}\n"),
            Op::Max => format!("if {r} > {var} {{ {var} = {r}; }}\n"),
        };
    }
    let index = if shape.has_index {
        "let __g1_index = __g1_start + __g1_offset;\n"
    } else {
        ""
    };
    let (call, prelude) = match shape.source {
        Source::Range => (
            "__g1_crate::parallel_chunks(__g1_expr, |__g1_range: ::core::ops::Range<usize>|",
            "",
        ),
        Source::Slice => (
            "__g1_crate::parallel_chunks(0..__g1_items.len(), |__g1_range: ::core::ops::Range<usize>|",
            "let __g1_items: &[_] = __g1_expr;\n",
        ),
        Source::SliceMut => (
            "__g1_crate::parallel_chunks_mut(__g1_expr, |__g1_start: usize, __g1_chunk: &mut [_]|",
            "",
        ),
    };
    let lp = match (shape.source, shape.has_index) {
        (Source::Range, _) => "for __g1_pat in __g1_range".to_string(),
        (Source::Slice, false) => "for __g1_pat in __g1_items[__g1_range].iter()".to_string(),
        (Source::Slice, true) => "let __g1_start = __g1_range.start;\n\
             for (__g1_offset, __g1_pat) in __g1_items[__g1_range].iter().enumerate()"
            .to_string(),
        (Source::SliceMut, false) => "for __g1_pat in __g1_chunk.iter_mut()".to_string(),
        (Source::SliceMut, true) => {
            "for (__g1_offset, __g1_pat) in __g1_chunk.iter_mut().enumerate()".to_string()
        }
    };
    let call_end = if shape.reductions.is_empty() {
        format!("{call} {{\n{init}{lp} {{\n{index}__g1_body\n}}\n{parts}\n}});\n")
    } else {
        format!(
            "let __g1_parts = {call} {{\n{init}{lp} {{\n{index}__g1_body\n}}\n({parts})\n}});\n\
             for ({part_names}) in __g1_parts {{\n{combine}}}\n"
        )
    };
    format!("{{\n{prelude}{call_end}}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(source: Source, has_index: bool, reductions: &[Op]) -> Shape {
        Shape {
            has_index,
            source,
            reductions: reductions.to_vec(),
        }
    }

    #[test]
    fn range_without_reductions_is_one_call() {
        let code = generate(&shape(Source::Range, false, &[]));
        assert!(code.contains("__g1_crate::parallel_chunks(__g1_expr,"));
        assert!(code.contains("for __g1_pat in __g1_range {"));
        assert!(!code.contains("__g1_parts"));
    }

    #[test]
    fn sum_starts_each_chunk_at_zero_and_adds_in_order() {
        let code = generate(&shape(Source::SliceMut, false, &[Op::Add]));
        assert!(code.contains("let mut __g1_v0 = __g1_crate::__reduce::zero_like(&__g1_v0);"));
        assert!(code.contains("(__g1_crate::__reduce::ChunkEnd, __g1_v0)"));
        assert!(code.contains("for (_, __g1_r0) in __g1_parts {\n__g1_v0 += __g1_r0;"));
    }

    #[test]
    fn max_starts_each_chunk_at_the_current_value() {
        let code = generate(&shape(Source::Slice, false, &[Op::Max]));
        assert!(code.contains("let mut __g1_v0 = __g1_v0;"));
        assert!(code.contains("if __g1_r0 > __g1_v0 { __g1_v0 = __g1_r0; }"));
    }

    #[test]
    fn index_binding_counts_from_the_chunk_start() {
        let code = generate(&shape(Source::SliceMut, true, &[]));
        assert!(code.contains("let __g1_index = __g1_start + __g1_offset;"));
        assert!(code.contains("enumerate()"));
    }

    #[test]
    fn op_names_map_to_ops() {
        assert_eq!(parse_op("&&"), Some(Op::And));
        assert_eq!(parse_op("min"), Some(Op::Min));
        assert_eq!(parse_op("-"), None);
    }
}
