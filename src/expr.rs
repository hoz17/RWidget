//! Bounded stack program. Stable Calc expressions are parsed once at load time.
enum Op {
    Number(f64),
    Name(Box<str>),
    Unary(fn(f64) -> f64),
    Binary(fn(f64, f64) -> f64),
    Ternary(fn(f64, f64, f64) -> f64),
}

pub struct Program(Box<[Op]>);
const MAX_DEPTH: u8 = 48;

impl Program {
    pub fn compile(s: &str) -> Option<Self> {
        if s.is_empty() || s.len() > 4096 {
            return None;
        }
        let mut p = Parser {
            rest: s,
            ops: Vec::new(),
        };
        p.expr(0, 0)?;
        p.rest
            .trim()
            .is_empty()
            .then(|| Self(p.ops.into_boxed_slice()))
    }

    pub fn run(&self, lookup: impl Fn(&str) -> Option<f64>) -> Option<f64> {
        // At most two pending operands per level (a ternary or a 3-argument call).
        let mut stack = [0.; 2 * MAX_DEPTH as usize + 1];
        let mut n = 0;
        for op in &self.0 {
            let v = match op {
                Op::Number(x) => *x,
                Op::Name(key) => lookup(key)?,
                Op::Unary(f) => {
                    n -= 1;
                    f(stack[n])
                }
                Op::Binary(f) => {
                    n -= 2;
                    f(stack[n], stack[n + 1])
                }
                Op::Ternary(f) => {
                    n -= 3;
                    f(stack[n], stack[n + 1], stack[n + 2])
                }
            };
            stack[n] = v;
            n += 1;
        }
        debug_assert_eq!(n, 1);
        stack[0].is_finite().then_some(stack[0])
    }
}
pub fn eval(s: &str, lookup: impl Fn(&str) -> Option<f64>) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    if let Ok(value) = s.parse::<f64>() {
        if value.is_finite() {
            return Some(value);
        }
    }
    Program::compile(s)?.run(lookup)
}

fn truth(v: bool) -> f64 {
    u8::from(v) as f64
}
fn round(x: f64, places: f64) -> f64 {
    let f = 10f64.powf(places.clamp(-12., 12.));
    (x * f).round() / f
}

struct Parser<'a> {
    rest: &'a str,
    ops: Vec<Op>,
}
impl Parser<'_> {
    fn take(&mut self, s: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(next) = self.rest.strip_prefix(s) {
            self.rest = next;
            true
        } else {
            false
        }
    }
    fn expr(&mut self, min: u8, depth: u8) -> Option<()> {
        use Op::*;
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        if self.take("(") {
            self.expr(0, d)?;
            self.take(")").then_some(())?;
        } else if self.take("-") {
            self.expr(8, d)?;
            self.ops.push(Unary(|x| -x));
        } else if self.take("+") {
            self.expr(8, d)?;
        } else if self.take("!") {
            self.expr(8, d)?;
            self.ops.push(Unary(|x| truth(x == 0.)));
        } else if self
            .rest
            .starts_with(|c: char| c.is_ascii_digit() || c == '.')
        {
            let n = self
                .rest
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(self.rest.len());
            self.ops.push(Number(self.rest[..n].parse().ok()?));
            self.rest = &self.rest[n..];
        } else {
            let n = self
                .rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(self.rest.len());
            if n == 0 {
                return None;
            }
            let id = self.rest[..n].to_lowercase();
            self.rest = &self.rest[n..];
            let op = if self.take("(") {
                self.expr(0, d)?;
                let mut arity = 1;
                while arity < 3 && self.take(",") {
                    self.expr(0, d)?;
                    arity += 1;
                }
                if !self.take(")") {
                    return None;
                }
                match (id.as_str(), arity) {
                    ("sin", 1) => Unary(f64::sin),
                    ("cos", 1) => Unary(f64::cos),
                    ("tan", 1) => Unary(f64::tan),
                    ("asin", 1) => Unary(f64::asin),
                    ("acos", 1) => Unary(f64::acos),
                    ("atan", 1) => Unary(f64::atan),
                    ("atan2", 2) => Binary(f64::atan2),
                    ("abs", 1) => Unary(f64::abs),
                    ("sqrt", 1) => Unary(f64::sqrt),
                    ("exp", 1) => Unary(f64::exp),
                    ("log", 1) => Unary(f64::log10),
                    ("ln", 1) => Unary(f64::ln),
                    ("floor", 1) => Unary(f64::floor),
                    ("ceil", 1) => Unary(f64::ceil),
                    ("trunc", 1) => Unary(f64::trunc),
                    ("frac", 1) => Unary(f64::fract),
                    ("sgn", 1) => Unary(|x| if x == 0. { 0. } else { x.signum() }),
                    ("round", 1) => Unary(f64::round),
                    ("round", 2) => Binary(round),
                    ("min", 2) => Binary(f64::min),
                    ("max", 2) => Binary(f64::max),
                    ("clamp", 3) => Ternary(|x, y, z| x.max(y).min(z)),
                    ("pow", 2) => Binary(f64::powf),
                    ("rad", 1) => Unary(f64::to_radians),
                    ("deg", 1) => Unary(f64::to_degrees),
                    _ => return None,
                }
            } else {
                match id.as_str() {
                    "pi" => Number(std::f64::consts::PI),
                    "e" => Number(std::f64::consts::E),
                    _ => Name(id.into_boxed_str()),
                }
            };
            self.ops.push(op);
        }
        loop {
            self.rest = self.rest.trim_start();
            let Some((op, bp)) = [
                ("||", 1),
                ("&&", 2),
                ("<=", 3),
                (">=", 3),
                ("<>", 3),
                ("!=", 3),
                ("==", 3),
                ("=", 3),
                ("<", 3),
                (">", 3),
                ("+", 4),
                ("-", 4),
                ("*", 5),
                ("/", 5),
                ("%", 5),
                ("**", 7),
                ("^", 7),
            ]
            .into_iter()
            .filter(|(op, _)| self.rest.starts_with(op))
            .max_by_key(|(op, _)| op.len()) else {
                break;
            };
            if bp < min {
                break;
            }
            self.rest = &self.rest[op.len()..];
            self.expr(if bp == 7 { bp } else { bp + 1 }, d)?;
            self.ops.push(Binary(match op {
                "+" => |a, b| a + b,
                "-" => |a, b| a - b,
                "*" => |a, b| a * b,
                "/" => |a, b| a / b,
                "%" => |a, b| a % b,
                "**" | "^" => f64::powf,
                "=" | "==" => |a, b| truth(a == b),
                "<>" | "!=" => |a, b| truth(a != b),
                "<" => |a, b| truth(a < b),
                ">" => |a, b| truth(a > b),
                "<=" => |a, b| truth(a <= b),
                ">=" => |a, b| truth(a >= b),
                "&&" => |a, b| truth(a != 0. && b != 0.),
                "||" => |a, b| truth(a != 0. || b != 0.),
                _ => return None,
            }));
        }
        if min == 0 && self.take("?") {
            self.expr(0, d)?;
            self.take(":").then_some(())?;
            self.expr(0, d)?;
            self.ops
                .push(Ternary(|a, yes, no| if a != 0. { yes } else { no }));
        }
        Some(())
    }
}

pub fn num(s: &str, default: f32) -> f32 {
    let v = s
        .trim()
        .parse::<f32>()
        .ok()
        .or_else(|| eval(s, |_| None).map(|v| v as f32));
    v.filter(|v| v.is_finite())
        .unwrap_or(default)
        .clamp(-1e6, 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compiled_expressions_reuse_live_inputs() {
        let p = Program::compile("ClAmp((A+b)*2, 0, 9) + (counter%2 ? 1 : -1)").unwrap();
        let run = |tick| p.run(|k| Some(if k == "counter" { tick } else { tick + 1. }));
        assert_eq!(run(0.), Some(3.));
        assert_eq!(run(1.), Some(9.));
        assert_eq!(run(2.), Some(8.));
        assert!(p.run(|_| None).is_none());
        assert!(Program::compile("pow(4)").is_none());
        assert!(Program::compile("floor(1,2)").is_none());
        assert_eq!(eval("2^3^2", |_| None), Some(512.));
    }
    #[test]
    fn math() {
        assert_eq!(
            eval("CPU > 20 && 2^3 = 8 ? round(Cpu/3,1) : 0", |k| (k == "cpu")
                .then_some(40.)),
            Some(13.3)
        );
        assert_eq!(eval("sin(pi/2) + 2*3", |_| None), Some(7.));
        assert!(eval(&"(".repeat(1500), |_| None).is_none());
        assert_eq!(eval("1/0", |_| None), None);
    }
}
