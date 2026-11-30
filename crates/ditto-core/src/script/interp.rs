//! Runs a parsed script, following ChaiScript's evaluator (chaiscript_eval.hpp).
//!
//! The rules that differ from most languages, and that scripts written for Ditto rely on:
//!
//! * A variable keeps the type of its first value: `var i = 1; i = 2.7` leaves `i` at 2, and
//!   `i = "text"` is an error.
//! * `var b = a` copies `a`; a function parameter *is* the caller's value, so a function can
//!   change it.
//! * A function sees its parameters, its own variables and `global`s, never the variables
//!   of the code that called it. `clip` is such a variable too, as in Ditto.
//! * A condition must be `true` or `false`; a number is not accepted.
//! * The value of a script, a block or a function is the value of its last statement.
//!
//! Every node evaluated costs one step, checked against the budget, the clock and the memory
//! in use, so a script can neither hang nor grow without bound.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use regex::Regex;

use super::ast::{AssignOp, BinOp, Case, CaseKind, Catch, Expr, FnDef, IfBranch, Node, Param, Pos, Program, StrPiece, Sym, UnOp};
use super::builtins::{self, Seq};
use super::clip::Work;
use super::regex::{NoAnswer, SEARCHES, SHORT_TEXT, search_until};
use super::value::{self, ArithError, Closure, ErrorClass, ErrorInfo, Func, Num, NumKind, Ref, Slot, Text, Val, Value};
use super::{Limits, ScriptEnv};

/// How deep evaluation may nest (blocks, expressions and calls together). The stack a
/// script runs on is sized for this, and watched as well (`Interp::stack_room`).
pub(crate) const MAX_EVAL_DEPTH: u32 = 1200;
/// How deep containers may nest for `==` and `to_string`.
pub(crate) const MAX_VALUE_DEPTH: u32 = 64;
/// How many steps pass between two looks at the clock and at the memory in use.
const LOOK_EVERY: u64 = 256;

pub(crate) enum FaultKind {
    /// Something a script can `catch`.
    Error(ErrorClass),
    /// A limit was reached: the script stops, whatever it wraps in `try`.
    Limit,
}

/// Why a script stopped early.
pub(crate) struct Fault {
    pub kind: FaultKind,
    pub pos: Pos,
    pub message: String,
    /// What `throw` threw.
    pub thrown: Option<Value>,
}

/// What interrupts evaluation.
pub(crate) enum Stop {
    Fault(Box<Fault>),
    Return(Val),
    Break(Pos),
    Continue(Pos),
}

pub(crate) type Eval<T = Val> = Result<T, Stop>;

pub(crate) fn fault(class: ErrorClass, pos: Pos, message: impl Into<String>) -> Stop {
    Stop::Fault(Box::new(Fault { kind: FaultKind::Error(class), pos, message: message.into(), thrown: None }))
}

/// The script is at fault (ChaiScript's `eval_error`).
pub(crate) fn eval_fault(pos: Pos, message: impl Into<String>) -> Stop {
    fault(ErrorClass::Eval, pos, message)
}

pub(crate) fn limit_fault(pos: Pos, message: impl Into<String>) -> Stop {
    Stop::Fault(Box::new(Fault { kind: FaultKind::Limit, pos, message: message.into(), thrown: None }))
}

pub(crate) fn arith_fault(pos: Pos, operator: &str, error: ArithError) -> Stop {
    match error {
        ArithError::DivideByZero => fault(ErrorClass::Arithmetic, pos, "Arithmetic error: divide by zero"),
        ArithError::NotForFloats => eval_fault(pos, format!("Error with numeric operator calling: {operator} works on whole numbers only")),
        ArithError::CharOutOfRange => eval_fault(pos, format!("Error with numeric operator calling: {operator} would leave the range of characters")),
    }
}

/// A count as a person reads it: 5,000,000.
fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Where the stack is now, near enough: the address of a local variable.
#[inline(never)]
fn stack_mark() -> usize {
    let mark = 0u8;
    std::hint::black_box(&mark) as *const u8 as usize
}

type Scope = Vec<(Sym, Ref)>;

pub(crate) struct Interp<'a> {
    prog: &'a Program,
    pub(super) clip: Work<'a>,
    pub(super) env: &'a ScriptEnv,
    limits: Limits,
    steps: u64,
    /// The step count at which the clock and the memory are looked at next.
    next_look: u64,
    deadline: Instant,
    depth: u32,
    calls: u32,
    /// Where the stack was when the script started, and how much of it the script may use.
    stack_base: usize,
    stack_room: usize,
    /// One list of scopes per function being run; the first belongs to the script itself.
    frames: Vec<Vec<Scope>>,
    globals: HashMap<Sym, Ref>,
    functions: HashMap<Sym, Vec<Rc<FnDef>>>,
    output: String,
    output_cut: bool,
    regexes: HashMap<(String, bool, bool), Rc<Regex>>,
}

impl<'a> Interp<'a> {
    /// `stack_room` is how many bytes of the current thread's stack the script may use from
    /// here on. The depth of evaluation is bounded by a count; this bounds it by what is
    /// really there, so that no script can run off the end of the stack whatever the size
    /// of the engine's own frames in this build.
    pub(crate) fn new(prog: &'a Program, clip: Work<'a>, env: &'a ScriptEnv, limits: &Limits, stack_room: usize) -> Self {
        value::set_limit(limits.max_memory_bytes);
        // `clip` is a variable of the script's outermost scope, exactly as Ditto adds it.
        let root: Scope = prog.syms.find("clip").map(|sym| (sym, Slot::new(Value::Clip))).into_iter().collect();
        Interp {
            prog,
            clip,
            env,
            limits: limits.clone(),
            steps: 0,
            next_look: LOOK_EVERY,
            // A limit too large to add to the clock is no limit: a year will do.
            deadline: Instant::now().checked_add(Duration::from_millis(limits.max_millis)).unwrap_or_else(|| Instant::now() + Duration::from_secs(365 * 24 * 3600)),
            depth: 0,
            calls: 0,
            stack_base: stack_mark(),
            stack_room,
            frames: vec![vec![root]],
            globals: HashMap::new(),
            functions: HashMap::new(),
            output: String::new(),
            output_cut: false,
            regexes: HashMap::new(),
        }
    }

    /// Run the script; its value is that of its last statement or of `return`.
    pub(crate) fn run(&mut self) -> Result<Val, Box<Fault>> {
        let prog = self.prog;
        let mut last = Val::void();
        for node in &prog.body {
            match self.eval(node) {
                Ok(value) => last = value,
                Err(Stop::Return(value)) => {
                    last = value;
                    break;
                }
                Err(stop) => return Err(Self::outside_loop(stop)),
            }
        }
        // A copy that was refused in the very last step.
        match self.reserve(prog.body.last().map_or(Pos::default(), |node| node.pos), 0) {
            Err(stop) => Err(Self::outside_loop(stop)),
            Ok(()) => Ok(last),
        }
    }

    /// `break` and `continue` that no loop took.
    fn outside_loop(stop: Stop) -> Box<Fault> {
        let (pos, word) = match stop {
            Stop::Fault(fault) => return fault,
            Stop::Break(pos) => (pos, "break"),
            Stop::Continue(pos) => (pos, "continue"),
            Stop::Return(_) => (Pos::default(), "return"),
        };
        Box::new(Fault { kind: FaultKind::Error(ErrorClass::Eval), pos, message: format!("Unexpected `{word}` statement outside of a loop"), thrown: None })
    }

    pub(crate) fn steps(&self) -> u64 {
        self.steps
    }

    pub(crate) fn into_parts(self) -> (Work<'a>, String) {
        (self.clip, self.output)
    }

    pub(super) fn name(&self, sym: Sym) -> &'a str {
        let prog = self.prog;
        prog.syms.name(sym)
    }

    /// Whether a function of this name can be called: the script's own or a built-in one.
    pub(super) fn has_function(&self, name: &str) -> bool {
        self.prog.syms.find(name).is_some_and(|sym| self.functions.contains_key(&sym)) || builtins::exists(name)
    }

    // ---- limits -----------------------------------------------------------------------

    fn tick(&mut self, pos: Pos) -> Eval<()> {
        // What was copied since the last step is paid for now.
        self.steps = self.steps.saturating_add(1 + value::take_copied() / 16);
        if self.steps > self.limits.max_steps {
            return Err(limit_fault(pos, format!("The script was stopped after {} step{}: it may be going round in circles", grouped(self.limits.max_steps), if self.limits.max_steps == 1 { "" } else { "s" })));
        }
        // Steps come one at a time and, from built-in functions, many at once: whichever
        // way the count passes the mark, the clock is looked at.
        if self.steps >= self.next_look {
            self.next_look = self.steps.saturating_add(LOOK_EVERY);
            self.look_at_the_clock(pos)?;
        }
        self.reserve(pos, 0)
    }

    fn look_at_the_clock(&self, pos: Pos) -> Eval<()> {
        if Instant::now() > self.deadline {
            return Err(limit_fault(pos, format!("The script was stopped after {} ms: it took too long", self.limits.max_millis)));
        }
        Ok(())
    }

    /// Run a regular expression over `text`. A search cannot be interrupted, and a pattern
    /// can be written that takes minutes over a long text, so all but a short text is
    /// searched on a thread of its own that is waited for only while the script has time.
    pub(super) fn search<T: Send + 'static>(&mut self, pos: Pos, text: String, search: impl FnOnce(&str) -> T + Send + 'static) -> Eval<T> {
        self.look_at_the_clock(pos)?;
        if text.len() <= SHORT_TEXT {
            return Ok(search(&text));
        }
        // Starting a search costs more than a step.
        self.work(pos, 1024)?;
        match search_until(&SEARCHES, self.deadline, move || search(&text)) {
            Ok(found) => Ok(found),
            Err(NoAnswer::TooSlow) => Err(limit_fault(pos, format!("The script was stopped after {} ms: the regular expression took too long over this text", self.limits.max_millis))),
            Err(NoAnswer::Busy) => Err(limit_fault(pos, "The script was stopped: regular expressions that took too long in earlier runs are still being worked on. Try again in a moment")),
            Err(NoAnswer::Failed) => Err(limit_fault(pos, "The script was stopped: the regular expression could not be run")),
        }
    }

    /// Count work a built-in function does on `items` characters or elements.
    pub(super) fn work(&mut self, pos: Pos, items: usize) -> Eval<()> {
        self.steps = self.steps.saturating_add(items as u64 / 16);
        self.tick(pos)
    }

    /// Fail if `bytes` more would take the script over its memory limit.
    pub(super) fn reserve(&mut self, pos: Pos, bytes: usize) -> Eval<()> {
        if value::refused() || value::live_bytes().saturating_add(bytes) > self.limits.max_memory_bytes {
            return Err(limit_fault(pos, format!("The script was stopped: it needs more memory than the {} MB a script may use", self.limits.max_memory_bytes / (1024 * 1024))));
        }
        Ok(())
    }

    /// How many more bytes the script may use.
    pub(super) fn memory_left(&self) -> usize {
        self.limits.max_memory_bytes.saturating_sub(value::live_bytes())
    }

    /// `print` and `puts` are collected, never written to a console.
    pub(super) fn print(&mut self, text: &str) {
        if self.output_cut {
            return;
        }
        let room = self.limits.max_output_bytes.saturating_sub(self.output.len());
        if text.len() <= room {
            self.output.push_str(text);
        } else {
            let mut cut = room;
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            self.output.push_str(&text[..cut]);
            self.output.push_str("\n[more output is not shown]\n");
            self.output_cut = true;
        }
    }

    /// The compiled form of a regular expression, kept for the rest of the run.
    pub(super) fn regex(&mut self, pos: Pos, pattern: &str, whole: bool, unicode: bool) -> Eval<Rc<Regex>> {
        let key = (pattern.to_string(), whole, unicode);
        if let Some(found) = self.regexes.get(&key) {
            return Ok(found.clone());
        }
        // Compiling a large pattern takes a while, and cannot be interrupted either.
        self.look_at_the_clock(pos)?;
        self.work(pos, pattern.len() * 16)?;
        let compiled = Rc::new(super::regex::compile(pattern, whole, unicode).map_err(|message| fault(ErrorClass::Runtime, pos, message))?);
        if self.regexes.len() >= 64 {
            self.regexes.clear();
        }
        self.regexes.insert(key, compiled.clone());
        Ok(compiled)
    }

    // ---- scopes -----------------------------------------------------------------------

    fn push_scope(&mut self) {
        if let Some(frame) = self.frames.last_mut() {
            frame.push(Vec::new());
        }
    }

    fn pop_scope(&mut self) {
        if let Some(frame) = self.frames.last_mut() {
            frame.pop();
        }
    }

    fn lookup(&self, sym: Sym) -> Option<Ref> {
        let frame = self.frames.last()?;
        for scope in frame.iter().rev() {
            if let Some((_, slot)) = scope.iter().rev().find(|(name, _)| *name == sym) {
                return Some(slot.clone());
            }
        }
        self.globals.get(&sym).cloned()
    }

    /// Add a variable to the innermost scope.
    fn bind(&mut self, pos: Pos, sym: Sym, slot: Ref) -> Eval<()> {
        let name = self.name(sym);
        let Some(scope) = self.frames.last_mut().and_then(|frame| frame.last_mut()) else { return Ok(()) };
        if scope.iter().any(|(existing, _)| *existing == sym) {
            return Err(eval_fault(pos, format!("Variable redefined '{name}'")));
        }
        scope.push((sym, slot));
        Ok(())
    }

    fn declare(&mut self, pos: Pos, sym: Sym) -> Eval<Ref> {
        let slot = Slot::new(Value::Undef);
        self.bind(pos, sym, slot.clone())?;
        Ok(slot)
    }

    // ---- evaluation -------------------------------------------------------------------

    pub(super) fn eval(&mut self, node: &Node) -> Eval {
        self.tick(node.pos)?;
        if self.depth >= MAX_EVAL_DEPTH || self.stack_base.abs_diff(stack_mark()) > self.stack_room {
            return Err(limit_fault(node.pos, "The script was stopped: its blocks, expressions and function calls are nested too deeply"));
        }
        self.depth += 1;
        let result = self.eval_node(node);
        self.depth -= 1;
        result
    }

    fn eval_node(&mut self, node: &Node) -> Eval {
        let pos = node.pos;
        match &node.kind {
            Expr::Bool(b) => Ok(Val::bool(*b)),
            Expr::Num(n) => Ok(Val::Temp(Value::Num(*n))),
            Expr::Str(chars) => {
                self.reserve(pos, value::text_bytes(chars.len()))?;
                Ok(Val::Temp(Value::Str(Text::from_chars(chars.to_vec()))))
            }
            Expr::Interpolated(pieces) => self.eval_interpolated(pos, pieces),
            Expr::Id(sym) => self.eval_id(pos, *sym),
            Expr::Var(sym) | Expr::VarRef(sym) => Ok(Val::Ref(self.declare(pos, *sym)?)),
            Expr::Global(sym) => Ok(Val::Ref(self.globals.entry(*sym).or_insert_with(|| Slot::new(Value::Undef)).clone())),
            Expr::Unary(op, operand) => self.eval_unary(pos, *op, operand),
            Expr::Binary(op, a, b) => {
                let left = self.eval(a)?;
                let right = self.eval(b)?;
                self.binary_op(pos, *op, &left, &right)
            }
            Expr::And(a, b) => {
                let left = self.eval(a)?;
                if !self.truth(a.pos, &left, "the left side of &&")? {
                    return Ok(Val::bool(false));
                }
                let right = self.eval(b)?;
                Ok(Val::bool(self.truth(b.pos, &right, "the right side of &&")?))
            }
            Expr::Or(a, b) => {
                let left = self.eval(a)?;
                if self.truth(a.pos, &left, "the left side of ||")? {
                    return Ok(Val::bool(true));
                }
                let right = self.eval(b)?;
                Ok(Val::bool(self.truth(b.pos, &right, "the right side of ||")?))
            }
            Expr::Ternary(cond, yes, no) => {
                let chosen = self.eval(cond)?;
                if self.truth(cond.pos, &chosen, "the condition before ?")? { self.eval(yes) } else { self.eval(no) }
            }
            Expr::Assign(op, target, value) => self.eval_assign(pos, *op, target, value),
            Expr::Call(callee, args) => self.eval_call(pos, callee, args),
            Expr::Method(receiver, name, args) => self.eval_method(pos, receiver, *name, args),
            Expr::Index(base, index) => {
                let base = self.eval(base)?;
                let index = self.eval(index)?;
                self.index(pos, &base, &index)
            }
            Expr::Vector(items) => {
                let mut slots = value::List::new();
                for item in items {
                    let slot = self.eval(item)?.into_own_slot();
                    slots.edit(|places| places.push(slot));
                }
                Ok(Val::Temp(Value::Vector(slots)))
            }
            Expr::Map(pairs) => self.eval_map(pairs),
            Expr::Range(first, last) => {
                let first = self.eval(first)?;
                let last = self.eval(last)?;
                builtins::generate_range(self, pos, &first, &last)
            }
            Expr::Lambda(def) => self.eval_lambda(def),
            Expr::Def(def) => self.eval_def(pos, def),
            Expr::Block(body) => {
                self.push_scope();
                let result = self.eval_all(body);
                self.pop_scope();
                result
            }
            Expr::If(branches, otherwise) => self.eval_if(branches, otherwise.as_deref()),
            Expr::While(cond, body) => {
                self.push_scope();
                let result = self.run_loop(None, Some(cond), None, body);
                self.pop_scope();
                result
            }
            Expr::For(init, cond, step, body) => {
                self.push_scope();
                let result = self.run_loop(init.as_deref(), cond.as_deref(), step.as_deref(), body);
                self.pop_scope();
                result
            }
            Expr::ForEach(var, container, body) => self.eval_for_each(pos, *var, container, body),
            Expr::Switch(subject, cases) => {
                self.push_scope();
                let result = self.eval_switch(subject, cases);
                self.pop_scope();
                result
            }
            Expr::Try(block, catches, finally) => self.eval_try(block, catches, finally.as_deref()),
            Expr::Return(value) => {
                let value = match value {
                    Some(node) => self.eval(node)?,
                    None => Val::void(),
                };
                Err(Stop::Return(value))
            }
            Expr::Break => Err(Stop::Break(pos)),
            Expr::Continue => Err(Stop::Continue(pos)),
        }
    }

    /// Statements in the current scope; the value is that of the last one.
    fn eval_all(&mut self, nodes: &[Node]) -> Eval {
        let mut last = Val::void();
        for node in nodes {
            last = self.eval(node)?;
        }
        Ok(last)
    }

    fn eval_id(&mut self, pos: Pos, sym: Sym) -> Eval {
        if let Some(slot) = self.lookup(sym) {
            return Ok(Val::Ref(slot));
        }
        let name = self.name(sym);
        if self.functions.contains_key(&sym) || builtins::exists(name) {
            return Ok(Val::Temp(Value::Func(Func::Named(sym))));
        }
        if let Some(op) = BinOp::from_symbol(name) {
            return Ok(Val::Temp(Value::Func(Func::Operator(op))));
        }
        // ChaiScript's message, and why, when the reason is its scoping.
        let hidden = self.frames.len() > 1 && self.frames.first().is_some_and(|frame| frame.iter().any(|scope| scope.iter().any(|(s, _)| *s == sym)));
        let hint = if !hidden {
            ""
        } else if name == "clip" {
            " (a function does not see clip: hand it over as a parameter, as in Ditto)"
        } else {
            " (a function does not see the variables outside it: hand it over as a parameter or declare it with global)"
        };
        Err(eval_fault(pos, format!("Can not find object: {name}{hint}")))
    }

    fn eval_interpolated(&mut self, pos: Pos, pieces: &[StrPiece]) -> Eval {
        let mut out = Text::new();
        for piece in pieces {
            match piece {
                StrPiece::Text(chars) => {
                    self.reserve(pos, value::text_bytes(chars.len()))?;
                    out.push_chars(chars);
                }
                StrPiece::Code(nodes) => {
                    let value = self.eval_all(nodes)?;
                    let text = builtins::to_text(self, pos, &value)?;
                    self.reserve(pos, value::text_bytes(text.len()))?;
                    out.push_chars(&text);
                }
            }
        }
        Ok(Val::Temp(Value::Str(out)))
    }

    fn eval_map(&mut self, pairs: &[(Node, Node)]) -> Eval {
        let mut map = value::Entries::default();
        for (key, item) in pairs {
            let slot = self.eval(item)?.into_own_slot();
            let key_value = self.eval(key)?;
            let key_text = match &*key_value.get() {
                Value::Str(text) => text.clone(),
                other => return Err(eval_fault(key.pos, format!("The key of a Map entry must be a string: this is {}", other.describe()))),
            };
            map.insert(key_text, slot);
        }
        Ok(Val::Temp(Value::Map(map)))
    }

    /// A condition, which ChaiScript only accepts as `true` or `false`.
    pub(super) fn truth(&self, pos: Pos, value: &Val, what: &str) -> Eval<bool> {
        match &*value.get() {
            Value::Bool(b) => Ok(*b),
            other => {
                let hint = if matches!(other, Value::Num(_)) { ". ChaiScript wants true or false there: compare the number, as in == 1 or != 0" } else { "" };
                Err(eval_fault(pos, format!("Condition not boolean: {what} is {}{hint}", other.describe())))
            }
        }
    }

    fn eval_unary(&mut self, pos: Pos, op: UnOp, operand: &Node) -> Eval {
        let value = self.eval(operand)?;
        let number = match &*value.get() {
            Value::Bool(b) if op == UnOp::Not => return Ok(Val::bool(!b)),
            Value::Num(n) if op != UnOp::Not => *n,
            other => {
                let hint = if op == UnOp::Not && matches!(other, Value::Num(_)) { ": ! needs true or false, so compare the number first, as in == 0" } else { "" };
                return Err(eval_fault(pos, format!("Error with prefix operator evaluation: '{}' cannot be used on {}{hint}", op.symbol(), other.describe())));
            }
        };
        match op {
            UnOp::Inc | UnOp::Dec => {
                let Val::Ref(slot) = value else {
                    return Err(eval_fault(pos, format!("Error with prefix operator evaluation: '{}' needs a variable to change", op.symbol())));
                };
                let next = number.step(op == UnOp::Inc).map_err(|e| arith_fault(pos, op.symbol(), e))?;
                Slot::set(&slot, Value::Num(next));
                Ok(Val::Ref(slot))
            }
            _ => Ok(Val::Temp(Value::Num(Num::unary(op, number).map_err(|e| arith_fault(pos, op.symbol(), e))?))),
        }
    }

    /// `left op right` for every pair of types ChaiScript has the operator for.
    pub(super) fn binary_op(&mut self, pos: Pos, op: BinOp, left: &Val, right: &Val) -> Eval {
        let (a, b) = (left.get(), right.get());
        let compared = |ordering: std::cmp::Ordering| match op {
            BinOp::Eq => Some(ordering.is_eq()),
            BinOp::Ne => Some(ordering.is_ne()),
            BinOp::Lt => Some(ordering.is_lt()),
            BinOp::Le => Some(ordering.is_le()),
            BinOp::Gt => Some(ordering.is_gt()),
            BinOp::Ge => Some(ordering.is_ge()),
            _ => None,
        };
        let found = match (&*a, &*b) {
            (Value::Num(x), Value::Num(y)) => Some(Val::Temp(Num::binary(op, *x, *y).map_err(|e| arith_fault(pos, op.symbol(), e))?)),
            (Value::Str(x), Value::Str(y)) if op == BinOp::Add => {
                self.reserve(pos, value::text_bytes(x.len() + y.len()))?;
                let mut joined = Vec::with_capacity(x.len() + y.len());
                joined.extend_from_slice(x.chars());
                joined.extend_from_slice(y.chars());
                Some(Val::Temp(Value::Str(Text::from_chars(joined))))
            }
            (Value::Str(x), Value::Num(Num::Char(c))) if op == BinOp::Add => {
                self.reserve(pos, value::text_bytes(x.len() + 1))?;
                let mut joined = x.chars().to_vec();
                joined.push(*c);
                Some(Val::Temp(Value::Str(Text::from_chars(joined))))
            }
            (Value::Str(x), Value::Str(y)) => {
                self.work(pos, x.len().min(y.len()))?;
                compared(x.chars().cmp(y.chars())).map(Val::bool)
            }
            (Value::Bool(x), Value::Bool(y)) if matches!(op, BinOp::Eq | BinOp::Ne) => Some(Val::bool((x == y) == (op == BinOp::Eq))),
            (x, y) if matches!(op, BinOp::Eq | BinOp::Ne) => self.equal(pos, x, y, 0)?.map(|same| Val::bool(same == (op == BinOp::Eq))),
            _ => None,
        };
        match found {
            Some(value) => Ok(value),
            None => {
                let hint = match (&*a, &*b) {
                    (Value::Str(_), Value::Num(_)) | (Value::Num(_), Value::Str(_)) if op == BinOp::Add => ": to join a number to text, turn it into text first with to_string(...)",
                    (Value::Bool(_), Value::Num(_)) | (Value::Num(_), Value::Bool(_)) => ": true and false are not numbers in ChaiScript. A function of clip answers 1 or 0, so compare with 1 or 0",
                    _ => "",
                };
                Err(eval_fault(pos, format!("Can not find appropriate '{}' operator for {} and {}{hint}", op.symbol(), a.describe(), b.describe())))
            }
        }
    }

    /// `a == b` where ChaiScript has such an operator for the two; `None` where it has none.
    pub(super) fn equal(&mut self, pos: Pos, a: &Value, b: &Value, depth: u32) -> Eval<Option<bool>> {
        if depth > MAX_VALUE_DEPTH {
            return Err(limit_fault(pos, "The script was stopped: the values to compare are nested too deeply"));
        }
        Ok(Some(match (a, b) {
            (Value::Num(x), Value::Num(y)) => matches!(Num::binary(BinOp::Eq, *x, *y), Ok(Value::Bool(true))),
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Str(x), Value::Str(y)) => {
                self.work(pos, x.len().min(y.len()))?;
                x == y
            }
            (Value::Vector(x), Value::Vector(y)) => {
                if x.len() != y.len() {
                    return Ok(Some(false));
                }
                self.work(pos, x.len() * 16)?;
                for (p, q) in x.iter().zip(y.iter()) {
                    // Elements ChaiScript cannot compare count as different (its `eq`).
                    if !Rc::ptr_eq(p, q) && self.equal(pos, &p.get(), &q.get(), depth + 1)? != Some(true) {
                        return Ok(Some(false));
                    }
                }
                true
            }
            (Value::Map(x), Value::Map(y)) => {
                if x.len() != y.len() {
                    return Ok(Some(false));
                }
                self.work(pos, x.len() * 16)?;
                for ((key_x, p), (key_y, q)) in x.iter().zip(y.iter()) {
                    if key_x != key_y || (!Rc::ptr_eq(p, q) && self.equal(pos, &p.get(), &q.get(), depth + 1)? != Some(true)) {
                        return Ok(Some(false));
                    }
                }
                true
            }
            (Value::Func(x), Value::Func(y)) => match (x, y) {
                (Func::Named(p), Func::Named(q)) => p == q,
                (Func::Lambda(p), Func::Lambda(q)) => Rc::ptr_eq(p, q),
                (Func::Operator(p), Func::Operator(q)) => p == q,
                _ => false,
            },
            _ => return Ok(None),
        }))
    }

    // ---- assignment -------------------------------------------------------------------

    fn eval_assign(&mut self, pos: Pos, op: AssignOp, target: &Node, value: &Node) -> Eval {
        // As in ChaiScript, the right side is evaluated first.
        let value = self.eval(value)?;
        match op {
            AssignOp::Alias => self.alias(pos, target, value),
            AssignOp::Compound(operator) => {
                let target = self.eval(target)?;
                self.compound(pos, operator, target, &value)
            }
            AssignOp::Set => match &target.kind {
                // `var &x = y`: x is another name for y.
                Expr::VarRef(sym) => {
                    let slot = value.into_shared_slot();
                    self.bind(pos, *sym, slot.clone())?;
                    Ok(Val::Ref(slot))
                }
                Expr::Index(base, index) => {
                    let base = self.eval(base)?;
                    let index = self.eval(index)?;
                    if matches!(&*base.get(), Value::Str(_)) {
                        return self.set_char(pos, base, &index, &value);
                    }
                    let element = self.index(pos, &base, &index)?;
                    self.assign(pos, element, value)
                }
                _ => {
                    let target = self.eval(target)?;
                    self.assign(pos, target, value)
                }
            },
        }
    }

    /// `target = value` with ChaiScript's rules: a new variable takes any value (a copy,
    /// unless the value is a temporary), a number keeps its type, anything else must be
    /// given a value of its own type.
    pub(super) fn assign(&mut self, pos: Pos, target: Val, value: Val) -> Eval {
        enum Plan {
            Take,
            Number(NumKind, Num),
            Mismatch(String),
        }
        let Val::Ref(slot) = target else {
            return Err(eval_fault(pos, "Error, cannot assign to temporary value."));
        };
        let plan = {
            let (current, new) = (slot.get(), value.get());
            match (&*current, &*new) {
                (Value::Undef, _) => Plan::Take,
                (Value::Num(old), Value::Num(n)) => Plan::Number(old.kind(), *n),
                (old, n) if std::mem::discriminant(old) == std::mem::discriminant(n) && !matches!(old, Value::Void) => Plan::Take,
                (old, n) => Plan::Mismatch(format!(
                    "Unable to find appropriate '=' operator: this holds {} and cannot be given {} (in ChaiScript a variable keeps the type of its first value)",
                    old.describe(),
                    n.describe()
                )),
            }
        };
        match plan {
            Plan::Take => {
                let value = value.into_value();
                Slot::set(&slot, value);
            }
            Plan::Number(kind, number) => Slot::set(&slot, Value::Num(number.cast(kind))),
            Plan::Mismatch(message) => return Err(eval_fault(pos, message)),
        }
        Ok(Val::Ref(slot))
    }

    /// `target op= value`.
    fn compound(&mut self, pos: Pos, op: BinOp, target: Val, value: &Val) -> Eval {
        let symbol = format!("{}=", op.symbol());
        let Val::Ref(slot) = target else {
            return Err(eval_fault(pos, format!("Unable to find appropriate '{symbol}' operator: its left side must be a variable")));
        };
        enum Plan {
            Number(Num, Num),
            Append(Vec<char>),
            Mismatch(String),
        }
        let plan = {
            let (current, new) = (slot.get(), value.get());
            match (&*current, &*new) {
                (Value::Num(old), Value::Num(n)) if !op.is_comparison() => Plan::Number(*old, *n),
                (Value::Str(_), Value::Str(text)) if op == BinOp::Add => Plan::Append(text.chars().to_vec()),
                (Value::Str(_), Value::Num(Num::Char(c))) if op == BinOp::Add => Plan::Append(vec![*c]),
                (old, n) => {
                    let hint = if matches!((old, n), (Value::Str(_), Value::Num(_))) { ": to add a number to text, turn it into text first with to_string(...)" } else { "" };
                    Plan::Mismatch(format!("Unable to find appropriate '{symbol}' operator for {} and {}{hint}", old.describe(), n.describe()))
                }
            }
        };
        match plan {
            // The result is computed in the common type and stored in the variable's own.
            Plan::Number(old, number) => match Num::binary(op, old, number).map_err(|e| arith_fault(pos, &symbol, e))? {
                Value::Num(result) => Slot::set(&slot, Value::Num(result.cast(old.kind()))),
                _ => return Err(eval_fault(pos, format!("Unable to find appropriate '{symbol}' operator"))),
            },
            Plan::Append(chars) => {
                self.reserve(pos, value::text_bytes(chars.len()))?;
                self.work(pos, chars.len())?;
                if let Value::Str(text) = &mut *slot.get_mut() {
                    text.push_chars(&chars);
                }
            }
            Plan::Mismatch(message) => return Err(eval_fault(pos, message)),
        }
        Ok(Val::Ref(slot))
    }

    /// `target := value`: the name on the left becomes another name for the value on the right.
    fn alias(&mut self, pos: Pos, target: &Node, value: Val) -> Eval {
        let slot = value.into_shared_slot();
        match target.kind {
            Expr::Var(sym) | Expr::VarRef(sym) => self.bind(pos, sym, slot.clone())?,
            Expr::Global(sym) => {
                self.globals.insert(sym, slot.clone());
            }
            Expr::Id(sym) => {
                let name = self.name(sym);
                let found = match self.frames.last_mut() {
                    Some(frame) => frame.iter_mut().rev().find_map(|scope| scope.iter_mut().rev().find(|(s, _)| *s == sym)).map(|entry| &mut entry.1),
                    None => None,
                };
                let binding = match found {
                    Some(binding) => binding,
                    None => match self.globals.get_mut(&sym) {
                        Some(binding) => binding,
                        None => return Err(eval_fault(pos, format!("Can not find object: {name}"))),
                    },
                };
                let same_type = {
                    let (old, new) = (binding.get(), slot.get());
                    matches!(&*old, Value::Undef) || old.type_name() == new.type_name()
                };
                if !same_type {
                    return Err(eval_fault(pos, "Mismatched types in equation"));
                }
                *binding = slot.clone();
            }
            _ => return Err(eval_fault(pos, "The left side of := must be the name of a variable")),
        }
        Ok(Val::Ref(slot))
    }

    /// `text[index] = character`.
    fn set_char(&mut self, pos: Pos, text: Val, index: &Val, value: &Val) -> Eval {
        let Val::Ref(slot) = text else {
            return Err(eval_fault(pos, "Error, cannot assign to temporary value."));
        };
        let character = match &*value.get() {
            Value::Num(n) => match n.cast(NumKind::Char) {
                Num::Char(c) => c,
                _ => char::REPLACEMENT_CHARACTER,
            },
            other => return Err(eval_fault(pos, format!("Unable to find appropriate '=' operator: a place in a string takes a character such as 'a', not {}", other.describe()))),
        };
        let position = self.position(pos, index)?;
        match &mut *slot.get_mut() {
            Value::Str(chars) if position.is_some_and(|p| p < chars.len()) => chars.set(position.unwrap_or(0), character),
            Value::Str(chars) => return Err(out_of_range(pos, "string", index, chars.len())),
            _ => {}
        }
        Ok(Val::Temp(Value::char(character)))
    }

    /// A position given to `[]`: ChaiScript converts any number to `int`; a negative one is past every end.
    fn position(&self, pos: Pos, index: &Val) -> Eval<Option<usize>> {
        match &*index.get() {
            Value::Num(n) => match n.cast(NumKind::Int) {
                Num::Int(i) => Ok(usize::try_from(i).ok()),
                _ => Ok(None),
            },
            other => Err(eval_fault(pos, format!("Can not find appropriate array lookup operator '[]': a position must be a number: this is {}", other.describe()))),
        }
    }

    /// `base[index]`: an element of a Vector or Map (the element itself, so it can be
    /// assigned to) or a character of a string.
    pub(super) fn index(&mut self, pos: Pos, base: &Val, index: &Val) -> Eval {
        enum Found {
            Value(Val),
            /// A Map key that is not there yet: `m["k"]` adds it, as in C++.
            NewKey(Text),
        }
        let found = match &*base.get() {
            Value::Vector(items) => {
                let position = self.position(pos, index)?;
                match position.and_then(|p| items.get(p)) {
                    Some(slot) => Found::Value(Val::Ref(slot.clone())),
                    None => return Err(out_of_range(pos, "Vector", index, items.len())),
                }
            }
            Value::Str(text) => {
                let position = self.position(pos, index)?;
                match position.and_then(|p| text.chars().get(p)) {
                    Some(c) => Found::Value(Val::Temp(Value::char(*c))),
                    None => return Err(out_of_range(pos, "string", index, text.len())),
                }
            }
            Value::Map(entries) => match &*index.get() {
                Value::Str(key) => match entries.get(key) {
                    Some(slot) => Found::Value(Val::Ref(slot.clone())),
                    None => Found::NewKey(key.clone()),
                },
                other => return Err(eval_fault(pos, format!("Can not find appropriate array lookup operator '[]': the key of a Map is a string: this is {}", other.describe()))),
            },
            other => return Err(eval_fault(pos, format!("Can not find appropriate array lookup operator '[]' for {}", other.describe()))),
        };
        match found {
            Found::Value(value) => Ok(value),
            Found::NewKey(key) => {
                let slot = Slot::new(Value::Undef);
                if let Val::Ref(map) = base {
                    if let Value::Map(entries) = &mut *map.get_mut() {
                        entries.insert(key, slot.clone());
                    }
                }
                Ok(Val::Ref(slot))
            }
        }
    }

    // ---- functions --------------------------------------------------------------------

    fn eval_lambda(&mut self, def: &Rc<FnDef>) -> Eval {
        let mut captures = Vec::with_capacity(def.captures.len());
        for (sym, pos) in &def.captures {
            let slot = match self.eval_id(*pos, *sym)? {
                Val::Ref(slot) => slot,
                Val::Temp(value) => Slot::new(value),
            };
            captures.push((*sym, slot));
        }
        Ok(Val::Temp(Value::Func(Func::Lambda(Rc::new(Closure::new(def.clone(), captures))))))
    }

    fn eval_def(&mut self, pos: Pos, def: &Rc<FnDef>) -> Eval {
        let Some(name) = def.name else { return Ok(Val::void()) };
        let same_signature = |other: &Rc<FnDef>| {
            other.params.len() == def.params.len() && other.guard.is_none() && def.guard.is_none() && other.params.iter().zip(&def.params).all(|(a, b)| a.ty == b.ty)
        };
        if self.functions.get(&name).is_some_and(|defs| defs.iter().any(same_signature)) {
            return Err(eval_fault(pos, format!("Function redefined '{}'", self.name(name))));
        }
        self.functions.entry(name).or_default().push(def.clone());
        Ok(Val::void())
    }

    fn eval_call(&mut self, pos: Pos, callee: &Node, arg_nodes: &[Node]) -> Eval {
        // As in ChaiScript, the arguments are evaluated before the function is looked up.
        let mut args = Vec::with_capacity(arg_nodes.len());
        for node in arg_nodes {
            args.push(self.eval(node)?);
        }
        let function = match callee.kind {
            Expr::Id(sym) => match self.lookup(sym) {
                Some(slot) => Val::Ref(slot),
                None => return self.call_named(pos, sym, args, false),
            },
            _ => self.eval(callee)?,
        };
        self.call_value(pos, &function, args)
    }

    fn eval_method(&mut self, pos: Pos, receiver: &Node, name: Sym, arg_nodes: &[Node]) -> Eval {
        let mut args = Vec::with_capacity(arg_nodes.len() + 1);
        args.push(self.eval(receiver)?);
        for node in arg_nodes {
            args.push(self.eval(node)?);
        }
        self.call_named(pos, name, args, true)
    }

    /// Call whatever `function` holds.
    pub(super) fn call_value(&mut self, pos: Pos, function: &Val, args: Vec<Val>) -> Eval {
        let callable = match &*function.get() {
            Value::Func(f) => f.clone(),
            other => return Err(eval_fault(pos, format!("This does not evaluate to a function: it is {}", other.describe()))),
        };
        match callable {
            Func::Named(sym) => self.call_named(pos, sym, args, false),
            Func::Operator(op) => match args.as_slice() {
                [left, right] => self.binary_op(pos, op, left, right),
                _ => Err(eval_fault(pos, format!("Error with function dispatch: the operator `{}` takes two values, not {}", op.symbol(), args.len()))),
            },
            Func::Lambda(closure) => {
                if closure.def.params.len() != args.len() || !self.types_fit(&closure.def, &args) {
                    return Err(eval_fault(pos, format!("Error with function dispatch: this function takes ({}) and was given ({})", self.signature(&closure.def), type_list(&args))));
                }
                self.call_user(pos, &closure.def, args, &closure.captures)
            }
        }
    }

    /// Call the function `sym`: one the script defined, else a built-in one.
    pub(super) fn call_named(&mut self, pos: Pos, sym: Sym, mut args: Vec<Val>, method: bool) -> Eval {
        let name = self.name(sym);
        if let Some(defs) = self.functions.get(&sym).cloned() {
            // Boxed once, so that a guard and the function itself see the same values.
            let slots: Vec<Ref> = args.into_iter().map(Val::into_shared_slot).collect();
            args = slots.iter().cloned().map(Val::Ref).collect();
            drop(slots);
            for def in &defs {
                if def.params.len() != args.len() || !self.types_fit(def, &args) {
                    continue;
                }
                if let Some(guard) = &def.guard {
                    let copies = args.iter().map(|a| match a { Val::Ref(slot) => Val::Ref(slot.clone()), Val::Temp(_) => Val::void() }).collect();
                    let holds = self.call_body(pos, def, guard, copies, &[])?;
                    if !matches!(&*holds.get(), Value::Bool(true)) {
                        continue;
                    }
                }
                return self.call_user(pos, def, args, &[]);
            }
            if !builtins::exists(name) {
                let versions: Vec<String> = defs.iter().map(|def| format!("{name}({})", self.signature(def))).collect();
                return Err(eval_fault(pos, format!("Error with function dispatch for function '{name}': it was given ({}) and the script defines {}", type_list(&args), versions.join(" and "))));
            }
        }
        // An operator called by its name: `+`(1, 2).
        if let Some(op) = BinOp::from_symbol(name) {
            return self.call_value(pos, &Val::Temp(Value::Func(Func::Operator(op))), args);
        }
        match builtins::call(self, name, args, pos)? {
            Some(value) => Ok(value),
            None if method => Err(eval_fault(pos, format!("'{name}' is not a function."))),
            None => Err(eval_fault(pos, format!("Can not find object: {name}"))),
        }
    }

    /// Whether the arguments are of the types the parameters ask for.
    fn types_fit(&self, def: &FnDef, args: &[Val]) -> bool {
        def.params.iter().zip(args).all(|(param, arg)| match param.ty {
            None => true,
            Some(ty) => {
                let wanted = self.name(ty);
                let value = arg.get();
                // Any number is accepted for a number, and converted (ChaiScript's arithmetic conversion).
                value.is_type(wanted) || (matches!(&*value, Value::Num(_)) && builtins::number_kind(wanted).is_some())
            }
        })
    }

    fn signature(&self, def: &FnDef) -> String {
        let params: Vec<String> = def
            .params
            .iter()
            .map(|p| match p.ty {
                Some(ty) => format!("{} {}", self.name(ty), self.name(p.name)),
                None => self.name(p.name).to_string(),
            })
            .collect();
        params.join(", ")
    }

    fn call_user(&mut self, pos: Pos, def: &Rc<FnDef>, args: Vec<Val>, captures: &[(Sym, Ref)]) -> Eval {
        self.call_body(pos, def, &def.body, args, captures)
    }

    /// Run `body` (a function's block or its guard) with the parameters of `def` bound to `args`.
    fn call_body(&mut self, pos: Pos, def: &FnDef, body: &Node, args: Vec<Val>, captures: &[(Sym, Ref)]) -> Eval {
        if self.calls >= self.limits.max_call_depth {
            return Err(limit_fault(pos, format!("The script was stopped: functions call each other more than {} deep. Does one call itself without end?", self.limits.max_call_depth)));
        }
        let mut scope: Scope = Vec::with_capacity(captures.len() + args.len());
        scope.extend(captures.iter().cloned());
        for (param, arg) in def.params.iter().zip(args) {
            scope.push((param.name, self.parameter(param, arg)));
        }
        self.frames.push(vec![scope]);
        self.calls += 1;
        let result = self.eval(body);
        self.calls -= 1;
        self.frames.pop();
        match result {
            Ok(value) | Err(Stop::Return(value)) => Ok(value),
            Err(stop) => Err(Stop::Fault(Self::outside_loop(stop))),
        }
    }

    /// The box a parameter is bound to: the caller's own, unless a number has to change type.
    fn parameter(&self, param: &Param, arg: Val) -> Ref {
        if let Some(kind) = param.ty.and_then(|ty| builtins::number_kind(self.name(ty))) {
            let converted = match &*arg.get() {
                Value::Num(n) if n.kind() != kind => Some(n.cast(kind)),
                _ => None,
            };
            if let Some(number) = converted {
                return Slot::new(Value::Num(number));
            }
        }
        arg.into_shared_slot()
    }

    // ---- control flow -----------------------------------------------------------------

    fn eval_if(&mut self, branches: &[IfBranch], otherwise: Option<&Node>) -> Eval {
        // A variable declared in `if (var x = ...; ...)` lives until the whole if/else ends.
        let mut scopes = 0;
        let result = self.if_chain(branches, otherwise, &mut scopes);
        for _ in 0..scopes {
            self.pop_scope();
        }
        result
    }

    fn if_chain(&mut self, branches: &[IfBranch], otherwise: Option<&Node>, scopes: &mut u32) -> Eval {
        for branch in branches {
            if let Some(init) = &branch.init {
                self.push_scope();
                *scopes += 1;
                self.eval(init)?;
            }
            let cond = self.eval(&branch.cond)?;
            if self.truth(branch.cond.pos, &cond, "the condition of 'if'")? {
                return self.eval(&branch.block);
            }
        }
        match otherwise {
            Some(block) => self.eval(block),
            None => Ok(Val::void()),
        }
    }

    /// `while` and the three-part `for`.
    fn run_loop(&mut self, init: Option<&Node>, cond: Option<&Node>, step: Option<&Node>, body: &Node) -> Eval {
        if let Some(init) = init {
            self.eval(init)?;
        }
        loop {
            if let Some(cond) = cond {
                self.push_scope();
                let value = self.eval(cond);
                self.pop_scope();
                if !self.truth(cond.pos, &value?, "the condition of the loop")? {
                    break;
                }
            }
            match self.eval(body) {
                Ok(_) | Err(Stop::Continue(_)) => {}
                Err(Stop::Break(_)) => break,
                Err(other) => return Err(other),
            }
            if let Some(step) = step {
                self.eval(step)?;
            }
        }
        Ok(Val::void())
    }

    fn eval_for_each(&mut self, pos: Pos, var: Sym, container: &Node, body: &Node) -> Eval {
        let source = self.eval(container)?;
        let items = builtins::sequence(self, pos, &source)?;
        drop(source);
        self.push_scope();
        let result = self.for_each(var, &items, body);
        self.pop_scope();
        result
    }

    fn for_each(&mut self, var: Sym, items: &Seq, body: &Node) -> Eval {
        for index in 0..items.len() {
            // The loop variable is the element itself: changing it changes the container.
            let slot = items.get(index).into_shared_slot();
            if let Some(scope) = self.frames.last_mut().and_then(|frame| frame.last_mut()) {
                match scope.iter_mut().find(|(name, _)| *name == var) {
                    Some(entry) => entry.1 = slot,
                    None => scope.push((var, slot)),
                }
            }
            match self.eval(body) {
                Ok(_) | Err(Stop::Continue(_)) => {}
                Err(Stop::Break(_)) => break,
                Err(other) => return Err(other),
            }
        }
        Ok(Val::void())
    }

    fn eval_switch(&mut self, subject: &Node, cases: &[Case]) -> Eval {
        let value = self.eval(subject)?;
        // Once a case has matched, the ones after it run too, until a `break`.
        let mut matched = false;
        for case in cases {
            if !matched {
                matched = match &case.kind {
                    CaseKind::Default => true,
                    CaseKind::Case(node) => {
                        let candidate = self.eval(node)?;
                        let same = self.binary_op(node.pos, BinOp::Eq, &value, &candidate)?;
                        matches!(&*same.get(), Value::Bool(true))
                    }
                };
            }
            if matched {
                self.push_scope();
                let result = self.eval(&case.block);
                self.pop_scope();
                match result {
                    Ok(_) => {}
                    Err(Stop::Break(_)) => break,
                    Err(other) => return Err(other),
                }
            }
        }
        Ok(Val::void())
    }

    fn eval_try(&mut self, block: &Node, catches: &[Catch], finally: Option<&Node>) -> Eval {
        self.push_scope();
        let tried = self.eval(block);
        self.pop_scope();
        let outcome = match tried {
            // A limit cannot be caught: the script has to stop.
            Err(Stop::Fault(fault)) if matches!(fault.kind, FaultKind::Limit) => return Err(Stop::Fault(fault)),
            Err(Stop::Fault(fault)) => self.catch(*fault, catches),
            other => other,
        };
        match finally {
            None => outcome,
            Some(finally) => match outcome {
                // As in ChaiScript, the value is then that of the finally block.
                Ok(_) => self.eval(finally),
                Err(stop) => {
                    self.eval(finally)?;
                    Err(stop)
                }
            },
        }
    }

    /// Run the first `catch` that takes what was thrown. As in ChaiScript, an error no
    /// `catch` takes is dropped, not passed on.
    fn catch(&mut self, fault: Fault, catches: &[Catch]) -> Eval {
        let thrown = match (fault.thrown, fault.kind) {
            (Some(value), _) => value,
            (None, FaultKind::Error(class)) => Value::Error(Rc::new(ErrorInfo { class, message: fault.message })),
            (None, FaultKind::Limit) => Value::Void,
        };
        for clause in catches {
            self.push_scope();
            let result = self.catch_clause(clause, &thrown);
            self.pop_scope();
            if let Some(value) = result? {
                return Ok(value);
            }
        }
        Ok(Val::Temp(Value::Undef))
    }

    fn catch_clause(&mut self, clause: &Catch, thrown: &Value) -> Eval<Option<Val>> {
        if let Some(param) = &clause.var {
            if param.ty.is_some_and(|ty| !thrown.is_type(self.name(ty))) {
                return Ok(None);
            }
            self.bind(clause.block.pos, param.name, Slot::new(thrown.clone()))?;
            if let Some(guard) = &clause.guard {
                let holds = self.eval(guard)?;
                match &*holds.get() {
                    Value::Bool(true) => {}
                    Value::Bool(false) => return Ok(None),
                    _ => return Err(eval_fault(guard.pos, "Guard condition not boolean")),
                }
            }
        }
        self.eval(&clause.block).map(Some)
    }
}

fn type_list(args: &[Val]) -> String {
    args.iter().map(|a| a.get().type_name()).collect::<Vec<_>>().join(", ")
}

fn out_of_range(pos: Pos, what: &str, index: &Val, len: usize) -> Stop {
    let given = match &*index.get() {
        Value::Num(n) => n.to_string(),
        other => other.describe(),
    };
    let size = match (what, len) {
        ("string", 1) => "1 character".to_string(),
        ("string", n) => format!("{n} characters"),
        (_, 1) => "1 element".to_string(),
        (_, n) => format!("{n} elements"),
    };
    fault(ErrorClass::OutOfRange, pos, format!("Position {given} is outside the {what}, which has {size} (the first is 0)"))
}
