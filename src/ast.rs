// The AST: the tree the parser builds from tokens.

use crate::checker::Base;
use std::cell::Cell;

// A guard's bounds, like the 0 and 120 in int[0..120]. Either side can be open.
#[derive(Debug, Clone, PartialEq)]
pub enum Bound {
    Int(i64),
    Float(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Guard {
    pub low: Option<Bound>,
    pub high: Option<Bound>,
}

// A type with an optional guard: int, int[0..], text[1..40]
#[derive(Debug, Clone, PartialEq)]
pub struct TypeName {
    pub name: String,
    pub guard: Option<Guard>,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UnaryOp {
    Neg, // -x
    Not, // not x
}

#[derive(Debug, Clone, PartialEq)]
pub enum BinaryOp {
    Add,    // +
    Sub,    // -
    Mul,    // *
    Div,    // /
    IntDiv, // div
    Mod,    // mod
    Pow,    // ^
    Concat, // ++
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CompareOp {
    Eq,    // ==
    NotEq, // !=
    Lt,
    Gt,
    LtEq,
    GtEq,
}

// Every expression remembers its position, so the checker can give good error messages.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: usize,
    pub col: usize,
    // Filled in by the checker. The code generator reads it.
    pub base: Cell<Option<Base>>,
}

impl Expr {
    pub fn new(kind: ExprKind, line: usize, col: usize) -> Expr {
        Expr {
            kind,
            line,
            col,
            base: Cell::new(None),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Text(String),
    Bool(bool),
    Var(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    // Chained comparison: 1 <= n <= 10  =>  first = 1, rest = [(<=, n), (<=, 10)]
    Compare {
        first: Box<Expr>,
        rest: Vec<(CompareOp, Expr)>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    // fix x: int[0..9] = 5      (locked)
    Fix {
        name: String,
        ty: Option<TypeName>,
        value: Expr,
    },
    // set x = 5                 (changeable)
    Set {
        name: String,
        ty: Option<TypeName>,
        value: Expr,
    },
    // x = x + 1
    Assign {
        name: String,
        value: Expr,
    },
    // input n: int[1..10] <- "prompt"
    Input {
        name: String,
        ty: TypeName,
        prompt: Expr,
    },
    // output <- "text"
    Output {
        value: Expr,
    },
    If {
        cond: Expr,
        then_block: Vec<Stmt>,
        else_block: Option<Vec<Stmt>>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    Return {
        value: Option<Expr>,
    },
    // A bare function call used as a statement: greet(name)
    Call(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: TypeName,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Option<TypeName>,
    pub body: Vec<Stmt>,
    pub line: usize,
    pub col: usize,
}

// A whole program: top-level fix/set, functions, and the main block.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub globals: Vec<Stmt>,
    pub functions: Vec<Function>,
    pub main: Option<Vec<Stmt>>,
}
