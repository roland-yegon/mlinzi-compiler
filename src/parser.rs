use crate::ast::*;
use crate::lexer::{Token, TokenKind};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Parser { tokens, pos: 0 }
    }

    // The token list always ends with Eof, and we never move past it.
    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    // Return the current token and move forward (stays put on Eof).
    fn advance(&mut self) -> Token {
        let tok = self.tokens[self.pos].clone();
        if tok.kind != TokenKind::Eof {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    // If the current token is `kind`, consume it and return true.
    fn matches(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    // Insist on a specific token, or fail with a helpful message.
    fn expect(&mut self, kind: TokenKind, what: &str) -> Result<Token, String> {
        if self.check(&kind) {
            Ok(self.advance())
        } else {
            let t = self.peek();
            Err(format!(
                "line {}, col {}: expected {}, found {:?}",
                t.line, t.col, what, t.kind
            ))
        }
    }

    pub fn at_end(&self) -> bool {
        self.check(&TokenKind::Eof)
    }

    fn binary(op: BinaryOp, left: Expr, right: Expr, at: &Token) -> Expr {
        Expr {
            kind: ExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
            line: at.line,
            col: at.col,
        }
    }

    // Loosest level: `or`
    pub fn parse_expr(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_and()?;
        while self.check(&TokenKind::Or) {
            let tok = self.advance();
            let right = self.parse_and()?;
            left = Self::binary(BinaryOp::Or, left, right, &tok);
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_not()?;
        while self.check(&TokenKind::And) {
            let tok = self.advance();
            let right = self.parse_not()?;
            left = Self::binary(BinaryOp::And, left, right, &tok);
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<Expr, String> {
        if self.check(&TokenKind::Not) {
            let tok = self.advance();
            let inner = self.parse_not()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(inner),
                },
                line: tok.line,
                col: tok.col,
            });
        }
        self.parse_comparison()
    }

    // Comparisons can chain: 1 <= n <= 10
    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let first = self.parse_additive()?;
        let mut rest = Vec::new();
        loop {
            let op = match self.peek().kind {
                TokenKind::EqEq => CompareOp::Eq,
                TokenKind::NotEq => CompareOp::NotEq,
                TokenKind::Lt => CompareOp::Lt,
                TokenKind::Gt => CompareOp::Gt,
                TokenKind::LtEq => CompareOp::LtEq,
                TokenKind::GtEq => CompareOp::GtEq,
                _ => break,
            };
            self.advance();
            let operand = self.parse_additive()?;
            rest.push((op, operand));
        }
        if rest.is_empty() {
            Ok(first)
        } else {
            let (line, col) = (first.line, first.col);
            Ok(Expr {
                kind: ExprKind::Compare {
                    first: Box::new(first),
                    rest,
                },
                line,
                col,
            })
        }
    }

    fn parse_additive(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_term()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                TokenKind::PlusPlus => BinaryOp::Concat,
                _ => break,
            };
            let tok = self.advance();
            let right = self.parse_term()?;
            left = Self::binary(op, left, right, &tok);
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Div => BinaryOp::IntDiv,
                TokenKind::Mod => BinaryOp::Mod,
                _ => break,
            };
            let tok = self.advance();
            let right = self.parse_unary()?;
            left = Self::binary(op, left, right, &tok);
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.check(&TokenKind::Minus) {
            let tok = self.advance();
            let inner = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(inner),
                },
                line: tok.line,
                col: tok.col,
            });
        }
        self.parse_power()
    }

    // Right-associative: 2 ^ 3 ^ 2 = 2 ^ (3 ^ 2)
    fn parse_power(&mut self) -> Result<Expr, String> {
        let base = self.parse_primary()?;
        if self.check(&TokenKind::Caret) {
            let tok = self.advance();
            let exponent = self.parse_unary()?;
            return Ok(Self::binary(BinaryOp::Pow, base, exponent, &tok));
        }
        Ok(base)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let tok = self.advance();
        let (line, col) = (tok.line, tok.col);

        let kind = match tok.kind {
            TokenKind::Int(n) => ExprKind::Int(n),
            TokenKind::Float(f) => ExprKind::Float(f),
            TokenKind::Text(s) => ExprKind::Text(s),
            TokenKind::Yes => ExprKind::Bool(true),
            TokenKind::No => ExprKind::Bool(false),
            TokenKind::Ident(name) => {
                if self.matches(&TokenKind::LParen) {
                    // A function call: name(arg, arg, ...)
                    let mut args = Vec::new();
                    if !self.check(&TokenKind::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            if !self.matches(&TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                    self.expect(TokenKind::RParen, "')' after the arguments")?;
                    ExprKind::Call { name, args }
                } else {
                    ExprKind::Var(name)
                }
            }
            TokenKind::LParen => {
                // A parenthesized group: just parse what's inside.
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "')'")?;
                return Ok(inner);
            }
            other => {
                return Err(format!(
                    "line {}, col {}: expected an expression, found {:?}",
                    line, col, other
                ));
            }
        };

        Ok(Expr { kind, line, col })
    }

    // A guard bound: a number (maybe negative), or nothing for an open end.
    fn parse_bound(&mut self) -> Result<Option<Bound>, String> {
        if self.check(&TokenKind::DotDot) || self.check(&TokenKind::RBracket) {
            return Ok(None);
        }
        let negative = self.matches(&TokenKind::Minus);
        let tok = self.advance();
        match tok.kind {
            TokenKind::Int(n) => Ok(Some(Bound::Int(if negative { -n } else { n }))),
            TokenKind::Float(f) => Ok(Some(Bound::Float(if negative { -f } else { f }))),
            other => Err(format!(
                "line {}, col {}: expected a number in the guard, found {:?}",
                tok.line, tok.col, other
            )),
        }
    }

    // A type, with an optional guard: int, int[0..120], text[1..40], float[..1.0]
    pub fn parse_type(&mut self) -> Result<TypeName, String> {
        let tok = self.advance();
        let name = match tok.kind {
            TokenKind::Ident(n) => n,
            other => {
                return Err(format!(
                    "line {}, col {}: expected a type name, found {:?}",
                    tok.line, tok.col, other
                ));
            }
        };

        let guard = if self.matches(&TokenKind::LBracket) {
            let open = self.peek().clone();
            let low = self.parse_bound()?;
            self.expect(TokenKind::DotDot, "'..' in the guard")?;
            let high = self.parse_bound()?;
            self.expect(TokenKind::RBracket, "']' to close the guard")?;
            if low.is_none() && high.is_none() {
                return Err(format!(
                    "line {}, col {}: a guard needs at least one bound",
                    open.line, open.col
                ));
            }
            Some(Guard { low, high })
        } else {
            None
        };

        Ok(TypeName { name, guard })
    }
}
