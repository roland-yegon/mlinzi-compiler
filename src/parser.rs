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

    // Temporary: for now an expression is just a primary. We grow this next step.
    pub fn parse_expr(&mut self) -> Result<Expr, String> {
        self.parse_primary()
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
}
