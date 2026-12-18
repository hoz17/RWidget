//! Small, bounded expression evaluator for Calc and numeric meter options.
pub fn eval(s: &str, lookup: impl Fn(&str) -> Option<f64>) -> Option<f64> {
    if s.len() > 4096 {
        return None;
    }
    let mut p = Parser {
        rest: s,
        lookup: &lookup,
    };
    let v = p.expr(0, 0)?;
    (v.is_finite() && p.rest.trim().is_empty()).then_some(v)
}

struct Parser<'a> {
    rest: &'a str,
    lookup: &'a dyn Fn(&str) -> Option<f64>,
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
    fn expr(&mut self, min: u8, depth: u8) -> Option<f64> {
        if depth > 48 {
            return None;
        }
        let d = depth + 1;
        let mut a = if self.take("(") {
            let x = self.expr(0, d)?;
            self.take(")").then_some(x)?
        } else if self.take("-") {
            -self.expr(8, d)?
        } else if self.take("+") {
            self.expr(8, d)?
        } else if self.take("!") {
            (self.expr(8, d)? == 0.) as u8 as f64
        } else if self
            .rest
            .starts_with(|c: char| c.is_ascii_digit() || c == '.')
        {
            let n = self
                .rest
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(self.rest.len());
            let v = self.rest[..n].parse().ok()?;
            self.rest = &self.rest[n..];
            v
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
            if self.take("(") {
                let x = self.expr(0, d)?;
                let y = if self.take(",") {
                    Some(self.expr(0, d)?)
                } else {
                    None
                };
                let z = if self.take(",") {
                    Some(self.expr(0, d)?)
                } else {
                    None
                };
                if !self.take(")") {
                    return None;
                }
                match id.as_str() {
                    "sin" => x.sin(),
                    "cos" => x.cos(),
                    "tan" => x.tan(),
                    "asin" => x.asin(),
                    "acos" => x.acos(),
                    "atan" => x.atan(),
                    "atan2" => x.atan2(y?),
                    "abs" => x.abs(),
                    "sqrt" => x.sqrt(),
                    "exp" => x.exp(),
                    "log" => x.log10(),
                    "ln" => x.ln(),
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    "trunc" => x.trunc(),
                    "frac" => x.fract(),
                    "sgn" => {
                        if x == 0. {
                            0.
                        } else {
                            x.signum()
                        }
                    }
                    "round" => {
                        let f = 10f64.powf(y.unwrap_or(0.).clamp(-12., 12.));
                        (x * f).round() / f
                    }
                    "min" => x.min(y?),
                    "max" => x.max(y?),
                    "clamp" => x.max(y?).min(z?),
                    "pow" => x.powf(y?),
                    "rad" => x.to_radians(),
                    "deg" => x.to_degrees(),
                    _ => return None,
                }
            } else {
                match id.as_str() {
                    "pi" => std::f64::consts::PI,
                    "e" => std::f64::consts::E,
                    _ => (self.lookup)(&id)?,
                }
            }
        };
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
            let b = self.expr(if bp == 7 { bp } else { bp + 1 }, d)?;
            a = match op {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" => a / b,
                "%" => a % b,
                "**" | "^" => a.powf(b),
                _ => {
                    (match op {
                        "=" | "==" => a == b,
                        "<>" | "!=" => a != b,
                        "<" => a < b,
                        ">" => a > b,
                        "<=" => a <= b,
                        ">=" => a >= b,
                        "&&" => a != 0. && b != 0.,
                        "||" => a != 0. || b != 0.,
                        _ => return None,
                    }) as u8 as f64
                }
            };
        }
        if min == 0 && self.take("?") {
            let yes = self.expr(0, d)?;
            if !self.take(":") {
                return None;
            }
            let no = self.expr(0, d)?;
            a = if a != 0. { yes } else { no };
        }
        Some(a)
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
