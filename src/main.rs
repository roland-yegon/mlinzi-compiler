mod lexer;
use lexer::{Lexer, TokenKind};

fn main() {
    let mut lexer = Lexer::new(
        "// a comment\nfun area(w: int) -> int {\n    return w\n}\nset score = yes and no",
    );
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
