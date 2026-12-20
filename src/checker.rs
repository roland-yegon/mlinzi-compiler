use crate::ast::*;
use std::collections::HashMap;

// The four base types of Mlinzi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Base {
    Int,
    Float,
    Bool,
    Text,
}

// A resolved type: a base type plus an optional guard.
#[derive(Debug, Clone, PartialEq)]
pub struct Ty {
    pub base: Base,
    pub guard: Option<Guard>,
}

fn bound_value(b: &Bound) -> f64 {
    match b {
        Bound::Int(n) => *n as f64,
        Bound::Float(f) => *f,
    }
}

// Turn what the parser read (just a name and bounds) into a real, validated type.
pub fn resolve_type(t: &TypeName) -> Result<Ty, String> {
    let base = match t.name.as_str() {
        "int" => Base::Int,
        "float" => Base::Float,
        "bool" => Base::Bool,
        "text" => Base::Text,
        other => {
            return Err(format!(
                "line {}, col {}: unknown type '{}' (the types are int, float, bool, text)",
                t.line, t.col, other
            ));
        }
    };

    if let Some(g) = &t.guard {
        if base == Base::Bool {
            return Err(format!(
                "line {}, col {}: bool can't have a guard",
                t.line, t.col
            ));
        }

        for bound in [&g.low, &g.high].into_iter().flatten() {
            if let Bound::Float(_) = bound {
                if base != Base::Float {
                    return Err(format!(
                        "line {}, col {}: a guard on {} needs whole-number bounds",
                        t.line, t.col, t.name
                    ));
                }
            }
            if base == Base::Text {
                if let Bound::Int(n) = bound {
                    if *n < 0 {
                        return Err(format!(
                            "line {}, col {}: a text length can't be negative",
                            t.line, t.col
                        ));
                    }
                }
            }
        }

        if let (Some(lo), Some(hi)) = (&g.low, &g.high) {
            if bound_value(lo) > bound_value(hi) {
                return Err(format!(
                    "line {}, col {}: the guard's low bound is bigger than its high bound",
                    t.line, t.col
                ));
            }
        }
    }

    Ok(Ty {
        base,
        guard: t.guard.clone(),
    })
}

impl Base {
    pub fn name(&self) -> &'static str {
        match self {
            Base::Int => "int",
            Base::Float => "float",
            Base::Bool => "bool",
            Base::Text => "text",
        }
    }
}

fn op_symbol(op: &BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::IntDiv => "div",
        BinaryOp::Mod => "mod",
        BinaryOp::Pow => "^",
        BinaryOp::Concat => "++",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
    }
}

#[derive(Debug, Clone)]
pub struct VarInfo {
    pub ty: Ty,
    pub mutable: bool,
}

#[derive(Debug, Clone)]
pub struct FuncSig {
    pub params: Vec<Ty>,
    pub ret: Option<Ty>,
}

pub struct Checker {
    scopes: Vec<HashMap<String, VarInfo>>,
    functions: HashMap<String, FuncSig>,
    // What `return` must give back in the function being checked (None = nothing).
    current_ret: Option<Ty>,
}

impl Checker {
    pub fn new() -> Self {
        Checker {
            scopes: vec![HashMap::new()],
            functions: HashMap::new(),
            current_ret: None,
        }
    }

    pub fn declare(&mut self, name: &str, ty: Ty, mutable: bool) {
        self.scopes
            .last_mut()
            .unwrap()
            .insert(name.to_string(), VarInfo { ty, mutable });
    }

    pub fn add_function(&mut self, name: &str, sig: FuncSig) {
        self.functions.insert(name.to_string(), sig);
    }

    fn lookup(&self, name: &str) -> Option<&VarInfo> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    // The base type of an expression, or a helpful error.
    pub fn expr_type(&self, e: &Expr) -> Result<Base, String> {
        let at = |msg: String| format!("line {}, col {}: {}", e.line, e.col, msg);

        match &e.kind {
            ExprKind::Int(_) => Ok(Base::Int),
            ExprKind::Float(_) => Ok(Base::Float),
            ExprKind::Text(_) => Ok(Base::Text),
            ExprKind::Bool(_) => Ok(Base::Bool),

            ExprKind::Var(name) => match self.lookup(name) {
                Some(v) => Ok(v.ty.base),
                None => Err(at(format!("unknown variable '{}'", name))),
            },

            ExprKind::Unary { op, expr } => {
                let t = self.expr_type(expr)?;
                match (op, t) {
                    (UnaryOp::Neg, Base::Int) | (UnaryOp::Neg, Base::Float) => Ok(t),
                    (UnaryOp::Not, Base::Bool) => Ok(Base::Bool),
                    (UnaryOp::Neg, _) => Err(at(format!("can't negate a {}", t.name()))),
                    (UnaryOp::Not, _) => Err(at(format!("'not' needs a bool, found {}", t.name()))),
                }
            }

            ExprKind::Binary { op, left, right } => {
                let l = self.expr_type(left)?;
                let r = self.expr_type(right)?;
                let numeric = l == r && (l == Base::Int || l == Base::Float);
                let result = match op {
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Pow => {
                        numeric.then_some(l)
                    }
                    BinaryOp::Div => numeric.then_some(Base::Float),
                    BinaryOp::IntDiv | BinaryOp::Mod => {
                        (l == Base::Int && r == Base::Int).then_some(Base::Int)
                    }
                    BinaryOp::Concat => (l == Base::Text && r == Base::Text).then_some(Base::Text),
                    BinaryOp::And | BinaryOp::Or => {
                        (l == Base::Bool && r == Base::Bool).then_some(Base::Bool)
                    }
                };
                result.ok_or_else(|| {
                    let mixed = (l == Base::Int && r == Base::Float)
                        || (l == Base::Float && r == Base::Int);
                    let hint = if mixed {
                        " (no implicit conversions: use float() or int())"
                    } else {
                        ""
                    };
                    at(format!(
                        "can't use '{}' on {} and {}{}",
                        op_symbol(op),
                        l.name(),
                        r.name(),
                        hint
                    ))
                })
            }

            ExprKind::Compare { first, rest } => {
                let t = self.expr_type(first)?;
                for (op, operand) in rest {
                    let rt = self.expr_type(operand)?;
                    if rt != t {
                        return Err(format!(
                            "line {}, col {}: can't compare {} with {}",
                            operand.line,
                            operand.col,
                            t.name(),
                            rt.name()
                        ));
                    }
                    let ordering = !matches!(op, CompareOp::Eq | CompareOp::NotEq);
                    if ordering && t != Base::Int && t != Base::Float {
                        return Err(at(format!(
                            "<, >, <= and >= only work on numbers, not {}",
                            t.name()
                        )));
                    }
                }
                Ok(Base::Bool)
            }

            ExprKind::Call { name, args } => match self.call_type(name, args, e)? {
                Some(b) => Ok(b),
                None => Err(at(format!(
                    "'{}' returns nothing, so it can't be used as a value",
                    name
                ))),
            },
        }
    }

    // What a call gives back, or None if the function returns nothing.
    pub fn call_type(&self, name: &str, args: &[Expr], e: &Expr) -> Result<Option<Base>, String> {
        let at = |msg: String| format!("line {}, col {}: {}", e.line, e.col, msg);

        // Built-in conversions
        if matches!(name, "int" | "float" | "str") {
            if args.len() != 1 {
                return Err(at(format!(
                    "{}() takes exactly 1 argument, found {}",
                    name,
                    args.len()
                )));
            }
            let t = self.expr_type(&args[0])?;
            return match (name, t) {
                ("str", _) => Ok(Some(Base::Text)),
                ("float", Base::Int) | ("float", Base::Float) => Ok(Some(Base::Float)),
                ("int", Base::Int) | ("int", Base::Float) => Ok(Some(Base::Int)),
                _ => Err(at(format!("{}() can't convert a {}", name, t.name()))),
            };
        }

        let sig = match self.functions.get(name) {
            Some(s) => s,
            None => return Err(at(format!("unknown function '{}'", name))),
        };

        if args.len() != sig.params.len() {
            return Err(at(format!(
                "'{}' takes {} argument(s), found {}",
                name,
                sig.params.len(),
                args.len()
            )));
        }

        for (i, (arg, param)) in args.iter().zip(&sig.params).enumerate() {
            let t = self.expr_type(arg)?;
            if t != param.base {
                return Err(format!(
                    "line {}, col {}: argument {} of '{}' should be {}, found {}",
                    arg.line,
                    arg.col,
                    i + 1,
                    name,
                    param.base.name(),
                    t.name()
                ));
            }
        }

        Ok(sig.ret.as_ref().map(|r| r.base))
    }
}

impl Checker {
    pub fn set_return(&mut self, ret: Option<Ty>) {
        self.current_ret = ret;
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declared_here(&self, name: &str) -> bool {
        self.scopes.last().is_some_and(|s| s.contains_key(name))
    }

    fn expect_bool(&self, cond: &Expr, what: &str) -> Result<(), String> {
        let t = self.expr_type(cond)?;
        if t != Base::Bool {
            return Err(format!(
                "line {}, col {}: the condition of '{}' must be a bool, found {}",
                cond.line,
                cond.col,
                what,
                t.name()
            ));
        }
        Ok(())
    }

    // A block gets its own scope: names declared inside vanish at the closing brace.
    pub fn check_block(&mut self, stmts: &[Stmt]) -> Result<(), String> {
        self.push_scope();
        for s in stmts {
            self.check_stmt(s)?;
        }
        self.pop_scope();
        Ok(())
    }

    pub fn check_stmt(&mut self, s: &Stmt) -> Result<(), String> {
        let at = |msg: String| format!("line {}, col {}: {}", s.line, s.col, msg);

        match &s.kind {
            StmtKind::Fix { name, ty, value } | StmtKind::Set { name, ty, value } => {
                let mutable = matches!(s.kind, StmtKind::Set { .. });
                if self.declared_here(name) {
                    return Err(at(format!("'{}' is already declared in this scope", name)));
                }
                // Check the value first, so `set x = x + 1` can't see its own new `x`.
                let value_base = self.expr_type(value)?;
                let var_ty = match ty {
                    Some(t) => {
                        let declared = resolve_type(t)?;
                        if declared.base != value_base {
                            return Err(format!(
                                "line {}, col {}: '{}' is declared as {} but the value is {}",
                                value.line,
                                value.col,
                                name,
                                declared.base.name(),
                                value_base.name()
                            ));
                        }
                        declared
                    }
                    None => Ty {
                        base: value_base,
                        guard: None,
                    },
                };
                self.declare(name, var_ty, mutable);
                Ok(())
            }

            StmtKind::Assign { name, value } => {
                let (var_base, mutable) = match self.lookup(name) {
                    Some(v) => (v.ty.base, v.mutable),
                    None => return Err(at(format!("unknown variable '{}'", name))),
                };
                if !mutable {
                    return Err(at(format!(
                        "'{}' is locked, it can't be reassigned (declare it with set to allow that)",
                        name
                    )));
                }
                let value_base = self.expr_type(value)?;
                if value_base != var_base {
                    return Err(format!(
                        "line {}, col {}: can't put a {} into '{}', which is {}",
                        value.line,
                        value.col,
                        value_base.name(),
                        name,
                        var_base.name()
                    ));
                }
                Ok(())
            }

            StmtKind::Input { name, ty, prompt } => {
                if self.declared_here(name) {
                    return Err(at(format!("'{}' is already declared in this scope", name)));
                }
                let declared = resolve_type(ty)?;
                let pt = self.expr_type(prompt)?;
                if pt != Base::Text {
                    return Err(format!(
                        "line {}, col {}: the prompt must be text, found {}",
                        prompt.line,
                        prompt.col,
                        pt.name()
                    ));
                }
                self.declare(name, declared, false);
                Ok(())
            }

            StmtKind::Output { value } => {
                self.expr_type(value)?;
                Ok(())
            }

            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.expect_bool(cond, "if")?;
                self.check_block(then_block)?;
                if let Some(eb) = else_block {
                    self.check_block(eb)?;
                }
                Ok(())
            }

            StmtKind::While { cond, body } => {
                self.expect_bool(cond, "while")?;
                self.check_block(body)
            }

            StmtKind::Return { value } => match (&self.current_ret, value) {
                (None, None) => Ok(()),
                (None, Some(_)) => Err(at(
                    "this function returns nothing, so 'return' can't have a value".to_string(),
                )),
                (Some(_), None) => Err(at("this function must return a value".to_string())),
                (Some(ret), Some(v)) => {
                    let t = self.expr_type(v)?;
                    if t != ret.base {
                        return Err(format!(
                            "line {}, col {}: this function returns {}, but this value is {}",
                            v.line,
                            v.col,
                            ret.base.name(),
                            t.name()
                        ));
                    }
                    Ok(())
                }
            },

            StmtKind::Call(expr) => {
                if let ExprKind::Call { name, args } = &expr.kind {
                    self.call_type(name, args, expr)?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    // Helper: lex + parse + resolve a type written as source text.
    fn check(src: &str) -> Result<Ty, String> {
        let tokens = Lexer::new(src).tokenize()?;
        let ty = Parser::new(tokens).parse_type()?;
        resolve_type(&ty)
    }

    #[test]
    fn plain_types() {
        for t in ["int", "float", "bool", "text"] {
            assert!(check(t).is_ok(), "{} should be valid", t);
        }
    }

    #[test]
    fn good_guards() {
        for t in [
            "int[0..120]",
            "int[1..]",
            "int[..9]",
            "text[1..40]",
            "float[0.0..1.0]",
            "float[0..1]",
        ] {
            assert!(check(t).is_ok(), "{} should be valid", t);
        }
    }

    #[test]
    fn unknown_type_is_rejected() {
        assert!(check("number").is_err());
    }

    #[test]
    fn bool_cannot_have_a_guard() {
        assert!(check("bool[0..1]").is_err());
    }

    #[test]
    fn int_needs_whole_bounds() {
        assert!(check("int[0.5..2]").is_err());
    }

    #[test]
    fn bounds_must_be_in_order() {
        assert!(check("int[10..5]").is_err());
    }

    #[test]
    fn text_length_cannot_be_negative() {
        assert!(check("text[-1..5]").is_err());
    }

    // A checker that already knows a few variables and functions.
    fn test_checker() -> Checker {
        let mut c = Checker::new();
        let plain = |base| Ty { base, guard: None };
        c.declare("n", plain(Base::Int), true);
        c.declare("x", plain(Base::Float), true);
        c.declare("s", plain(Base::Text), true);
        c.declare("ok", plain(Base::Bool), true);
        c.add_function(
            "add",
            FuncSig {
                params: vec![plain(Base::Int), plain(Base::Int)],
                ret: Some(plain(Base::Int)),
            },
        );
        c.add_function(
            "hello",
            FuncSig {
                params: vec![plain(Base::Text)],
                ret: None,
            },
        );
        c
    }

    fn type_of(src: &str) -> Result<Base, String> {
        let tokens = Lexer::new(src).tokenize()?;
        let expr = Parser::new(tokens).parse_expr()?;
        test_checker().expr_type(&expr)
    }

    #[test]
    fn arithmetic_types() {
        assert_eq!(type_of("1 + 2"), Ok(Base::Int));
        assert_eq!(type_of("1.5 * x"), Ok(Base::Float));
        assert_eq!(type_of("7 / 2"), Ok(Base::Float));
        assert_eq!(type_of("7 div 2"), Ok(Base::Int));
        assert_eq!(type_of("n mod 2"), Ok(Base::Int));
        assert_eq!(type_of("2 ^ 10"), Ok(Base::Int));
        assert_eq!(type_of("-n"), Ok(Base::Int));
    }

    #[test]
    fn no_implicit_conversions() {
        assert!(type_of("1 + 2.5").is_err());
        assert!(type_of("n * x").is_err());
        assert!(type_of("2.5 div 2").is_err());
    }

    #[test]
    fn text_rules() {
        assert_eq!(type_of(r#""a" ++ "b""#), Ok(Base::Text));
        assert_eq!(type_of(r#"str(n) ++ "!""#), Ok(Base::Text));
        assert!(type_of(r#""a" + "b""#).is_err());
        assert!(type_of(r#""a" ++ 5"#).is_err());
    }

    #[test]
    fn logic_rules() {
        assert_eq!(type_of("not ok and ok"), Ok(Base::Bool));
        assert_eq!(type_of("n > 1 or ok"), Ok(Base::Bool));
        assert!(type_of("not n").is_err());
        assert!(type_of("n and ok").is_err());
    }

    #[test]
    fn comparison_rules() {
        assert_eq!(type_of("1 <= n <= 10"), Ok(Base::Bool));
        assert_eq!(type_of("ok == ok"), Ok(Base::Bool));
        assert!(type_of("n == x").is_err());
        assert!(type_of("ok < ok").is_err());
        assert!(type_of(r#"s < "b""#).is_err());
    }

    #[test]
    fn calls_and_conversions() {
        assert_eq!(type_of("float(n) / x"), Ok(Base::Float));
        assert_eq!(type_of("int(x)"), Ok(Base::Int));
        assert_eq!(type_of("add(1, 2)"), Ok(Base::Int));
        assert!(type_of("add(1)").is_err());
        assert!(type_of(r#"add(1, "a")"#).is_err());
        assert!(type_of(r#"hello("hi")"#).is_err()); // returns nothing
        assert!(type_of("float(s)").is_err());
        assert!(type_of("nope(1)").is_err());
    }

    #[test]
    fn unknown_variable() {
        assert!(type_of("ghost + 1").is_err());
    }

    // Not a real test: prints the messages so you can judge them.
    // Run with: cargo test show_messages -- --nocapture
    #[test]
    fn show_messages() {
        for src in [
            "1 + 2.5",
            r#""a" + "b""#,
            "not n",
            "n == x",
            "add(1)",
            "ghost + 1",
        ] {
            println!("{:<12} =>  {}", src, type_of(src).unwrap_err());
        }
    }

    // Parse and check a list of statements, one after another.
    fn check_stmts(src: &str, ret: Option<Ty>) -> Result<(), String> {
        let tokens = Lexer::new(src).tokenize()?;
        let mut parser = Parser::new(tokens);
        let mut c = test_checker();
        c.set_return(ret);
        while !parser.at_end() {
            let stmt = parser.parse_stmt()?;
            c.check_stmt(&stmt)?;
        }
        Ok(())
    }

    #[test]
    fn declarations() {
        assert!(check_stmts("fix a = 5\nset b: float = 2.5\nset c: int[0..9] = 3", None).is_ok());
        assert!(check_stmts("fix a = 5\nfix a = 6", None).is_err()); // declared twice
        assert!(check_stmts("set b: float = 5", None).is_err()); // int into float
        assert!(check_stmts("set t: nonsense = 5", None).is_err()); // unknown type
        assert!(check_stmts("set y = y + 1", None).is_err()); // y doesn't exist yet
    }

    #[test]
    fn assignment_rules() {
        assert!(check_stmts("n = n + 1", None).is_ok());
        assert!(check_stmts("set k = 1\nk = 2", None).is_ok());
        assert!(check_stmts("fix k = 1\nk = 2", None).is_err()); // fix is locked
        assert!(check_stmts(r#"n = "hi""#, None).is_err()); // wrong type
        assert!(check_stmts("ghost = 1", None).is_err()); // unknown variable
    }

    #[test]
    fn input_and_output() {
        assert!(
            check_stmts(
                "input age: int[0..120] <- \"Age? \"\noutput <- \"Age: \" ++ str(age)",
                None
            )
            .is_ok()
        );
        assert!(check_stmts("input a: int <- 5", None).is_err()); // prompt must be text
        assert!(check_stmts(r#"output <- "Total: " ++ n"#, None).is_err()); // forgot str()
        assert!(check_stmts("output <- n", None).is_ok());
        assert!(check_stmts("input a: int <- \"A? \"\na = 3", None).is_err()); // input is locked
    }

    #[test]
    fn control_flow() {
        assert!(check_stmts("if n > 1 { output <- n } else { output <- s }", None).is_ok());
        assert!(check_stmts("if n { output <- n }", None).is_err()); // not a bool
        assert!(check_stmts("while ok { n = n + 1 }", None).is_ok());
        // a name declared inside a block is gone after it
        assert!(check_stmts("if ok { fix inner = 1 }\noutput <- inner", None).is_err());
    }

    #[test]
    fn return_rules() {
        let int_ret = Some(Ty {
            base: Base::Int,
            guard: None,
        });
        assert!(check_stmts("if ok { return n }", int_ret.clone()).is_ok());
        assert!(check_stmts("if ok { return }", int_ret.clone()).is_err()); // must give a value
        assert!(check_stmts(r#"if ok { return "a" }"#, int_ret).is_err()); // wrong type
        assert!(check_stmts("if ok { return }", None).is_ok());
        assert!(check_stmts("if ok { return 1 }", None).is_err()); // returns nothing
    }

    #[test]
    fn call_statements() {
        assert!(check_stmts(r#"hello("hi")"#, None).is_ok()); // void call is fine alone
        assert!(check_stmts("add(1, 2)", None).is_ok()); // result is simply ignored
        assert!(check_stmts("hello(5)", None).is_err());
    }
}
