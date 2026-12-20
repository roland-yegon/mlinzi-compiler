mod lexer;
use lexer::{Lexer, TokenKind};

fn main() {
    let mut lexer = Lexer::new(r#""hello" "tab\there" "say \"hi\"" "oops"#);
    loop {
        match lexer.next_token() {
            Ok(tok) => {
                println!("{:?}", tok);
                if tok.kind == TokenKind::Eof {
                    break;
                }
            }
            Err(e) => {
                println!("error: {}", e);
                break;
            }
        }
    }
}
