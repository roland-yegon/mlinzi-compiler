mod ast;
mod lexer;
use lexer::Lexer;

fn main() {
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => {
            eprintln!("usage: mlinzi <file.mlz>");
            std::process::exit(1);
        }
    };

    let source = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot read {}: {}", path, e);
            std::process::exit(1);
        }
    };

    match Lexer::new(&source).tokenize() {
        Ok(tokens) => {
            for tok in &tokens {
                println!("{:?}", tok);
            }
        }
        Err(e) => {
            eprintln!("error: {}", e);
            std::process::exit(1);
        }
    }
}
