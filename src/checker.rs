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

    // Works out the type of an expression and records it on the node,
    // so the code generator can read it later.
    pub fn expr_type(&self, e: &Expr) -> Result<Base, String> {
        let b = self.expr_type_inner(e)?;
        e.base.set(Some(b));
        Ok(b)
    }

    // The base type of an expression, or a helpful error.
    fn expr_type_inner(&self, e: &Expr) -> Result<Base, String> {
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
            check_guard(param, arg, &format!("parameter {} of '{}'", i + 1, name))?;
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

    // Names can't be reused while an earlier one is still in scope (no shadowing).
    fn declared_here(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.contains_key(name))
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
                check_guard(&var_ty, value, &format!("the type of '{}'", name))?;
                self.declare(name, var_ty, mutable);
                Ok(())
            }

            StmtKind::Assign { name, value } => {
                let (var_ty, mutable) = match self.lookup(name) {
                    Some(v) => (v.ty.clone(), v.mutable),
                    None => return Err(at(format!("unknown variable '{}'", name))),
                };
                if !mutable {
                    return Err(at(format!(
                        "'{}' is locked, it can't be reassigned (declare it with set to allow that)",
                        name
                    )));
                }
                let value_base = self.expr_type(value)?;
                if value_base != var_ty.base {
                    return Err(format!(
                        "line {}, col {}: can't put a {} into '{}', which is {}",
                        value.line,
                        value.col,
                        value_base.name(),
                        name,
                        var_ty.base.name()
                    ));
                }
                check_guard(&var_ty, value, &format!("the type of '{}'", name))?;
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
                    check_guard(ret, v, "the return type of this function")?;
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

// Does this list of statements always end in a return?
// (A `while` never counts, since its body might not run.)
fn always_returns(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt {
            kind: StmtKind::Return { .. },
            ..
        }) => true,
        Some(Stmt {
            kind:
                StmtKind::If {
                    then_block,
                    else_block: Some(eb),
                    ..
                },
            ..
        }) => always_returns(then_block) && always_returns(eb),
        _ => false,
    }
}

impl Checker {
    pub fn check_program(&mut self, prog: &Program) -> Result<(), String> {
        // 1. Register every signature first, so call order doesn't matter.
        for f in &prog.functions {
            let at = |msg: String| format!("line {}, col {}: {}", f.line, f.col, msg);

            if matches!(f.name.as_str(), "int" | "float" | "str") {
                return Err(at(format!(
                    "'{}' is a built-in conversion and can't be redefined",
                    f.name
                )));
            }
            if self.functions.contains_key(&f.name) {
                return Err(at(format!("function '{}' is defined twice", f.name)));
            }

            let mut params = Vec::new();
            for (i, param) in f.params.iter().enumerate() {
                if f.params[..i].iter().any(|q| q.name == param.name) {
                    return Err(at(format!("parameter '{}' appears twice", param.name)));
                }
                params.push(resolve_type(&param.ty)?);
            }
            let ret = match &f.ret {
                Some(t) => Some(resolve_type(t)?),
                None => None,
            };
            self.add_function(&f.name, FuncSig { params, ret });
        }

        // 2. Globals, in the order they're written.
        for g in &prog.globals {
            self.check_stmt(g)?;
        }

        // 3. Function bodies.
        for f in &prog.functions {
            let sig = self.functions.get(&f.name).cloned().unwrap();
            self.set_return(sig.ret.clone());

            self.push_scope();
            for (param, ty) in f.params.iter().zip(&sig.params) {
                if self.declared_here(&param.name) {
                    return Err(format!(
                        "line {}, col {}: parameter '{}' reuses the name of a global variable",
                        f.line, f.col, param.name
                    ));
                }
                self.declare(&param.name, ty.clone(), false); // parameters are locked
            }
            for st in &f.body {
                self.check_stmt(st)?;
            }
            self.pop_scope();

            if sig.ret.is_some() && !always_returns(&f.body) {
                return Err(format!(
                    "line {}, col {}: function '{}' must return a value on every path",
                    f.line, f.col, f.name
                ));
            }
        }

        // 4. main is required, and it returns nothing.
        self.set_return(None);
        match &prog.main {
            Some(body) => self.check_block(body)?,
            None => return Err("the program needs a main { } block".to_string()),
        }

        Ok(())
    }
}

// A value known at compile time.
#[derive(Debug, Clone, PartialEq)]
pub enum Const {
    Int(i64),
    Float(f64),
    Text(String),
}

// The compile-time value of an expression, if it's built only from literals.
pub fn const_value(e: &Expr) -> Option<Const> {
    match &e.kind {
        ExprKind::Int(n) => Some(Const::Int(*n)),
        ExprKind::Float(f) => Some(Const::Float(*f)),
        ExprKind::Text(s) => Some(Const::Text(s.clone())),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => match const_value(expr)? {
            Const::Int(n) => Some(Const::Int(n.checked_neg()?)),
            Const::Float(f) => Some(Const::Float(-f)),
            _ => None,
        },
        ExprKind::Binary { op, left, right } => {
            let l = const_value(left)?;
            let r = const_value(right)?;
            match (op, l, r) {
                (BinaryOp::Add, Const::Int(a), Const::Int(b)) => a.checked_add(b).map(Const::Int),
                (BinaryOp::Sub, Const::Int(a), Const::Int(b)) => a.checked_sub(b).map(Const::Int),
                (BinaryOp::Mul, Const::Int(a), Const::Int(b)) => a.checked_mul(b).map(Const::Int),
                (BinaryOp::Add, Const::Float(a), Const::Float(b)) => Some(Const::Float(a + b)),
                (BinaryOp::Sub, Const::Float(a), Const::Float(b)) => Some(Const::Float(a - b)),
                (BinaryOp::Mul, Const::Float(a), Const::Float(b)) => Some(Const::Float(a * b)),
                (BinaryOp::Concat, Const::Text(a), Const::Text(b)) => Some(Const::Text(a + &b)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn bound_string(b: &Option<Bound>) -> String {
    match b {
        None => String::new(),
        Some(Bound::Int(n)) => n.to_string(),
        Some(Bound::Float(f)) => format!("{:?}", f),
    }
}

// A type written the way you'd write it in source: int[0..120]
pub fn ty_string(t: &Ty) -> String {
    match &t.guard {
        None => t.base.name().to_string(),
        Some(g) => format!(
            "{}[{}..{}]",
            t.base.name(),
            bound_string(&g.low),
            bound_string(&g.high)
        ),
    }
}

// If the value is known at compile time, make sure it fits the guard.
// A value only known at runtime passes here; the generated code will check it.
fn check_guard(ty: &Ty, e: &Expr, what: &str) -> Result<(), String> {
    let guard = match &ty.guard {
        Some(g) => g,
        None => return Ok(()),
    };
    let c = match const_value(e) {
        Some(c) => c,
        None => return Ok(()),
    };

    // For text, the guard is about the length.
    let value = match &c {
        Const::Int(n) => *n as f64,
        Const::Float(f) => *f,
        Const::Text(s) => s.chars().count() as f64,
    };
    let shown = match &c {
        Const::Int(n) => n.to_string(),
        Const::Float(f) => format!("{:?}", f),
        Const::Text(s) => format!("a text of length {}", s.chars().count()),
    };

    let too_low = guard.low.as_ref().is_some_and(|b| value < bound_value(b));
    let too_high = guard.high.as_ref().is_some_and(|b| value > bound_value(b));
    if too_low || too_high {
        return Err(format!(
            "line {}, col {}: {} doesn't fit {}, {}",
            e.line,
            e.col,
            shown,
            ty_string(ty),
            what
        ));
    }
    Ok(())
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

    fn check_program_src(src: &str) -> Result<(), String> {
        let tokens = Lexer::new(src).tokenize()?;
        let program = Parser::new(tokens).parse_program()?;
        Checker::new().check_program(&program)
    }

    #[test]
    fn good_program() {
        let src = r#"
fix pi = 3.14159

fun percent(part: int[0..], whole: int[1..]) -> float[0.0..100.0] {
    return float(part) / float(whole) * 100.0
}

fun greet(name: text) {
    output <- "Hello, " ++ name
}

main {
    input got: int[0..] <- "Questions right? "
    input total: int[1..] <- "Out of? "
    greet("friend")
    output <- "Score: " ++ str(percent(got, total)) ++ "%"
}
"#;
        assert!(check_program_src(src).is_ok());
    }

    #[test]
    fn call_before_definition() {
        let src = "main { output <- str(double(4)) }\nfun double(n: int) -> int { return n * 2 }";
        assert!(check_program_src(src).is_ok());
    }

    #[test]
    fn needs_main() {
        assert!(check_program_src("fun f() { }").is_err());
    }

    #[test]
    fn bad_function_definitions() {
        let twice = "fun f() { }\nfun f() { }\nmain { }";
        assert!(check_program_src(twice).is_err());
        let builtin = "fun str(a: int) -> text { return \"x\" }\nmain { }";
        assert!(check_program_src(builtin).is_err());
        let dup_param = "fun f(a: int, a: int) { }\nmain { }";
        assert!(check_program_src(dup_param).is_err());
    }

    #[test]
    fn parameters_are_locked_and_scoped() {
        assert!(check_program_src("fun f(a: int) { a = 2 }\nmain { }").is_err());
        assert!(check_program_src("fun f(a: int) { fix a = 1 }\nmain { }").is_err());
    }

    #[test]
    fn return_on_every_path() {
        let missing = "fun f(a: int) -> int { if a > 1 { return 1 } }\nmain { }";
        assert!(check_program_src(missing).is_err());
        let both = "fun f(a: int) -> int { if a > 1 { return 1 } else { return 2 } }\nmain { }";
        assert!(check_program_src(both).is_ok());
        let plain = "fun f(a: int) -> int { return a }\nmain { }";
        assert!(check_program_src(plain).is_ok());
    }

    #[test]
    fn globals_visible_in_functions() {
        let src = "set counter = 0\nfun bump() { counter = counter + 1 }\nmain { bump() }";
        assert!(check_program_src(src).is_ok());
    }

    #[test]
    fn main_cannot_return_a_value() {
        assert!(check_program_src("main { return 1 }").is_err());
    }

    #[test]
    fn hello_needs_str() {
        let bad = r#"
fun add(a: int[0..], b: int[0..]) -> int[0..] { return a + b }
main {
    input num1: int[0..] <- "First? "
    fix num2: int[0..] = 3
    set total = add(num1, num2)
    output <- "Total: " ++ total
}"#;
        assert!(check_program_src(bad).is_err());
        let good = bad.replace("++ total", "++ str(total)");
        assert!(check_program_src(&good).is_ok());
    }

    #[test]
    fn guards_on_declarations_and_assignments() {
        assert!(check_stmts("set age: int[0..120] = 500", None).is_err());
        assert!(check_stmts("set age: int[0..120] = 120", None).is_ok()); // edge is fine
        assert!(check_stmts("set age: int[0..120] = -1", None).is_err());
        assert!(check_stmts("set h: float[0.0..1.0] = 1.5", None).is_err());
        assert!(check_stmts(r#"fix w: text[1..5] = "toolong""#, None).is_err());
        assert!(check_stmts(r#"fix w: text[1..5] = "abc""#, None).is_ok());
        assert!(check_stmts(r#"fix w: text[1..5] = "" "#, None).is_err()); // too short
        assert!(check_stmts("set a: int[0..10] = 5 * 3", None).is_err()); // folded: 15
        assert!(check_stmts("set a: int[0..10] = 5 + 3", None).is_ok()); // folded: 8
        assert!(check_stmts("set k: int[0..10] = 5\nk = 11", None).is_err());
        assert!(check_stmts("set k: int[0..10] = 5\nk = 10", None).is_ok());
    }

    #[test]
    fn guards_on_arguments_and_returns() {
        let prog = |body: &str| {
            format!(
                "fun percent(part: int[0..], whole: int[1..]) -> float[0.0..100.0] {{ return float(part) / float(whole) * 100.0 }}\nmain {{ {} }}",
                body
            )
        };
        assert!(check_program_src(&prog("output <- str(percent(3, 0))")).is_err());
        assert!(check_program_src(&prog("output <- str(percent(-1, 4))")).is_err());
        assert!(check_program_src(&prog("output <- str(percent(3, 4))")).is_ok());

        assert!(check_program_src("fun f() -> int[0..9] { return 10 }\nmain { }").is_err());
        assert!(check_program_src("fun f() -> int[0..9] { return 9 }\nmain { }").is_ok());
    }

    #[test]
    fn unknown_values_are_left_for_runtime() {
        // n is only known at runtime, so the compiler can't reject these.
        assert!(check_stmts("set a: int[0..10] = n", None).is_ok());
        assert!(check_stmts("set a: int[0..10] = 5\na = n * 100", None).is_ok());
    }

    // Prints the messages so you can judge them: cargo test show_guard_messages -- --nocapture
    #[test]
    fn show_guard_messages() {
        for src in [
            "set age: int[0..120] = 500",
            "set h: float[0.0..1.0] = 1.5",
            "fix w: text[1..5] = \"toolong\"",
        ] {
            println!("{}  =>  {}", src, check_stmts(src, None).unwrap_err());
        }
    }

    #[test]
    fn types_are_recorded_on_the_tree() {
        let tokens = Lexer::new("float(n) / x").tokenize().unwrap();
        let expr = Parser::new(tokens).parse_expr().unwrap();
        assert_eq!(expr.base.get(), None); // nothing is known before checking
        test_checker().expr_type(&expr).unwrap();
        assert_eq!(expr.base.get(), Some(Base::Float));
        if let ExprKind::Binary { left, .. } = &expr.kind {
            assert_eq!(left.base.get(), Some(Base::Float)); // the float(n) part
        } else {
            panic!("expected a binary expression");
        }
    }

    #[test]
    fn names_cannot_be_reused() {
        // n already exists outside the block
        assert!(check_stmts("if ok { fix n = 1 }", None).is_err());
        // sibling blocks are fine, the first one is gone by then
        assert!(check_stmts("if ok { fix fresh = 1 }\nif ok { fix fresh = 2 }", None).is_ok());
        assert!(check_program_src("set g = 1\nfun f(g: int) { }\nmain { }").is_err());
    }
}
