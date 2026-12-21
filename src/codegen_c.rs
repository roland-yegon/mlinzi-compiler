use crate::ast::*;
use crate::checker::{Base, FuncSig, Ty, const_value, resolve_type, ty_string};
use std::collections::HashMap;

const RUNTIME: &str = include_str!("runtime.h");

// Generates C code. The checker must have run first: it records every
// expression's type on the tree, and this file reads those types.
pub struct CGen {
    functions: HashMap<String, FuncSig>,
    tmp: usize,
    // Types of the variables currently in scope (the guards matter for assignments).
    scopes: Vec<HashMap<String, Ty>>,
    // What we're generating code for right now.
    ret: Option<Ty>,
    in_main: bool,
    fname: String,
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
    let mut prev_q = false;
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            // Two '?' in a row can form a C trigraph, so break up the pair.
            '?' if prev_q => out.push_str("\\?"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\{:03o}", c as u32))
            }
            c => out.push(c),
        }
        prev_q = ch == '?';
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
        CGen {
            functions,
            tmp: 0,
            scopes: vec![HashMap::new()],
            ret: None,
            in_main: false,
            fname: String::new(),
        }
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

fn emit(out: &mut String, depth: usize, text: &str) {
    for _ in 0..depth {
        out.push_str("    ");
    }
    out.push_str(text);
    out.push('\n');
}

impl CGen {
    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare(&mut self, name: &str, ty: Ty) {
        self.scopes.last_mut().unwrap().insert(name.to_string(), ty);
    }

    fn lookup(&self, name: &str) -> Option<Ty> {
        self.scopes.iter().rev().find_map(|s| s.get(name)).cloned()
    }

    // The type of a variable being declared: the written type, or the value's own type.
    fn var_type(ty: &Option<TypeName>, value: &Expr) -> Ty {
        match ty {
            Some(t) => resolve_type(t).unwrap(),
            None => Ty {
                base: value.base.get().unwrap(),
                guard: None,
            },
        }
    }

    // A block of statements. It gets its own scope, just like the C braces around it.
    pub fn block(&mut self, stmts: &[Stmt], depth: usize, out: &mut String) {
        self.push_scope();
        for s in stmts {
            self.stmt(s, depth, out);
        }
        self.pop_scope();
    }

    pub fn stmt(&mut self, s: &Stmt, depth: usize, out: &mut String) {
        match &s.kind {
            StmtKind::Fix { name, ty, value } | StmtKind::Set { name, ty, value } => {
                let is_fix = matches!(s.kind, StmtKind::Fix { .. });
                let var_ty = CGen::var_type(ty, value);
                let code = self.expr(value);
                let what = format!("the type of '{}'", name);
                let code = self.guard_wrap(&var_ty, code, value, &what);
                let qual = if is_fix { "const " } else { "" };
                emit(
                    out,
                    depth,
                    &format!(
                        "{}{} {} = {};",
                        qual,
                        c_type(var_ty.base),
                        var_name(name),
                        code
                    ),
                );
                self.declare(name, var_ty);
            }

            StmtKind::Assign { name, value } => {
                let var_ty = self.lookup(name).unwrap();
                let code = self.expr(value);
                let what = format!("the type of '{}'", name);
                let code = self.guard_wrap(&var_ty, code, value, &what);
                emit(out, depth, &format!("{} = {};", var_name(name), code));
            }

            StmtKind::Input { name, ty, prompt } => {
                let var_ty = resolve_type(ty).unwrap();
                let prompt_code = self.expr(prompt);
                let tystr = c_string(&ty_string(&var_ty));
                let (low, high) = match &var_ty.guard {
                    Some(g) => (g.low.clone(), g.high.clone()),
                    None => (None, None),
                };
                let call = match var_ty.base {
                    Base::Int => format!(
                        "mz_input_int({}, {}, {}, {})",
                        prompt_code,
                        int_bound(&low, "INT64_MIN"),
                        int_bound(&high, "INT64_MAX"),
                        tystr
                    ),
                    Base::Float => format!(
                        "mz_input_float({}, {}, {}, {})",
                        prompt_code,
                        float_bound(&low, "-INFINITY"),
                        float_bound(&high, "INFINITY"),
                        tystr
                    ),
                    Base::Text => format!(
                        "mz_input_text({}, {}, {}, {})",
                        prompt_code,
                        int_bound(&low, "INT64_MIN"),
                        int_bound(&high, "INT64_MAX"),
                        tystr
                    ),
                    Base::Bool => format!("mz_input_bool({})", prompt_code),
                };
                emit(
                    out,
                    depth,
                    &format!(
                        "const {} {} = {};",
                        c_type(var_ty.base),
                        var_name(name),
                        call
                    ),
                );
                self.declare(name, var_ty);
            }

            StmtKind::Output { value } => {
                let code = self.expr(value);
                let text = match value.base.get().unwrap() {
                    Base::Int => format!("mz_str_int({})", code),
                    Base::Float => format!("mz_str_float({})", code),
                    Base::Bool => format!("mz_str_bool({})", code),
                    Base::Text => code,
                };
                emit(out, depth, &format!("mz_print({});", text));
            }

            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let c = self.expr(cond);
                emit(out, depth, &format!("if ({}) {{", c));
                self.block(then_block, depth + 1, out);
                match else_block {
                    Some(eb) => {
                        emit(out, depth, "} else {");
                        self.block(eb, depth + 1, out);
                        emit(out, depth, "}");
                    }
                    None => emit(out, depth, "}"),
                }
            }

            StmtKind::While { cond, body } => {
                let c = self.expr(cond);
                emit(out, depth, &format!("while ({}) {{", c));
                self.block(body, depth + 1, out);
                emit(out, depth, "}");
            }

            StmtKind::Return { value } => match value {
                Some(v) => {
                    let code = self.expr(v);
                    let ret = self.ret.clone().unwrap();
                    let what = format!("the return type of '{}'", self.fname);
                    let code = self.guard_wrap(&ret, code, v, &what);
                    emit(out, depth, &format!("return {};", code));
                }
                None => {
                    if self.in_main {
                        emit(out, depth, "return 0;");
                    } else {
                        emit(out, depth, "return;");
                    }
                }
            },

            StmtKind::Call(expr) => {
                let code = self.expr(expr);
                emit(out, depth, &format!("(void){};", code));
            }
        }
    }
}

impl CGen {
    // `static mz_int f_add(mz_int v_a, mz_int v_b)`
    fn header(&self, f: &Function) -> String {
        let sig = self.functions.get(&f.name).unwrap();
        let ret = match &sig.ret {
            Some(t) => c_type(t.base),
            None => "void",
        };
        let params: Vec<String> = f
            .params
            .iter()
            .zip(&sig.params)
            .map(|(p, t)| format!("{} {}", c_type(t.base), var_name(&p.name)))
            .collect();
        let params = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        format!("static {} {}({})", ret, func_name(&f.name), params)
    }

    fn function(&mut self, f: &Function, out: &mut String) {
        let sig = self.functions.get(&f.name).cloned().unwrap();
        self.ret = sig.ret.clone();
        self.fname = f.name.clone();
        self.in_main = false;

        out.push_str(&format!("{} {{\n", self.header(f)));
        self.push_scope();
        for (p, t) in f.params.iter().zip(&sig.params) {
            self.declare(&p.name, t.clone());
        }
        for st in &f.body {
            self.stmt(st, 1, out);
        }
        self.pop_scope();
        out.push_str("}\n\n");
    }

    // The complete C file for a checked program.
    pub fn program(&mut self, prog: &Program) -> String {
        let mut out = String::new();
        out.push_str(RUNTIME);
        out.push_str("\n/* ---------- your program ---------- */\n\n");

        // Globals: declared at file level, filled in at the start of main.
        let mut init = String::new();
        for g in &prog.globals {
            if let StmtKind::Fix { name, ty, value } | StmtKind::Set { name, ty, value } = &g.kind {
                let var_ty = CGen::var_type(ty, value);
                let code = self.expr(value);
                let what = format!("the type of '{}'", name);
                let code = self.guard_wrap(&var_ty, code, value, &what);
                out.push_str(&format!(
                    "static {} {};\n",
                    c_type(var_ty.base),
                    var_name(name)
                ));
                emit(&mut init, 1, &format!("{} = {};", var_name(name), code));
                self.declare(name, var_ty);
            }
        }
        out.push('\n');

        // Prototypes first, so the order of your functions never matters.
        for f in &prog.functions {
            out.push_str(&format!("{};\n", self.header(f)));
        }
        out.push('\n');

        for f in &prog.functions {
            self.function(f, &mut out);
        }

        self.ret = None;
        self.in_main = true;
        self.fname = "main".to_string();
        out.push_str("int main(void) {\n");
        out.push_str(&init);
        if let Some(body) = &prog.main {
            self.block(body, 1, &mut out);
        }
        emit(&mut out, 1, "return 0;");
        out.push_str("}\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::Checker;
    use crate::lexer::Lexer;
    use crate::parser::Parser;
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    // Compile some statements inside main and return the C generated for them.
    fn c_stmts(body: &str) -> String {
        let src = r#"
fun add(a: int, b: int) -> int { return a + b }
fun greet(who: text) { output <- "hi " ++ who }
main {
BODY
}
"#
        .replace("BODY", body);
        let tokens = Lexer::new(&src).tokenize().unwrap();
        let program = Parser::new(tokens).parse_program().unwrap();
        Checker::new().check_program(&program).unwrap();
        let mut g = CGen::new(&program);
        let mut out = String::new();
        g.block(program.main.as_ref().unwrap(), 0, &mut out);
        out
    }

    #[test]
    fn declarations_and_assignments() {
        let c = c_stmts("fix pi = 3.5\nset n: int[0..9] = 4\nn = n + 1");
        assert!(c.contains("const mz_float v_pi = 3.5;"));
        assert!(c.contains("mz_int v_n = INT64_C(4);")); // 4 was checked at compile time
        assert!(!c.contains("const mz_int v_n")); // set is changeable
        // n + 1 is only known at runtime, so the assignment gets a runtime guard
        assert!(c.contains("v_n = mz_guard_int(mz_add(v_n, INT64_C(1), "));
        assert!(c.contains(r#"INT64_C(0), INT64_C(9), "int[0..9]", "the type of 'n'""#));
    }

    #[test]
    fn input_and_output() {
        let c = c_stmts(
            "input age: int[0..120] <- \"Age? \"\noutput <- \"You are \" ++ str(age)\noutput <- age\noutput <- yes",
        );
        assert!(c.contains(
            r#"const mz_int v_age = mz_input_int("Age? ", INT64_C(0), INT64_C(120), "int[0..120]");"#
        ));
        assert!(c.contains(r#"mz_print(mz_concat("You are ", mz_str_int(v_age)));"#));
        assert!(c.contains("mz_print(mz_str_int(v_age));"));
        assert!(c.contains("mz_print(mz_str_bool(true));"));

        let c = c_stmts(
            r#"input h: float[0.0..1.0] <- "H? "
input w: text[1..5] <- "W? "
input k: bool <- "K? ""#,
        );
        assert!(c.contains(
            r#"const mz_float v_h = mz_input_float("H? ", 0.0, 1.0, "float[0.0..1.0]");"#
        ));
        assert!(c.contains(
            r#"const mz_text v_w = mz_input_text("W? ", INT64_C(1), INT64_C(5), "text[1..5]");"#
        ));
        assert!(c.contains(r#"const mz_bool v_k = mz_input_bool("K? ");"#));
    }

    #[test]
    fn control_flow() {
        let c = c_stmts(
            "set n = 0\nwhile n < 3 {\n n = n + 1\n}\nif n == 3 { output <- \"three\" } else { output <- \"other\" }",
        );
        assert!(c.contains("while ((v_n < INT64_C(3))) {"));
        assert!(c.contains("    v_n = mz_add(v_n, INT64_C(1), ")); // indented inside the loop
        assert!(c.contains("if ((v_n == INT64_C(3))) {"));
        assert!(c.contains("} else {"));
        assert!(c.contains(r#"mz_print("three");"#));
    }

    #[test]
    fn call_statements() {
        let c = c_stmts("greet(\"x\")\nadd(1, 2)");
        assert!(c.contains(r#"(void)f_greet("x");"#));
        assert!(c.contains("(void)f_add(INT64_C(1), INT64_C(2));"));
    }

    #[test]
    fn sibling_blocks_may_reuse_names() {
        let c = c_stmts("if yes { fix a = 1 } else { fix a = 2 }");
        assert!(c.contains("const mz_int v_a = INT64_C(1);"));
        assert!(c.contains("const mz_int v_a = INT64_C(2);"));
    }

    // Prints the generated C: cargo test show_generated_statements -- --nocapture
    #[test]
    fn show_generated_statements() {
        let c = c_stmts(
            r#"input age: int[0..120] <- "Age? "
set total = age * 2
while total > 100 {
    total = total - 50
}
if 18 <= age <= 65 {
    output <- "Working age"
} else {
    output <- "Not working age"
}
greet("friend")"#,
        );
        println!("{}", c);
    }

    struct Run {
        stdout: String,
        stderr: String,
        ok: bool,
    }

    // The real thing: compile a program all the way, run it, collect what it printed.
    fn run_program(src: &str, input: &str) -> Run {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let tokens = Lexer::new(src).tokenize().unwrap();
        let program = Parser::new(tokens).parse_program().unwrap();
        Checker::new().check_program(&program).unwrap();
        let c = CGen::new(&program).program(&program);

        let id = format!(
            "mlz_test_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        );
        let c_path = std::env::temp_dir().join(format!("{}.c", id));
        let exe_path = std::env::temp_dir().join(&id);
        std::fs::write(&c_path, &c).unwrap();

        let status = Command::new("gcc")
            .args(["-O2", "-w", "-o"])
            .arg(&exe_path)
            .arg(&c_path)
            .arg("-lm")
            .status()
            .expect("these tests need gcc");
        assert!(status.success(), "gcc rejected the generated C:\n{}", c);

        let mut child = Command::new(&exe_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let out = child.wait_with_output().unwrap();

        let _ = std::fs::remove_file(&c_path);
        let _ = std::fs::remove_file(&exe_path);
        Run {
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
            ok: out.status.success(),
        }
    }

    #[test]
    fn whole_program_runs() {
        let src = r#"
fix pi = 3.14159

fun percent(part: int[0..], whole: int[1..]) -> float[0.0..100.0] {
    return float(part) / float(whole) * 100.0
}

main {
    input got: int[0..] <- "Questions right? "
    input total: int[1..] <- "Out of? "
    output <- "Score: " ++ str(percent(got, total)) ++ "%"
    output <- "pi is " ++ str(pi)
}
"#;
        let run = run_program(src, "7\n8\n");
        assert!(run.ok);
        assert_eq!(
            run.stdout,
            "Questions right? Out of? Score: 87.5%\npi is 3.14159\n"
        );
    }

    #[test]
    fn bad_input_is_rejected_by_the_type() {
        let src = r#"
main {
    input age: int[0..120] <- "Age? "
    output <- "You are " ++ str(age)
}
"#;
        let run = run_program(src, "abc\n200\n30\n");
        assert!(run.ok);
        assert_eq!(
            run.stdout,
            "Age?   Please type a whole number.\nAge?   200 doesn't fit int[0..120]. Try again.\nAge? You are 30\n"
        );
    }

    #[test]
    fn runtime_guard_failure_stops_the_program() {
        let src = r#"
fun half(w: int[1..]) -> int { return w div 2 }
main {
    input n: int <- "n? "
    output <- str(half(n))
}
"#;
        let run = run_program(src, "0\n");
        assert!(!run.ok);
        assert!(
            run.stderr
                .contains("0 doesn't fit int[1..], parameter 1 of 'half'")
        );
    }

    #[test]
    fn recursion_globals_and_loops() {
        let src = r#"
set calls = 0

fun fact(n: int[0..20]) -> int {
    calls = calls + 1
    if n <= 1 { return 1 } else { return n * fact(n - 1) }
}

main {
    output <- str(fact(5))
    output <- str(calls)
    set i = 0
    while i < 3 {
        output <- "i=" ++ str(i)
        i = i + 1
    }
}
"#;
        let run = run_program(src, "");
        assert!(run.ok);
        assert_eq!(run.stdout, "120\n5\ni=0\ni=1\ni=2\n");
    }

    #[test]
    fn evaluation_order_is_left_to_right() {
        let src = r#"
fun say(t: text) -> int {
    output <- t
    return 1
}
fun add(a: int, b: int) -> int { return a + b }
main {
    output <- str(add(say("first"), say("second")))
}
"#;
        let run = run_program(src, "");
        assert_eq!(run.stdout, "first\nsecond\n2\n");
    }

    #[test]
    fn operators_end_to_end() {
        let src = r#"
main {
    set n = 5
    if 1 <= n <= 10 { output <- "in range" } else { output <- "out" }
    output <- str(7 / 2)
    output <- str(7 div 2)
    output <- str(2 ^ 10)
    output <- "ab" ++ "cd"
    output <- str(n == 5)
}
"#;
        let run = run_program(src, "");
        assert_eq!(run.stdout, "in range\n3.5\n3\n1024\nabcd\nyes\n");
    }
}
