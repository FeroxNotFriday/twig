#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Greater,
    Less,
    AtLeast,
    Exact,
}

#[derive(Clone, Debug)]
pub enum Leaf {
    Size(Sign, u64),
    /// Threshold in nanoseconds (signed; a negative age means "in the future").
    Time(Sign, i128),
    Lines(Sign, usize),
    Chars(Sign, usize),
    Ext(Vec<String>),
    Glob(String),
    Regex(String),
    Substring(String),
}

#[derive(Clone, Debug)]
pub enum Expr {
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    Leaf(Leaf),
}

#[derive(Clone, Debug)]
enum Token {
    Plus,
    Minus,
    Eq,
    Percent,
    OrOp,
    Dots,
    LParen,
    RParen,
    Qty(Sign, f64, Unit),
    Name(String),
}

#[derive(Clone, Copy, Debug)]
enum Unit {
    Bytes,
    Kb,
    Mb,
    Gb,
    Tb,
    Pb,
    Nanos,
    Micros,
    Millis,
    Secs,
    Mins,
    Hours,
    Days,
    Weeks,
    Months,
    Years,
    Lines,
    Chars,
}

fn unit_from_str(s: &str) -> Option<Unit> {
    Some(match s.to_lowercase().as_str() {
        "b" => Unit::Bytes,
        "kb" | "k" => Unit::Kb,
        "mb" => Unit::Mb,
        "gb" | "g" => Unit::Gb,
        "tb" | "t" => Unit::Tb,
        "pb" | "p" => Unit::Pb,
        "ns" => Unit::Nanos,
        "us" | "µs" => Unit::Micros,
        "ms" => Unit::Millis,
        "s" => Unit::Secs,
        "m" => Unit::Mins,
        "h" => Unit::Hours,
        "d" => Unit::Days,
        "w" => Unit::Weeks,
        "mo" => Unit::Months,
        "y" => Unit::Years,
        "l" => Unit::Lines,
        "c" => Unit::Chars,
        _ => return None,
    })
}

fn is_unit_token(s: &str) -> bool {
    unit_from_str(s).is_some()
}

fn is_pure_number(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn is_signed_pure_number(s: &str) -> bool {
    if let Some(rest) = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .or_else(|| s.strip_prefix('='))
    {
        is_pure_number(rest)
    } else {
        false
    }
}

fn normalize(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let t = raw[i].trim();
        if t.is_empty() {
            i += 1;
            continue;
        }

        if t == "+" || t == "-" || t == "=" {
            if i + 1 < raw.len() && is_pure_number(raw[i + 1].trim()) {
                if i + 2 < raw.len() && is_unit_token(raw[i + 2].trim()) {
                    out.push(format!("{}{}{}", t, raw[i + 1].trim(), raw[i + 2].trim()));
                    i += 3;
                } else {
                    out.push(format!("{}{}", t, raw[i + 1].trim()));
                    i += 2;
                }
                continue;
            }
            out.push(t.to_string());
            i += 1;
            continue;
        }

        if is_signed_pure_number(t) {
            if i + 1 < raw.len() && is_unit_token(raw[i + 1].trim()) {
                out.push(format!("{}{}", t, raw[i + 1].trim()));
                i += 2;
            } else {
                out.push(t.to_string());
                i += 1;
            }
            continue;
        }

        if is_pure_number(t) && i + 1 < raw.len() && is_unit_token(raw[i + 1].trim()) {
            out.push(format!("{}{}", t, raw[i + 1].trim()));
            i += 2;
            continue;
        }

        out.push(t.to_string());
        i += 1;
    }
    out
}

fn split_percent_prefix(raw: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(raw.len());
    for s in raw {
        if s.len() > 1 && s.starts_with('%') {
            let mut rest = s.as_str();
            while let Some(r) = rest.strip_prefix('%') {
                out.push("%".to_string());
                rest = r;
            }
            if !rest.is_empty() {
                out.push(rest.to_string());
            }
        } else {
            out.push(s);
        }
    }
    out
}

fn classify(s: &str) -> Result<Token, String> {
    Ok(match s {
        "+" => Token::Plus,
        "-" => Token::Minus,
        "=" => Token::Eq,
        "%" => Token::Percent,
        "$" => Token::OrOp,
        "..." | "…" => Token::Dots,
        _ => {
            if let Some(tok) = try_parse_quantity(s)? {
                return Ok(tok);
            }
            Token::Name(s.to_string())
        }
    })
}

fn try_parse_quantity(s: &str) -> Result<Option<Token>, String> {
    let (sign, explicit, rest) = if let Some(r) = s.strip_prefix('+') {
        (Sign::Greater, true, r)
    } else if let Some(r) = s.strip_prefix('-') {
        (Sign::Less, true, r)
    } else if let Some(r) = s.strip_prefix('=') {
        (Sign::Exact, true, r)
    } else {
        (Sign::AtLeast, false, s)
    };

    if rest.is_empty() {
        return Ok(None);
    }

    let idx = rest.find(|c: char| !c.is_ascii_digit() && c != '.');
    let (num_str, unit_str) = match idx {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    if num_str.is_empty() {
        return Ok(None);
    }
    let value: f64 = match num_str.parse() {
        Ok(v) => v,
        Err(_) => {
            return if explicit {
                Err(format!("invalid quantity '{}'", s))
            } else {
                Ok(None)
            };
        }
    };
    let unit = if unit_str.is_empty() {
        // A bare number without a unit is a search term ("100", "2024"), but an
        // explicitly signed number ("=0", "+10", "-5") is a size in bytes.
        if explicit {
            Unit::Bytes
        } else {
            return Ok(None);
        }
    } else {
        match unit_from_str(unit_str) {
            Some(u) => u,
            None => {
                return if explicit {
                    Err(format!("unknown unit '{}' in '{}'", unit_str, s))
                } else {
                    Ok(None)
                };
            }
        }
    };
    Ok(Some(Token::Qty(sign, value, unit)))
}

fn resolve_dots(tokens: Vec<Token>) -> Result<Vec<Token>, String> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut depth: usize = 0;
    let mut expect_operand = true;

    for t in tokens {
        match t {
            Token::Dots => {
                if expect_operand {
                    out.push(Token::LParen);
                    depth += 1;
                } else if depth > 0 {
                    out.push(Token::RParen);
                    depth -= 1;
                    expect_operand = false;
                } else {
                    return Err("unmatched '...' — there is no open group to close".into());
                }
            }
            Token::OrOp => {
                out.push(t);
                expect_operand = true;
            }
            Token::Percent => {
                out.push(t);
                expect_operand = true;
            }
            Token::Plus | Token::Minus | Token::Eq => {
                out.push(t);
                expect_operand = true;
            }
            Token::Qty(..) | Token::Name(..) => {
                out.push(t);
                expect_operand = false;
            }
            Token::LParen | Token::RParen => {
                out.push(t);
            }
        }
    }

    while depth > 0 {
        out.push(Token::RParen);
        depth -= 1;
    }

    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut items = vec![self.parse_and()?];
        while matches!(self.peek(), Some(Token::OrOp)) {
            self.pos += 1;
            items.push(self.parse_and()?);
        }
        Ok(if items.len() == 1 {
            items.pop().unwrap()
        } else {
            Expr::Or(items)
        })
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut items = Vec::new();
        loop {
            match self.peek() {
                None | Some(Token::RParen) | Some(Token::OrOp) => break,
                _ => items.push(self.parse_unary()?),
            }
        }
        if items.is_empty() {
            return Err("expected an expression".into());
        }
        Ok(if items.len() == 1 {
            items.pop().unwrap()
        } else {
            Expr::And(items)
        })
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if matches!(self.peek(), Some(Token::Percent)) {
            self.pos += 1;
            let inner = self.parse_unary()?;
            return Ok(Expr::Not(Box::new(inner)));
        }
        self.parse_atom()
    }

    fn parse_atom(&mut self) -> Result<Expr, String> {
        let tok = self
            .tokens
            .get(self.pos)
            .cloned()
            .ok_or_else(|| "unexpected end of expression".to_string())?;
        self.pos += 1;
        match tok {
            Token::LParen => {
                let inner = self.parse_or()?;
                match self.tokens.get(self.pos) {
                    Some(Token::RParen) => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err("expected closing '...'".into()),
                }
            }
            Token::Qty(sign, value, unit) => Ok(Expr::Leaf(qty_to_leaf(sign, value, unit))),
            Token::Name(n) => Ok(Expr::Leaf(name_to_leaf(&n))),
            Token::Plus => Err("'+' must be followed by a number+unit (e.g. +10mb)".into()),
            Token::Minus => Err("'-' must be followed by a number+unit (e.g. -10mb)".into()),
            Token::Eq => Err("'=' must be followed by a number+unit (e.g. =10mb)".into()),
            Token::Percent => Err("'%' must be followed by an expression".into()),
            Token::OrOp => Err("'$' must be between expressions".into()),
            Token::Dots => unreachable!(),
            Token::RParen => Err("unexpected closing '...'".into()),
        }
    }
}

fn qty_to_leaf(sign: Sign, value: f64, unit: Unit) -> Leaf {
    const NS: f64 = 1.0;
    const US: f64 = 1_000.0;
    const MS: f64 = 1_000_000.0;
    const SEC: f64 = 1_000_000_000.0;
    const MIN: f64 = 60.0 * SEC;
    const HOUR: f64 = 60.0 * MIN;
    const DAY: f64 = 24.0 * HOUR;
    const WEEK: f64 = 7.0 * DAY;
    const MONTH: f64 = 30.0 * DAY;
    const YEAR: f64 = 365.0 * DAY;

    let v = value.max(0.0);
    match unit {
        // Size units are decimal, matching the sizes shown in the output.
        Unit::Bytes => Leaf::Size(sign, v as u64),
        Unit::Kb => Leaf::Size(sign, (v * 1e3) as u64),
        Unit::Mb => Leaf::Size(sign, (v * 1e6) as u64),
        Unit::Gb => Leaf::Size(sign, (v * 1e9) as u64),
        Unit::Tb => Leaf::Size(sign, (v * 1e12) as u64),
        Unit::Pb => Leaf::Size(sign, (v * 1e15) as u64),
        Unit::Nanos => Leaf::Time(sign, (v * NS) as i128),
        Unit::Micros => Leaf::Time(sign, (v * US) as i128),
        Unit::Millis => Leaf::Time(sign, (v * MS) as i128),
        Unit::Secs => Leaf::Time(sign, (v * SEC) as i128),
        Unit::Mins => Leaf::Time(sign, (v * MIN) as i128),
        Unit::Hours => Leaf::Time(sign, (v * HOUR) as i128),
        Unit::Days => Leaf::Time(sign, (v * DAY) as i128),
        Unit::Weeks => Leaf::Time(sign, (v * WEEK) as i128),
        Unit::Months => Leaf::Time(sign, (v * MONTH) as i128),
        Unit::Years => Leaf::Time(sign, (v * YEAR) as i128),
        Unit::Lines => Leaf::Lines(sign, v as usize),
        Unit::Chars => Leaf::Chars(sign, v as usize),
    }
}

fn name_to_leaf(s: &str) -> Leaf {
    let s = s.trim();

    // Strip leading "./" or ".\" before any classification so "./*.rs" and
    // "./target" behave like "*.rs" and "target".
    let mut cur = s;
    while let Some(r) = cur.strip_prefix("./").or_else(|| cur.strip_prefix(".\\")) {
        cur = r;
    }

    let stripped = cur.trim_end_matches(['/', '\\']);
    if stripped.is_empty() {
        return Leaf::Substring(s.to_string());
    }

    if cur.len() > 2 && cur.starts_with('/') && cur.ends_with('/') {
        return Leaf::Regex(cur[1..cur.len() - 1].to_string());
    }

    if cur.contains('*') || cur.contains('?') || (cur.contains('[') && cur.contains(']')) {
        return Leaf::Glob(cur.to_string());
    }

    let looks_like_ext = stripped.starts_with('.')
        || (!stripped.contains('.')
            && !stripped.contains('/')
            && !stripped.contains('\\')
            && stripped
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == ',')
            && stripped.chars().next().is_some_and(|c| c.is_alphabetic()));

    if looks_like_ext {
        let exts: Vec<String> = stripped
            .trim_start_matches('.')
            .split(',')
            .map(|x| x.trim().trim_start_matches('.').to_lowercase())
            .filter(|x| {
                !x.is_empty()
                    && x.chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
            })
            .collect();
        if !exts.is_empty() {
            return Leaf::Ext(exts);
        }
    }

    Leaf::Substring(stripped.to_string())
}

pub fn parse_expression(raw: &[String]) -> Result<Expr, String> {
    if raw.is_empty() {
        return Ok(Expr::And(Vec::new()));
    }
    for tok in raw {
        let t = tok.trim();
        if t == "@" {
            return Err("'@' is not a valid operator. Use '$' for OR".into());
        }
        if t.eq_ignore_ascii_case("or") {
            return Err("'or' is not a valid operator. Use '$' for OR".into());
        }
    }
    let norm = normalize(raw);
    let norm = split_percent_prefix(norm);
    let raw_tokens: Vec<Token> = norm
        .iter()
        .map(|s| classify(s))
        .collect::<Result<Vec<_>, String>>()?;
    let tokens = resolve_dots(raw_tokens)?;
    let mut parser = Parser { tokens, pos: 0 };
    let expr = parser.parse_or()?;
    if parser.pos < parser.tokens.len() {
        return Err("unexpected tokens after expression".into());
    }
    Ok(expr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(tokens: &[&str]) -> Result<Expr, String> {
        let v: Vec<String> = tokens.iter().map(|s| s.to_string()).collect();
        parse_expression(&v)
    }

    fn single(t: &str) -> Leaf {
        match parse(&[t]) {
            Ok(Expr::Leaf(l)) => l,
            other => panic!("expected a single leaf, got {:?}", other),
        }
    }

    #[test]
    fn exact_zero_is_a_size() {
        assert!(matches!(single("=0"), Leaf::Size(Sign::Exact, 0)));
        assert!(matches!(
            parse(&["=", "0"]).unwrap(),
            Expr::Leaf(Leaf::Size(Sign::Exact, 0))
        ));
    }

    #[test]
    fn signed_number_without_unit_is_bytes() {
        assert!(matches!(single("+10"), Leaf::Size(Sign::Greater, 10)));
        assert!(matches!(single("-5"), Leaf::Size(Sign::Less, 5)));
    }

    #[test]
    fn bare_number_is_a_search_term() {
        assert!(matches!(single("100"), Leaf::Substring(s) if s == "100"));
        assert!(matches!(single("2024-01-01"), Leaf::Substring(_)));
    }

    #[test]
    fn decimal_size_units() {
        assert!(matches!(
            single("+10mb"),
            Leaf::Size(Sign::Greater, 10_000_000)
        ));
        assert!(matches!(single("+1kb"), Leaf::Size(Sign::Greater, 1_000)));
        assert!(matches!(
            parse(&["+", "1", "kb"]).unwrap(),
            Expr::Leaf(Leaf::Size(Sign::Greater, 1_000))
        ));
        assert!(matches!(
            parse(&["=", "10", "mb"]).unwrap(),
            Expr::Leaf(Leaf::Size(Sign::Exact, 10_000_000))
        ));
    }

    #[test]
    fn subsecond_time_is_preserved() {
        assert!(matches!(
            single("-500ms"),
            Leaf::Time(Sign::Less, 500_000_000)
        ));
        assert!(matches!(
            single("-1d"),
            Leaf::Time(Sign::Less, 86_400_000_000_000)
        ));
    }

    #[test]
    fn repeated_percent_prefix_matches_separate_tokens() {
        let a = format!("{:?}", parse(&["%%target"]).unwrap());
        let b = format!("{:?}", parse(&["%", "%target"]).unwrap());
        assert_eq!(a, b);
    }

    #[test]
    fn dot_slash_is_stripped_before_classification() {
        assert!(matches!(single("./*.rs"), Leaf::Glob(g) if g == "*.rs"));
        assert!(matches!(single(".\\*.rs"), Leaf::Glob(g) if g == "*.rs"));
    }

    #[test]
    fn bare_word_is_extension_or_stem() {
        match single("Cargo") {
            Leaf::Ext(v) => assert_eq!(v, vec!["cargo".to_string()]),
            other => panic!("unexpected {:?}", other),
        }
        assert!(matches!(single("main.rs"), Leaf::Substring(s) if s == "main.rs"));
    }

    #[test]
    fn invalid_signed_unit_is_an_error() {
        assert!(parse(&["+10xb"]).is_err());
        assert!(parse(&["+10.5.5mb"]).is_err());
    }
}
