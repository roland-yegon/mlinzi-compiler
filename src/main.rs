mod ast;
mod checker;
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

fn show_type(t: &ast::TypeName) -> String {
    match &t.guard {
        None => t.name.clone(),
        Some(g) => {
            let bound = |b: &Option<ast::Bound>| match b {
                None => String::new(),
                Some(ast::Bound::Int(n)) => n.to_string(),
                Some(ast::Bound::Float(f)) => format!("{:?}", f),
            };
            format!("{}[{}..{}]", t.name, bound(&g.low), bound(&g.high))
        }
    }
}

fn show_stmt(s: &ast::Stmt, depth: usize) -> String {
    use ast::StmtKind::*;
    let pad = "  ".repeat(depth);
    let ty_str = |t: &Option<ast::TypeName>| match t {
        Some(t) => format!(": {}", show_type(t)),
        None => String::new(),
    };
    match &s.kind {
        Fix { name, ty, value } => format!("{}fix {}{} = {}", pad, name, ty_str(ty), show(value)),
        Set { name, ty, value } => format!("{}set {}{} = {}", pad, name, ty_str(ty), show(value)),
        Assign { name, value } => format!("{}{} = {}", pad, name, show(value)),
        Input { name, ty, prompt } => {
            format!(
                "{}input {}: {} <- {}",
                pad,
                name,
                show_type(ty),
                show(prompt)
            )
        }
        Output { value } => format!("{}output <- {}", pad, show(value)),
        Return { value } => match value {
            Some(v) => format!("{}return {}", pad, show(v)),
            None => format!("{}return", pad),
        },
        Call(e) => format!("{}{}", pad, show(e)),
        While { cond, body } => {
            let mut out = format!("{}while {}", pad, show(cond));
            for st in body {
                out.push('\n');
                out.push_str(&show_stmt(st, depth + 1));
            }
            out
        }
        If {
            cond,
            then_block,
            else_block,
        } => {
            let mut out = format!("{}if {}", pad, show(cond));
            for st in then_block {
                out.push('\n');
                out.push_str(&show_stmt(st, depth + 1));
            }
            if let Some(eb) = else_block {
                out.push_str(&format!("\n{}else", pad));
                for st in eb {
                    out.push('\n');
                    out.push_str(&show_stmt(st, depth + 1));
                }
            }
            out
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

    let tokens = match Lexer::new(&source).tokenize() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("lexer error: {}", e);
            std::process::exit(1);
        }
    };

    let mut parser = Parser::new(tokens);
    match parser.parse_program() {
        Ok(program) => {
            for g in &program.globals {
                println!("{}", show_stmt(g, 0));
            }
            for f in &program.functions {
                let params: Vec<String> = f
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, show_type(&p.ty)))
                    .collect();
                let ret = match &f.ret {
                    Some(t) => format!(" -> {}", show_type(t)),
                    None => String::new(),
                };
                println!("fun {}({}){}", f.name, params.join(", "), ret);
                for st in &f.body {
                    println!("{}", show_stmt(st, 1));
                }
            }
            match &program.main {
                Some(body) => {
                    println!("main");
                    for st in body {
                        println!("{}", show_stmt(st, 1));
                    }
                }
                None => println!("(no main block)"),
            }
        }
        Err(e) => {
            eprintln!("parse error: {}", e);
            std::process::exit(1);
        }
    }
}
