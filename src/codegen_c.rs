use crate::ast::*;
use crate::checker::{Base, FuncSig, Ty, const_value, resolve_type, ty_string};
use std::collections::HashMap;

// Generates C code. The checker must have run first: it records every
// expression's type on the tree, and this file reads those types.
pub struct CGen {
    functions: HashMap<String, FuncSig>,
    tmp: usize,
}

fn c_type(b: Base) -> &'static str {
    match b {
        Base::Int => "mz_int",
        Base::Float => "mz_float",
        Base::Bool => "mz_bool",
        Base::Text => "mz_text",
    }
}

// Your names get prefixes so they can never clash with C keywords or the runtime.
pub fn var_name(n: &str) -> String {
    format!("v_{}", n)
}

pub fn func_name(n: &str) -> String {
    format!("f_{}", n)
}

// A C string literal holding the given text.
pub fn c_string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '?' => out.push_str("\\?"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\{:03o}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn int_bound(b: &Option<Bound>, open: &str) -> String {
    match b {
        None => open.to_string(),
        Some(Bound::Int(n)) => format!("INT64_C({})", n),
        Some(Bound::Float(f)) => format!("INT64_C({})", *f as i64),
    }
}

fn float_bound(b: &Option<Bound>, open: &str) -> String {
    match b {
        None => open.to_string(),
        Some(Bound::Int(n)) => format!("{:?}", *n as f64),
        Some(Bound::Float(f)) => format!("{:?}", f),
    }
}

// Does this expression contain a function call (which might have side effects)?
fn has_call(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Call { .. } => true,
        ExprKind::Unary { expr, .. } => has_call(expr),
        ExprKind::Binary { left, right, .. } => has_call(left) || has_call(right),
        ExprKind::Compare { first, rest } => {
            has_call(first) || rest.iter().any(|(_, x)| has_call(x))
        }
        _ => false,
    }
}

impl CGen {
    pub fn new(prog: &Program) -> CGen {
        let mut functions = HashMap::new();
        for f in &prog.functions {
            let params = f
                .params
                .iter()
                .map(|p| resolve_type(&p.ty).unwrap())
                .collect();
            let ret = f.ret.as_ref().map(|t| resolve_type(t).unwrap());
            functions.insert(f.name.clone(), FuncSig { params, ret });
        }
        CGen { functions, tmp: 0 }
    }

    fn tmp(&mut self) -> String {
        self.tmp += 1;
        format!("_t{}", self.tmp)
    }

    // If a value is only known at runtime and its destination has a guard,
    // wrap it in a runtime check. Constants were already checked by the checker.
    pub fn guard_wrap(&self, ty: &Ty, code: String, e: &Expr, what: &str) -> String {
        let guard = match &ty.guard {
            Some(g) => g,
            None => return code,
        };
        if const_value(e).is_some() {
            return code;
        }
        let tystr = c_string(&ty_string(ty));
        let whatc = c_string(what);
        let (line, col) = (e.line, e.col);
        match ty.base {
            Base::Int | Base::Text => {
                let lo = int_bound(&guard.low, "INT64_MIN");
                let hi = int_bound(&guard.high, "INT64_MAX");
                let func = if ty.base == Base::Int {
                    "mz_guard_int"
                } else {
                    "mz_guard_text"
                };
                format!(
                    "{}({}, {}, {}, {}, {}, {}, {})",
                    func, code, lo, hi, tystr, whatc, line, col
                )
            }
            Base::Float => {
                let lo = float_bound(&guard.low, "-INFINITY");
                let hi = float_bound(&guard.high, "INFINITY");
                format!(
                    "mz_guard_float({}, {}, {}, {}, {}, {}, {})",
                    code, lo, hi, tystr, whatc, line, col
                )
            }
            Base::Bool => code,
        }
    }

    // C doesn't promise left-to-right evaluation of arguments, but Mlinzi does.
    // If more than one part contains a call, evaluate the parts into temporaries
    // first, in order; otherwise use them directly.
    fn ordered(
        &mut self,
        parts: Vec<(&Expr, String)>,
        build: impl FnOnce(&[String]) -> String,
    ) -> String {
        let impure = parts.iter().filter(|(p, _)| has_call(p)).count();
        if impure <= 1 {
            let codes: Vec<String> = parts.into_iter().map(|(_, c)| c).collect();
            return build(&codes);
        }
        let mut s = String::from("({ ");
        let mut names = Vec::new();
        for (p, code) in parts {
            let t = self.tmp();
            s.push_str(&format!(
                "{} {} = {}; ",
                c_type(p.base.get().unwrap()),
                t,
                code
            ));
            names.push(t);
        }
        s.push_str(&build(&names));
        s.push_str("; })");
        s
    }

    fn compare_op(op: &CompareOp, base: Base, l: &str, r: &str) -> String {
        if base == Base::Text {
            match op {
                CompareOp::Eq => return format!("mz_text_eq({}, {})", l, r),
                CompareOp::NotEq => return format!("(!mz_text_eq({}, {}))", l, r),
                _ => {}
            }
        }
        let sym = match op {
            CompareOp::Eq => "==",
            CompareOp::NotEq => "!=",
            CompareOp::Lt => "<",
            CompareOp::Gt => ">",
            CompareOp::LtEq => "<=",
            CompareOp::GtEq => ">=",
        };
        format!("({} {} {})", l, sym, r)
    }

    // The C expression for a Mlinzi expression.
    pub fn expr(&mut self, e: &Expr) -> String {
        let (line, col) = (e.line, e.col);

        match &e.kind {
            ExprKind::Int(n) => format!("INT64_C({})", n),
            ExprKind::Float(f) => format!("{:?}", f),
            ExprKind::Text(s) => c_string(s),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Var(name) => var_name(name),

            ExprKind::Unary { op, expr } => {
                let inner = self.expr(expr);
                match op {
                    UnaryOp::Not => format!("(!{})", inner),
                    UnaryOp::Neg => {
                        if expr.base.get() == Some(Base::Int) {
                            format!("mz_neg({}, {}, {})", inner, line, col)
                        } else {
                            format!("(-{})", inner)
                        }
                    }
                }
            }

            ExprKind::Binary { op, left, right } => {
                let is_int = left.base.get() == Some(Base::Int);
                let l = self.expr(left);
                let r = self.expr(right);
                // && and || already evaluate left to right and short-circuit in C.
                match op {
                    BinaryOp::And => return format!("({} && {})", l, r),
                    BinaryOp::Or => return format!("({} || {})", l, r),
                    _ => {}
                }
                let op = op.clone();
                self.ordered(vec![(&**left, l), (&**right, r)], move |a| {
                    let (l, r) = (&a[0], &a[1]);
                    match op {
                        BinaryOp::Add if is_int => {
                            format!("mz_add({}, {}, {}, {})", l, r, line, col)
                        }
                        BinaryOp::Add => format!("({} + {})", l, r),
                        BinaryOp::Sub if is_int => {
                            format!("mz_sub({}, {}, {}, {})", l, r, line, col)
                        }
                        BinaryOp::Sub => format!("({} - {})", l, r),
                        BinaryOp::Mul if is_int => {
                            format!("mz_mul({}, {}, {}, {})", l, r, line, col)
                        }
                        BinaryOp::Mul => format!("({} * {})", l, r),
                        BinaryOp::Div => {
                            if is_int {
                                format!(
                                    "mz_fdiv(((mz_float){}), ((mz_float){}), {}, {})",
                                    l, r, line, col
                                )
                            } else {
                                format!("mz_fdiv({}, {}, {}, {})", l, r, line, col)
                            }
                        }
                        BinaryOp::IntDiv => format!("mz_div({}, {}, {}, {})", l, r, line, col),
                        BinaryOp::Mod => format!("mz_mod({}, {}, {}, {})", l, r, line, col),
                        BinaryOp::Pow if is_int => {
                            format!("mz_pow({}, {}, {}, {})", l, r, line, col)
                        }
                        BinaryOp::Pow => format!("pow({}, {})", l, r),
                        BinaryOp::Concat => format!("mz_concat({}, {})", l, r),
                        BinaryOp::And | BinaryOp::Or => unreachable!(),
                    }
                })
            }

            ExprKind::Compare { first, rest } => {
                let base = first.base.get().unwrap();

                // One comparison: a plain C comparison.
                if rest.len() == 1 {
                    let (op, operand) = &rest[0];
                    let l = self.expr(first);
                    let r = self.expr(operand);
                    let op = op.clone();
                    return self.ordered(vec![(&**first, l), (operand, r)], move |a| {
                        CGen::compare_op(&op, base, &a[0], &a[1])
                    });
                }

                // A chain: each operand is evaluated once, left to right, and we
                // stop at the first comparison that fails.
                let cty = c_type(base);
                let mut s = String::from("({ ");
                let mut prev = self.tmp();
                let first_code = self.expr(first);
                s.push_str(&format!("{} {} = {}; ", cty, prev, first_code));
                let res = self.tmp();
                s.push_str(&format!("mz_bool {} = true; ", res));
                let mut open = 0;
                for (i, (op, operand)) in rest.iter().enumerate() {
                    let cur = self.tmp();
                    let code = self.expr(operand);
                    s.push_str(&format!("{} {} = {}; ", cty, cur, code));
                    s.push_str(&format!(
                        "{} = {}; ",
                        res,
                        CGen::compare_op(op, base, &prev, &cur)
                    ));
                    if i + 1 < rest.len() {
                        s.push_str(&format!("if ({}) {{ ", res));
                        open += 1;
                    }
                    prev = cur;
                }
                for _ in 0..open {
                    s.push_str("} ");
                }
                s.push_str(&format!("{}; }})", res));
                s
            }

            ExprKind::Call { name, args } => {
                // Built-in conversions
                if matches!(name.as_str(), "str" | "float" | "int") {
                    let a = self.expr(&args[0]);
                    let ab = args[0].base.get().unwrap();
                    return match (name.as_str(), ab) {
                        ("str", Base::Int) => format!("mz_str_int({})", a),
                        ("str", Base::Float) => format!("mz_str_float({})", a),
                        ("str", Base::Bool) => format!("mz_str_bool({})", a),
                        ("str", Base::Text) => a,
                        ("float", Base::Int) => format!("((mz_float){})", a),
                        ("float", _) => a,
                        ("int", Base::Float) => {
                            format!("mz_int_of_float({}, {}, {})", a, line, col)
                        }
                        _ => a,
                    };
                }

                // Your own functions
                let sig = self.functions.get(name).cloned().unwrap();
                let mut parts = Vec::new();
                for (i, (arg, param)) in args.iter().zip(&sig.params).enumerate() {
                    let code = self.expr(arg);
                    let what = format!("parameter {} of '{}'", i + 1, name);
                    let wrapped = self.guard_wrap(param, code, arg, &what);
                    parts.push((arg, wrapped));
                }
                let fname = func_name(name);
                self.ordered(parts, move |a| format!("{}({})", fname, a.join(", ")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::Checker;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    // Compile `expr` inside a small program and return the C generated for it.
    fn c_of(expr: &str) -> String {
        let src = r#"
fun add(a: int, b: int) -> int { return a + b }
fun half(w: int[1..]) -> int { return w }
fun say(t: text) -> int {
    output <- t
    return 1
}
main {
    set n = 3
    set x = 2.5
    set s = "hi"
    set ok = yes
    output <- EXPR
}
"#
        .replace("EXPR", expr);
        let tokens = Lexer::new(&src).tokenize().unwrap();
        let program = Parser::new(tokens).parse_program().unwrap();
        Checker::new().check_program(&program).unwrap(); // this fills in the types
        let last = program.main.as_ref().unwrap().last().unwrap();
        match &last.kind {
            StmtKind::Output { value } => CGen::new(&program).expr(value),
            _ => panic!("expected an output statement"),
        }
    }

    #[test]
    fn literals_and_variables() {
        assert_eq!(c_of("42"), "INT64_C(42)");
        assert_eq!(c_of("3.0"), "3.0");
        assert_eq!(c_of(r#""say \"hi\"""#), r#""say \"hi\"""#);
        assert_eq!(c_of("yes"), "true");
        assert_eq!(c_of("n"), "v_n");
    }

    #[test]
    fn int_arithmetic_uses_checked_helpers() {
        assert!(c_of("n + 1").starts_with("mz_add(v_n, INT64_C(1), "));
        assert!(c_of("n * 2").starts_with("mz_mul("));
        assert!(c_of("n div 2").starts_with("mz_div("));
        assert!(c_of("n mod 2").starts_with("mz_mod("));
        assert!(c_of("n ^ 2").starts_with("mz_pow("));
        assert!(c_of("-n").starts_with("mz_neg(v_n, "));
    }

    #[test]
    fn floats_use_plain_c() {
        assert_eq!(c_of("x + 1.5"), "(v_x + 1.5)");
        assert_eq!(c_of("-x"), "(-v_x)");
        assert_eq!(c_of("x ^ 2.0"), "pow(v_x, 2.0)");
        assert!(c_of("n / 2").starts_with("mz_fdiv(((mz_float)v_n), ((mz_float)INT64_C(2)), "));
        assert!(c_of("x / 2.0").starts_with("mz_fdiv(v_x, 2.0, "));
    }

    #[test]
    fn text_and_logic() {
        assert_eq!(c_of(r#"s ++ "!""#), r#"mz_concat(v_s, "!")"#);
        assert_eq!(c_of("ok and not ok"), "(v_ok && (!v_ok))");
        assert_eq!(c_of("ok or ok"), "(v_ok || v_ok)");
        assert_eq!(c_of(r#"s == "hi""#), r#"mz_text_eq(v_s, "hi")"#);
        assert_eq!(c_of(r#"s != "hi""#), r#"(!mz_text_eq(v_s, "hi"))"#);
    }

    #[test]
    fn comparisons() {
        assert_eq!(c_of("n < 5"), "(v_n < INT64_C(5))");
        assert_eq!(c_of("n == 5"), "(v_n == INT64_C(5))");
        let chain = c_of("1 <= n <= 10");
        assert!(chain.starts_with("({ "));
        assert!(chain.contains("mz_bool"));
        assert!(chain.contains("if ("));
    }

    #[test]
    fn calls() {
        assert_eq!(c_of("str(n)"), "mz_str_int(v_n)");
        assert_eq!(c_of("str(x)"), "mz_str_float(v_x)");
        assert_eq!(c_of("str(ok)"), "mz_str_bool(v_ok)");
        assert_eq!(c_of("str(s)"), "v_s");
        assert_eq!(c_of("float(n)"), "((mz_float)v_n)");
        assert!(c_of("int(x)").starts_with("mz_int_of_float(v_x, "));
        assert_eq!(c_of("add(n, 1)"), "f_add(v_n, INT64_C(1))");
    }

    #[test]
    fn argument_guards_become_runtime_checks() {
        let c = c_of("half(n)");
        assert!(c.contains("mz_guard_int(v_n, INT64_C(1), INT64_MAX"));
        assert!(c.contains("parameter 1 of 'half'"));
        // a constant was already checked at compile time, so no runtime check
        assert_eq!(c_of("half(7)"), "f_half(INT64_C(7))");
    }

    #[test]
    fn order_of_evaluation_is_preserved() {
        // two calls with side effects: evaluated into temporaries, left one first
        assert_eq!(
            c_of(r#"add(say("a"), say("b"))"#),
            r#"({ mz_int _t1 = f_say("a"); mz_int _t2 = f_say("b"); f_add(_t1, _t2); })"#
        );
        // only one call: no temporaries needed
        assert_eq!(
            c_of(r#"add(say("a"), 2)"#),
            r#"f_add(f_say("a"), INT64_C(2))"#
        );
    }

    // Prints the generated C so you can read it: cargo test show_generated -- --nocapture
    #[test]
    fn show_generated() {
        for src in [
            "n + 1",
            "x / 2.0",
            "1 <= n <= 10",
            r#"s ++ "!""#,
            "str(add(n, 1))",
            "half(n)",
        ] {
            println!("{:<16} =>  {}", src, c_of(src));
        }
    }
}
