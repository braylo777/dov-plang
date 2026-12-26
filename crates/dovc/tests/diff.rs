//! Differential test: 300 generated programs, each built at -O0, at -O2 and with ASan + UBSan.
//!
//! A small interpreter in this file gives the expected stdout, stderr and exit code, with the
//! panic message and its line. It shares no code with `dovc`. All 900 runs must agree with it.
//!
//! - Programs use i64, bool, [i64], functions, shadowed names, `if`, bounded `while`, `return`
//!   and `defer`. Many of them panic: overflow, division by zero, index or range out of bounds.
//! - The operand order of .dov is unspecified (SPEC §8). When 2 operands of one expression both
//!   print or panic, the result depends on that order, so the generator drops the program.
//! - The seed is fixed. A failure prints the program.
//! - For speed, one `cc` call builds 25 programs into one binary. Its argument selects one.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const SEED: u64 = 0x5eed_d1ff;
const PROGRAMS: usize = 300;
const PER_BINARY: usize = 25;
const JOBS: usize = 4;
const MAX_STEPS: u32 = 50_000;
const MAX_LEN: usize = 2_000;
const STOP_AFTER: usize = 5;

// ---------- the generated language ----------

#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Int,
    Bool,
    Slice,
}

const TYPES: [Ty; 3] = [Ty::Int, Ty::Bool, Ty::Slice];

impl Ty {
    fn dov(self) -> &'static str {
        match self {
            Ty::Int => "i64",
            Ty::Bool => "bool",
            Ty::Slice => "[i64]",
        }
    }
}

enum Expr {
    Int(i64),
    Bool(bool),
    /// The slot in the frame, and the name in the source. Two slots can share one name.
    Var(usize, String),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Call(usize, Vec<Expr>),
    Len(Box<Expr>),
    Items(Vec<Expr>),
    Append(Box<[Expr; 2]>),
    Concat(Box<[Expr; 2]>),
    Index(Box<[Expr; 2]>),
    Range(Box<[Expr; 3]>),
}

enum Kind {
    Decl(usize, String, Ty, bool, Expr),
    Assign(usize, String, Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    Print(Vec<Expr>),
    /// `show(xs);` prints each item of a slice.
    Show(Expr),
    Defer(Vec<Expr>),
    Return(Expr),
}

struct Stmt {
    kind: Kind,
    line: u32,
}

struct Func {
    params: Vec<Ty>,
    ret: Option<Ty>,
    slots: usize,
    body: Vec<Stmt>,
}

// ---------- generator ----------

/// xorshift64* — small, deterministic.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize]
    }
}

struct Var {
    slot: usize,
    name: String,
    ty: Ty,
    assignable: bool,
}

struct Gen<'a> {
    r: &'a mut Rng,
    fns: Vec<Func>,
    scopes: Vec<Vec<Var>>,
    slots: usize,
    ret: Option<Ty>,
}

fn bx(e: Expr) -> Box<Expr> {
    Box::new(e)
}

impl Gen<'_> {
    /// Visible variables of type `ty`. An inner name hides the same outer name.
    fn vars(&self, ty: Ty, assignable: bool) -> Vec<(usize, String)> {
        let mut seen: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for v in self.scopes.iter().rev().flatten() {
            if seen.contains(&v.name.as_str()) {
                continue;
            }
            seen.push(&v.name);
            if v.ty == ty && (v.assignable || !assignable) {
                out.push((v.slot, v.name.clone()));
            }
        }
        out
    }

    fn var(&mut self, ty: Ty, assignable: bool) -> Option<(usize, String)> {
        let mut vs = self.vars(ty, assignable);
        if vs.is_empty() {
            return None;
        }
        let i = self.r.below(vs.len() as u64) as usize;
        Some(vs.swap_remove(i))
    }

    fn declare(&mut self, name: String, ty: Ty, assignable: bool) -> usize {
        let slot = self.slots;
        self.slots += 1;
        self.scopes.last_mut().unwrap().push(Var {
            slot,
            name,
            ty,
            assignable,
        });
        slot
    }

    fn int(&mut self) -> Expr {
        match self.r.below(100) {
            0..=59 => Expr::Int(self.r.below(10) as i64),
            60..=79 => Expr::Int(self.r.below(1000) as i64),
            80..=91 => Expr::Neg(bx(Expr::Int(self.r.below(10) as i64))),
            92..=94 => Expr::Int(i64::MAX),
            // i64::MIN has no literal in .dov.
            95..=96 => Expr::Bin(
                "-",
                bx(Expr::Neg(bx(Expr::Int(i64::MAX)))),
                bx(Expr::Int(1)),
            ),
            _ => Expr::Int((self.r.next() >> 2) as i64),
        }
    }

    fn call(&mut self, ty: Ty, depth: u32) -> Option<Expr> {
        let ok: Vec<usize> = (0..self.fns.len())
            .filter(|&i| self.fns[i].ret == Some(ty))
            .collect();
        if ok.is_empty() {
            return None;
        }
        let f = self.r.pick(&ok);
        let params = self.fns[f].params.clone();
        let args = params.iter().map(|&t| self.expr(t, depth)).collect();
        Some(Expr::Call(f, args))
    }

    fn expr(&mut self, ty: Ty, depth: u32) -> Expr {
        if depth == 0 || self.r.chance(20) {
            if self.r.chance(75) {
                if let Some((slot, name)) = self.var(ty, false) {
                    return Expr::Var(slot, name);
                }
            }
            return match ty {
                Ty::Int => self.int(),
                Ty::Bool => Expr::Bool(self.r.chance(50)),
                Ty::Slice => {
                    let n = 1 + self.r.below(4);
                    Expr::Items((0..n).map(|_| self.int()).collect())
                }
            };
        }
        let d = depth - 1;
        if self.r.chance(15) {
            if let Some(c) = self.call(ty, d) {
                return c;
            }
        }
        match ty {
            Ty::Int => match self.r.below(10) {
                0 => Expr::Neg(bx(self.expr(Ty::Int, d))),
                1 => Expr::Len(bx(self.expr(Ty::Slice, d))),
                2 | 3 => {
                    if self.r.chance(95) {
                        let i = Expr::Int(self.r.below(3) as i64);
                        return Expr::Index(Box::new([self.long_slice(d), i]));
                    }
                    Expr::Index(Box::new([self.expr(Ty::Slice, d), self.expr(Ty::Int, d)]))
                }
                _ => {
                    let op = self.r.pick(&["+", "-", "*", "/", "%"]);
                    let a = self.expr(Ty::Int, d);
                    let b = if matches!(op, "/" | "%") && self.r.chance(80) {
                        Expr::Int(1 + self.r.below(9) as i64)
                    } else {
                        self.expr(Ty::Int, d)
                    };
                    Expr::Bin(op, bx(a), bx(b))
                }
            },
            Ty::Bool => {
                let (ops, t): (&[&'static str], Ty) = match self.r.below(6) {
                    0 => return Expr::Not(bx(self.expr(Ty::Bool, d))),
                    1 => (&["==", "!="], Ty::Bool),
                    2 | 3 => (&["&&", "||"], Ty::Bool),
                    _ => (&["<", "<=", ">", ">=", "==", "!="], Ty::Int),
                };
                let op = self.r.pick(ops);
                Expr::Bin(op, bx(self.expr(t, d)), bx(self.expr(t, d)))
            }
            Ty::Slice => match self.r.below(6) {
                0 => Expr::Concat(Box::new([self.expr(Ty::Slice, d), self.expr(Ty::Slice, d)])),
                1 | 2 => self.range(d),
                _ => Expr::Append(Box::new([self.expr(Ty::Slice, d), self.expr(Ty::Int, d)])),
            },
        }
    }

    /// A slice with at least 3 items.
    fn long_slice(&mut self, depth: u32) -> Expr {
        let more = (0..3).map(|_| self.int()).collect();
        Expr::Concat(Box::new([self.expr(Ty::Slice, depth), Expr::Items(more)]))
    }

    /// A range of a slice. Most ranges are a part of a variable, so views share one buffer.
    fn range(&mut self, depth: u32) -> Expr {
        let lo = Expr::Int(self.r.below(3) as i64);
        let var = self.var(Ty::Slice, false);
        if var.is_none() && self.r.chance(95) {
            let xs = self.long_slice(depth);
            return Expr::Range(Box::new([xs, lo, Expr::Int(3)]));
        }
        let (Some((slot, name)), true) = (var, self.r.chance(95)) else {
            let hi = self.expr(Ty::Int, depth);
            return Expr::Range(Box::new([self.expr(Ty::Slice, depth), lo, hi]));
        };
        let xs = || Expr::Var(slot, name.clone());
        let len = || Expr::Len(bx(xs()));
        let half = || Expr::Bin("/", bx(len()), bx(Expr::Int(2)));
        let (lo, hi) = match self.r.below(3) {
            0 => (Expr::Int(0), half()),
            1 => (half(), len()),
            _ => (Expr::Int(0), len()),
        };
        Expr::Range(Box::new([xs(), lo, hi]))
    }

    /// 1 to 3 values for `print`.
    fn printed(&mut self) -> Vec<Expr> {
        (0..1 + self.r.below(3))
            .map(|_| {
                let t = self.r.pick(&[Ty::Int, Ty::Int, Ty::Bool]);
                self.expr(t, 2)
            })
            .collect()
    }

    /// A block with its own scope. With `ret` it ends with a `return` that can use its names.
    fn block(&mut self, depth: u32, len: u64, ret: Option<Ty>) -> Vec<Stmt> {
        self.scopes.push(Vec::new());
        let mut out = Vec::new();
        for _ in 0..len {
            self.stmt(depth, &mut out);
        }
        if let Some(t) = ret {
            let kind = Kind::Return(self.expr(t, 2));
            out.push(Stmt { kind, line: 0 });
        }
        self.scopes.pop();
        out
    }

    fn stmt(&mut self, depth: u32, out: &mut Vec<Stmt>) {
        let mut push = |kind| out.push(Stmt { kind, line: 0 });
        match self.r.below(if depth == 0 { 12 } else { 18 }) {
            0..=3 => {
                let ty = self.r.pick(&TYPES);
                let e = if ty == Ty::Slice && self.r.chance(20) {
                    Expr::Items(Vec::new())
                } else {
                    self.expr(ty, 3)
                };
                // A small set of names, so an inner block often hides an outer name.
                let name = format!("v{}", self.r.below(8));
                if self.scopes.last().unwrap().iter().any(|v| v.name == name) {
                    return;
                }
                let mutable = self.r.chance(70);
                let slot = self.declare(name.clone(), ty, mutable);
                push(Kind::Decl(slot, name, ty, mutable, e));
            }
            4..=7 => {
                let ty = self.r.pick(&TYPES);
                if let Some((slot, name)) = self.var(ty, true) {
                    let e = self.expr(ty, 3);
                    push(Kind::Assign(slot, name, e));
                }
            }
            8 | 9 => push(Kind::Print(self.printed())),
            10 => push(Kind::Show(self.expr(Ty::Slice, 2))),
            11 => push(Kind::Defer(self.printed())),
            12..=14 => {
                let c = self.expr(Ty::Bool, 2);
                let n = 1 + self.r.below(3);
                let ret = self.ret.filter(|_| self.r.chance(30));
                let then = self.block(depth - 1, n, ret);
                let n = self.r.below(3);
                let els = self.block(depth - 1, n, None);
                push(Kind::If(c, then, els));
            }
            _ => {
                // `var k = 0; while k < n { ...; k = k + 1; }`. No other statement assigns `k`.
                let name = format!("k{}", self.slots);
                let slot = self.declare(name.clone(), Ty::Int, false);
                let k = || bx(Expr::Var(slot, name.clone()));
                push(Kind::Decl(slot, name.clone(), Ty::Int, true, Expr::Int(0)));
                let limit = Expr::Int(self.r.below(12) as i64);
                let mut c = Expr::Bin("<", k(), bx(limit));
                if self.r.chance(30) {
                    c = Expr::Bin("&&", bx(c), bx(self.expr(Ty::Bool, 2)));
                }
                let n = 1 + self.r.below(4);
                let mut body = self.block(depth - 1, n, None);
                let next = Expr::Bin("+", k(), bx(Expr::Int(1)));
                body.push(Stmt {
                    kind: Kind::Assign(slot, name.clone(), next),
                    line: 0,
                });
                push(Kind::While(c, body));
            }
        }
    }

    fn func(&mut self, ret: Option<Ty>) {
        let n = if ret.is_some() { self.r.below(4) } else { 0 };
        let params: Vec<Ty> = (0..n).map(|_| self.r.pick(&TYPES)).collect();
        self.ret = ret;
        self.slots = 0;
        self.scopes = vec![Vec::new()];
        for (i, &t) in params.iter().enumerate() {
            self.declare(format!("p{i}"), t, false);
        }
        self.scopes.push(Vec::new());
        let mut body = Vec::new();
        for _ in 0..4 + self.r.below(6) {
            self.stmt(2, &mut body);
        }
        let mut push = |kind| body.push(Stmt { kind, line: 0 });
        if let Some(t) = ret {
            push(Kind::Return(self.expr(t, 2)));
        } else {
            // `main` ends with the final value of each variable.
            for t in TYPES {
                for (slot, name) in self.vars(t, false) {
                    let v = Expr::Var(slot, name);
                    push(if t == Ty::Slice {
                        Kind::Show(v)
                    } else {
                        Kind::Print(vec![v])
                    });
                }
            }
        }
        self.fns.push(Func {
            params,
            ret,
            slots: self.slots,
            body,
        });
    }
}

// ---------- source text ----------

fn list(es: &[Expr]) -> String {
    es.iter().map(text).collect::<Vec<_>>().join(", ")
}

fn text(e: &Expr) -> String {
    match e {
        Expr::Int(v) => v.to_string(),
        Expr::Bool(b) => b.to_string(),
        Expr::Var(_, n) => n.clone(),
        Expr::Neg(a) => format!("(-{})", text(a)),
        Expr::Not(a) => format!("(!{})", text(a)),
        Expr::Bin(op, a, b) => format!("({} {op} {})", text(a), text(b)),
        Expr::Call(f, args) => format!("f{f}({})", list(args)),
        Expr::Len(a) => format!("len({})", text(a)),
        Expr::Items(es) => format!("[{}]", list(es)),
        Expr::Append(p) => format!("append({})", list(&p[..])),
        Expr::Concat(p) => format!("concat({})", list(&p[..])),
        Expr::Index(p) => format!("{}[{}]", text(&p[0]), text(&p[1])),
        Expr::Range(p) => format!("{}[{}..{}]", text(&p[0]), text(&p[1]), text(&p[2])),
    }
}

/// Source text with one statement on each line. It also sets the line of each statement.
#[derive(Default)]
struct Printer {
    out: String,
    line: u32,
}

impl Printer {
    fn put(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push('\n');
        self.line += 1;
    }

    fn stmts(&mut self, body: &mut [Stmt]) {
        for s in body {
            s.line = self.line + 1;
            match &mut s.kind {
                Kind::Decl(_, n, t, mutable, e) => {
                    let kw = if *mutable { "var" } else { "let" };
                    self.put(&format!("{kw} {n}: {} = {};", t.dov(), text(e)));
                }
                Kind::Assign(_, n, e) => self.put(&format!("{n} = {};", text(e))),
                Kind::Print(es) => self.put(&format!("print({});", list(es))),
                Kind::Show(e) => self.put(&format!("show({});", text(e))),
                Kind::Defer(es) => self.put(&format!("defer print({});", list(es))),
                Kind::Return(e) => self.put(&format!("return {};", text(e))),
                Kind::If(c, then, els) => {
                    self.put(&format!("if {} {{", text(c)));
                    self.stmts(then);
                    self.put("} else {");
                    self.stmts(els);
                    self.put("}");
                }
                Kind::While(c, body) => {
                    self.put(&format!("while {} {{", text(c)));
                    self.stmts(body);
                    self.put("}");
                }
            }
        }
    }

    fn program(mut self, fns: &mut [Func]) -> String {
        let last = fns.len() - 1;
        for (i, f) in fns.iter_mut().enumerate() {
            let ps: Vec<String> = (f.params.iter().enumerate())
                .map(|(i, t)| format!("p{i}: {}", t.dov()))
                .collect();
            match f.ret {
                Some(t) => self.put(&format!("fn f{i}({}) -> {} {{", ps.join(", "), t.dov())),
                None => {
                    assert_eq!(i, last);
                    self.put("fn main() {");
                }
            }
            self.stmts(&mut f.body);
            self.put("}");
        }
        self.put("fn show(xs: [i64]) {\nvar i = 0;\nwhile i < len(xs) {");
        self.put("print(\"[\", i, \"] \", xs[i]);\ni = i + 1;\n}\n}");
        self.out
    }
}

// ---------- interpreter ----------

#[derive(Clone)]
enum Val {
    Int(i64),
    Bool(bool),
    Slice(Vec<i64>),
}

impl Val {
    fn int(self) -> i64 {
        match self {
            Val::Int(v) => v,
            _ => unreachable!("typed generator"),
        }
    }
    fn bool(self) -> bool {
        match self {
            Val::Bool(v) => v,
            _ => unreachable!("typed generator"),
        }
    }
    fn slice(self) -> Vec<i64> {
        match self {
            Val::Slice(v) => v,
            _ => unreachable!("typed generator"),
        }
    }
}

enum Stop {
    Panic(&'static str, u32),
    /// Too long, too large, or the result depends on the operand order.
    Drop,
}

type Res<T> = Result<T, Stop>;
type Frame = Vec<Option<Val>>;

struct Interp<'a> {
    fns: &'a [Func],
    out: String,
    steps: u32,
}

impl Interp<'_> {
    fn tick(&mut self) -> Res<()> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(Stop::Drop);
        }
        Ok(())
    }

    /// Evaluate operands that C can evaluate in any order. At most 1 may print or panic.
    fn operands(&mut self, es: &[&Expr], fr: &Frame, line: u32) -> Res<Vec<Val>> {
        let (mut vals, mut effects, mut panic) = (Vec::new(), 0, None);
        for e in es {
            let before = self.out.len();
            match self.eval(e, fr, line) {
                Ok(v) => {
                    vals.push(v);
                    effects += usize::from(self.out.len() > before);
                }
                Err(Stop::Drop) => return Err(Stop::Drop),
                Err(p) => {
                    effects += 1;
                    panic = Some(p);
                }
            }
        }
        match panic {
            _ if effects > 1 => Err(Stop::Drop),
            Some(p) => Err(p),
            None => Ok(vals),
        }
    }

    fn ints(&mut self, es: &[Expr], fr: &Frame, line: u32) -> Res<Vec<i64>> {
        let vs = self.operands(&es.iter().collect::<Vec<_>>(), fr, line)?;
        Ok(vs.into_iter().map(Val::int).collect())
    }

    fn eval(&mut self, e: &Expr, fr: &Frame, line: u32) -> Res<Val> {
        self.tick()?;
        let panic = |m| Err(Stop::Panic(m, line));
        Ok(match e {
            Expr::Int(v) => Val::Int(*v),
            Expr::Bool(b) => Val::Bool(*b),
            Expr::Var(slot, _) => fr[*slot].clone().expect("declared before use"),
            Expr::Neg(a) => match self.eval(a, fr, line)?.int().checked_neg() {
                Some(v) => Val::Int(v),
                None => return panic("integer overflow in unary `-`"),
            },
            Expr::Not(a) => Val::Bool(!self.eval(a, fr, line)?.bool()),
            Expr::Bin("&&", a, b) => {
                Val::Bool(self.eval(a, fr, line)?.bool() && self.eval(b, fr, line)?.bool())
            }
            Expr::Bin("||", a, b) => {
                Val::Bool(self.eval(a, fr, line)?.bool() || self.eval(b, fr, line)?.bool())
            }
            Expr::Bin(op, a, b) => {
                let mut vs = self.operands(&[a, b], fr, line)?.into_iter();
                let (a, b) = (vs.next().unwrap(), vs.next().unwrap());
                if let (Val::Bool(a), Val::Bool(b)) = (&a, &b) {
                    return Ok(Val::Bool((a == b) == (*op == "==")));
                }
                let (a, b) = (a.int(), b.int());
                let (r, message) = match *op {
                    "<" => return Ok(Val::Bool(a < b)),
                    "<=" => return Ok(Val::Bool(a <= b)),
                    ">" => return Ok(Val::Bool(a > b)),
                    ">=" => return Ok(Val::Bool(a >= b)),
                    "==" => return Ok(Val::Bool(a == b)),
                    "!=" => return Ok(Val::Bool(a != b)),
                    "+" => (a.checked_add(b), "integer overflow in `+`"),
                    "-" => (a.checked_sub(b), "integer overflow in `-`"),
                    "*" => (a.checked_mul(b), "integer overflow in `*`"),
                    "/" if b == 0 => (None, "division by zero"),
                    "/" => (a.checked_div(b), "integer overflow in `/`"),
                    "%" if b == 0 => (None, "remainder by zero"),
                    "%" => (Some(a.wrapping_rem(b)), ""),
                    _ => unreachable!("operator {op}"),
                };
                match r {
                    Some(v) => Val::Int(v),
                    None => return panic(message),
                }
            }
            Expr::Call(f, args) => {
                let vs = self.operands(&args.iter().collect::<Vec<_>>(), fr, line)?;
                self.call(*f, vs)?.expect("a function with a value")
            }
            Expr::Len(a) => Val::Int(self.eval(a, fr, line)?.slice().len() as i64),
            Expr::Items(es) => Val::Slice(self.ints(es, fr, line)?),
            Expr::Append(p) | Expr::Concat(p) => {
                let mut vs = self.operands(&[&p[0], &p[1]], fr, line)?.into_iter();
                let mut xs = vs.next().unwrap().slice();
                match vs.next().unwrap() {
                    Val::Slice(ys) => xs.extend(ys),
                    y => xs.push(y.int()),
                }
                if xs.len() > MAX_LEN {
                    return Err(Stop::Drop);
                }
                Val::Slice(xs)
            }
            Expr::Index(p) => {
                let mut vs = self.operands(&[&p[0], &p[1]], fr, line)?.into_iter();
                let (xs, i) = (vs.next().unwrap().slice(), vs.next().unwrap().int());
                match usize::try_from(i).ok().and_then(|i| xs.get(i)) {
                    Some(v) => Val::Int(*v),
                    None => return panic("slice index out of bounds"),
                }
            }
            Expr::Range(p) => {
                let mut vs = self.operands(&[&p[0], &p[1], &p[2]], fr, line)?.into_iter();
                let xs = vs.next().unwrap().slice();
                let (a, b) = (vs.next().unwrap().int(), vs.next().unwrap().int());
                if a < 0 || a > b || b > xs.len() as i64 {
                    return panic("slice range out of bounds");
                }
                Val::Slice(xs[a as usize..b as usize].to_vec())
            }
        })
    }

    fn call(&mut self, f: usize, args: Vec<Val>) -> Res<Option<Val>> {
        let f = &self.fns[f];
        let mut fr: Frame = args.into_iter().map(Some).collect();
        fr.resize_with(f.slots, || None);
        self.block(&f.body, &mut fr)
    }

    fn print(&mut self, es: &[Expr], fr: &Frame, line: u32) -> Res<()> {
        for e in es {
            match self.eval(e, fr, line)? {
                Val::Int(v) => write!(self.out, "{v}").unwrap(),
                v => write!(self.out, "{}", v.bool()).unwrap(),
            }
        }
        self.out.push('\n');
        Ok(())
    }

    /// `Some(v)` means that a `return` ran. The deferred prints run last, the latest one first.
    fn block(&mut self, body: &[Stmt], fr: &mut Frame) -> Res<Option<Val>> {
        let mut deferred = Vec::new();
        let mut returned = None;
        for s in body {
            self.tick()?;
            let line = s.line;
            match &s.kind {
                Kind::Decl(slot, .., e) | Kind::Assign(slot, _, e) => {
                    fr[*slot] = Some(self.eval(e, fr, line)?);
                }
                Kind::Print(es) => self.print(es, fr, line)?,
                Kind::Show(e) => {
                    for (i, x) in self.eval(e, fr, line)?.slice().iter().enumerate() {
                        writeln!(self.out, "[{i}] {x}").unwrap();
                    }
                }
                Kind::Defer(es) => deferred.push((es, line)),
                Kind::Return(e) => returned = Some(self.eval(e, fr, line)?),
                Kind::If(c, then, els) => {
                    let c = self.eval(c, fr, line)?.bool();
                    returned = self.block(if c { then } else { els }, fr)?;
                }
                Kind::While(c, body) => {
                    while returned.is_none() && self.eval(c, fr, line)?.bool() {
                        returned = self.block(body, fr)?;
                    }
                }
            }
            if returned.is_some() {
                break;
            }
        }
        for (es, line) in deferred.into_iter().rev() {
            self.print(es, fr, line)?;
        }
        Ok(returned)
    }
}

// ---------- the test ----------

struct Case {
    src: String,
    stdout: String,
    /// The panic message, or "" when the program ends normally.
    message: &'static str,
    stderr: String,
}

/// Generate one program and its expected result. `None` means that the program was dropped.
fn case(r: &mut Rng) -> Option<Case> {
    let mut g = Gen {
        r,
        fns: Vec::new(),
        scopes: Vec::new(),
        slots: 0,
        ret: None,
    };
    for _ in 0..1 + g.r.below(3) {
        let t = g.r.pick(&TYPES);
        g.func(Some(t));
    }
    g.func(None);
    let mut fns = g.fns;
    let src = Printer::default().program(&mut fns);
    let mut m = Interp {
        fns: &fns,
        out: String::new(),
        steps: 0,
    };
    let (message, stderr) = match m.call(fns.len() - 1, Vec::new()) {
        Ok(_) => ("", String::new()),
        Err(Stop::Panic(msg, line)) => (msg, format!("dov panic: {msg} (line {line})\n")),
        Err(Stop::Drop) => return None,
    };
    Some(Case {
        src,
        stdout: m.out,
        message,
        stderr,
    })
}

const SAN: &[&str] = &[
    "-O1",
    "-g",
    "-fsanitize=address,undefined",
    "-fno-sanitize-recover=all",
];

fn cc(args: &[&str], out: &Path, files: &[PathBuf]) -> Result<(), String> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let o = Command::new(cc)
        .args(["-std=c11", "-w"])
        .args(args)
        .arg("-o")
        .arg(out)
        .args(files)
        .output()
        .map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).into_owned())
    }
}

/// Can this machine build and run a sanitizer binary? `DOV_REQUIRE_SAN=1` makes "no" a failure.
fn sanitizers() -> bool {
    let dir = dovc::scratch_dir().unwrap();
    let (c, exe) = (dir.join("probe.c"), dir.join("probe"));
    std::fs::write(&c, "int main(void) { return 0; }\n").unwrap();
    let ok = cc(SAN, &exe, &[c]).is_ok() && Command::new(&exe).status().is_ok_and(|s| s.success());
    assert!(
        ok || std::env::var_os("DOV_REQUIRE_SAN").is_none(),
        "DOV_REQUIRE_SAN is set but the sanitizers do not work"
    );
    ok
}

/// Write the C of up to 25 programs, the runtime and a `main` that selects one of them.
fn write_batch(cases: &[Case]) -> (PathBuf, Vec<PathBuf>) {
    let dir = dovc::scratch_dir().unwrap();
    let mut files = Vec::new();
    let mut put = |name: String, body: &str| {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        files.push(p);
    };
    let (mut protos, mut table) = (String::new(), String::new());
    for (i, c) in cases.iter().enumerate() {
        let body = dovc::compile_file(&c.src, "diff.dov")
            .unwrap_or_else(|e| panic!("a generated program does not compile: {e}\n{}", c.src));
        // Everything else in the generated C is `static`, so the programs link together.
        put(format!("p{i}.c"), &format!("#define main prog_{i}\n{body}"));
        writeln!(protos, "int prog_{i}(void);").unwrap();
        write!(table, "prog_{i}, ").unwrap();
    }
    put("dov_rt.c".into(), dovc::RUNTIME_C);
    // `alarm` stops a program that hangs, so a wrong loop is a failure and not a stuck test.
    let main = format!(
        "#include <stdlib.h>\n#include <unistd.h>\n{protos}\
         static int (*const progs[])(void) = {{ {table} }};\n\
         int main(int argc, char **argv) {{\n    (void)argc;\n    alarm(10);\n    \
         return progs[atoi(argv[1])]();\n}}\n"
    );
    put("main.c".into(), &main);
    std::fs::write(dir.join("dov_rt.h"), dovc::RUNTIME_H).unwrap();
    (dir, files)
}

#[test]
fn compiled_programs_match_the_interpreter() {
    let start = std::time::Instant::now();
    let mut r = Rng(SEED);
    let (mut cases, mut dropped) = (Vec::new(), 0);
    while cases.len() < PROGRAMS {
        match case(&mut r) {
            Some(c) => cases.push(c),
            None => dropped += 1,
        }
    }
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &cases {
        *kinds.entry(c.message).or_default() += 1;
    }
    eprintln!("{PROGRAMS} programs, {dropped} dropped, by panic message: {kinds:?}");
    // The mix must stay useful: many normal ends, many panics, and each kind of panic.
    let normal = kinds.get("").copied().unwrap_or(0);
    assert!(
        (100..=250).contains(&normal),
        "{normal} programs end normally"
    );
    assert!(kinds.len() >= 9, "fewer than 8 kinds of panic");

    let mut levels: Vec<(&str, &[&str])> = vec![("-O0", &["-O0"]), ("-O2", &["-O2"])];
    if sanitizers() {
        levels.push(("ASan+UBSan", SAN));
    } else {
        eprintln!("note: sanitizers unavailable; skipping the ASan+UBSan runs");
    }
    let batches: Vec<_> = (cases.chunks(PER_BINARY))
        .map(|b| (b, write_batch(b)))
        .collect();
    let jobs: Vec<_> = (batches.iter())
        .flat_map(|b| levels.iter().map(move |l| (b, l)))
        .collect();

    let (next, agree) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let failed = Mutex::new(Vec::new());
    let enough = || failed.lock().unwrap().len() >= STOP_AFTER;
    std::thread::scope(|s| {
        for _ in 0..JOBS {
            s.spawn(|| {
                while let Some(((batch, (dir, files)), (tag, flags))) =
                    jobs.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let exe = dir.join(format!("prog{tag}"));
                    if let Err(e) = cc(flags, &exe, files) {
                        failed
                            .lock()
                            .unwrap()
                            .push(format!("cc {tag} failed:\n{e}"));
                        continue;
                    }
                    for (i, c) in batch.iter().enumerate() {
                        if enough() {
                            return;
                        }
                        let o = Command::new(&exe)
                            .arg(i.to_string())
                            .env("ASAN_OPTIONS", "detect_leaks=0:abort_on_error=0")
                            .output()
                            .unwrap();
                        let code = if c.message.is_empty() { 0 } else { 101 };
                        let want = (Some(code), c.stdout.as_str(), c.stderr.as_str());
                        let stdout = String::from_utf8_lossy(&o.stdout);
                        let stderr = String::from_utf8_lossy(&o.stderr);
                        let got = (o.status.code(), &*stdout, &*stderr);
                        if want == got {
                            agree.fetch_add(1, Ordering::Relaxed);
                        } else {
                            failed.lock().unwrap().push(format!(
                                "{tag}\n--- program\n{}--- expected\n{want:?}\n--- got\n{got:?}",
                                c.src
                            ));
                        }
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    let total = PROGRAMS * levels.len();
    let agree = agree.into_inner();
    eprintln!(
        "{agree} of {total} runs agree, {:.1} s",
        start.elapsed().as_secs_f64()
    );
    assert!(
        failed.is_empty(),
        "{} failures (the test stops at {STOP_AFTER}):\n{}",
        failed.len(),
        failed.join("\n\n")
    );
    assert_eq!(agree, total);
}
