//! Values of the script language, and the memory they use.
//!
//! ChaiScript keeps every value in a shared box (`Boxed_Value`): a variable, an element of a
//! Vector and a function parameter can all be the same box, so `v[0] = 1` or `++x` inside a
//! function changes what the caller sees. [`Slot`] is that box here. An expression
//! evaluates to a [`Val`]: a temporary of its own, or a reference to a slot.
//!
//! Two things a script must not be able to do are handled here rather than trusted to the
//! evaluator. Memory: every slot, every character of text and every place in a Vector or a
//! Map is counted while it is alive ([`live_bytes`]), and a copy that does not fit under the
//! limit is not made: an empty one takes its place and the run is marked ([`refused`]), so
//! that the evaluator stops it at the next step. Stack: a structure nested a million deep is
//! freed from a queue instead of by recursion, and what a script ties into a ring (a Map that
//! holds itself, a lambda that captures its own variable) is taken apart by [`sweep`] when
//! the run ends.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::rc::{Rc, Weak};

use super::ast::{BinOp, FnDef, Sym, UnOp};

// ---- memory ---------------------------------------------------------------------------

/// Text is kept as `char`s, so that a position in it is found in one step.
const CHAR_BYTES: usize = std::mem::size_of::<char>();
/// A round figure for one boxed value: the box and its counters.
const SLOT_BYTES: usize = 80;
/// One place in a list: the reference to the box.
const PLACE_BYTES: usize = std::mem::size_of::<Ref>();
/// A round figure for a piece of text besides its characters: where it is kept, its own
/// block of memory and, for the key of a Map, its place there.
const TEXT_BYTES: usize = 64;

// A script runs on one thread from start to finish, so the bookkeeping is per thread.
thread_local! {
    static LIVE: Cell<usize> = const { Cell::new(0) };
    static LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
    static REFUSED: Cell<bool> = const { Cell::new(false) };
    static COPIED: Cell<u64> = const { Cell::new(0) };
    static DRAINING: Cell<bool> = const { Cell::new(false) };
    static PENDING: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static TRACKED: RefCell<Vec<Weak<Slot>>> = const { RefCell::new(Vec::new()) };
}

/// Bytes of script values alive on this thread.
pub(crate) fn live_bytes() -> usize {
    LIVE.try_with(Cell::get).unwrap_or(0)
}

fn charge(bytes: usize) {
    let _ = LIVE.try_with(|live| live.set(live.get().saturating_add(bytes)));
}

fn release(bytes: usize) {
    let _ = LIVE.try_with(|live| live.set(live.get().saturating_sub(bytes)));
}

/// From now on no copy is made on this thread that would take the live bytes over `bytes`.
pub(crate) fn set_limit(bytes: usize) {
    let _ = LIMIT.try_with(|limit| limit.set(bytes));
    let _ = REFUSED.try_with(|refused| refused.set(false));
    let _ = COPIED.try_with(|copied| copied.set(0));
}

/// Whether a copy was not made for want of room. Whatever the script goes on to do is not
/// what it says, so the run has to be stopped.
pub(crate) fn refused() -> bool {
    REFUSED.try_with(Cell::get).unwrap_or(true)
}

/// How many characters and places have been copied since the last time this was asked.
/// Copies are made in many places, so they are paid for here and not where they are made.
pub(crate) fn take_copied() -> u64 {
    COPIED.try_with(|copied| copied.replace(0)).unwrap_or(0)
}

/// Whether `items` characters or places that take `bytes` may be copied.
fn may_copy(items: usize, bytes: usize) -> bool {
    let _ = COPIED.try_with(|copied| copied.set(copied.get().saturating_add(items as u64)));
    let fits = live_bytes().saturating_add(bytes) <= LIMIT.try_with(Cell::get).unwrap_or(0);
    if !fits {
        let _ = REFUSED.try_with(|refused| refused.set(true));
    }
    fits
}

/// Bytes a function holds on to while it works, besides the values that count themselves.
pub(crate) struct Held(usize);

impl Held {
    pub fn new() -> Self {
        Held(0)
    }

    pub fn add(&mut self, bytes: usize) {
        charge(bytes);
        self.0 = self.0.saturating_add(bytes);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        release(self.0);
    }
}

/// What `chars` characters of text cost.
pub(crate) fn text_bytes(chars: usize) -> usize {
    chars.saturating_mul(CHAR_BYTES)
}

/// What a list of `count` values costs, besides the values.
pub(crate) fn place_bytes(count: usize) -> usize {
    count.saturating_mul(PLACE_BYTES)
}

/// What holding `count` values that are not in a container yet costs.
pub(crate) fn val_bytes(count: usize) -> usize {
    count.saturating_mul(std::mem::size_of::<Val>())
}

/// What `count` boxed values cost.
pub(crate) fn slot_bytes(count: usize) -> usize {
    count.saturating_mul(SLOT_BYTES)
}

/// Free `value` without recursing into what it holds.
fn discard(value: Value) {
    let mut value = Some(value);
    let queued = PENDING
        .try_with(|pending| match pending.try_borrow_mut() {
            Ok(mut queue) => {
                if let Some(v) = value.take() {
                    queue.push(v);
                }
                true
            }
            Err(_) => false,
        })
        .unwrap_or(false);
    // Somebody further up the stack is already emptying the queue (or the thread is ending).
    if !queued || DRAINING.try_with(|d| d.replace(true)).unwrap_or(true) {
        return;
    }
    loop {
        let next = PENDING.try_with(|pending| pending.try_borrow_mut().ok().and_then(|mut queue| queue.pop())).ok().flatten();
        match next {
            Some(v) => drop(v),
            None => break,
        }
    }
    let _ = DRAINING.try_with(|d| d.set(false));
}

/// Empty every container and lambda that is still alive, which undoes any ring of values
/// referring to each other. Called when a run ends; nothing of the script is used afterwards.
pub(crate) fn sweep() {
    let tracked = TRACKED.try_with(|t| std::mem::take(&mut *t.borrow_mut())).unwrap_or_default();
    let mut garbage = Vec::new();
    for slot in tracked.iter().filter_map(Weak::upgrade) {
        slot.tracked.set(false);
        if let Ok(mut value) = slot.value.try_borrow_mut() {
            garbage.push(std::mem::replace(&mut *value, Value::Void));
        }
    }
    drop(tracked);
    garbage.into_iter().for_each(discard);
}

fn track(slot: &Ref) {
    if slot.tracked.replace(true) {
        return;
    }
    let _ = TRACKED.try_with(|t| {
        let mut tracked = t.borrow_mut();
        // Forget the slots that are gone now and then, so that the list follows what is alive.
        if tracked.len() >= 1024 && tracked.len().is_power_of_two() {
            tracked.retain(|weak| weak.strong_count() > 0);
        }
        tracked.push(Rc::downgrade(slot));
    });
}

// ---- text -----------------------------------------------------------------------------

/// A script string. ChaiScript's are `std::string`s in the Windows code page, where one
/// character is one byte for most users of Ditto; here one character is one Unicode
/// character, so `size`, `find` and `substr` count the same way for plain text and nothing
/// is ever cut in the middle of a character.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Text(Vec<char>);

impl Text {
    pub fn new() -> Self {
        Self::from_chars(Vec::new())
    }

    pub fn from_chars(chars: Vec<char>) -> Self {
        charge(TEXT_BYTES + text_bytes(chars.len()));
        Text(chars)
    }

    /// A copy of `chars`, or an empty text when there is no room for one ([`refused`]).
    pub fn copy_of(chars: &[char]) -> Self {
        // Characters are copied in one go, so they cost a script less time than as many places.
        if may_copy(chars.len() / 4, TEXT_BYTES + text_bytes(chars.len())) { Self::from_chars(chars.to_vec()) } else { Self::new() }
    }

    #[cfg(test)]
    pub fn from_str(s: &str) -> Self {
        Self::from_chars(s.chars().collect())
    }

    pub fn chars(&self) -> &[char] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn push(&mut self, c: char) {
        charge(CHAR_BYTES);
        self.0.push(c);
    }

    pub fn push_chars(&mut self, chars: &[char]) {
        charge(text_bytes(chars.len()));
        self.0.extend_from_slice(chars);
    }

    pub fn clear(&mut self) {
        release(text_bytes(self.0.len()));
        self.0.clear();
    }

    /// Replace the character at `index`, which must exist.
    pub fn set(&mut self, index: usize, c: char) {
        self.0[index] = c;
    }

    /// Insert before `index`, which is at most the length.
    pub fn insert(&mut self, index: usize, c: char) {
        charge(CHAR_BYTES);
        self.0.insert(index, c);
    }

    /// Remove the character at `index`, which must exist.
    pub fn remove(&mut self, index: usize) {
        release(CHAR_BYTES);
        self.0.remove(index);
    }

    pub fn reverse(&mut self) {
        self.0.reverse();
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for Text {
    fn clone(&self) -> Self {
        Self::copy_of(&self.0)
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        release(TEXT_BYTES + text_bytes(self.0.len()));
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|c| fmt::Write::write_char(f, *c))
    }
}

// ---- numbers --------------------------------------------------------------------------

/// ChaiScript computes with C++'s number types and C++'s rules: `int` stays `int`, `size()`
/// is unsigned, a variable keeps its type when assigned to. These are the types a Ditto
/// script meets; the rarer ones are folded into them (`float` and `long double` into
/// `double`, `long` into `int` as on Windows).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Num {
    Char(char),
    /// `int`
    Int(i32),
    /// `unsigned int`
    UInt(u32),
    /// `long long`
    Long(i64),
    /// `size_t`, `unsigned long long`
    ULong(u64),
    Double(f64),
}

/// The number types in the order of C++'s usual arithmetic conversions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum NumKind {
    Char,
    Int,
    UInt,
    Long,
    ULong,
    Double,
}

impl NumKind {
    /// The number type a ChaiScript type name stands for: `int(...)`, `def f(double x)`.
    pub fn from_type_name(name: &str) -> Option<NumKind> {
        Some(match name {
            "int" | "long" | "int8_t" | "int16_t" | "int32_t" => NumKind::Int,
            "unsigned_int" | "unsigned_long" | "uint8_t" | "uint16_t" | "uint32_t" => NumKind::UInt,
            "long_long" | "int64_t" => NumKind::Long,
            "size_t" | "unsigned_long_long" | "uint64_t" => NumKind::ULong,
            "double" | "float" | "long_double" => NumKind::Double,
            "char" | "wchar_t" | "char16_t" | "char32_t" => NumKind::Char,
            _ => return None,
        })
    }
}

pub(crate) enum ArithError {
    DivideByZero,
    /// `%`, shifts and bit operations on floating point numbers.
    NotForFloats,
    /// `++` past the last character.
    CharOutOfRange,
}

fn char_from_code(code: i64) -> char {
    u32::try_from(code).ok().and_then(char::from_u32).unwrap_or(char::REPLACEMENT_CHARACTER)
}

macro_rules! int_binary {
    ($op:expr, $a:expr, $b:expr, $variant:ident) => {{
        let (a, b) = ($a, $b);
        match $op {
            BinOp::Add => Value::Num(Num::$variant(a.wrapping_add(b))),
            BinOp::Sub => Value::Num(Num::$variant(a.wrapping_sub(b))),
            BinOp::Mul => Value::Num(Num::$variant(a.wrapping_mul(b))),
            BinOp::Div | BinOp::Rem if b == 0 => return Err(ArithError::DivideByZero),
            BinOp::Div => Value::Num(Num::$variant(a.wrapping_div(b))),
            BinOp::Rem => Value::Num(Num::$variant(a.wrapping_rem(b))),
            BinOp::Shl => Value::Num(Num::$variant(a.wrapping_shl(b as u32))),
            BinOp::Shr => Value::Num(Num::$variant(a.wrapping_shr(b as u32))),
            BinOp::BitAnd => Value::Num(Num::$variant(a & b)),
            BinOp::BitOr => Value::Num(Num::$variant(a | b)),
            BinOp::BitXor => Value::Num(Num::$variant(a ^ b)),
            BinOp::Eq => Value::Bool(a == b),
            BinOp::Ne => Value::Bool(a != b),
            BinOp::Lt => Value::Bool(a < b),
            BinOp::Le => Value::Bool(a <= b),
            BinOp::Gt => Value::Bool(a > b),
            BinOp::Ge => Value::Bool(a >= b),
        }
    }};
}

impl Num {
    pub fn kind(self) -> NumKind {
        match self {
            Num::Char(_) => NumKind::Char,
            Num::Int(_) => NumKind::Int,
            Num::UInt(_) => NumKind::UInt,
            Num::Long(_) => NumKind::Long,
            Num::ULong(_) => NumKind::ULong,
            Num::Double(_) => NumKind::Double,
        }
    }

    pub fn to_f64(self) -> f64 {
        match self {
            Num::Char(c) => f64::from(c as u32),
            Num::Int(i) => f64::from(i),
            Num::UInt(u) => f64::from(u),
            Num::Long(l) => l as f64,
            Num::ULong(u) => u as f64,
            Num::Double(d) => d,
        }
    }

    /// As a signed 64-bit integer, the way a C++ cast gets there (floats are cut off, out of
    /// range ones clamped).
    pub fn to_i64(self) -> i64 {
        match self {
            Num::Char(c) => i64::from(c as u32),
            Num::Int(i) => i64::from(i),
            Num::UInt(u) => i64::from(u),
            Num::Long(l) => l,
            Num::ULong(u) => u as i64,
            Num::Double(d) => d as i64,
        }
    }

    /// As `size_t`: a negative number wraps round to a very large one, as in C++.
    pub fn to_u64(self) -> u64 {
        match self {
            Num::Double(d) if d >= 0.0 => d as u64,
            other => other.to_i64() as u64,
        }
    }

    pub fn cast(self, kind: NumKind) -> Num {
        match kind {
            NumKind::Char => Num::Char(char_from_code(self.to_i64())),
            NumKind::Int => Num::Int(match self {
                Num::Double(d) => d as i32,
                other => other.to_i64() as i32,
            }),
            NumKind::UInt => Num::UInt(self.to_i64() as u32),
            NumKind::Long => Num::Long(self.to_i64()),
            NumKind::ULong => Num::ULong(self.to_u64()),
            NumKind::Double => Num::Double(self.to_f64()),
        }
    }


    /// The type both operands of `a op b` are converted to (`char` is promoted to `int`).
    pub fn common_kind(a: Num, b: Num) -> NumKind {
        a.kind().max(b.kind()).max(NumKind::Int)
    }

    /// `a op b` by C++'s rules: both sides in their common type, integers wrapping round.
    pub fn binary(op: BinOp, a: Num, b: Num) -> Result<Value, ArithError> {
        Ok(match Self::common_kind(a, b) {
            NumKind::Double => {
                let (a, b) = (a.to_f64(), b.to_f64());
                match op {
                    BinOp::Add => Value::Num(Num::Double(a + b)),
                    BinOp::Sub => Value::Num(Num::Double(a - b)),
                    BinOp::Mul => Value::Num(Num::Double(a * b)),
                    BinOp::Div => Value::Num(Num::Double(a / b)),
                    BinOp::Eq => Value::Bool(a == b),
                    BinOp::Ne => Value::Bool(a != b),
                    BinOp::Lt => Value::Bool(a < b),
                    BinOp::Le => Value::Bool(a <= b),
                    BinOp::Gt => Value::Bool(a > b),
                    BinOp::Ge => Value::Bool(a >= b),
                    BinOp::Rem | BinOp::Shl | BinOp::Shr | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => return Err(ArithError::NotForFloats),
                }
            }
            NumKind::ULong => int_binary!(op, a.to_u64(), b.to_u64(), ULong),
            NumKind::Long => int_binary!(op, a.to_i64(), b.to_i64(), Long),
            NumKind::UInt => int_binary!(op, a.to_i64() as u32, b.to_i64() as u32, UInt),
            NumKind::Int | NumKind::Char => int_binary!(op, a.to_i64() as i32, b.to_i64() as i32, Int),
        })
    }

    /// `-a`, `+a`, `~a`.
    pub fn unary(op: UnOp, a: Num) -> Result<Num, ArithError> {
        let a = if let Num::Char(c) = a { Num::Int(c as i32) } else { a };
        Ok(match (op, a) {
            (UnOp::Plus, n) => n,
            (UnOp::Neg, Num::Int(i)) => Num::Int(i.wrapping_neg()),
            (UnOp::Neg, Num::UInt(u)) => Num::UInt(u.wrapping_neg()),
            (UnOp::Neg, Num::Long(l)) => Num::Long(l.wrapping_neg()),
            (UnOp::Neg, Num::ULong(u)) => Num::ULong(u.wrapping_neg()),
            (UnOp::Neg, Num::Double(d)) => Num::Double(-d),
            (UnOp::BitNot, Num::Int(i)) => Num::Int(!i),
            (UnOp::BitNot, Num::UInt(u)) => Num::UInt(!u),
            (UnOp::BitNot, Num::Long(l)) => Num::Long(!l),
            (UnOp::BitNot, Num::ULong(u)) => Num::ULong(!u),
            (UnOp::BitNot, Num::Double(_)) => return Err(ArithError::NotForFloats),
            (_, n) => n,
        })
    }

    /// `++a` / `--a`: the same type, one more or less.
    pub fn step(self, up: bool) -> Result<Num, ArithError> {
        Ok(match self {
            Num::Char(c) => {
                let code = if up { (c as u32).checked_add(1) } else { (c as u32).checked_sub(1) };
                Num::Char(code.and_then(char::from_u32).ok_or(ArithError::CharOutOfRange)?)
            }
            Num::Int(i) => Num::Int(if up { i.wrapping_add(1) } else { i.wrapping_sub(1) }),
            Num::UInt(u) => Num::UInt(if up { u.wrapping_add(1) } else { u.wrapping_sub(1) }),
            Num::Long(l) => Num::Long(if up { l.wrapping_add(1) } else { l.wrapping_sub(1) }),
            Num::ULong(u) => Num::ULong(if up { u.wrapping_add(1) } else { u.wrapping_sub(1) }),
            Num::Double(d) => Num::Double(if up { d + 1.0 } else { d - 1.0 }),
        })
    }

    /// The name ChaiScript gives the type.
    pub fn type_name(self) -> &'static str {
        match self {
            Num::Char(_) => "char",
            Num::Int(_) => "int",
            Num::UInt(_) => "unsigned_int",
            Num::Long(_) => "long_long",
            Num::ULong(_) => "size_t",
            Num::Double(_) => "double",
        }
    }
}

impl fmt::Display for Num {
    /// What ChaiScript's `to_string` gives.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Num::Char(c) => write!(f, "{c}"),
            Num::Int(i) => write!(f, "{i}"),
            Num::UInt(u) => write!(f, "{u}"),
            Num::Long(l) => write!(f, "{l}"),
            Num::ULong(u) => write!(f, "{u}"),
            Num::Double(d) => f.write_str(&format_double(*d)),
        }
    }
}

/// A `double` as a C++ stream prints it: six significant digits, no trailing zeros, an
/// exponent when the number is very large or very small (`%g`).
pub(crate) fn format_double(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.into();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.into();
    }
    fn trim(digits: &str) -> &str {
        if digits.contains('.') { digits.trim_end_matches('0').trim_end_matches('.') } else { digits }
    }
    let scientific = format!("{value:.5e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else { return scientific };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-4..6).contains(&exponent) {
        format!("{}e{}{:02}", trim(mantissa), if exponent < 0 { '-' } else { '+' }, exponent.abs())
    } else {
        trim(&format!("{value:.*}", (5 - exponent).max(0) as usize)).to_string()
    }
}

// ---- values ---------------------------------------------------------------------------

/// What `throw` threw, or what went wrong, as seen by `catch (e)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorClass {
    /// `eval_error`: the script itself is at fault (no such function, wrong types).
    Eval,
    /// `arithmetic_error`: a division by zero.
    Arithmetic,
    /// `out_of_range`: a position past the end of a string, Vector or Map.
    OutOfRange,
    /// `runtime_error`: a bad regular expression, an empty container, `runtime_error("...")`.
    Runtime,
}

impl ErrorClass {
    pub fn type_name(self) -> &'static str {
        match self {
            ErrorClass::Eval => "eval_error",
            ErrorClass::Arithmetic => "arithmetic_error",
            ErrorClass::OutOfRange => "out_of_range",
            ErrorClass::Runtime => "runtime_error",
        }
    }

    /// Whether `catch (name e)` catches this kind of error (C++'s exception classes).
    pub fn is_a(self, name: &str) -> bool {
        match name {
            "exception" => true,
            "runtime_error" => self != ErrorClass::OutOfRange,
            "logic_error" => self == ErrorClass::OutOfRange,
            other => other == self.type_name(),
        }
    }
}

pub(crate) struct ErrorInfo {
    pub class: ErrorClass,
    pub message: String,
}

/// A `fun` lambda together with the variables it holds on to.
pub(crate) struct Closure {
    pub def: Rc<FnDef>,
    pub captures: Vec<(Sym, Ref)>,
    _held: Held,
}

impl Closure {
    pub fn new(def: Rc<FnDef>, captures: Vec<(Sym, Ref)>) -> Self {
        let mut held = Held::new();
        held.add(SLOT_BYTES + captures.len().saturating_mul(std::mem::size_of::<(Sym, Ref)>()));
        Closure { def, captures, _held: held }
    }
}

// ---- containers -----------------------------------------------------------------------

/// The elements of a Vector or a range. Every place in it is counted while the list is
/// alive, whoever else shares the elements.
pub(crate) struct List {
    items: Vec<Ref>,
    counted: usize,
}

impl List {
    pub fn new() -> Self {
        List { items: Vec::new(), counted: 0 }
    }

    pub fn from_vec(items: Vec<Ref>) -> Self {
        let mut list = List { items, counted: 0 };
        list.count();
        list
    }

    /// A list of its own with the elements of `items`, or an empty one when there is no room
    /// for it ([`refused`]).
    pub fn copy_of(items: &[Ref]) -> Self {
        if may_copy(items.len(), place_bytes(items.len())) { Self::from_vec(items.to_vec()) } else { Self::new() }
    }

    /// Change the list in place.
    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Vec<Ref>) -> R) -> R {
        let result = change(&mut self.items);
        self.count();
        result
    }

    fn count(&mut self) {
        let now = place_bytes(self.items.len());
        if now >= self.counted {
            charge(now - self.counted);
        } else {
            release(self.counted - now);
        }
        self.counted = now;
    }
}

impl Clone for List {
    fn clone(&self) -> Self {
        Self::copy_of(&self.items)
    }
}

impl Drop for List {
    fn drop(&mut self) {
        release(self.counted);
    }
}

impl Deref for List {
    type Target = [Ref];

    fn deref(&self) -> &[Ref] {
        &self.items
    }
}

/// The entries of a Map. The keys count themselves.
#[derive(Default)]
pub(crate) struct Entries(BTreeMap<Text, Ref>);

impl Entries {
    /// What a copy costs: the keys and their places, not the elements, which are shared.
    pub fn copy_cost(&self) -> usize {
        self.0.keys().map(|key| TEXT_BYTES + text_bytes(key.len())).sum()
    }
}

impl Clone for Entries {
    fn clone(&self) -> Self {
        let chars = self.0.keys().map(Text::len).sum::<usize>();
        // Refused as a whole: a Map with some of its keys missing would not be in order.
        if may_copy(self.0.len().saturating_mul(8).saturating_add(chars), self.copy_cost()) { Entries(self.0.clone()) } else { Entries::default() }
    }
}

impl Deref for Entries {
    type Target = BTreeMap<Text, Ref>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Entries {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Clone)]
pub(crate) enum Func {
    /// A function known by its name: the script's own `def`s and the built-in ones.
    Named(Sym),
    Lambda(Rc<Closure>),
    /// An operator used as a function, written `` `+` ``.
    Operator(BinOp),
}

/// What `range(x)` gives: a view that shrinks from either end.
#[derive(Clone)]
pub(crate) struct RangeVal {
    pub items: RangeItems,
    pub front: usize,
    /// One past the last item.
    pub back: usize,
}

#[derive(Clone)]
pub(crate) enum RangeItems {
    Slots(Rc<List>),
    Chars(Rc<Text>),
}

impl RangeVal {
    pub fn is_empty(&self) -> bool {
        self.front >= self.back
    }

    pub fn item(&self, index: usize) -> Val {
        match &self.items {
            RangeItems::Slots(slots) => Val::Ref(slots[index].clone()),
            RangeItems::Chars(text) => Val::Temp(Value::Num(Num::Char(text.chars()[index]))),
        }
    }
}

#[derive(Clone)]
pub(crate) enum Value {
    /// A variable that has been declared and not given a value yet.
    Undef,
    Void,
    Bool(bool),
    Num(Num),
    Str(Text),
    /// Copying a Vector copies the list, not the elements: both lists then share them, as
    /// in ChaiScript.
    Vector(List),
    Map(Entries),
    Pair(Ref, Ref),
    Func(Func),
    Range(RangeVal),
    /// The clip the script is run for (Ditto's `clip`).
    Clip,
    Error(Rc<ErrorInfo>),
}

impl Value {
    pub fn int(i: i32) -> Value {
        Value::Num(Num::Int(i))
    }

    pub fn size(n: usize) -> Value {
        Value::Num(Num::ULong(n as u64))
    }

    pub fn char(c: char) -> Value {
        Value::Num(Num::Char(c))
    }

    #[cfg(test)]
    pub fn str(s: &str) -> Value {
        Value::Str(Text::from_str(s))
    }

    /// Whether the value holds other boxed values.
    fn has_children(&self) -> bool {
        match self {
            Value::Vector(_) | Value::Map(_) | Value::Pair(..) => true,
            Value::Func(Func::Lambda(closure)) => !closure.captures.is_empty(),
            Value::Range(range) => matches!(range.items, RangeItems::Slots(_)),
            _ => false,
        }
    }

    /// The name ChaiScript's `type_name` gives.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Undef => "undefined",
            Value::Void => "void",
            Value::Bool(_) => "bool",
            Value::Num(n) => n.type_name(),
            Value::Str(_) => "string",
            Value::Vector(_) => "Vector",
            Value::Map(_) => "Map",
            Value::Pair(..) => "Pair",
            Value::Func(_) => "Function",
            Value::Range(_) => "Range",
            Value::Clip => "clip",
            Value::Error(e) => e.class.type_name(),
        }
    }

    /// Whether a parameter or `is_type` asking for `name` accepts this value.
    pub fn is_type(&self, name: &str) -> bool {
        match (self, name) {
            (_, "Object") => !matches!(self, Value::Undef),
            (Value::Num(_), "Number") => true,
            (Value::Num(n), _) => NumKind::from_type_name(name) == Some(n.kind()),
            (Value::Pair(..), "Pair" | "Map_Pair") => true,
            (Value::Func(_), "Function") => true,
            (Value::Range(_), "Range" | "Vector_Range" | "Map_Range" | "string_Range") => true,
            (Value::Error(e), _) => e.class.is_a(name),
            _ => self.type_name() == name,
        }
    }

    /// A short description for error messages: `the int 5`, `a string`.
    pub fn describe(&self) -> String {
        match self {
            Value::Undef => "a variable without a value".into(),
            Value::Void => "nothing (void)".into(),
            Value::Bool(b) => format!("{b}"),
            Value::Num(Num::Char(c)) => format!("the char '{}'", shown(*c, '\'')),
            Value::Num(n) => format!("the {} {n}", n.type_name()),
            Value::Str(t) => {
                let start: String = t.chars().iter().take(24).map(|c| shown(*c, '"')).collect();
                let more = if t.len() > 24 { "..." } else { "" };
                format!("the string \"{start}{more}\"")
            }
            Value::Vector(v) => format!("a Vector of {}", v.len()),
            Value::Map(m) => format!("a Map of {}", m.len()),
            Value::Pair(..) => "a Pair".into(),
            Value::Func(_) => "a function".into(),
            Value::Range(_) => "a range".into(),
            Value::Clip => "the clip".into(),
            Value::Error(e) => format!("the error \"{}\"", e.message),
        }
    }
}

/// A character as a message shows it inside `quote`s: what cannot be seen is written the
/// way a script would write it.
fn shown(c: char, quote: char) -> String {
    match c {
        '\n' => "\\n".into(),
        '\r' => "\\r".into(),
        '\t' => "\\t".into(),
        '\\' => "\\\\".into(),
        c if c == quote => format!("\\{c}"),
        c if c.is_control() => c.escape_unicode().to_string(),
        c => c.to_string(),
    }
}

// ---- boxes ----------------------------------------------------------------------------

pub(crate) struct Slot {
    value: RefCell<Value>,
    tracked: Cell<bool>,
}

pub(crate) type Ref = Rc<Slot>;

impl Slot {
    pub fn new(value: Value) -> Ref {
        charge(SLOT_BYTES);
        let children = value.has_children();
        let slot = Rc::new(Slot { value: RefCell::new(value), tracked: Cell::new(false) });
        if children {
            track(&slot);
        }
        slot
    }

    pub fn get(&self) -> std::cell::Ref<'_, Value> {
        self.value.borrow()
    }

    /// For changing a value in place (adding to a Vector, appending to a string). To put a
    /// different value in the box use [`Slot::set`], which keeps track of containers.
    pub fn get_mut(&self) -> std::cell::RefMut<'_, Value> {
        self.value.borrow_mut()
    }

    pub fn set(this: &Ref, value: Value) {
        let children = value.has_children();
        let old = std::mem::replace(&mut *this.value.borrow_mut(), value);
        if children {
            track(this);
        }
        drop(old);
    }

    /// Take the value out, leaving nothing behind.
    pub fn take(&self) -> Value {
        std::mem::replace(&mut *self.value.borrow_mut(), Value::Void)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        release(SLOT_BYTES);
        let value = std::mem::replace(self.value.get_mut(), Value::Void);
        if value.has_children() {
            discard(value);
        }
    }
}

/// What an expression evaluates to.
pub(crate) enum Val {
    /// A value of its own: a literal, the result of `a + b`, of most function calls.
    Temp(Value),
    /// A variable, an element of a container: changing it changes the original.
    Ref(Ref),
}

/// A borrowed look at a [`Val`].
pub(crate) enum Guard<'a> {
    Temp(&'a Value),
    Slot(std::cell::Ref<'a, Value>),
}

impl Deref for Guard<'_> {
    type Target = Value;

    fn deref(&self) -> &Value {
        match self {
            Guard::Temp(value) => value,
            Guard::Slot(value) => value,
        }
    }
}

impl Val {
    pub fn void() -> Val {
        Val::Temp(Value::Void)
    }

    pub fn bool(b: bool) -> Val {
        Val::Temp(Value::Bool(b))
    }

    pub fn get(&self) -> Guard<'_> {
        match self {
            Val::Temp(value) => Guard::Temp(value),
            Val::Ref(slot) => Guard::Slot(slot.get()),
        }
    }

    /// Whether nothing else can see this value: a temporary, or a box only we hold.
    pub fn is_temporary(&self) -> bool {
        match self {
            Val::Temp(_) => true,
            Val::Ref(slot) => Rc::strong_count(slot) == 1,
        }
    }

    /// The value itself: moved out when it is a temporary, copied otherwise.
    pub fn into_value(self) -> Value {
        match self {
            Val::Temp(value) => value,
            Val::Ref(slot) if Rc::strong_count(&slot) == 1 => slot.take(),
            Val::Ref(slot) => slot.get().clone(),
        }
    }

    /// A box for a function parameter: the caller's own box when there is one, so that the
    /// function works on the caller's value, as in ChaiScript.
    pub fn into_shared_slot(self) -> Ref {
        match self {
            Val::Temp(value) => Slot::new(value),
            Val::Ref(slot) => slot,
        }
    }

    /// A box of its own (`var x = y`, `v.push_back(y)`): ChaiScript copies the value unless
    /// it is a temporary.
    pub fn into_own_slot(self) -> Ref {
        match self {
            Val::Temp(value) => Slot::new(value),
            Val::Ref(slot) if Rc::strong_count(&slot) == 1 => slot,
            Val::Ref(slot) => {
                let copy = slot.get().clone();
                Slot::new(copy)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_print_like_a_cpp_stream() {
        for (value, text) in [
            (0.0, "0"),
            (1.0, "1"),
            (-2.5, "-2.5"),
            (1.23456789, "1.23457"),
            (0.1 + 0.2, "0.3"),
            (100000.0, "100000"),
            (1000000.0, "1e+06"),
            (1234567.0, "1.23457e+06"),
            (0.0001, "0.0001"),
            (0.00001234, "1.234e-05"),
            (1e100, "1e+100"),
            (999999.9, "1e+06"),
            (2.0 / 3.0, "0.666667"),
            (f64::INFINITY, "inf"),
            (f64::NEG_INFINITY, "-inf"),
        ] {
            assert_eq!(format_double(value), text, "{value}");
        }
        assert_eq!(format_double(f64::NAN), "nan");
    }

    fn num(v: Value) -> Num {
        match v {
            Value::Num(n) => n,
            _ => panic!("not a number"),
        }
    }

    #[test]
    fn arithmetic_follows_the_types_of_cpp() {
        // int with int stays int and wraps round.
        assert_eq!(num(Num::binary(BinOp::Add, Num::Int(i32::MAX), Num::Int(1)).ok().unwrap()), Num::Int(i32::MIN));
        assert_eq!(num(Num::binary(BinOp::Div, Num::Int(7), Num::Int(2)).ok().unwrap()), Num::Int(3));
        assert_eq!(num(Num::binary(BinOp::Div, Num::Int(7), Num::Double(2.0)).ok().unwrap()), Num::Double(3.5));
        // A size and an int are compared as sizes: -1 is the largest size there is.
        assert!(matches!(Num::binary(BinOp::Eq, Num::ULong(u64::MAX), Num::Int(-1)), Ok(Value::Bool(true))));
        assert!(matches!(Num::binary(BinOp::Lt, Num::ULong(3), Num::Int(-1)), Ok(Value::Bool(true))));
        assert_eq!(num(Num::binary(BinOp::Sub, Num::ULong(2), Num::Int(5)).ok().unwrap()), Num::ULong(u64::MAX - 2));
        // Characters are small numbers.
        assert_eq!(num(Num::binary(BinOp::Add, Num::Char('a'), Num::Int(1)).ok().unwrap()), Num::Int(98));
        assert!(matches!(Num::binary(BinOp::Lt, Num::Char('a'), Num::Char('b')), Ok(Value::Bool(true))));
        assert!(matches!(Num::binary(BinOp::Div, Num::Int(1), Num::Int(0)), Err(ArithError::DivideByZero)));
        assert!(matches!(Num::binary(BinOp::Rem, Num::Long(1), Num::Int(0)), Err(ArithError::DivideByZero)));
        assert!(matches!(Num::binary(BinOp::Div, Num::Double(1.0), Num::Int(0)), Ok(Value::Num(Num::Double(d))) if d.is_infinite()));
        assert!(matches!(Num::binary(BinOp::Rem, Num::Double(1.0), Num::Int(2)), Err(ArithError::NotForFloats)));
        // Nothing here may panic, whatever the operands.
        assert_eq!(num(Num::binary(BinOp::Div, Num::Int(i32::MIN), Num::Int(-1)).ok().unwrap()), Num::Int(i32::MIN));
        assert_eq!(num(Num::binary(BinOp::Shl, Num::Int(1), Num::Int(100)).ok().unwrap()), Num::Int(16));
        assert_eq!(num(Num::binary(BinOp::Shr, Num::Long(-8), Num::Int(1)).ok().unwrap()), Num::Long(-4));
    }

    #[test]
    fn casts_cut_off_and_clamp() {
        assert_eq!(Num::Double(2.9).cast(NumKind::Int), Num::Int(2));
        assert_eq!(Num::Double(-2.9).cast(NumKind::Int), Num::Int(-2));
        assert_eq!(Num::Double(1e30).cast(NumKind::Int), Num::Int(i32::MAX));
        assert_eq!(Num::Double(f64::NAN).cast(NumKind::Int), Num::Int(0));
        assert_eq!(Num::Int(-1).cast(NumKind::ULong), Num::ULong(u64::MAX));
        assert_eq!(Num::Int(65).cast(NumKind::Char), Num::Char('A'));
        assert_eq!(Num::Int(-5).cast(NumKind::Char), Num::Char(char::REPLACEMENT_CHARACTER));
        assert_eq!(Num::Long(5_000_000_000).cast(NumKind::Int), Num::Int(705032704));
        assert_eq!(Num::Char('A').cast(NumKind::Double), Num::Double(65.0));
        assert!(matches!(Num::Char(char::MAX).step(true), Err(ArithError::CharOutOfRange)));
        assert_eq!(Num::Int(i32::MAX).step(true).ok(), Some(Num::Int(i32::MIN)));
        assert_eq!(Num::ULong(0).step(false).ok(), Some(Num::ULong(u64::MAX)));
    }

    #[test]
    fn text_and_boxes_are_counted_while_alive() {
        let before = live_bytes();
        {
            let mut t = Text::from_str("héllo");
            let one = live_bytes() - before;
            assert_eq!(one, TEXT_BYTES + text_bytes(5));
            t.push('!');
            t.push_chars(&['a', 'b']);
            t.insert(0, '>');
            t.remove(1);
            t.set(0, '<');
            assert_eq!(t.to_string(), "<éllo!ab");
            assert_eq!(live_bytes() - before, TEXT_BYTES + text_bytes(8));
            t.clear();
            t.push_chars(&['<', 'é', 'l']);
            assert_eq!(live_bytes() - before, TEXT_BYTES + text_bytes(3));
            let copy = t.clone();
            let slot = Slot::new(Value::Str(copy));
            assert_eq!(live_bytes() - before, 2 * TEXT_BYTES + text_bytes(6) + slot_bytes(1));
            drop(slot);
            t.clear();
            assert_eq!(live_bytes() - before, TEXT_BYTES);
        }
        assert_eq!(live_bytes(), before);
    }

    #[test]
    fn a_very_deep_structure_is_freed_without_recursion() {
        let before = live_bytes();
        let mut inner = Slot::new(Value::int(1));
        for _ in 0..200_000 {
            inner = Slot::new(Value::Vector(List::from_vec(vec![inner])));
        }
        assert!(live_bytes() - before >= slot_bytes(200_000));
        drop(inner);
        assert_eq!(live_bytes(), before);
    }

    #[test]
    fn rings_of_values_are_taken_apart_by_the_sweep() {
        let before = live_bytes();
        // A Map whose entry is the Map itself.
        let entry = Slot::new(Value::Undef);
        let mut map = Entries::default();
        map.insert(Text::from_str("self"), entry.clone());
        Slot::set(&entry, Value::Map(map));
        drop(entry);
        // A Pair of two boxes that each hold the Pair.
        let (a, b) = (Slot::new(Value::Undef), Slot::new(Value::Undef));
        Slot::set(&a, Value::Pair(a.clone(), b.clone()));
        Slot::set(&b, Value::Pair(a.clone(), b.clone()));
        drop((a, b));
        assert!(live_bytes() > before, "the rings keep themselves alive");
        sweep();
        assert_eq!(live_bytes(), before);
    }

    #[test]
    fn copying_a_value_shares_only_what_chaiscript_shares() {
        let element = Slot::new(Value::int(1));
        let original = Val::Ref(Slot::new(Value::Vector(List::from_vec(vec![element.clone()]))));
        let Val::Ref(original_slot) = &original else { unreachable!() };
        let keep = original_slot.clone();
        let copy = original.into_own_slot();
        assert!(!Rc::ptr_eq(&copy, &keep), "a list of its own");
        let Value::Vector(items) = &*copy.get() else { panic!("not a Vector") };
        assert!(Rc::ptr_eq(&items[0], &element), "with the same elements");
        // A temporary is moved, not copied.
        let temp = Val::Temp(Value::str("abc"));
        assert!(temp.is_temporary());
        assert!(matches!(temp.into_value(), Value::Str(t) if t.to_string() == "abc"));
    }
}
