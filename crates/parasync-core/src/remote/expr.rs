//! Small expression language used by repository configs.
//!
//! Syntax follows the familiar `expr-eval` style so existing configs keep
//! working: `'a' || b` concatenates, `case(...)`, `map(getFn('x'), list)`,
//! member access (`song.id`, `list[0]`), arithmetic, comparisons,
//! `and`/`or`/`not` and the ternary operator.

use anyhow::{anyhow, bail, Result};
use serde_json::{Map, Number, Value};
use std::rc::Rc;

type Func = Rc<dyn Fn(&[Val]) -> Result<Val>>;

/// Runtime value: JSON data or a function (for `map(getFn('x'), ...)`).
#[derive(Clone)]
pub enum Val {
    Data(Value),
    Func(Func),
}

impl Val {
    fn data(self) -> Result<Value> {
        match self {
            Val::Data(v) => Ok(v),
            Val::Func(_) => bail!("expected a value, got a function"),
        }
    }
}

impl From<Value> for Val {
    fn from(v: Value) -> Self {
        Val::Data(v)
    }
}

/// Parses and evaluates `source` with the given variables.
pub fn eval(source: &str, vars: &Map<String, Value>) -> Result<Value> {
    let tokens = tokenize(source)?;
    let mut parser = Parser { tokens, pos: 0 };
    let ast = parser.expression()?;
    if parser.pos < parser.tokens.len() {
        bail!("unexpected `{}`", parser.tokens[parser.pos]);
    }
    evaluate(&ast, vars)?.data()
}

// ── Tokenizer ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
}

impl std::fmt::Display for Tok {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tok::Num(n) => write!(f, "{n}"),
            Tok::Str(s) => write!(f, "'{s}'"),
            Tok::Ident(s) => write!(f, "{s}"),
            Tok::Op(s) => write!(f, "{s}"),
        }
    }
}

const OPS: &[&str] = &[
    "||", "==", "!=", "<=", ">=", "&&", "(", ")", "[", "]", ",", ".", "?", ":", "+", "-", "*", "/", "%", "^", "<", ">",
    "!",
];

fn tokenize(src: &str) -> Result<Vec<Tok>> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            out.push(Tok::Num(text.parse().map_err(|_| anyhow!("bad number `{text}`"))?));
        } else if c == '\'' || c == '"' {
            i += 1;
            let mut s = String::new();
            loop {
                let Some(&ch) = chars.get(i) else { bail!("unterminated string") };
                i += 1;
                match ch {
                    '\\' => {
                        let esc = *chars.get(i).ok_or_else(|| anyhow!("bad escape"))?;
                        i += 1;
                        s.push(match esc {
                            'n' => '\n',
                            't' => '\t',
                            other => other,
                        });
                    }
                    ch if ch == c => break,
                    ch => s.push(ch),
                }
            }
            out.push(Tok::Str(s));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                i += 1;
            }
            out.push(Tok::Ident(chars[start..i].iter().collect()));
        } else {
            let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let op =
                OPS.iter().find(|op| rest.starts_with(**op)).ok_or_else(|| anyhow!("unexpected character `{c}`"))?;
            i += op.len();
            out.push(Tok::Op(op));
        }
    }
    Ok(out)
}

// ── Parser ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum Ast {
    Lit(Value),
    Var(String),
    Array(Vec<Ast>),
    Member(Box<Ast>, Box<Ast>),
    Call(Box<Ast>, Vec<Ast>),
    Unary(&'static str, Box<Ast>),
    Binary(&'static str, Box<Ast>, Box<Ast>),
    And(Box<Ast>, Box<Ast>),
    Or(Box<Ast>, Box<Ast>),
    Cond(Box<Ast>, Box<Ast>, Box<Ast>),
}

struct Parser {
    tokens: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Op(o)) if *o == op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_word(&mut self, word: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Ident(w)) if w == word) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, op: &str) -> Result<()> {
        if self.eat_op(op) {
            Ok(())
        } else {
            bail!("expected `{op}`, found {}", self.peek().map_or("end of input".into(), |t| format!("`{t}`")))
        }
    }

    fn expression(&mut self) -> Result<Ast> {
        let cond = self.or()?;
        if self.eat_op("?") {
            let yes = self.expression()?;
            self.expect(":")?;
            let no = self.expression()?;
            return Ok(Ast::Cond(Box::new(cond), Box::new(yes), Box::new(no)));
        }
        Ok(cond)
    }

    fn or(&mut self) -> Result<Ast> {
        let mut left = self.and()?;
        while self.eat_word("or") {
            left = Ast::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Ast> {
        let mut left = self.comparison()?;
        while self.eat_word("and") || self.eat_op("&&") {
            left = Ast::And(Box::new(left), Box::new(self.comparison()?));
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Ast> {
        let mut left = self.additive()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op(op @ ("==" | "!=" | "<" | "<=" | ">" | ">="))) => *op,
                _ => return Ok(left),
            };
            self.pos += 1;
            left = Ast::Binary(op, Box::new(left), Box::new(self.additive()?));
        }
    }

    fn additive(&mut self) -> Result<Ast> {
        let mut left = self.term()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op(op @ ("+" | "-" | "||"))) => *op,
                _ => return Ok(left),
            };
            self.pos += 1;
            left = Ast::Binary(op, Box::new(left), Box::new(self.term()?));
        }
    }

    fn term(&mut self) -> Result<Ast> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op(op @ ("*" | "/" | "%"))) => *op,
                _ => return Ok(left),
            };
            self.pos += 1;
            left = Ast::Binary(op, Box::new(left), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Ast> {
        if self.eat_op("-") {
            return Ok(Ast::Unary("-", Box::new(self.unary()?)));
        }
        if self.eat_op("+") {
            return self.unary();
        }
        if self.eat_op("!") || self.eat_word("not") {
            return Ok(Ast::Unary("!", Box::new(self.unary()?)));
        }
        let base = self.postfix()?;
        if self.eat_op("^") {
            return Ok(Ast::Binary("^", Box::new(base), Box::new(self.unary()?)));
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Result<Ast> {
        let mut node = self.primary()?;
        loop {
            if self.eat_op(".") {
                match self.tokens.get(self.pos).cloned() {
                    Some(Tok::Ident(name)) => {
                        self.pos += 1;
                        node = Ast::Member(Box::new(node), Box::new(Ast::Lit(Value::String(name))));
                    }
                    _ => bail!("expected a property name after `.`"),
                }
            } else if self.eat_op("[") {
                let index = self.expression()?;
                self.expect("]")?;
                node = Ast::Member(Box::new(node), Box::new(index));
            } else if self.eat_op("(") {
                let mut args = Vec::new();
                if !self.eat_op(")") {
                    loop {
                        args.push(self.expression()?);
                        if self.eat_op(")") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                node = Ast::Call(Box::new(node), args);
            } else {
                return Ok(node);
            }
        }
    }

    fn primary(&mut self) -> Result<Ast> {
        let tok = self.tokens.get(self.pos).cloned().ok_or_else(|| anyhow!("unexpected end of expression"))?;
        self.pos += 1;
        Ok(match tok {
            Tok::Num(n) => Ast::Lit(number(n)),
            Tok::Str(s) => Ast::Lit(Value::String(s)),
            Tok::Ident(word) => match word.as_str() {
                "true" => Ast::Lit(Value::Bool(true)),
                "false" => Ast::Lit(Value::Bool(false)),
                "null" | "undefined" => Ast::Lit(Value::Null),
                _ => Ast::Var(word),
            },
            Tok::Op("(") => {
                let inner = self.expression()?;
                self.expect(")")?;
                inner
            }
            Tok::Op("[") => {
                let mut items = Vec::new();
                if !self.eat_op("]") {
                    loop {
                        items.push(self.expression()?);
                        if self.eat_op("]") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Ast::Array(items)
            }
            other => bail!("unexpected `{other}`"),
        })
    }
}

// ── Evaluation ───────────────────────────────────────────────────────────────

fn evaluate(ast: &Ast, vars: &Map<String, Value>) -> Result<Val> {
    Ok(match ast {
        Ast::Lit(v) => Val::Data(v.clone()),
        Ast::Var(name) => match vars.get(name) {
            Some(v) => Val::Data(v.clone()),
            None => builtin(name).ok_or_else(|| anyhow!("unknown variable `{name}`"))?,
        },
        Ast::Array(items) => {
            Val::Data(Value::Array(items.iter().map(|i| evaluate(i, vars)?.data()).collect::<Result<_>>()?))
        }
        Ast::Member(obj, key) => {
            let obj = evaluate(obj, vars)?.data()?;
            let key = evaluate(key, vars)?.data()?;
            Val::Data(member(&obj, &key))
        }
        Ast::Call(func, args) => {
            let Val::Func(f) = evaluate(func, vars)? else { bail!("value is not a function") };
            let args = args.iter().map(|a| evaluate(a, vars)).collect::<Result<Vec<_>>>()?;
            f(&args)?
        }
        Ast::Unary(op, inner) => {
            let v = evaluate(inner, vars)?.data()?;
            Val::Data(match *op {
                "-" => number(-to_number(&v)),
                _ => Value::Bool(!truthy(&v)),
            })
        }
        Ast::And(a, b) => {
            let a = evaluate(a, vars)?.data()?;
            if !truthy(&a) {
                Val::Data(a)
            } else {
                evaluate(b, vars)?
            }
        }
        Ast::Or(a, b) => {
            let a = evaluate(a, vars)?.data()?;
            if truthy(&a) {
                Val::Data(a)
            } else {
                evaluate(b, vars)?
            }
        }
        Ast::Cond(c, yes, no) => {
            if truthy(&evaluate(c, vars)?.data()?) {
                evaluate(yes, vars)?
            } else {
                evaluate(no, vars)?
            }
        }
        Ast::Binary(op, a, b) => {
            let a = evaluate(a, vars)?.data()?;
            let b = evaluate(b, vars)?.data()?;
            Val::Data(binary(op, &a, &b))
        }
    })
}

fn binary(op: &str, a: &Value, b: &Value) -> Value {
    match op {
        "||" => match (a, b) {
            (Value::Array(x), Value::Array(y)) => Value::Array(x.iter().chain(y).cloned().collect()),
            _ => Value::String(to_text(a) + &to_text(b)),
        },
        "+" if a.is_string() || b.is_string() => Value::String(to_text(a) + &to_text(b)),
        "+" => number(to_number(a) + to_number(b)),
        "-" => number(to_number(a) - to_number(b)),
        "*" => number(to_number(a) * to_number(b)),
        "/" => number(to_number(a) / to_number(b)),
        "%" => number(to_number(a) % to_number(b)),
        "^" => number(to_number(a).powf(to_number(b))),
        "==" => Value::Bool(loose_eq(a, b)),
        "!=" => Value::Bool(!loose_eq(a, b)),
        _ => {
            let ordering = match (a, b) {
                (Value::String(x), Value::String(y)) => x.partial_cmp(y),
                _ => to_number(a).partial_cmp(&to_number(b)),
            };
            Value::Bool(match (op, ordering) {
                ("<", Some(o)) => o.is_lt(),
                ("<=", Some(o)) => o.is_le(),
                (">", Some(o)) => o.is_gt(),
                (">=", Some(o)) => o.is_ge(),
                _ => false,
            })
        }
    }
}

fn member(obj: &Value, key: &Value) -> Value {
    match (obj, key) {
        (Value::Object(map), key) => map.get(&to_text(key)).cloned().unwrap_or(Value::Null),
        (Value::Array(items), Value::String(s)) if s == "length" => number(items.len() as f64),
        (Value::String(s), Value::String(k)) if k == "length" => number(s.chars().count() as f64),
        (Value::Array(items), key) => items.get(to_number(key) as usize).cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

fn loose_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), _) | (_, Value::Number(_)) => to_number(a) == to_number(b),
        _ => a == b,
    }
}

/// JSON number (integers stay integers so URLs read `20`, not `20.0`).
fn number(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15 {
        Value::Number(Number::from(n as i64))
    } else {
        Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

pub fn to_number(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(f64::NAN),
        Value::Bool(b) => *b as u8 as f64,
        _ => 0.0,
    }
}

/// String form used for concatenation; `null` becomes an empty string.
pub fn to_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(to_text).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn func(f: impl Fn(&[Val]) -> Result<Val> + 'static) -> Val {
    Val::Func(Rc::new(f))
}

fn arg(args: &[Val], i: usize) -> Result<Value> {
    args.get(i).cloned().map_or(Ok(Value::Null), Val::data)
}

fn call(f: &Val, args: &[Val]) -> Result<Value> {
    match f {
        Val::Func(f) => f(args)?.data(),
        Val::Data(_) => bail!("expected a function"),
    }
}

fn list(v: Value) -> Vec<Value> {
    match v {
        Value::Array(items) => items,
        Value::Null => Vec::new(),
        other => vec![other],
    }
}

fn case_lookup(value: &Value, keys: &Value, values: &Value, fallback: Option<Value>) -> Value {
    let keys = keys.as_array().cloned().unwrap_or_default();
    let values = values.as_array().cloned().unwrap_or_default();
    match keys.iter().position(|k| loose_eq(k, value)) {
        Some(i) => values.get(i).cloned().unwrap_or(Value::Null),
        None => fallback.unwrap_or_else(|| value.clone()),
    }
}

fn math(f: fn(f64) -> f64) -> Val {
    func(move |a| Ok(Val::Data(number(f(to_number(&arg(a, 0)?))))))
}

fn builtin(name: &str) -> Option<Val> {
    Some(match name {
        "encodeURIComponent" => func(|a| Ok(Val::Data(Value::String(encode_uri_component(&to_text(&arg(a, 0)?)))))),
        "case" => func(|a| {
            let fallback = if a.len() > 3 { Some(arg(a, 3)?) } else { None };
            Ok(Val::Data(case_lookup(&arg(a, 0)?, &arg(a, 1)?, &arg(a, 2)?, fallback)))
        }),
        "caseFn" => func(|a| {
            let (keys, values) = (arg(a, 0)?, arg(a, 1)?);
            let fallback = if a.len() > 2 { Some(arg(a, 2)?) } else { None };
            Ok(func(move |x| Ok(Val::Data(case_lookup(&arg(x, 0)?, &keys, &values, fallback.clone())))))
        }),
        "get" => func(|a| Ok(Val::Data(member(&arg(a, 0)?, &arg(a, 1)?)))),
        "getFn" => func(|a| {
            let key = arg(a, 0)?;
            Ok(func(move |x| Ok(Val::Data(member(&arg(x, 0)?, &key)))))
        }),
        "map" => func(|a| {
            let f = a.first().cloned().ok_or_else(|| anyhow!("map(f, list)"))?;
            let items = list(arg(a, 1)?);
            let out = items
                .into_iter()
                .enumerate()
                .map(|(i, v)| call(&f, &[Val::Data(v), Val::Data(number(i as f64))]))
                .collect::<Result<_>>()?;
            Ok(Val::Data(Value::Array(out)))
        }),
        "filter" => func(|a| {
            let f = a.first().cloned().ok_or_else(|| anyhow!("filter(f, list)"))?;
            let mut out = Vec::new();
            for v in list(arg(a, 1)?) {
                if truthy(&call(&f, &[Val::Data(v.clone())])?) {
                    out.push(v);
                }
            }
            Ok(Val::Data(Value::Array(out)))
        }),
        "join" => func(|a| {
            let sep = to_text(&arg(a, 0)?);
            let items: Vec<String> = list(arg(a, 1)?).iter().map(to_text).collect();
            Ok(Val::Data(Value::String(items.join(&sep))))
        }),
        "indexOf" => func(|a| {
            let target = arg(a, 0)?;
            let pos = list(arg(a, 1)?).iter().position(|v| loose_eq(v, &target));
            Ok(Val::Data(number(pos.map_or(-1.0, |p| p as f64))))
        }),
        "coalesce" => func(|a| {
            for v in a {
                let v = v.clone().data()?;
                if !v.is_null() {
                    return Ok(Val::Data(v));
                }
            }
            Ok(Val::Data(Value::Null))
        }),
        "if" => func(|a| Ok(Val::Data(if truthy(&arg(a, 0)?) { arg(a, 1)? } else { arg(a, 2)? }))),
        "length" => func(|a| {
            Ok(Val::Data(number(match arg(a, 0)? {
                Value::Array(v) => v.len() as f64,
                Value::String(s) => s.chars().count() as f64,
                _ => 0.0,
            })))
        }),
        "lower" => func(|a| Ok(Val::Data(Value::String(to_text(&arg(a, 0)?).to_lowercase())))),
        "upper" => func(|a| Ok(Val::Data(Value::String(to_text(&arg(a, 0)?).to_uppercase())))),
        "string" => func(|a| Ok(Val::Data(Value::String(to_text(&arg(a, 0)?))))),
        "number" => func(|a| Ok(Val::Data(number(to_number(&arg(a, 0)?))))),
        "min" => func(|a| {
            Ok(Val::Data(number(
                a.iter().filter_map(|v| v.clone().data().ok()).map(|v| to_number(&v)).fold(f64::INFINITY, f64::min),
            )))
        }),
        "max" => func(|a| {
            Ok(Val::Data(number(
                a.iter().filter_map(|v| v.clone().data().ok()).map(|v| to_number(&v)).fold(f64::NEG_INFINITY, f64::max),
            )))
        }),
        "floor" => math(f64::floor),
        "ceil" => math(f64::ceil),
        "round" => math(f64::round),
        "abs" => math(f64::abs),
        _ => return None,
    })
}

pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(src: &str, vars: Value) -> Value {
        eval(src, vars.as_object().unwrap()).unwrap()
    }

    #[test]
    fn concatenation_and_arithmetic() {
        let v = run(
            "'a=' || encodeURIComponent(q) || '&o=' || ((page - 1) * size)",
            json!({"q": "a b&c", "page": 3, "size": 20}),
        );
        assert_eq!(v, json!("a=a%20b%26c&o=40"));
        assert_eq!(run("1 + 2 * 3 ^ 2", json!({})), json!(19));
        assert_eq!(run("'x' + 1", json!({})), json!("x1"));
    }

    #[test]
    fn functions_members_and_conditionals() {
        let song = json!({"song": {"id": "M1", "d": [{"n": "Easy"}, {"n": "Hard"}], "author": null, "art": "a b.png"}});
        assert_eq!(run("map(getFn('n'), song.d)", song.clone()), json!(["Easy", "Hard"]));
        assert_eq!(run("song.d[1].n", song.clone()), json!("Hard"));
        assert_eq!(run("coalesce(song.author, 'anon')", song.clone()), json!("anon"));
        assert_eq!(run("song.art ? 'u/' || encodeURIComponent(song.art) : ''", song.clone()), json!("u/a%20b.png"));
        assert_eq!(run("song.missing ? 1 : 2", song), json!(2));
        assert_eq!(run("case('title', ['uploadedAt', 'title'], ['date', 'name'])", json!({})), json!("name"));
        assert_eq!(run("case('zzz', ['a'], ['b'], 'fb')", json!({})), json!("fb"));
        assert_eq!(run("map(caseFn(['a'], ['A']), ['a', 'b'])", json!({})), json!(["A", "b"]));
        assert_eq!(run("not (1 > 2) and 'x' == 'x'", json!({})), json!(true));
    }

    #[test]
    fn reports_errors() {
        assert!(eval("foo(", &Map::new()).is_err());
        assert!(eval("unknownVar", &Map::new()).is_err());
    }
}
