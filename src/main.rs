mod ast;
mod checker;
mod codegen_c;
mod lexer;
mod parser;

use checker::Checker;
use codegen_c::CGen;
use lexer::Lexer;
use parser::Parser;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fail(msg: &str) -> ! {
    eprintln!("{}", msg);
    std::process::exit(1);
}

fn usage() -> ! {
    fail("usage: mlinzi <file.mlz> [--emit c] [-o <output>]")
}

struct Options {
    input: String,
    emit_c: bool,
    output: Option<String>,
}

fn parse_args() -> Options {
    let mut input: Option<String> = None;
    let mut emit_c = false;
    let mut output: Option<String> = None;
    let mut args = std::env::args().skip(1);

    while let Some(a) = args.next() {
        match a.as_str() {
            "--emit" => match args.next().as_deref() {
                Some("c") => emit_c = true,
                _ => fail("--emit needs a backend name (only 'c' exists so far)"),
            },
            "-o" => match args.next() {
                Some(p) => output = Some(p),
                None => fail("-o needs a file name"),
            },
            "-h" | "--help" => usage(),
            other if other.starts_with('-') => fail(&format!("unknown option '{}'", other)),
            other => {
                if input.is_some() {
                    fail("only one input file at a time");
                }
                input = Some(other.to_string());
            }
        }
    }

    match input {
        Some(input) => Options {
            input,
            emit_c,
            output,
        },
        None => usage(),
    }
}

fn main() {
    let opts = parse_args();
    let path = &opts.input;

    let source = std::fs::read_to_string(path)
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

    let c_code = CGen::new(&program).program(&program);

    let input_path = Path::new(path);
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out")
        .to_string();
    let dir: PathBuf = input_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();

    // --emit c: just write the C file.
    if opts.emit_c {
        let out_path = match &opts.output {
            Some(o) => PathBuf::from(o),
            None => dir.join(format!("{}.c", stem)),
        };
        std::fs::write(&out_path, &c_code)
            .unwrap_or_else(|e| fail(&format!("cannot write {}: {}", out_path.display(), e)));
        println!("{}: wrote {}", path, out_path.display());
        return;
    }

    // Default: write the C to a temp file and let gcc turn it into an executable.
    let exe_path = match &opts.output {
        Some(o) => PathBuf::from(o),
        None => dir.join(&stem),
    };
    let tmp_c = std::env::temp_dir().join(format!("mlinzi-{}-{}.c", std::process::id(), stem));
    std::fs::write(&tmp_c, &c_code)
        .unwrap_or_else(|e| fail(&format!("cannot write {}: {}", tmp_c.display(), e)));

    let status = Command::new("gcc")
        .args(["-O2", "-w", "-o"])
        .arg(&exe_path)
        .arg(&tmp_c)
        .arg("-lm")
        .status();

    match status {
        Ok(s) if s.success() => {
            let _ = std::fs::remove_file(&tmp_c);
            println!("{}: compiled to {}", path, exe_path.display());
        }
        Ok(_) => fail(&format!(
            "gcc could not compile the generated C (that's a bug in mlinzi). The C is kept at {}",
            tmp_c.display()
        )),
        Err(e) => fail(&format!(
            "could not run gcc ({}). Install gcc, or use --emit c to get the C file instead",
            e
        )),
    }
}
