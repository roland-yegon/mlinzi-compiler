mod ast;
mod checker;
mod codegen_c;
mod lexer;
mod parser;

use checker::Checker;
use lexer::Lexer;
use parser::Parser;

fn fail(msg: &str) -> ! {
    eprintln!("{}", msg);
    std::process::exit(1);
}

fn main() {
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => fail("usage: mlinzi <file.mlz>"),
    };

    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| fail(&format!("cannot read {}: {}", path, e)));

    let tokens = Lexer::new(&source)
        .tokenize()
        .unwrap_or_else(|e| fail(&format!("{}: {}", path, e)));

    let program = Parser::new(tokens)
        .parse_program()
        .unwrap_or_else(|e| fail(&format!("{}: {}", path, e)));

    if let Err(e) = Checker::new().check_program(&program) {
        fail(&format!("{}: {}", path, e));
    }

    println!("{}: OK", path);
}
