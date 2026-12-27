//! Keyframe Curve Graph, Spring Physics, Recursive-Descent Math Expression Engine,
//! and Audio-Stem Modulation Matrix for CoCut v3.0.0 "Plus Ultra".
//!
//! All non-test paths are strictly panic-free (`#![forbid(unsafe_code)]`, zero
//! `unwrap`/`expect`/`panic`/`todo`/`unimplemented`/`unreachable`), bounded in
//! recursion depth and token count, and finite-sanitized.

use std::collections::BTreeMap;
use std::f64::consts::{E, PI, TAU};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

const MAX_EXPR_LEN: usize = 4096;
const MAX_TOKENS: usize = 512;
const MAX_RECURSION_DEPTH: usize = 64;
const EMA_LOOKBACK_LIMIT: usize = 256;

/// Interpolation mode applied across the segment starting at a [`Keyframe`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum InterpMode {
    Linear,
    Hold,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
    Bezier {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Spring {
        stiffness: f64,
        damping: f64,
        mass: f64,
    },
}

impl InterpMode {
    /// Convenience constructor for linear interpolation.
    #[must_use]
    pub fn linear() -> Self {
        Self::Linear
    }

    /// Convenience constructor for standard CSS/cinema ease-in-out.
    #[must_use]
    pub fn ease_in_out() -> Self {
        Self::EaseInOut
    }
}

/// Single keyframe sample along a [`CurveTrack`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub time: f64,
    pub value: f64,
    #[serde(default)]
    pub interp: InterpMode,
}

/// Audio-stem modulation binding applied after keyframes and expressions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioModBinding {
    pub stem: String,
    pub gain: f64,
    pub bias: f64,
    pub attack_smooth: f64,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

/// Animated parameter track combining optional keyframes, math expression, and audio modulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurveTrack {
    pub param: String,
    #[serde(default)]
    pub keyframes: Vec<Keyframe>,
    #[serde(default)]
    pub expression: Option<String>,
    #[serde(default)]
    pub audio_mod: Option<AudioModBinding>,
}

/// Evaluation context exposed to [`eval_expression`] and [`eval_track`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExprContext {
    pub t: f64,
    pub time: f64,
    pub frame: f64,
    pub fps: f64,
    pub duration: f64,
    pub value: f64,
    pub beat: f64,
    pub vocal: f64,
    pub bass: f64,
    pub drums: f64,
    pub other: f64,
    pub energy: f64,
    #[serde(default)]
    pub custom: BTreeMap<String, f64>,
}

impl ExprContext {
    /// Creates an [`ExprContext`] populating `t`, `time`, and `frame = t * fps`.
    #[must_use]
    pub fn new(t: f64, fps: f64, duration: f64, value: f64) -> Self {
        let st = sanitize_f64(t);
        let sfps = sanitize_f64(fps).max(0.0);
        let sduration = sanitize_f64(duration).max(0.0);
        let svalue = sanitize_f64(value);
        Self {
            t: st,
            time: st,
            frame: sanitize_f64(st * sfps),
            fps: sfps,
            duration: sduration,
            value: svalue,
            beat: 0.0,
            vocal: 0.0,
            bass: 0.0,
            drums: 0.0,
            other: 0.0,
            energy: 0.0,
            custom: BTreeMap::new(),
        }
    }
}

#[inline]
fn sanitize_f64(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn sample_cubic_bezier(s: f64, a: f64, b: f64, c: f64) -> f64 {
    ((a * s + b) * s + c) * s
}

#[inline]
fn sample_cubic_bezier_deriv(s: f64, a: f64, b: f64, c: f64) -> f64 {
    (3.0 * a * s + 2.0 * b) * s + c
}

/// Evaluates a cubic Bezier easing curve with control points `(x1, y1)` and `(x2, y2)`.
///
/// Uses safeguarded Newton-Raphson solving on `x(s) = u` with bisection fallback.
/// `x1` and `x2` are clamped to `[0.0, 1.0]` for guaranteed monotonicity, while
/// `y1` and `y2` may overshoot. Accuracy is better than `1e-6`.
#[must_use]
pub fn eval_bezier_ease(u: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let su = sanitize_f64(u).clamp(0.0, 1.0);
    if su <= 0.0 {
        return 0.0;
    }
    if su >= 1.0 {
        return 1.0;
    }

    let cx1 = sanitize_f64(x1).clamp(0.0, 1.0);
    let cy1 = sanitize_f64(y1);
    let cx2 = sanitize_f64(x2).clamp(0.0, 1.0);
    let cy2 = sanitize_f64(y2);

    // Exact linear fast path.
    if (cx1 - cy1).abs() < 1e-12 && (cx2 - cy2).abs() < 1e-12 {
        return su;
    }

    let cx = 3.0 * cx1;
    let bx = 3.0 * (cx2 - cx1) - cx;
    let ax = 1.0 - cx - bx;

    let cy = 3.0 * cy1;
    let by = 3.0 * (cy2 - cy1) - cy;
    let ay = 1.0 - cy - by;

    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut s = su;

    // Safeguarded Newton-Raphson solver.
    for _ in 0..12 {
        let x_val = sample_cubic_bezier(s, ax, bx, cx);
        let err = x_val - su;
        if err.abs() < 1e-9 {
            return sanitize_f64(sample_cubic_bezier(s, ay, by, cy));
        }
        if err < 0.0 {
            lo = s;
        } else {
            hi = s;
        }
        let dx = sample_cubic_bezier_deriv(s, ax, bx, cx);
        let candidate = if dx.abs() > 1e-9 {
            s - err / dx
        } else {
            f64::NAN
        };
        if candidate.is_finite() && candidate > lo && candidate < hi {
            s = candidate;
        } else {
            s = 0.5 * (lo + hi);
        }
    }

    // Bisection fallback guarantees convergence even on flat derivative regions.
    if (sample_cubic_bezier(s, ax, bx, cx) - su).abs() > 1e-7 {
        for _ in 0..52 {
            let mid = 0.5 * (lo + hi);
            let x_val = sample_cubic_bezier(mid, ax, bx, cx);
            let err = x_val - su;
            s = mid;
            if err.abs() < 1e-9 || (hi - lo) < 1e-11 {
                break;
            }
            if err < 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
    }

    sanitize_f64(sample_cubic_bezier(s, ay, by, cy))
}

/// Evaluates the analytical step response of a damped harmonic oscillator at progress `u`.
///
/// Cleanly handles underdamped (`zeta < 1`), critically damped (`zeta == 1`), and
/// overdamped (`zeta > 1`) regimes with no NaN or division-by-zero hazards.
#[must_use]
pub fn eval_spring_progress(u: f64, stiffness: f64, damping: f64, mass: f64) -> f64 {
    let t = sanitize_f64(u);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }

    let k = sanitize_f64(stiffness).max(1e-6);
    let m = sanitize_f64(mass).max(1e-6);
    let c = sanitize_f64(damping).max(0.0);

    let omega0 = (k / m).sqrt();
    if !omega0.is_finite() || omega0 <= 1e-12 {
        return 0.0;
    }
    let zeta = c / (2.0 * (k * m).sqrt());

    let y = if zeta < 1.0 - 1e-6 {
        // Underdamped oscillator: overshoots and rings down around 1.0.
        let root = (1.0 - zeta * zeta).max(0.0).sqrt();
        let omega_d = omega0 * root;
        let decay = (-zeta * omega0 * t).exp();
        let phase = omega_d * t;
        let sin_coeff = if omega_d.abs() > 1e-12 {
            (zeta * omega0) / omega_d
        } else {
            0.0
        };
        1.0 - decay * (phase.cos() + sin_coeff * phase.sin())
    } else if zeta <= 1.0 + 1e-6 {
        // Critically damped oscillator: fastest monotonic convergence without overshoot.
        let decay = (-omega0 * t).exp();
        1.0 - (1.0 + omega0 * t) * decay
    } else {
        // Overdamped oscillator: monotonic sum of two real decaying exponentials.
        let disc = (zeta * zeta - 1.0).max(0.0).sqrt();
        let r1 = -omega0 * (zeta - disc);
        let r2 = -omega0 * (zeta + disc);
        let denom = r2 - r1;
        if denom.abs() <= 1e-12 {
            let decay = (-omega0 * t).exp();
            1.0 - (1.0 + omega0 * t) * decay
        } else {
            1.0 - (r2 * (r1 * t).exp() - r1 * (r2 * t).exp()) / denom
        }
    };

    sanitize_f64(y)
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
    Comma,
}

fn tokenize(expr: &str) -> Result<Vec<Token>, String> {
    if expr.len() > MAX_EXPR_LEN {
        return Err(format!(
            "expression length {} exceeds maximum ({MAX_EXPR_LEN})",
            expr.len()
        ));
    }

    let mut tokens = Vec::new();
    let bytes = expr.as_bytes();
    let mut i = 0_usize;

    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_whitespace() {
            i = i.saturating_add(1);
            continue;
        }
        if tokens.len() >= MAX_TOKENS {
            return Err(format!(
                "expression token count exceeds maximum ({MAX_TOKENS})"
            ));
        }

        match b {
            b'+' => {
                tokens.push(Token::Plus);
                i = i.saturating_add(1);
            }
            b'-' => {
                tokens.push(Token::Minus);
                i = i.saturating_add(1);
            }
            b'*' => {
                tokens.push(Token::Star);
                i = i.saturating_add(1);
            }
            b'/' => {
                tokens.push(Token::Slash);
                i = i.saturating_add(1);
            }
            b'^' => {
                tokens.push(Token::Caret);
                i = i.saturating_add(1);
            }
            b'(' => {
                tokens.push(Token::LParen);
                i = i.saturating_add(1);
            }
            b')' => {
                tokens.push(Token::RParen);
                i = i.saturating_add(1);
            }
            b',' => {
                tokens.push(Token::Comma);
                i = i.saturating_add(1);
            }
            b'0'..=b'9' | b'.' => {
                let start = i;
                let mut seen_dot = false;
                let mut seen_digit = false;
                while let Some(&cb) = bytes.get(i) {
                    if cb.is_ascii_digit() {
                        seen_digit = true;
                        i = i.saturating_add(1);
                    } else if cb == b'.' && !seen_dot {
                        seen_dot = true;
                        i = i.saturating_add(1);
                    } else {
                        break;
                    }
                }
                if !seen_digit {
                    return Err(format!("invalid numeric literal at position {start}"));
                }
                // Optional scientific exponent: e[+-]?digits
                if let Some(&eb) = bytes.get(i)
                    && (eb == b'e' || eb == b'E')
                {
                    let exp_start = i;
                    i = i.saturating_add(1);
                    if let Some(&sb) = bytes.get(i)
                        && (sb == b'+' || sb == b'-')
                    {
                        i = i.saturating_add(1);
                    }
                    let mut exp_digits = false;
                    while let Some(&db) = bytes.get(i) {
                        if db.is_ascii_digit() {
                            exp_digits = true;
                            i = i.saturating_add(1);
                        } else {
                            break;
                        }
                    }
                    if !exp_digits {
                        return Err(format!("invalid exponent at position {exp_start}"));
                    }
                }
                let slice = expr
                    .get(start..i)
                    .ok_or_else(|| "internal slice bounds error while tokenizing".to_owned())?;
                let val = slice
                    .parse::<f64>()
                    .map_err(|_| format!("invalid numeric literal '{slice}'"))?;
                if !val.is_finite() {
                    return Err(format!("numeric literal '{slice}' is not finite"));
                }
                tokens.push(Token::Number(val));
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                i = i.saturating_add(1);
                while let Some(&cb) = bytes.get(i) {
                    if cb.is_ascii_alphanumeric() || cb == b'_' {
                        i = i.saturating_add(1);
                    } else {
                        break;
                    }
                }
                let ident = expr
                    .get(start..i)
                    .ok_or_else(|| "internal slice bounds error while tokenizing".to_owned())?;
                tokens.push(Token::Ident(ident.to_owned()));
            }
            _ => {
                let ch = expr
                    .get(i..)
                    .and_then(|s| s.chars().next())
                    .map_or('?', |c| c);
                return Err(format!("unexpected character '{ch}' at position {i}"));
            }
        }
    }

    if tokens.is_empty() {
        return Err("expression is empty".to_owned());
    }
    Ok(tokens)
}

#[inline]
fn hash1d(n: i64, seed: u64) -> f64 {
    let mut x = (n as u64).wrapping_add(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let unit = (x >> 11) as f64 / ((1_u64 << 53) as f64);
    unit * 2.0 - 1.0
}

#[inline]
fn smooth_noise1d(x: f64, seed: u64) -> f64 {
    let sx = sanitize_f64(x);
    let i0 = sx.floor() as i64;
    let f = (sx - i0 as f64).clamp(0.0, 1.0);
    let u = f * f * (3.0 - 2.0 * f);
    let n0 = hash1d(i0, seed);
    let n1 = hash1d(i0.wrapping_add(1), seed);
    n0 + (n1 - n0) * u
}

/// Deterministic smooth multi-octave hash noise in `[-1.0, 1.0]`.
fn wiggle_noise(x: f64) -> f64 {
    let o1 = smooth_noise1d(x, 0x1357_9BDF_2468_ACE0);
    let o2 = smooth_noise1d(x * 2.03 + 17.3, 0xA5A5_5A5A_3C3C_C3C3);
    let o3 = smooth_noise1d(x * 4.07 + 41.9, 0x517C_C1B7_2722_0A95);
    (o1 * 4.0 + o2 * 2.0 + o3) / 7.0
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    ctx: &'a ExprContext,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token], ctx: &'a ExprContext) -> Self {
        Self {
            tokens,
            pos: 0,
            depth: 0,
            ctx,
        }
    }

    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn advance(&mut self) -> Option<&'a Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos = self.pos.saturating_add(1);
        Some(tok)
    }

    fn enter_depth(&mut self) -> Result<(), String> {
        let next = self.depth.saturating_add(1);
        if next > MAX_RECURSION_DEPTH {
            return Err(format!(
                "expression nesting exceeds maximum depth ({MAX_RECURSION_DEPTH})"
            ));
        }
        self.depth = next;
        Ok(())
    }

    fn leave_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn parse_expr(&mut self) -> Result<f64, String> {
        self.parse_add_sub()
    }

    fn parse_add_sub(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_mul_div()?;
        loop {
            match self.peek() {
                Some(Token::Plus) => {
                    self.advance();
                    let rhs = self.parse_mul_div()?;
                    lhs = check_finite(lhs + rhs, "addition")?;
                }
                Some(Token::Minus) => {
                    self.advance();
                    let rhs = self.parse_mul_div()?;
                    lhs = check_finite(lhs - rhs, "subtraction")?;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul_div(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Token::Star) => {
                    self.advance();
                    let rhs = self.parse_unary()?;
                    lhs = check_finite(lhs * rhs, "multiplication")?;
                }
                Some(Token::Slash) => {
                    self.advance();
                    let rhs = self.parse_unary()?;
                    if rhs.abs() == 0.0 {
                        return Err("division by zero".to_owned());
                    }
                    lhs = check_finite(lhs / rhs, "division")?;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(Token::Plus) => {
                self.enter_depth()?;
                self.advance();
                let res = self.parse_unary();
                self.leave_depth();
                res
            }
            Some(Token::Minus) => {
                self.enter_depth()?;
                self.advance();
                let res = self.parse_unary().map(|v| -v);
                self.leave_depth();
                res.and_then(|v| check_finite(v, "negation"))
            }
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<f64, String> {
        let base = self.parse_primary()?;
        if matches!(self.peek(), Some(Token::Caret)) {
            self.enter_depth()?;
            self.advance();
            let exp_res = self.parse_unary();
            self.leave_depth();
            let exp = exp_res?;
            return check_finite(base.powf(exp), "exponentiation");
        }
        Ok(base)
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        let Some(tok) = self.advance() else {
            return Err("unexpected end of expression".to_owned());
        };
        match tok {
            Token::Number(n) => check_finite(*n, "literal"),
            Token::LParen => {
                self.enter_depth()?;
                let val_res = self.parse_expr();
                self.leave_depth();
                let val = val_res?;
                match self.advance() {
                    Some(Token::RParen) => Ok(val),
                    _ => Err("expected closing parenthesis ')'".to_owned()),
                }
            }
            Token::Ident(name) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.enter_depth()?;
                    self.advance();
                    let call_res = self.parse_call_args_and_eval(name);
                    self.leave_depth();
                    call_res
                } else {
                    self.resolve_var(name)
                }
            }
            other => Err(format!("unexpected token {other:?}")),
        }
    }

    fn parse_call_args_and_eval(&mut self, name: &str) -> Result<f64, String> {
        let mut args = Vec::new();
        if !matches!(self.peek(), Some(Token::RParen)) {
            loop {
                let arg = self.parse_expr()?;
                args.push(arg);
                match self.peek() {
                    Some(Token::Comma) => {
                        self.advance();
                    }
                    Some(Token::RParen) => break,
                    _ => {
                        return Err(format!(
                            "expected ',' or ')' in call to function '{name}'"
                        ));
                    }
                }
            }
        }
        match self.advance() {
            Some(Token::RParen) => self.eval_func(name, &args),
            _ => Err(format!("unclosed parenthesis in call to function '{name}'")),
        }
    }

    fn resolve_var(&self, name: &str) -> Result<f64, String> {
        let val = match name {
            "t" => Some(self.ctx.t),
            "time" => Some(self.ctx.time),
            "frame" => Some(self.ctx.frame),
            "fps" => Some(self.ctx.fps),
            "duration" => Some(self.ctx.duration),
            "value" => Some(self.ctx.value),
            "beat" => Some(self.ctx.beat),
            "vocal" => Some(self.ctx.vocal),
            "bass" => Some(self.ctx.bass),
            "drums" => Some(self.ctx.drums),
            "other" => Some(self.ctx.other),
            "energy" => Some(self.ctx.energy),
            "pi" => Some(PI),
            "tau" => Some(TAU),
            "e" => Some(E),
            _ => self.ctx.custom.get(name).copied(),
        };
        match val {
            Some(v) => Ok(sanitize_f64(v)),
            None => Err(format!("unknown variable '{name}'")),
        }
    }

    fn eval_func(&self, name: &str, args: &[f64]) -> Result<f64, String> {
        let require_arity = |expected: usize| -> Result<(), String> {
            if args.len() != expected {
                Err(format!(
                    "function '{name}' expects {expected} argument(s), got {}",
                    args.len()
                ))
            } else {
                Ok(())
            }
        };
        let arg = |idx: usize| -> Result<f64, String> {
            args.get(idx)
                .copied()
                .ok_or_else(|| format!("missing argument {idx} for function '{name}'"))
        };

        let result = match name {
            "sin" => {
                require_arity(1)?;
                arg(0)?.sin()
            }
            "cos" => {
                require_arity(1)?;
                arg(0)?.cos()
            }
            "tan" => {
                require_arity(1)?;
                arg(0)?.tan()
            }
            "abs" => {
                require_arity(1)?;
                arg(0)?.abs()
            }
            "sqrt" => {
                require_arity(1)?;
                let x = arg(0)?;
                if x < 0.0 {
                    return Err("sqrt of negative value".to_owned());
                }
                x.sqrt()
            }
            "floor" => {
                require_arity(1)?;
                arg(0)?.floor()
            }
            "ceil" => {
                require_arity(1)?;
                arg(0)?.ceil()
            }
            "round" => {
                require_arity(1)?;
                arg(0)?.round()
            }
            "min" => {
                require_arity(2)?;
                arg(0)?.min(arg(1)?)
            }
            "max" => {
                require_arity(2)?;
                arg(0)?.max(arg(1)?)
            }
            "pow" => {
                require_arity(2)?;
                arg(0)?.powf(arg(1)?)
            }
            "clamp" => {
                require_arity(3)?;
                let x = arg(0)?;
                let lo = arg(1)?;
                let hi = arg(2)?;
                let (min_v, max_v) = if lo <= hi { (lo, hi) } else { (hi, lo) };
                x.clamp(min_v, max_v)
            }
            "lerp" => {
                require_arity(3)?;
                let a = arg(0)?;
                let b = arg(1)?;
                let t = arg(2)?;
                a + (b - a) * t
            }
            "smoothstep" => {
                require_arity(3)?;
                let e0 = arg(0)?;
                let e1 = arg(1)?;
                let x = arg(2)?;
                let span = e1 - e0;
                if span.abs() < 1e-12 {
                    if x >= e1 { 1.0 } else { 0.0 }
                } else {
                    let s = ((x - e0) / span).clamp(0.0, 1.0);
                    s * s * (3.0 - 2.0 * s)
                }
            }
            "wiggle" => {
                require_arity(2)?;
                let freq = sanitize_f64(arg(0)?);
                let amp = sanitize_f64(arg(1)?);
                wiggle_noise(self.ctx.t * freq) * amp
            }
            "pulse" => {
                require_arity(2)?;
                let freq = sanitize_f64(arg(0)?);
                let duty = sanitize_f64(arg(1)?).clamp(0.0, 1.0);
                if freq <= 0.0 || duty <= 0.0 {
                    0.0
                } else if duty >= 1.0 {
                    1.0
                } else {
                    let phase = (self.ctx.t * freq).rem_euclid(1.0);
                    if phase < duty { 1.0 } else { 0.0 }
                }
            }
            _ => return Err(format!("unknown function '{name}'")),
        };

        check_finite(result, name)
    }
}

#[inline]
fn check_finite(v: f64, op: &str) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("{op} produced a non-finite value"))
    }
}

/// Parses and evaluates a math expression against `ctx` using a bounded-depth
/// recursive-descent parser.
///
/// Supports literals (including scientific notation), unary `+`/`-`, binary
/// `+ - * / ^` (with right-associative `^`), parentheses, all [`ExprContext`]
/// variables plus `custom`, constants (`pi`, `tau`, `e`), and built-in functions:
/// `sin`, `cos`, `tan`, `abs`, `min`, `max`, `clamp`, `lerp`, `smoothstep`,
/// `pow`, `sqrt`, `floor`, `ceil`, `round`, `wiggle(freq, amp)`, `pulse(freq, duty)`.
pub fn eval_expression(expr: &str, ctx: &ExprContext) -> Result<f64, String> {
    let tokens = tokenize(expr)?;
    let mut parser = Parser::new(&tokens, ctx);
    let value = parser.parse_expr()?;
    if let Some(trailing) = parser.peek() {
        return Err(format!("unexpected trailing token {trailing:?}"));
    }
    check_finite(value, "expression")
}

fn eval_keyframes(keyframes: &[Keyframe], t: f64, default_value: f64) -> f64 {
    let mut sorted: Vec<&Keyframe> = keyframes
        .iter()
        .filter(|kf| kf.time.is_finite())
        .collect();
    if sorted.is_empty() {
        return sanitize_f64(default_value);
    }
    sorted.sort_by(|a, b| a.time.total_cmp(&b.time));

    let Some(first) = sorted.first().copied() else {
        return sanitize_f64(default_value);
    };
    let Some(last) = sorted.last().copied() else {
        return sanitize_f64(default_value);
    };

    if sorted.len() == 1 || t <= first.time {
        return sanitize_f64(first.value);
    }
    if t >= last.time {
        return sanitize_f64(last.value);
    }

    for pair in sorted.windows(2) {
        let (Some(k0), Some(k1)) = (pair.first().copied(), pair.get(1).copied()) else {
            continue;
        };
        if t <= k1.time {
            let v0 = sanitize_f64(k0.value);
            let v1 = sanitize_f64(k1.value);
            let span = k1.time - k0.time;
            if span <= 1e-12 {
                return v1;
            }
            let u = ((t - k0.time) / span).clamp(0.0, 1.0);
            let out = match k0.interp {
                InterpMode::Hold => v0,
                InterpMode::Linear => v0 + (v1 - v0) * u,
                InterpMode::EaseIn => v0 + (v1 - v0) * (u * u * u),
                InterpMode::EaseOut => {
                    let inv = 1.0 - u;
                    v0 + (v1 - v0) * (1.0 - inv * inv * inv)
                }
                InterpMode::EaseInOut => {
                    let eased = u * u * (3.0 - 2.0 * u);
                    v0 + (v1 - v0) * eased
                }
                InterpMode::Bezier { x1, y1, x2, y2 } => {
                    v0 + (v1 - v0) * eval_bezier_ease(u, x1, y1, x2, y2)
                }
                InterpMode::Spring {
                    stiffness,
                    damping,
                    mass,
                } => v0 + (v1 - v0) * eval_spring_progress(u, stiffness, damping, mass),
            };
            return sanitize_f64(out);
        }
    }

    sanitize_f64(last.value)
}

fn sample_stem_envelope(env: &[f64], ctx: &ExprContext, attack_smooth: f64) -> f64 {
    if env.is_empty() {
        return 0.0;
    }
    let last_idx = env.len().saturating_sub(1);
    let pos = if ctx.duration > 1e-9 {
        (ctx.t / ctx.duration).clamp(0.0, 1.0) * last_idx as f64
    } else if ctx.fps > 1e-9 {
        (ctx.t * ctx.fps).clamp(0.0, last_idx as f64)
    } else {
        0.0
    };

    let lo_idx = (pos.floor() as usize).min(last_idx);
    let hi_idx = lo_idx.saturating_add(1).min(last_idx);
    let frac = (pos - lo_idx as f64).clamp(0.0, 1.0);

    let smooth = sanitize_f64(attack_smooth).clamp(0.0, 0.999);
    if smooth <= 1e-9 || env.len() == 1 {
        let a = sanitize_f64(env.get(lo_idx).copied().unwrap_or(0.0));
        let b = sanitize_f64(env.get(hi_idx).copied().unwrap_or(a));
        return sanitize_f64(a + (b - a) * frac);
    }

    let alpha = 1.0 - smooth;
    let start_idx = lo_idx.saturating_sub(EMA_LOOKBACK_LIMIT);
    let mut ema = sanitize_f64(env.get(start_idx).copied().unwrap_or(0.0));
    for idx in start_idx.saturating_add(1)..=lo_idx {
        let sample = sanitize_f64(env.get(idx).copied().unwrap_or(0.0));
        ema = ema * smooth + sample * alpha;
    }
    let ema_lo = ema;
    let ema_hi = if hi_idx > lo_idx {
        let sample = sanitize_f64(env.get(hi_idx).copied().unwrap_or(ema_lo));
        ema_lo * smooth + sample * alpha
    } else {
        ema_lo
    };

    sanitize_f64(ema_lo + (ema_hi - ema_lo) * frac)
}

fn stem_fallback_from_ctx(stem: &str, ctx: &ExprContext) -> f64 {
    let raw = match stem {
        "beat" => ctx.beat,
        "vocal" | "vocals" => ctx.vocal,
        "bass" => ctx.bass,
        "drums" | "drum" => ctx.drums,
        "other" => ctx.other,
        "energy" => ctx.energy,
        _ => ctx.custom.get(stem).copied().unwrap_or(0.0),
    };
    sanitize_f64(raw)
}

/// Evaluates a [`CurveTrack`] at `ctx`:
/// 1. Samples sorted keyframes (or falls back to `default_value` when empty).
/// 2. Applies `track.expression` with `ctx.value` set to the keyframed value.
/// 3. Applies `track.audio_mod` from `stem_envelope` (with EMA attack smoothing)
///    or matching stem fields on `ctx`, clamping optional `min`/`max`.
pub fn eval_track(
    track: &CurveTrack,
    ctx: &ExprContext,
    stem_envelope: Option<&[f64]>,
    default_value: f64,
) -> Result<f64, String> {
    let base = eval_keyframes(&track.keyframes, sanitize_f64(ctx.t), default_value);

    let mut val = if let Some(expr) = track.expression.as_deref() {
        if expr.trim().is_empty() {
            base
        } else {
            let mut local_ctx = ctx.clone();
            local_ctx.value = base;
            sanitize_f64(eval_expression(expr, &local_ctx)?)
        }
    } else {
        base
    };

    if let Some(binding) = track.audio_mod.as_ref() {
        let env_val = match stem_envelope {
            Some(env) if !env.is_empty() => {
                sample_stem_envelope(env, ctx, binding.attack_smooth)
            }
            _ => stem_fallback_from_ctx(&binding.stem, ctx),
        };
        val = sanitize_f64(val + env_val * sanitize_f64(binding.gain) + sanitize_f64(binding.bias));

        match (binding.min, binding.max) {
            (Some(lo), Some(hi)) => {
                let s_lo = sanitize_f64(lo);
                let s_hi = sanitize_f64(hi);
                let (min_v, max_v) = if s_lo <= s_hi {
                    (s_lo, s_hi)
                } else {
                    (s_hi, s_lo)
                };
                val = val.clamp(min_v, max_v);
            }
            (Some(lo), None) => {
                val = val.max(sanitize_f64(lo));
            }
            (None, Some(hi)) => {
                val = val.min(sanitize_f64(hi));
            }
            (None, None) => {}
        }
    }

    Ok(sanitize_f64(val))
}

/// Evaluates all `tracks` against `ctx` and `stem_envelopes`, inserting resulting
/// numeric values into a cloned JSON object based on `base_params` (non-objects
/// are treated as `{}`).
pub fn evaluate_animated_params(
    base_params: &Value,
    tracks: &[CurveTrack],
    ctx: &ExprContext,
    stem_envelopes: &BTreeMap<String, Vec<f64>>,
) -> Result<Value, String> {
    let mut map = match base_params {
        Value::Object(obj) => obj.clone(),
        _ => Map::new(),
    };

    for track in tracks {
        let default_value = map
            .get(&track.param)
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let stem_env = track
            .audio_mod
            .as_ref()
            .and_then(|binding| stem_envelopes.get(&binding.stem))
            .map(Vec::as_slice);
        let val = sanitize_f64(eval_track(track, ctx, stem_env, default_value)?);
        let num = Number::from_f64(val).ok_or_else(|| {
            format!(
                "animated parameter '{}' produced a non-finite value",
                track.param
            )
        })?;
        map.insert(track.param.clone(), Value::Number(num));
    }

    Ok(Value::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_ease_endpoints_midpoints_and_monotonicity() {
        assert_eq!(eval_bezier_ease(0.0, 0.42, 0.0, 0.58, 1.0), 0.0);
        assert_eq!(eval_bezier_ease(1.0, 0.42, 0.0, 0.58, 1.0), 1.0);
        let mid = eval_bezier_ease(0.5, 0.42, 0.0, 0.58, 1.0);
        assert!((mid - 0.5).abs() < 1e-6, "expected 0.5 midpoint, got {mid}");

        // Linear control points match identity.
        for i in 0..=20 {
            let u = i as f64 / 20.0;
            let y = eval_bezier_ease(u, 0.25, 0.25, 0.75, 0.75);
            assert!((y - u).abs() < 1e-6, "linear mismatch at u={u}: {y}");
        }

        // Verify strict monotonic ease-in-out and accuracy against curve definition.
        let mut prev = -1.0_f64;
        for i in 0..=100 {
            let u = i as f64 / 100.0;
            let y = eval_bezier_ease(u, 0.42, 0.0, 0.58, 1.0);
            assert!(y >= prev, "non-monotonic at u={u}: {y} < {prev}");
            prev = y;
        }

        // Overshoot y-control points stay finite and preserve endpoints.
        let over = eval_bezier_ease(0.7, 0.2, 1.6, 0.8, 1.2);
        assert!(over.is_finite() && over > 1.0);
        assert_eq!(eval_bezier_ease(-0.5, 0.4, 0.0, 0.6, 1.0), 0.0);
        assert_eq!(eval_bezier_ease(1.5, 0.4, 0.0, 0.6, 1.0), 1.0);
    }

    #[test]
    fn spring_progress_underdamped_critical_and_overdamped() {
        // Underdamped spring overshoots above 1.0.
        let mut max_under = 0.0_f64;
        for i in 0..=100 {
            let u = i as f64 / 100.0;
            let y = eval_spring_progress(u, 180.0, 12.0, 1.0);
            assert!(y.is_finite());
            max_under = max_under.max(y);
        }
        assert!(max_under > 1.1, "expected overshoot, got {max_under}");
        assert_eq!(eval_spring_progress(0.0, 180.0, 12.0, 1.0), 0.0);
        assert_eq!(eval_spring_progress(1.0, 180.0, 12.0, 1.0), 1.0);

        // Critically damped: zeta = 20 / (2 * sqrt(100)) = 1.0, monotonic <= 1.0.
        let mut prev_crit = -1.0_f64;
        for i in 0..=100 {
            let u = i as f64 / 100.0;
            let y = eval_spring_progress(u, 100.0, 20.0, 1.0);
            assert!(y.is_finite() && y >= prev_crit && y <= 1.0);
            prev_crit = y;
        }

        // Overdamped: zeta = 30 / (2 * sqrt(100)) = 1.5, slower monotonic convergence.
        let mut prev_over = -1.0_f64;
        for i in 0..=100 {
            let u = i as f64 / 100.0;
            let y = eval_spring_progress(u, 100.0, 30.0, 1.0);
            assert!(y.is_finite() && y >= prev_over && y <= 1.0);
            prev_over = y;
        }
        assert!(
            eval_spring_progress(0.3, 100.0, 30.0, 1.0)
                < eval_spring_progress(0.3, 100.0, 20.0, 1.0),
            "overdamped should settle slower than critically damped"
        );

        // Zero mass / stiffness / damping hazards must not NaN.
        assert!(eval_spring_progress(0.5, 0.0, 0.0, 0.0).is_finite());
        assert!(eval_spring_progress(0.5, 100.0, 0.0, 1.0).is_finite());
    }

    #[test]
    fn expression_precedence_functions_wiggle_pulse_and_errors() {
        let mut ctx = ExprContext::new(0.25, 24.0, 10.0, 2.0);
        ctx.bass = 0.5;
        ctx.custom.insert("boost".to_owned(), 3.0);

        // Precedence & right-associative exponentiation.
        assert!((eval_expression("1 + 2 * 3", &ctx).unwrap() - 7.0).abs() < 1e-12);
        assert!((eval_expression("2 ^ 3 ^ 2", &ctx).unwrap() - 512.0).abs() < 1e-12);
        assert!((eval_expression("-2 ^ 2", &ctx).unwrap() + 4.0).abs() < 1e-12);
        assert!((eval_expression("(-2) ^ 2", &ctx).unwrap() - 4.0).abs() < 1e-12);
        assert!((eval_expression("2 ^ -3", &ctx).unwrap() - 0.125).abs() < 1e-12);

        // Variables & constants.
        assert!((eval_expression("value + bass * boost", &ctx).unwrap() - 3.5).abs() < 1e-12);
        assert!((eval_expression("frame / fps - t", &ctx).unwrap()).abs() < 1e-12);
        assert!((eval_expression("tau - 2 * pi", &ctx).unwrap()).abs() < 1e-12);

        // Built-in math functions.
        assert!((eval_expression("clamp(5, 0, 2)", &ctx).unwrap() - 2.0).abs() < 1e-12);
        assert!((eval_expression("lerp(10, 20, 0.25)", &ctx).unwrap() - 12.5).abs() < 1e-12);
        assert!((eval_expression("smoothstep(0, 1, 0.5)", &ctx).unwrap() - 0.5).abs() < 1e-12);
        assert!((eval_expression("sin(pi / 2) + cos(0)", &ctx).unwrap() - 2.0).abs() < 1e-12);
        assert!((eval_expression("sqrt(abs(-9)) + floor(1.9) + ceil(1.1) + round(1.6)", &ctx).unwrap() - 8.0).abs() < 1e-12);
        assert!((eval_expression("pow(min(3, 5), max(1, 2))", &ctx).unwrap() - 9.0).abs() < 1e-12);

        // Wiggle determinism & amplitude bound.
        let w1 = eval_expression("wiggle(3.0, 0.4)", &ctx).unwrap();
        let w2 = eval_expression("wiggle(3.0, 0.4)", &ctx).unwrap();
        assert_eq!(w1, w2);
        assert!(w1.abs() <= 0.4 + 1e-12);

        // Pulse duty cycle.
        let mut pctx = ExprContext::new(0.1, 24.0, 10.0, 0.0);
        assert_eq!(eval_expression("pulse(2.0, 0.5)", &pctx).unwrap(), 1.0);
        pctx.t = 0.4;
        assert_eq!(eval_expression("pulse(2.0, 0.5)", &pctx).unwrap(), 0.0);

        // Error guards.
        assert!(eval_expression("", &ctx).is_err());
        assert!(eval_expression("1 / 0", &ctx).is_err());
        assert!(eval_expression("sqrt(-1)", &ctx).is_err());
        assert!(eval_expression("unknown_var + 1", &ctx).is_err());
        assert!(eval_expression("unknown_fn(1)", &ctx).is_err());
        assert!(eval_expression("sin(1, 2)", &ctx).is_err());
        assert!(eval_expression("1 + (2 * 3", &ctx).is_err());
        assert!(eval_expression("1 2", &ctx).is_err());

        // Recursion depth guard.
        let deep = format!("{}{}", "(".repeat(80), format!("1{}", ")".repeat(80)));
        assert!(eval_expression(&deep, &ctx).is_err());
    }

    #[test]
    fn eval_track_combines_keyframes_expression_and_audio_mod() {
        let track = CurveTrack {
            param: "exposure".to_owned(),
            keyframes: vec![
                Keyframe {
                    time: 2.0,
                    value: 10.0,
                    interp: InterpMode::Linear,
                },
                Keyframe {
                    time: 0.0,
                    value: 0.0,
                    interp: InterpMode::Linear,
                },
            ],
            expression: Some("value * 2 + 1".to_owned()),
            audio_mod: Some(AudioModBinding {
                stem: "bass".to_owned(),
                gain: 4.0,
                bias: -0.5,
                attack_smooth: 0.0,
                min: Some(0.0),
                max: Some(12.0),
            }),
        };

        let ctx = ExprContext::new(1.0, 24.0, 2.0, 0.0);
        let env = [0.0, 0.5, 1.0];
        // At t=1.0: keyframe=5.0, expr=11.0, audio_mod=0.5*4.0 - 0.5 = +1.5 => 12.5 clamped to 12.0
        let val = eval_track(&track, &ctx, Some(&env), 0.0).unwrap();
        assert!((val - 12.0).abs() < 1e-9);

        // Hold interpolation keeps start value until next keyframe.
        let hold_track = CurveTrack {
            param: "cut".to_owned(),
            keyframes: vec![
                Keyframe {
                    time: 0.0,
                    value: 3.0,
                    interp: InterpMode::Hold,
                },
                Keyframe {
                    time: 1.0,
                    value: 9.0,
                    interp: InterpMode::Linear,
                },
            ],
            expression: None,
            audio_mod: None,
        };
        let hold_ctx = ExprContext::new(0.99, 24.0, 1.0, 0.0);
        assert_eq!(eval_track(&hold_track, &hold_ctx, None, 0.0).unwrap(), 3.0);

        // EMA smoothing damps a sudden impulse.
        let smooth_track = CurveTrack {
            param: "bloom".to_owned(),
            keyframes: vec![],
            expression: None,
            audio_mod: Some(AudioModBinding {
                stem: "drums".to_owned(),
                gain: 1.0,
                bias: 0.0,
                attack_smooth: 0.8,
                min: None,
                max: None,
            }),
        };
        let impulse = [0.0, 0.0, 1.0];
        let s_ctx = ExprContext::new(1.0, 24.0, 1.0, 0.0);
        let smoothed = eval_track(&smooth_track, &s_ctx, Some(&impulse), 0.0).unwrap();
        assert!((smoothed - 0.2).abs() < 1e-9, "expected EMA 0.2, got {smoothed}");
    }

    #[test]
    fn evaluate_animated_params_updates_object() {
        let base = serde_json::json!({
            "intensity": 1.0,
            "mode": "cinema"
        });
        let tracks = vec![
            CurveTrack {
                param: "intensity".to_owned(),
                keyframes: vec![],
                expression: Some("value + bass * 0.5".to_owned()),
                audio_mod: None,
            },
            CurveTrack {
                param: "glow".to_owned(),
                keyframes: vec![
                    Keyframe {
                        time: 0.0,
                        value: 0.0,
                        interp: InterpMode::EaseInOut,
                    },
                    Keyframe {
                        time: 2.0,
                        value: 1.0,
                        interp: InterpMode::Linear,
                    },
                ],
                expression: None,
                audio_mod: Some(AudioModBinding {
                    stem: "energy".to_owned(),
                    gain: 0.25,
                    bias: 0.0,
                    attack_smooth: 0.0,
                    min: Some(0.0),
                    max: Some(1.0),
                }),
            },
        ];

        let mut ctx = ExprContext::new(1.0, 24.0, 2.0, 0.0);
        ctx.bass = 0.8;
        let mut envs = BTreeMap::new();
        envs.insert("energy".to_owned(), vec![0.0, 0.4, 1.0]);

        let out = evaluate_animated_params(&base, &tracks, &ctx, &envs).unwrap();
        assert_eq!(out.get("mode").and_then(Value::as_str), Some("cinema"));
        assert!((out.get("intensity").and_then(Value::as_f64).unwrap() - 1.4).abs() < 1e-9);
        assert!((out.get("glow").and_then(Value::as_f64).unwrap() - 0.6).abs() < 1e-9);
    }
}
