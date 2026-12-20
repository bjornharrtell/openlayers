//! Expression engine for flat styles (`ol/expr` subset): parses the
//! JSON-like arrays (`["get","name"]`, `["case", ...]`, ...) into an AST
//! and evaluates them against a feature context. Pure; native tested.
//!
//! Typing is light: operators coerce their arguments at evaluation time
//! (number/string/boolean/color/array) and yield `Null` for values that
//! cannot be coerced. Arity and operator names are checked when parsing.
use ol_core::color;
use ol_geom::feature::Id;
use serde_json::{Map, Value};

/// A runtime value. Colors are `[r, g, b, a]` with r/g/b in 0..=255 and
/// `a` in 0..=1 (`NaN` components = the `none` color).
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Num(f64),
    Str(String),
    Bool(bool),
    Color([f64; 4]),
    Arr(Vec<Val>),
}

impl Val {
    pub fn from_json(v: &Value) -> Val {
        match v {
            Value::Number(n) => Val::Num(n.as_f64().unwrap_or(f64::NAN)),
            Value::String(s) => Val::Str(s.clone()),
            Value::Bool(b) => Val::Bool(*b),
            Value::Array(a) => Val::Arr(a.iter().map(Val::from_json).collect()),
            _ => Val::Null,
        }
    }

    pub fn to_num(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            Val::Bool(b) => f64::from(u8::from(*b)),
            Val::Str(s) => s.trim().parse().unwrap_or(f64::NAN),
            _ => f64::NAN,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            Val::Num(n) => *n != 0.0 && !n.is_nan(),
            Val::Str(s) => !s.is_empty(),
            Val::Null => false,
            _ => true,
        }
    }

    /// Color coercion: a color, a CSS string or `[r, g, b(, a)]`.
    pub fn to_color(&self) -> Option<[f64; 4]> {
        match self {
            Val::Color(c) => Some(*c),
            Val::Str(s) => color::from_string(s).ok(),
            Val::Arr(a) if a.len() == 3 || a.len() == 4 => {
                let mut c = [0.0, 0.0, 0.0, 1.0];
                for (i, v) in a.iter().enumerate() {
                    match v {
                        Val::Num(n) => c[i] = *n,
                        _ => return None,
                    }
                }
                Some(c)
            }
            _ => None,
        }
    }

    /// Color for interpolation: only real colors (not strings).
    fn to_color_strict(&self) -> Option<[f64; 4]> {
        match self {
            Val::Color(c) => Some(*c),
            _ => None,
        }
    }

    pub fn to_text(&self) -> String {
        match self {
            Val::Null => String::new(),
            Val::Num(n) => format!("{n}"),
            Val::Str(s) => s.clone(),
            Val::Bool(b) => b.to_string(),
            Val::Color(c) => format!("rgba({},{},{},{})", c[0], c[1], c[2], c[3]),
            Val::Arr(a) => a.iter().map(Val::to_text).collect::<Vec<_>>().join(","),
        }
    }
}

/// Evaluation context.
pub struct Ctx<'a> {
    pub properties: &'a Map<String, Value>,
    pub id: Option<&'a Id>,
    /// `Point`, `LineString`, `Polygon` or "" (see [`simple_geometry_type`]).
    pub geometry_type: &'a str,
    pub resolution: f64,
    pub zoom: f64,
    pub variables: &'a Map<String, Value>,
}

/// `["geometry-type"]` value: `Multi*` collapse to the simple type.
pub fn simple_geometry_type(t: &str) -> &str {
    match t {
        "Point" | "LineString" | "Polygon" => t,
        "MultiPoint" => "Point",
        "MultiLineString" => "LineString",
        "MultiPolygon" => "Polygon",
        "Circle" => "Polygon",
        _ => "",
    }
}

/// Web Mercator zoom for a resolution (256 px tiles).
pub fn zoom_for_resolution(res: f64) -> f64 {
    (156543.033_928_041_f64 / res).log2()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Lit(Val),
    /// Array of expressions (`[1, ["get","x"]]`).
    Arr(Vec<Expr>),
    Get(Vec<Expr>),
    Has(Vec<Expr>),
    Id,
    GeometryType,
    Resolution,
    Zoom,
    Var(String),
    Case(Vec<(Expr, Expr)>, Box<Expr>),
    Match(Box<Expr>, Vec<(Vec<Val>, Expr)>, Box<Expr>),
    /// `base` 1 = linear.
    Interpolate(f64, Box<Expr>, Vec<(f64, Expr)>),
    Step(Box<Expr>, Box<Expr>, Vec<(f64, Expr)>),
    Call(&'static str, Vec<Expr>),
}

/// (name, min args, max args)
const OPS: &[(&str, usize, usize)] = &[
    ("==", 2, 2),
    ("!=", 2, 2),
    ("<", 2, 2),
    ("<=", 2, 2),
    (">", 2, 2),
    (">=", 2, 2),
    ("!", 1, 1),
    ("all", 1, usize::MAX),
    ("any", 1, usize::MAX),
    ("+", 2, usize::MAX),
    ("-", 1, 2),
    ("*", 2, usize::MAX),
    ("/", 2, 2),
    ("%", 2, 2),
    ("^", 2, 2),
    ("abs", 1, 1),
    ("floor", 1, 1),
    ("ceil", 1, 1),
    ("round", 1, 1),
    ("sqrt", 1, 1),
    ("clamp", 3, 3),
    ("between", 3, 3),
    ("min", 1, usize::MAX),
    ("max", 1, usize::MAX),
    ("in", 2, 2),
    ("concat", 1, usize::MAX),
    ("to-string", 1, 1),
    ("to-number", 1, 1),
    ("number-format", 2, 3),
    ("upcase", 1, 1),
    ("downcase", 1, 1),
    ("coalesce", 1, usize::MAX),
    ("color", 3, 4),
    ("string", 1, usize::MAX),
    ("number", 1, usize::MAX),
    ("boolean", 1, usize::MAX),
];

fn lit_color(e: Expr) -> Expr {
    if let Expr::Lit(v @ (Val::Str(_) | Val::Arr(_))) = &e {
        if let Some(c) = v.to_color() {
            return Expr::Lit(Val::Color(c));
        }
    }
    e
}

fn num_lit(v: &Value, what: &str) -> Result<f64, String> {
    v.as_f64()
        .ok_or_else(|| format!("{what} must be a number literal"))
}

pub fn parse(v: &Value) -> Result<Expr, String> {
    match v {
        Value::Array(a) => match a.first() {
            Some(Value::String(op)) => parse_call(op, &a[1..]),
            _ => Ok(fold_arr(Expr::Arr(parse_all(a)?))),
        },
        Value::Object(_) => Err("object literals are not supported in expressions".into()),
        _ => Ok(Expr::Lit(Val::from_json(v))),
    }
}

fn fold_arr(e: Expr) -> Expr {
    if let Expr::Arr(items) = &e {
        if items.iter().all(|i| matches!(i, Expr::Lit(_))) {
            return Expr::Lit(Val::Arr(
                items
                    .iter()
                    .map(|i| match i {
                        Expr::Lit(v) => v.clone(),
                        _ => Val::Null,
                    })
                    .collect(),
            ));
        }
    }
    e
}

fn parse_all(a: &[Value]) -> Result<Vec<Expr>, String> {
    a.iter().map(parse).collect()
}

fn parse_call(op: &str, args: &[Value]) -> Result<Expr, String> {
    match op {
        "literal" => {
            return match args {
                [v] => Ok(Expr::Lit(Val::from_json(v))),
                _ => Err("literal takes one argument".into()),
            }
        }
        "get" | "has" => {
            if args.is_empty() {
                return Err(format!("{op} needs a property name"));
            }
            let a = parse_all(args)?;
            return Ok(if op == "get" {
                Expr::Get(a)
            } else {
                Expr::Has(a)
            });
        }
        "id" => return Ok(Expr::Id),
        "geometry-type" => return Ok(Expr::GeometryType),
        "resolution" => return Ok(Expr::Resolution),
        "zoom" => return Ok(Expr::Zoom),
        "var" => {
            return match args {
                [Value::String(s)] => Ok(Expr::Var(s.clone())),
                _ => Err("var takes a variable name".into()),
            }
        }
        "case" => {
            if args.len() < 3 || args.len().is_multiple_of(2) {
                return Err("case needs condition/output pairs and a fallback".into());
            }
            let mut pairs = Vec::new();
            for c in args[..args.len() - 1].chunks(2) {
                pairs.push((parse(&c[0])?, parse(&c[1])?));
            }
            return Ok(Expr::Case(pairs, Box::new(parse(&args[args.len() - 1])?)));
        }
        "match" => {
            if args.len() < 4 || !args.len().is_multiple_of(2) {
                return Err("match needs input, label/output pairs and a fallback".into());
            }
            let input = parse(&args[0])?;
            let mut arms = Vec::new();
            for c in args[1..args.len() - 1].chunks(2) {
                let labels = match &c[0] {
                    Value::Array(l) => l.iter().map(Val::from_json).collect(),
                    l => vec![Val::from_json(l)],
                };
                arms.push((labels, parse(&c[1])?));
            }
            let fallback = parse(&args[args.len() - 1])?;
            return Ok(Expr::Match(Box::new(input), arms, Box::new(fallback)));
        }
        "interpolate" => {
            if args.len() < 6 || !args.len().is_multiple_of(2) {
                return Err("interpolate needs type, input and at least two stops".into());
            }
            let base = match &args[0] {
                Value::Array(t) => match t.first().and_then(Value::as_str) {
                    Some("linear") => 1.0,
                    Some("exponential") => num_lit(t.get(1).unwrap_or(&Value::Null), "base")?,
                    _ => return Err("interpolate type must be linear or exponential".into()),
                },
                _ => return Err("interpolate type must be an array".into()),
            };
            let input = parse(&args[1])?;
            let mut stops = Vec::new();
            for c in args[2..].chunks(2) {
                stops.push((
                    num_lit(&c[0], "interpolate stop")?,
                    lit_color(parse(&c[1])?),
                ));
            }
            return Ok(Expr::Interpolate(base, Box::new(input), stops));
        }
        "step" => {
            if args.len() < 4 || !args.len().is_multiple_of(2) {
                return Err("step needs input, first output and stop/output pairs".into());
            }
            let input = parse(&args[0])?;
            let first = parse(&args[1])?;
            let mut stops = Vec::new();
            for c in args[2..].chunks(2) {
                stops.push((num_lit(&c[0], "step stop")?, parse(&c[1])?));
            }
            return Ok(Expr::Step(Box::new(input), Box::new(first), stops));
        }
        _ => {}
    }
    let (name, min, max) = OPS
        .iter()
        .find(|o| o.0 == op)
        .copied()
        .ok_or_else(|| format!("unsupported operator '{op}'"))?;
    if args.len() < min || args.len() > max {
        return Err(format!("wrong number of arguments for '{op}'"));
    }
    Ok(Expr::Call(name, parse_all(args)?))
}

impl Expr {
    fn children(&self) -> Vec<&Expr> {
        match self {
            Expr::Arr(a) | Expr::Get(a) | Expr::Has(a) | Expr::Call(_, a) => a.iter().collect(),
            Expr::Case(p, f) => p
                .iter()
                .flat_map(|(c, o)| [c, o])
                .chain(std::iter::once(&**f))
                .collect(),
            Expr::Match(i, arms, f) => std::iter::once(&**i)
                .chain(arms.iter().map(|a| &a.1))
                .chain(std::iter::once(&**f))
                .collect(),
            Expr::Interpolate(_, i, s) => std::iter::once(&**i)
                .chain(s.iter().map(|a| &a.1))
                .collect(),
            Expr::Step(i, f, s) => [&**i, &**f]
                .into_iter()
                .chain(s.iter().map(|a| &a.1))
                .collect(),
            _ => vec![],
        }
    }

    /// Whether the value can differ between features. `var` counts: the
    /// variables are not known at parse time, so it is never folded.
    pub fn uses_feature(&self) -> bool {
        matches!(
            self,
            Expr::Get(_) | Expr::Has(_) | Expr::Id | Expr::GeometryType | Expr::Var(_)
        ) || self.children().iter().any(|c| c.uses_feature())
    }

    /// Whether the geometry type is read (the facade then has to fetch it).
    pub fn uses_geometry(&self) -> bool {
        matches!(self, Expr::GeometryType) || self.children().iter().any(|c| c.uses_geometry())
    }

    /// Whether the value can differ between resolutions.
    pub fn uses_view(&self) -> bool {
        matches!(self, Expr::Resolution | Expr::Zoom)
            || self.children().iter().any(|c| c.uses_view())
    }

    pub fn eval(&self, c: &Ctx) -> Val {
        match self {
            Expr::Lit(v) => v.clone(),
            Expr::Arr(a) => Val::Arr(a.iter().map(|e| e.eval(c)).collect()),
            Expr::Get(a) => {
                let name = a[0].eval(c).to_text();
                let mut v = c.properties.get(&name).map_or(Val::Null, Val::from_json);
                for k in &a[1..] {
                    v = match (v, k.eval(c)) {
                        (Val::Arr(items), Val::Num(i)) => {
                            items.get(i as usize).cloned().unwrap_or(Val::Null)
                        }
                        _ => Val::Null,
                    };
                }
                v
            }
            Expr::Has(a) => Val::Bool(c.properties.contains_key(&a[0].eval(c).to_text())),
            Expr::Id => match c.id {
                Some(Id::String(s)) => Val::Str(s.clone()),
                Some(Id::Number(n)) => Val::Num(*n),
                None => Val::Null,
            },
            Expr::GeometryType => Val::Str(c.geometry_type.to_string()),
            Expr::Resolution => Val::Num(c.resolution),
            Expr::Zoom => Val::Num(c.zoom),
            Expr::Var(n) => c.variables.get(n).map_or(Val::Null, Val::from_json),
            Expr::Case(pairs, fb) => {
                for (cond, out) in pairs {
                    if cond.eval(c).truthy() {
                        return out.eval(c);
                    }
                }
                fb.eval(c)
            }
            Expr::Match(input, arms, fb) => {
                let v = input.eval(c);
                for (labels, out) in arms {
                    if labels.iter().any(|l| vals_equal(l, &v)) {
                        return out.eval(c);
                    }
                }
                fb.eval(c)
            }
            Expr::Interpolate(base, input, stops) => {
                let x = input.eval(c).to_num();
                if x.is_nan() {
                    return Val::Null;
                }
                if x <= stops[0].0 {
                    return stops[0].1.eval(c);
                }
                let last = stops.len() - 1;
                if x >= stops[last].0 {
                    return stops[last].1.eval(c);
                }
                let i = stops
                    .iter()
                    .rposition(|s| s.0 <= x)
                    .unwrap_or(0)
                    .min(last - 1);
                let (x1, e1) = (&stops[i].0, &stops[i].1);
                let (x2, e2) = (&stops[i + 1].0, &stops[i + 1].1);
                let t = interp_factor(*base, x - x1, x2 - x1);
                let (a, b) = (e1.eval(c), e2.eval(c));
                match (a.to_color_strict(), b.to_color_strict()) {
                    (Some(ca), Some(cb)) => Val::Color([
                        ca[0] + t * (cb[0] - ca[0]),
                        ca[1] + t * (cb[1] - ca[1]),
                        ca[2] + t * (cb[2] - ca[2]),
                        ca[3] + t * (cb[3] - ca[3]),
                    ]),
                    _ => {
                        let (na, nb) = (a.to_num(), b.to_num());
                        Val::Num(na + t * (nb - na))
                    }
                }
            }
            Expr::Step(input, first, stops) => {
                let x = input.eval(c).to_num();
                let mut out: &Expr = first;
                for (s, e) in stops {
                    if x >= *s {
                        out = e;
                    }
                }
                out.eval(c)
            }
            Expr::Call(name, args) => call(name, args, c),
        }
    }
}

fn interp_factor(base: f64, along: f64, delta: f64) -> f64 {
    if delta == 0.0 {
        return 0.0;
    }
    if base == 1.0 {
        along / delta
    } else {
        (base.powf(along) - 1.0) / (base.powf(delta) - 1.0)
    }
}

fn vals_equal(a: &Val, b: &Val) -> bool {
    a == b
}

fn compare(a: &Val, b: &Val) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Val::Str(x), Val::Str(y)) => Some(x.cmp(y)),
        _ => a.to_num().partial_cmp(&b.to_num()),
    }
}

fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

fn call(name: &str, args: &[Expr], c: &Ctx) -> Val {
    use std::cmp::Ordering::*;
    let n = |i: usize| args[i].eval(c).to_num();
    let all_nums = || args.iter().map(|a| a.eval(c).to_num());
    let cmp = || compare(&args[0].eval(c), &args[1].eval(c));
    match name {
        "==" => Val::Bool(vals_equal(&args[0].eval(c), &args[1].eval(c))),
        "!=" => Val::Bool(!vals_equal(&args[0].eval(c), &args[1].eval(c))),
        "<" => Val::Bool(cmp() == Some(Less)),
        ">" => Val::Bool(cmp() == Some(Greater)),
        "<=" => Val::Bool(matches!(cmp(), Some(Less | Equal))),
        ">=" => Val::Bool(matches!(cmp(), Some(Greater | Equal))),
        "!" => Val::Bool(!args[0].eval(c).truthy()),
        "all" => Val::Bool(args.iter().all(|a| a.eval(c).truthy())),
        "any" => Val::Bool(args.iter().any(|a| a.eval(c).truthy())),
        "+" => Val::Num(all_nums().sum()),
        "*" => Val::Num(all_nums().product()),
        "-" => Val::Num(if args.len() == 1 { -n(0) } else { n(0) - n(1) }),
        "/" => Val::Num(n(0) / n(1)),
        "%" => Val::Num(n(0) % n(1)),
        "^" => Val::Num(n(0).powf(n(1))),
        "abs" => Val::Num(n(0).abs()),
        "floor" => Val::Num(n(0).floor()),
        "ceil" => Val::Num(n(0).ceil()),
        "round" => Val::Num(js_round(n(0))),
        "sqrt" => Val::Num(n(0).sqrt()),
        "clamp" => Val::Num(n(0).max(n(1)).min(n(2))),
        "between" => Val::Bool(n(0) >= n(1) && n(0) <= n(2)),
        "min" => Val::Num(all_nums().fold(f64::INFINITY, f64::min)),
        "max" => Val::Num(all_nums().fold(f64::NEG_INFINITY, f64::max)),
        "in" => {
            let needle = args[0].eval(c);
            match args[1].eval(c) {
                Val::Arr(h) => Val::Bool(h.iter().any(|v| vals_equal(v, &needle))),
                _ => Val::Bool(false),
            }
        }
        "concat" => Val::Str(args.iter().map(|a| a.eval(c).to_text()).collect()),
        "to-string" => Val::Str(args[0].eval(c).to_text()),
        "to-number" => Val::Num(n(0)),
        "number-format" => {
            let v = n(0);
            let digits = args[1].eval(c).to_num();
            if digits.is_finite() && digits >= 0.0 {
                Val::Str(format!("{:.*}", digits as usize, v))
            } else {
                Val::Str(format!("{v}"))
            }
        }
        "upcase" => Val::Str(args[0].eval(c).to_text().to_uppercase()),
        "downcase" => Val::Str(args[0].eval(c).to_text().to_lowercase()),
        "coalesce" => args
            .iter()
            .map(|a| a.eval(c))
            .find(|v| *v != Val::Null)
            .unwrap_or(Val::Null),
        "color" => {
            let a = if args.len() == 4 { n(3) } else { 1.0 };
            Val::Color([n(0), n(1), n(2), a])
        }
        "string" | "number" | "boolean" => args
            .iter()
            .map(|a| a.eval(c))
            .find(|v| {
                matches!(
                    (name, v),
                    ("string", Val::Str(_)) | ("number", Val::Num(_)) | ("boolean", Val::Bool(_))
                )
            })
            .unwrap_or(Val::Null),
        _ => Val::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(e: Value, props: Value) -> Val {
        ev_ctx(e, props, 10.0)
    }

    fn ev_ctx(e: Value, props: Value, res: f64) -> Val {
        let p = props.as_object().cloned().unwrap_or_default();
        let vars = json!({"lim": 3}).as_object().cloned().unwrap();
        let id = Id::Number(7.0);
        let ctx = Ctx {
            properties: &p,
            id: Some(&id),
            geometry_type: "Polygon",
            resolution: res,
            zoom: zoom_for_resolution(res),
            variables: &vars,
        };
        parse(&e).unwrap().eval(&ctx)
    }

    fn num(v: f64) -> Val {
        Val::Num(v)
    }

    fn st(s: &str) -> Val {
        Val::Str(s.into())
    }

    #[test]
    fn literals_and_accessors() {
        assert_eq!(ev(json!(5), json!({})), num(5.0));
        assert_eq!(ev(json!(["get", "a"]), json!({"a": "x"})), st("x"));
        assert_eq!(ev(json!(["get", "m"]), json!({})), Val::Null);
        assert_eq!(ev(json!(["get", "a", 1]), json!({"a": [1, 2]})), num(2.0));
        assert_eq!(ev(json!(["has", "a"]), json!({"a": 1})), Val::Bool(true));
        assert_eq!(ev(json!(["id"]), json!({})), num(7.0));
        assert_eq!(ev(json!(["geometry-type"]), json!({})), st("Polygon"));
        assert_eq!(ev(json!(["resolution"]), json!({})), num(10.0));
        assert_eq!(ev(json!(["var", "lim"]), json!({})), num(3.0));
        assert_eq!(ev(json!(["var", "nope"]), json!({})), Val::Null);
        assert_eq!(
            ev(json!(["literal", [1, 2]]), json!({})),
            Val::Arr(vec![num(1.0), num(2.0)])
        );
        let z = ev_ctx(json!(["zoom"]), json!({}), 156543.033_928_041);
        assert!(matches!(z, Val::Num(n) if n.abs() < 1e-9));
    }

    #[test]
    fn comparison_and_logic() {
        let t = |e: Value| ev(e, json!({"n": 4, "s": "b"}));
        assert_eq!(t(json!(["==", ["get", "n"], 4])), Val::Bool(true));
        assert_eq!(t(json!(["!=", ["get", "s"], "b"])), Val::Bool(false));
        assert_eq!(t(json!(["<", ["get", "n"], 5])), Val::Bool(true));
        assert_eq!(t(json!(["<=", ["get", "n"], 4])), Val::Bool(true));
        assert_eq!(t(json!([">", ["get", "n"], 4])), Val::Bool(false));
        assert_eq!(t(json!([">=", ["get", "s"], "a"])), Val::Bool(true));
        assert_eq!(t(json!(["!", ["has", "zz"]])), Val::Bool(true));
        assert_eq!(t(json!(["all", true, [">", 2, 1]])), Val::Bool(true));
        assert_eq!(t(json!(["any", false, ["==", 1, 2]])), Val::Bool(false));
        assert_eq!(
            t(json!(["in", ["get", "s"], ["literal", ["a", "b"]]])),
            Val::Bool(true)
        );
        assert_eq!(t(json!(["between", 5, 1, 5])), Val::Bool(true));
    }

    #[test]
    fn math() {
        let t = |e: Value| ev(e, json!({}));
        assert_eq!(t(json!(["+", 1, 2, 3])), num(6.0));
        assert_eq!(t(json!(["-", 5, 2])), num(3.0));
        assert_eq!(t(json!(["-", 5])), num(-5.0));
        assert_eq!(t(json!(["*", 2, 3])), num(6.0));
        assert_eq!(t(json!(["/", 1, 4])), num(0.25));
        assert_eq!(t(json!(["%", 7, 4])), num(3.0));
        assert_eq!(t(json!(["^", 2, 10])), num(1024.0));
        assert_eq!(t(json!(["abs", -2])), num(2.0));
        assert_eq!(t(json!(["floor", 1.7])), num(1.0));
        assert_eq!(t(json!(["ceil", 1.2])), num(2.0));
        assert_eq!(t(json!(["round", 2.5])), num(3.0));
        assert_eq!(t(json!(["round", -2.5])), num(-2.0));
        assert_eq!(t(json!(["sqrt", 9])), num(3.0));
        assert_eq!(t(json!(["clamp", 12, 0, 10])), num(10.0));
        assert_eq!(t(json!(["min", 3, 1, 2])), num(1.0));
        assert_eq!(t(json!(["max", 3, 1, 2])), num(3.0));
    }

    #[test]
    fn strings_and_coercion() {
        let t = |e: Value| ev(e, json!({"n": 2.5, "s": "Ab", "z": "12"}));
        assert_eq!(
            t(json!(["concat", "a", ["get", "n"], true])),
            st("a2.5true")
        );
        assert_eq!(t(json!(["to-string", 3])), st("3"));
        assert_eq!(t(json!(["upcase", ["get", "s"]])), st("AB"));
        assert_eq!(t(json!(["downcase", ["get", "s"]])), st("ab"));
        assert_eq!(t(json!(["number-format", 3.14259, 2])), st("3.14"));
        assert_eq!(t(json!(["+", ["get", "z"], 1])), num(13.0));
        assert_eq!(t(json!(["coalesce", ["get", "none"], "x"])), st("x"));
        assert_eq!(t(json!(["string", ["get", "n"], "fb"])), st("fb"));
        assert_eq!(t(json!(["number", ["get", "n"], 0])), num(2.5));
        assert_eq!(t(json!(["to-number", ["get", "z"]])), num(12.0));
    }

    #[test]
    fn case_match_step() {
        let p = json!({"k": "b", "v": 5});
        let case = json!([
            "case",
            ["==", ["get", "k"], "a"],
            1,
            [">", ["get", "v"], 3],
            2,
            3
        ]);
        assert_eq!(ev(case, p.clone()), num(2.0));
        let m = json!(["match", ["get", "k"], "a", "A", ["b", "c"], "BC", "other"]);
        assert_eq!(ev(m, p.clone()), st("BC"));
        let m = json!(["match", ["get", "v"], 1, "one", "many"]);
        assert_eq!(ev(m, p), st("many"));
        let s = |v: f64| {
            ev(
                json!(["step", ["get", "v"], "lo", 3, "mid", 10, "hi"]),
                json!({"v": v}),
            )
        };
        assert_eq!(s(1.0), st("lo"));
        assert_eq!(s(3.0), st("mid"));
        assert_eq!(s(11.0), st("hi"));
    }

    #[test]
    fn interpolation() {
        let lin = |x: f64| {
            ev(
                json!(["interpolate", ["linear"], ["get", "x"], 0, 10, 10, 20]),
                json!({"x": x}),
            )
        };
        assert_eq!(lin(-5.0), num(10.0));
        assert_eq!(lin(5.0), num(15.0));
        assert_eq!(lin(50.0), num(20.0));
        let ex = ev(
            json!(["interpolate", ["exponential", 2], ["get", "x"], 0, 0, 2, 3]),
            json!({"x": 1}),
        );
        match ex {
            Val::Num(n) => assert!((n - 1.0).abs() < 1e-12),
            o => panic!("{o:?}"),
        }
        let col = ev(
            json!([
                "interpolate",
                ["linear"],
                ["resolution"],
                0,
                "rgba(0,0,0,0)",
                20,
                [255, 100, 50, 1]
            ]),
            json!({}),
        );
        assert_eq!(col, Val::Color([127.5, 50.0, 25.0, 0.5]));
    }

    #[test]
    fn color_and_arrays() {
        assert_eq!(
            ev(json!(["color", 1, 2, 3]), json!({})),
            Val::Color([1.0, 2.0, 3.0, 1.0])
        );
        assert_eq!(
            ev(json!(["color", 1, 2, 3, 0.5]), json!({})),
            Val::Color([1.0, 2.0, 3.0, 0.5])
        );
        assert_eq!(st("red").to_color(), Some([255.0, 0.0, 0.0, 1.0]));
        assert_eq!(st("#00f").to_color(), Some([0.0, 0.0, 255.0, 1.0]));
        assert_eq!(
            Val::Arr(vec![num(1.0), num(2.0), num(3.0)]).to_color(),
            Some([1.0, 2.0, 3.0, 1.0])
        );
        assert_eq!(
            ev(json!([1, ["get", "a"]]), json!({"a": 2})),
            Val::Arr(vec![num(1.0), num(2.0)])
        );
    }

    #[test]
    fn parse_errors_and_deps() {
        assert!(parse(&json!(["frobnicate", 1])).is_err());
        assert!(parse(&json!(["==", 1])).is_err());
        assert!(parse(&json!(["case", 1, 2])).is_err());
        assert!(parse(&json!([
            "interpolate",
            ["cubic-bezier", 0, 0, 1, 1],
            1,
            0,
            1,
            1,
            2
        ]))
        .is_err());
        let f = parse(&json!(["case", ["==", ["get", "a"], 1], ["resolution"], 0])).unwrap();
        assert!(f.uses_feature() && f.uses_view());
        let k = parse(&json!(["+", 1, ["floor", 2.5]])).unwrap();
        assert!(!k.uses_feature() && !k.uses_view());
        assert_eq!(simple_geometry_type("MultiPolygon"), "Polygon");
        assert!(simple_geometry_type("GeometryCollection").is_empty());
    }
}
