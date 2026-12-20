mod lexer;
use lexer::{Lexer, TokenKind};

fn main() {
    let mut lexer = Lexer::new("42 3.14 int[0..120] float[0.0..1.0] 99999999999999999999");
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
