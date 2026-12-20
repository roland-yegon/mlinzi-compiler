mod ast;
mod lexer;
mod parser;

use lexer::Lexer;
use parser::Parser;

// Temporary helper: show an expression tree on one line.
fn show(e: &ast::Expr) -> String {
    use ast::ExprKind::*;
    match &e.kind {
        Int(n) => n.to_string(),
        Float(f) => f.to_string(),
        Text(s) => format!("{:?}", s),
        Bool(b) => b.to_string(),
        Var(v) => v.clone(),
        Unary { op, expr } => format!("({:?} {})", op, show(expr)),
        Binary { op, left, right } => format!("({:?} {} {})", op, show(left), show(right)),
        Compare { first, rest } => {
            let mut s = format!("(cmp {}", show(first));
            for (op, operand) in rest {
                s.push_str(&format!(" {:?} {}", op, show(operand)));
            }
            s.push(')');
            s
        }
        Call { name, args } => {
            let shown: Vec<String> = args.iter().map(show).collect();
            format!("{}({})", name, shown.join(", "))
        }
    }
}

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

    // Temporary test: every line of the file is parsed as one expression.
    for line in source.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let tokens = match Lexer::new(line).tokenize() {
            Ok(t) => t,
            Err(e) => {
                println!("{}  =>  lexer error: {}", line, e);
                continue;
            }
        };
        let mut parser = Parser::new(tokens);
        match parser.parse_expr() {
            Ok(expr) if parser.at_end() => println!("{}  =>  {}", line, show(&expr)),
            Ok(_) => println!("{}  =>  error: unexpected extra tokens", line),
            Err(e) => println!("{}  =>  parse error: {}", line, e),
        }
    }
}
