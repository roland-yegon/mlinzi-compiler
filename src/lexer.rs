// Tokens: the labeled pieces the lexer chops source code into.

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literals and names
    Int(i64),
    Float(f64),
    Char(char),
    Text(String),
    Ident(String), // also covers the type names: int, float, bool, text

    // Keywords
    Fun,
    Main,
    Fix,
    Set,
    Return,
    Input,
    Output,
    If,
    Else,
    While,
    And,
    Or,
    Not,
    Yes,
    No,
    Div,
    Mod,

    // Symbols
    LParen,   // (
    RParen,   // )
    LBrace,   // {
    RBrace,   // }
    LBracket, // [
    RBracket, // ]
    Comma,    // ,
    Colon,    // :
    DotDot,   // ..
    Arrow,    // ->
    LArrow,   // <-
    Eq,       // =

    // Operators
    Plus,     // +
    Minus,    // -
    Star,     // *
    Slash,    // /
    Caret,    // ^
    PlusPlus, // ++
    EqEq,     // ==
    NotEq,    // !=
    Lt,       // <
    Gt,       // >
    LtEq,     // <=
    GtEq,     // >=

    Eof, // end of the file
}

// A token remembers where it came from, so error messages can say "line 3, column 7".
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

pub struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize,
}

impl Lexer {
    pub fn new(source: &str) -> Self {
        Lexer {
            chars: source.chars().collect(),
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    // Look at the current character without moving.
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    // Look one character ahead without moving.
    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    // Return the current character and move forward, keeping line/col up to date.
    fn advance(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    // Skip spaces, newlines and // comments.
    fn skip_whitespace_and_comments(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.advance();
                }
                Some('/') if self.peek_next() == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.advance();
                    }
                }
                _ => break,
            }
        }
    }
}

impl Lexer {
    // If the current character is `expected`, consume it and return true.
    fn matches(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.advance();
            true
        } else {
            false
        }
    }

    // Read a whole word, then decide: keyword or plain name?
    fn lex_word(&mut self, first: char) -> TokenKind {
        let mut word = String::new();
        word.push(first);
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || c == '_' {
                word.push(c);
                self.advance();
            } else {
                break;
            }
        }

        match word.as_str() {
            "fun" => TokenKind::Fun,
            "main" => TokenKind::Main,
            "fix" => TokenKind::Fix,
            "set" => TokenKind::Set,
            "return" => TokenKind::Return,
            "input" => TokenKind::Input,
            "output" => TokenKind::Output,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "and" => TokenKind::And,
            "or" => TokenKind::Or,
            "not" => TokenKind::Not,
            "yes" => TokenKind::Yes,
            "no" => TokenKind::No,
            "div" => TokenKind::Div,
            "mod" => TokenKind::Mod,
            _ => TokenKind::Ident(word),
        }
    }

    // Read a number: whole (42) or decimal (3.14).
    fn lex_number(&mut self, first: char, line: usize, col: usize) -> Result<TokenKind, String> {
        let mut text = String::new();
        text.push(first);

        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                text.push(c);
                self.advance();
            } else {
                break;
            }
        }

        // A '.' only makes it a decimal if a digit follows it.
        // This keeps `0..120` working as 0, .., 120.
        let mut is_float = false;
        if self.peek() == Some('.') && self.peek_next().is_some_and(|c| c.is_ascii_digit()) {
            is_float = true;
            text.push('.');
            self.advance();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    text.push(c);
                    self.advance();
                } else {
                    break;
                }
            }
        }

        if is_float {
            text.parse::<f64>()
                .map(TokenKind::Float)
                .map_err(|_| format!("line {}, col {}: bad number '{}'", line, col, text))
        } else {
            text.parse::<i64>()
                .map(TokenKind::Int)
                .map_err(|_| format!("line {}, col {}: number '{}' is too big", line, col, text))
        }
    }

    // Read a text literal. The opening quote has already been consumed.
    fn lex_text(&mut self, line: usize, col: usize) -> Result<TokenKind, String> {
        let mut text = String::new();
        loop {
            match self.advance() {
                None | Some('\n') => {
                    return Err(format!(
                        "line {}, col {}: text starting here is never closed",
                        line, col
                    ));
                }
                Some('"') => break,
                Some('\\') => match self.advance() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some('"') => text.push('"'),
                    Some('\\') => text.push('\\'),
                    Some(other) => {
                        return Err(format!(
                            "line {}, col {}: unknown escape '\\{}' in text",
                            line, col, other
                        ));
                    }
                    None => {
                        return Err(format!(
                            "line {}, col {}: text starting here is never closed",
                            line, col
                        ));
                    }
                },
                Some(c) => text.push(c),
            }
        }
        Ok(TokenKind::Text(text))
    }

    pub fn next_token(&mut self) -> Result<Token, String> {
        self.skip_whitespace_and_comments();
        let line = self.line;
        let col = self.col;

        let c = match self.advance() {
            Some(c) => c,
            None => {
                return Ok(Token {
                    kind: TokenKind::Eof,
                    line,
                    col,
                });
            }
        };

        let kind = match c {
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            ',' => TokenKind::Comma,
            ':' => TokenKind::Colon,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '^' => TokenKind::Caret,
            '+' => {
                if self.matches('+') {
                    TokenKind::PlusPlus
                } else {
                    TokenKind::Plus
                }
            }
            '-' => {
                if self.matches('>') {
                    TokenKind::Arrow
                } else {
                    TokenKind::Minus
                }
            }
            '<' => {
                if self.matches('-') {
                    TokenKind::LArrow
                } else if self.matches('=') {
                    TokenKind::LtEq
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                if self.matches('=') {
                    TokenKind::GtEq
                } else {
                    TokenKind::Gt
                }
            }
            '=' => {
                if self.matches('=') {
                    TokenKind::EqEq
                } else {
                    TokenKind::Eq
                }
            }
            '!' => {
                if self.matches('=') {
                    TokenKind::NotEq
                } else {
                    return Err(format!(
                        "line {}, col {}: lone '!' (use `not` for logic)",
                        line, col
                    ));
                }
            }
            '.' => {
                if self.matches('.') {
                    TokenKind::DotDot
                } else {
                    return Err(format!(
                        "line {}, col {}: lone '.' (did you mean '..'?)",
                        line, col
                    ));
                }
            }
            '"' => self.lex_text(line, col)?,
            c if c.is_ascii_digit() => self.lex_number(c, line, col)?,
            c if c.is_alphabetic() || c == '_' => self.lex_word(c),
            other => {
                return Err(format!(
                    "line {}, col {}: unexpected character '{}'",
                    line, col, other
                ));
            }
        };

        Ok(Token { kind, line, col })
    }

    // Run the lexer over the whole source and collect every token.
    pub fn tokenize(&mut self) -> Result<Vec<Token>, String> {
        let mut tokens = Vec::new();
        loop {
            let tok = self.next_token()?;
            let done = tok.kind == TokenKind::Eof;
            tokens.push(tok);
            if done {
                break;
            }
        }
        Ok(tokens)
    }
}
