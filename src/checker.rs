use crate::ast::*;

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
}
