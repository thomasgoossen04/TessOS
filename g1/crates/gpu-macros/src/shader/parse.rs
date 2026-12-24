//! A recursive-descent parser for the shader language: a Rust-like subset. It accepts only what
//! the language documents and reports the first problem with the token it found.

use super::ast::*;
use super::lex::{Result, Tok, Token, error};

pub(crate) struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

pub(crate) fn parse(tokens: Vec<Token>) -> Result<Module> {
    let mut parser = Parser { tokens, pos: 0 };
    parser.module()
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos.min(self.tokens.len() - 1)].tok
    }

    fn peek_at(&self, offset: usize) -> &Tok {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)].tok
    }

    fn here(&self) -> usize {
        self.pos.min(self.tokens.len() - 1)
    }

    fn next(&mut self) -> Tok {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        tok
    }

    fn describe(&self) -> String {
        match self.peek() {
            Tok::Ident(name) => format!("`{name}`"),
            Tok::Int(value, _) => format!("`{value}`"),
            Tok::Float(value) => format!("`{value}`"),
            Tok::Str(_) => "a string".into(),
            Tok::Punct(p) => format!("`{p}`"),
            Tok::Open(c) | Tok::Close(c) => format!("`{c}`"),
            Tok::Eof => "the end of the shader".into(),
        }
    }

    fn fail<T>(&self, expected: &str) -> Result<T> {
        error(
            self.here(),
            format!("expected {expected}, found {}", self.describe()),
        )
    }

    fn is_punct(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(q) if *q == p)
    }

    fn is_ident(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Ident(name) if name == word)
    }

    fn is_open(&self, c: char) -> bool {
        matches!(self.peek(), Tok::Open(o) if *o == c)
    }

    fn eat_punct(&mut self, p: &str) -> bool {
        let found = self.is_punct(p);
        if found {
            self.next();
        }
        found
    }

    fn eat_ident(&mut self, word: &str) -> bool {
        let found = self.is_ident(word);
        if found {
            self.next();
        }
        found
    }

    fn expect_punct(&mut self, p: &str) -> Result<()> {
        if self.eat_punct(p) {
            Ok(())
        } else {
            self.fail(&format!("`{p}`"))
        }
    }

    fn expect_keyword(&mut self, word: &str) -> Result<()> {
        if self.eat_ident(word) {
            Ok(())
        } else {
            self.fail(&format!("`{word}`"))
        }
    }

    fn expect_open(&mut self, c: char) -> Result<()> {
        if self.is_open(c) {
            self.next();
            Ok(())
        } else {
            self.fail(&format!("`{c}`"))
        }
    }

    fn expect_close(&mut self, c: char) -> Result<()> {
        if matches!(self.peek(), Tok::Close(o) if *o == c) {
            self.next();
            Ok(())
        } else {
            self.fail(&format!("`{c}`"))
        }
    }

    fn ident(&mut self) -> Result<String> {
        match self.peek().clone() {
            Tok::Ident(name) if !is_keyword(&name) => {
                self.next();
                Ok(name)
            }
            _ => self.fail("a name"),
        }
    }

    fn module(&mut self) -> Result<Module> {
        let public = self.eat_ident("pub");
        self.expect_keyword("static")?;
        let name = self.ident()?;
        self.expect_punct(";")?;
        let mut items = Vec::new();
        while *self.peek() != Tok::Eof {
            items.push(self.item()?);
        }
        Ok(Module {
            public,
            name,
            items,
        })
    }

    fn attrs(&mut self) -> Result<Vec<Attr>> {
        let mut attrs = Vec::new();
        while self.is_punct("#") {
            let tok = self.here();
            self.next();
            self.expect_open('[')?;
            let name = self.ident()?;
            let mut args = Vec::new();
            if self.is_open('(') {
                self.next();
                while !matches!(self.peek(), Tok::Close(')')) {
                    args.push(match self.next() {
                        Tok::Ident(name) => AttrArg::Ident(name),
                        Tok::Int(value, _) => AttrArg::Int(value),
                        _ => {
                            self.pos -= 1;
                            return self.fail("an attribute argument");
                        }
                    });
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_close(')')?;
            }
            self.expect_close(']')?;
            attrs.push(Attr { name, args, tok });
        }
        Ok(attrs)
    }

    fn item(&mut self) -> Result<Item> {
        let attrs = self.attrs()?;
        let tok = self.here();
        let public = self.eat_ident("pub");
        if self.is_ident("struct") {
            if !attrs.is_empty() {
                return error(attrs[0].tok, "attributes are not allowed on structs");
            }
            return self.struct_def(public, tok).map(Item::Struct);
        }
        if public {
            return error(tok, "only `struct` can be `pub`");
        }
        if self.eat_ident("static") {
            let name = self.ident()?;
            self.expect_punct(":")?;
            let ty = self.type_expr()?;
            self.expect_punct(";")?;
            return Ok(Item::Static(StaticDef {
                attrs,
                name,
                ty,
                tok,
            }));
        }
        if self.eat_ident("const") {
            let name = self.ident()?;
            self.expect_punct(":")?;
            let ty = self.type_expr()?;
            self.expect_punct("=")?;
            let value = self.expr()?;
            self.expect_punct(";")?;
            return Ok(Item::Const(ConstDef { name, ty, value }));
        }
        if self.is_ident("fn") {
            return self.fn_def(attrs, tok).map(Item::Fn);
        }
        self.fail("`struct`, `static`, `const` or `fn`")
    }

    fn struct_def(&mut self, public: bool, tok: usize) -> Result<StructDef> {
        self.expect_keyword("struct")?;
        let name = self.ident()?;
        self.expect_open('{')?;
        let mut fields = Vec::new();
        while !matches!(self.peek(), Tok::Close('}')) {
            let attrs = self.attrs()?;
            let tok = self.here();
            let name = self.ident()?;
            self.expect_punct(":")?;
            let ty = self.type_expr()?;
            fields.push(FieldDef {
                attrs,
                name,
                ty,
                tok,
            });
            if !self.eat_punct(",") {
                break;
            }
        }
        self.expect_close('}')?;
        Ok(StructDef {
            public,
            name,
            fields,
            tok,
        })
    }

    fn type_expr(&mut self) -> Result<TypeExpr> {
        let tok = self.here();
        if self.is_open('[') {
            self.next();
            let element = self.type_expr()?;
            if self.eat_punct(";") {
                let len = match self.next() {
                    Tok::Int(value, _) => ArrayLen::Lit(value as u32),
                    Tok::Ident(name) => ArrayLen::Named(name),
                    _ => {
                        self.pos -= 1;
                        return self.fail("an array length");
                    }
                };
                self.expect_close(']')?;
                return Ok(TypeExpr::Array(Box::new(element), len, tok));
            }
            self.expect_close(']')?;
            return Ok(TypeExpr::RuntimeArray(Box::new(element), tok));
        }
        let name = self.ident()?;
        Ok(TypeExpr::Named(name, tok))
    }

    fn fn_def(&mut self, attrs: Vec<Attr>, tok: usize) -> Result<FnDef> {
        self.expect_keyword("fn")?;
        let name = self.ident()?;
        self.expect_open('(')?;
        let mut params = Vec::new();
        while !matches!(self.peek(), Tok::Close(')')) {
            let attrs = self.attrs()?;
            let tok = self.here();
            let name = self.ident()?;
            self.expect_punct(":")?;
            let ty = self.type_expr()?;
            params.push(Param {
                attrs,
                name,
                ty,
                tok,
            });
            if !self.eat_punct(",") {
                break;
            }
        }
        self.expect_close(')')?;
        let ret = if self.eat_punct("->") {
            Some(self.type_expr()?)
        } else {
            None
        };
        let body = self.block()?;
        Ok(FnDef {
            attrs,
            name,
            params,
            ret,
            body,
            tok,
        })
    }

    fn block(&mut self) -> Result<Block> {
        let tok = self.here();
        self.expect_open('{')?;
        let mut stmts = Vec::new();
        let mut tail = None;
        while !matches!(self.peek(), Tok::Close('}')) {
            match self.stmt()? {
                Parsed::Stmt(stmt) => stmts.push(stmt),
                Parsed::Tail(expr) => {
                    tail = Some(Box::new(expr));
                    break;
                }
            }
        }
        self.expect_close('}')?;
        Ok(Block { stmts, tail, tok })
    }

    fn stmt(&mut self) -> Result<Parsed> {
        let tok = self.here();
        if self.eat_ident("let") {
            let mutable = self.eat_ident("mut");
            let name = self.ident()?;
            let ty = if self.eat_punct(":") {
                Some(self.type_expr()?)
            } else {
                None
            };
            self.expect_punct("=")?;
            let value = self.expr()?;
            self.expect_punct(";")?;
            return Ok(Parsed::Stmt(Stmt::Let {
                name,
                mutable,
                ty,
                value,
                tok,
            }));
        }
        if self.is_ident("while") {
            self.next();
            let cond = self.expr_no_struct()?;
            let body = self.block()?;
            return Ok(Parsed::Stmt(Stmt::While { cond, body }));
        }
        if self.is_ident("loop") {
            self.next();
            return Ok(Parsed::Stmt(Stmt::Loop(self.block()?)));
        }
        if self.is_ident("for") {
            self.next();
            let var = self.ident()?;
            self.expect_keyword("in")?;
            let from = self.expr_no_struct_until_range()?;
            let inclusive = if self.eat_punct("..=") {
                true
            } else if self.eat_punct("..") {
                false
            } else {
                return self.fail("`..` or `..=`");
            };
            let to = self.expr_no_struct()?;
            let body = self.block()?;
            return Ok(Parsed::Stmt(Stmt::For {
                var,
                from,
                to,
                inclusive,
                body,
                tok,
            }));
        }
        if self.eat_ident("break") {
            self.expect_punct(";")?;
            return Ok(Parsed::Stmt(Stmt::Break(tok)));
        }
        if self.eat_ident("continue") {
            self.expect_punct(";")?;
            return Ok(Parsed::Stmt(Stmt::Continue(tok)));
        }
        if self.eat_ident("return") {
            let value = if self.is_punct(";") {
                None
            } else {
                Some(self.expr()?)
            };
            self.expect_punct(";")?;
            return Ok(Parsed::Stmt(Stmt::Return(value, tok)));
        }
        let block_like = self.is_ident("if") || self.is_open('{');
        let expr = self.expr()?;
        if let Some(op) = self.assign_op() {
            let value = self.expr()?;
            self.expect_punct(";")?;
            return Ok(Parsed::Stmt(Stmt::Assign {
                target: expr,
                op,
                value,
                tok,
            }));
        }
        if self.eat_punct(";") {
            return Ok(Parsed::Stmt(Stmt::Expr(expr)));
        }
        if matches!(self.peek(), Tok::Close('}')) {
            return Ok(Parsed::Tail(expr));
        }
        if block_like {
            return Ok(Parsed::Stmt(Stmt::Expr(expr)));
        }
        self.fail("`;` or `}`")
    }

    fn assign_op(&mut self) -> Option<Option<BinOp>> {
        let op = match self.peek() {
            Tok::Punct("=") => None,
            Tok::Punct("+=") => Some(BinOp::Add),
            Tok::Punct("-=") => Some(BinOp::Sub),
            Tok::Punct("*=") => Some(BinOp::Mul),
            Tok::Punct("/=") => Some(BinOp::Div),
            Tok::Punct("%=") => Some(BinOp::Rem),
            Tok::Punct("&=") => Some(BinOp::BitAnd),
            Tok::Punct("|=") => Some(BinOp::BitOr),
            Tok::Punct("^=") => Some(BinOp::BitXor),
            Tok::Punct("<<=") => Some(BinOp::Shl),
            Tok::Punct(">>=") => Some(BinOp::Shr),
            _ => return None,
        };
        self.next();
        Some(op)
    }

    fn expr(&mut self) -> Result<Expr> {
        self.binary(0, true)
    }

    fn expr_no_struct(&mut self) -> Result<Expr> {
        self.binary(0, false)
    }

    fn expr_no_struct_until_range(&mut self) -> Result<Expr> {
        self.binary(0, false)
    }

    fn binary(&mut self, min_prec: u8, structs: bool) -> Result<Expr> {
        let mut lhs = self.unary(structs)?;
        while let Some((op, prec)) = self.peek_binop() {
            if prec < min_prec {
                break;
            }
            let tok = self.here();
            self.next();
            let rhs = self.binary(prec + 1, structs)?;
            lhs = Expr {
                kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                tok,
            };
        }
        Ok(lhs)
    }

    fn peek_binop(&self) -> Option<(BinOp, u8)> {
        let Tok::Punct(p) = self.peek() else {
            return None;
        };
        Some(match *p {
            "||" => (BinOp::Or, 1),
            "&&" => (BinOp::And, 2),
            "==" => (BinOp::Eq, 3),
            "!=" => (BinOp::Ne, 3),
            "<" => (BinOp::Lt, 3),
            "<=" => (BinOp::Le, 3),
            ">" => (BinOp::Gt, 3),
            ">=" => (BinOp::Ge, 3),
            "|" => (BinOp::BitOr, 4),
            "^" => (BinOp::BitXor, 5),
            "&" => (BinOp::BitAnd, 6),
            "<<" => (BinOp::Shl, 7),
            ">>" => (BinOp::Shr, 7),
            "+" => (BinOp::Add, 8),
            "-" => (BinOp::Sub, 8),
            "*" => (BinOp::Mul, 9),
            "/" => (BinOp::Div, 9),
            "%" => (BinOp::Rem, 9),
            _ => return None,
        })
    }

    fn unary(&mut self, structs: bool) -> Result<Expr> {
        let tok = self.here();
        if self.eat_punct("-") {
            let operand = self.unary(structs)?;
            return Ok(Expr {
                kind: ExprKind::Unary(UnOp::Neg, Box::new(operand)),
                tok,
            });
        }
        if self.eat_punct("!") {
            let operand = self.unary(structs)?;
            return Ok(Expr {
                kind: ExprKind::Unary(UnOp::Not, Box::new(operand)),
                tok,
            });
        }
        let mut expr = self.postfix(structs)?;
        while self.is_ident("as") {
            let tok = self.here();
            self.next();
            let ty = self.type_expr()?;
            expr = Expr {
                kind: ExprKind::Cast(Box::new(expr), ty),
                tok,
            };
        }
        Ok(expr)
    }

    fn postfix(&mut self, structs: bool) -> Result<Expr> {
        let mut expr = self.primary(structs)?;
        loop {
            let tok = self.here();
            if self.eat_punct(".") {
                let field = match self.next() {
                    Tok::Ident(name) => name,
                    Tok::Int(index, None) => index.to_string(),
                    _ => {
                        self.pos -= 1;
                        return self.fail("a field name");
                    }
                };
                expr = Expr {
                    kind: ExprKind::Field(Box::new(expr), field),
                    tok,
                };
            } else if self.is_open('[') {
                self.next();
                let index = self.expr()?;
                self.expect_close(']')?;
                expr = Expr {
                    kind: ExprKind::Index(Box::new(expr), Box::new(index)),
                    tok,
                };
            } else {
                return Ok(expr);
            }
        }
    }

    fn primary(&mut self, structs: bool) -> Result<Expr> {
        let tok = self.here();
        match self.peek().clone() {
            Tok::Int(value, suffix) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Int(value, suffix),
                    tok,
                })
            }
            Tok::Float(value) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Float(value),
                    tok,
                })
            }
            Tok::Open('(') => {
                self.next();
                let inner = self.expr()?;
                self.expect_close(')')?;
                Ok(inner)
            }
            Tok::Open('{') => Ok(Expr {
                kind: ExprKind::Block(self.block()?),
                tok,
            }),
            Tok::Ident(word) if word == "true" || word == "false" => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Bool(word == "true"),
                    tok,
                })
            }
            Tok::Ident(word) if word == "if" => self.if_expr(),
            Tok::Ident(word) if !is_keyword(&word) => {
                self.next();
                if self.is_open('(') {
                    self.next();
                    let mut args = Vec::new();
                    while !matches!(self.peek(), Tok::Close(')')) {
                        args.push(self.expr()?);
                        if !self.eat_punct(",") {
                            break;
                        }
                    }
                    self.expect_close(')')?;
                    return Ok(Expr {
                        kind: ExprKind::Call(word, args),
                        tok,
                    });
                }
                if structs
                    && self.is_open('{')
                    && starts_upper(&word)
                    && self.looks_like_struct_body()
                {
                    return self.struct_literal(word, tok);
                }
                Ok(Expr {
                    kind: ExprKind::Ident(word),
                    tok,
                })
            }
            _ => self.fail("an expression"),
        }
    }

    fn looks_like_struct_body(&self) -> bool {
        matches!(
            (self.peek_at(1), self.peek_at(2)),
            (Tok::Close('}'), _) | (Tok::Ident(_), Tok::Punct(":"))
        )
    }

    fn struct_literal(&mut self, name: String, tok: usize) -> Result<Expr> {
        self.expect_open('{')?;
        let mut fields = Vec::new();
        while !matches!(self.peek(), Tok::Close('}')) {
            let field = self.ident()?;
            self.expect_punct(":")?;
            let value = self.expr()?;
            fields.push((field, value));
            if !self.eat_punct(",") {
                break;
            }
        }
        self.expect_close('}')?;
        Ok(Expr {
            kind: ExprKind::StructLit(name, fields),
            tok,
        })
    }

    fn if_expr(&mut self) -> Result<Expr> {
        let tok = self.here();
        self.expect_keyword("if")?;
        let cond = self.expr_no_struct()?;
        let then = self.block()?;
        let otherwise = if self.eat_ident("else") {
            if self.is_ident("if") {
                Some(Box::new(self.if_expr()?))
            } else {
                let tok = self.here();
                Some(Box::new(Expr {
                    kind: ExprKind::Block(self.block()?),
                    tok,
                }))
            }
        } else {
            None
        };
        Ok(Expr {
            kind: ExprKind::If(Box::new(cond), then, otherwise),
            tok,
        })
    }
}

enum Parsed {
    Stmt(Stmt),
    Tail(Expr),
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "let"
            | "mut"
            | "fn"
            | "struct"
            | "static"
            | "const"
            | "if"
            | "else"
            | "while"
            | "loop"
            | "for"
            | "in"
            | "break"
            | "continue"
            | "return"
            | "as"
            | "pub"
            | "true"
            | "false"
    )
}

fn starts_upper(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_uppercase)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader::lex::lex;

    fn parse_source(source: &str) -> Result<Module> {
        parse(lex(source)?)
    }

    #[test]
    fn parses_a_compute_shader() {
        let module = parse_source(
            "pub static FILL;
             struct Params { scale: f32, offset: vec3 }
             #[storage(0)] static data: [f32];
             #[push] static params: Params;
             #[compute(64, 1, 1)]
             fn main() {
                 let i = global_invocation_id().x;
                 data[i] = data[i] * params.scale + 1.0;
             }",
        )
        .expect("parses");
        assert!(module.public);
        assert_eq!(module.name, "FILL");
        assert_eq!(module.items.len(), 4);
    }

    #[test]
    fn struct_literals_are_not_allowed_in_conditions() {
        assert!(parse_source("static S; fn f() { if x == Foo { a: 1 } { } }").is_err());
        assert!(parse_source("static S; fn f() { let a = Foo { a: 1 }; }").is_ok());
        assert!(parse_source("static S; fn f() { if a { } else if b { } else { } }").is_ok());
    }

    #[test]
    fn respects_operator_precedence() {
        let module = parse_source("static S; fn f() -> u32 { 1 + 2 * 3 << 1 }").expect("parses");
        let Item::Fn(f) = &module.items[0] else {
            panic!("a fn")
        };
        let tail = f.body.tail.as_ref().expect("tail");
        assert!(matches!(tail.kind, ExprKind::Binary(BinOp::Shl, _, _)));
    }

    #[test]
    fn reports_what_was_expected() {
        let err = parse_source("static S; fn f() { let = 1; }").expect_err("invalid");
        assert!(err.message.contains("expected a name"), "{}", err.message);
        let err = parse_source("static S; fn f() { 1 + }").expect_err("invalid");
        assert!(err.message.contains("expected an expression"));
    }

    #[test]
    fn parses_for_ranges_and_arrays() {
        parse_source(
            "static S; struct A { v: [f32; 4] } fn f() { for i in 0..10 { } for j in 1..=n { } }",
        )
        .expect("parses");
    }
}
