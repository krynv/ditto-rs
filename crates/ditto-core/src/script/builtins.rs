//! The functions a script can call: what ChaiScript's standard library gives a script in
//! Ditto (bootstrap.hpp, bootstrap_stl.hpp and the prelude that is itself written in
//! ChaiScript), as far as a script for a clipboard manager has a use for it. Ditto's own
//! functions are in [`super::clip`].
//!
//! Differences from the library Ditto ships, each on purpose:
//!
//! * `trim()` and `rtrim()` work on any string. In Ditto they fail on a string variable,
//!   because the `reverse` Ditto added to strings shadows the one the prelude relies on.
//! * `length()` is `size()`, `substr(pos)` runs to the end, and `find(char)` needs no start
//!   position. ChaiScript has none of the three.
//! * `replace` with nothing to look for is an error. In Ditto it never returns.
//! * Positions and sizes count characters, not the bytes of the Windows code page.

use std::collections::HashSet;
use std::rc::Rc;

use super::ast::{BinOp, Pos};
use super::clip;
use super::interp::{Eval, Fault, FaultKind, Interp, MAX_VALUE_DEPTH, Stop, arith_fault, eval_fault, fault, limit_fault};
use super::value::{self, Entries, ErrorClass, ErrorInfo, Held, List, Num, NumKind, RangeItems, RangeVal, Ref, Slot, Text, Val, Value};

/// Every built-in function, apart from Ditto's own and the number types (`int(...)`,
/// `to_int(...)` and so on, which follow from [`NumKind::from_type_name`]).
pub(crate) const NAMES: &[&str] = &[
    "Map",
    "Map_Pair",
    "Pair",
    "Vector",
    "all_of",
    "any_of",
    "at",
    "back",
    "bool",
    "c_str",
    "capacity",
    "clear",
    "clone",
    "collate",
    "concat",
    "contains",
    "count",
    "data",
    "drop",
    "drop_while",
    "empty",
    "eq",
    "erase",
    "erase_at",
    "even",
    "filter",
    "find",
    "find_first_not_of",
    "find_first_of",
    "find_last_not_of",
    "find_last_of",
    "first",
    "foldl",
    "for_each",
    "front",
    "function_exists",
    "generate_range",
    "gt",
    "insert",
    "insert_at",
    "insert_ref",
    "insert_ref_at",
    "is_type",
    "is_var_const",
    "is_var_null",
    "is_var_pointer",
    "is_var_reference",
    "is_var_return_value",
    "is_var_undef",
    "join",
    "length",
    "lt",
    "ltrim",
    "map",
    "max",
    "min",
    "new",
    "odd",
    "pop_back",
    "pop_front",
    "print",
    "print_string",
    "println_string",
    "product",
    "push_back",
    "push_back_ref",
    "puts",
    "range",
    "reduce",
    "replace",
    "reserve",
    "resize",
    "reverse",
    "rfind",
    "rtrim",
    "runtime_error",
    "second",
    "size",
    "string",
    "substr",
    "sum",
    "take",
    "take_while",
    "throw",
    "to_string",
    "trim",
    "type_name",
    "what",
    "zip",
    "zip_with",
];

/// Whether `name` is a function a script did not have to define.
pub(crate) fn exists(name: &str) -> bool {
    NAMES.contains(&name)
        || clip::FUNCTIONS.contains(&name)
        || name == "FormatCurrentTime"
        || number_kind(name).is_some()
        || name.strip_prefix("to_").is_some_and(|ty| number_kind(ty).is_some())
}

/// The number type a ChaiScript type name stands for.
pub(crate) fn number_kind(type_name: &str) -> Option<NumKind> {
    NumKind::from_type_name(type_name)
}

/// Functions ChaiScript has and Ditto-RS scripts do not, and why.
fn unsupported(name: &str) -> Option<String> {
    let why = match name {
        "eval" | "eval_file" | "use" | "load_module" | "parse" => "a script cannot load or run other code",
        "dump_system" | "dump_object" | "get_functions" | "get_objects" | "get_contained_functions" | "get_param_types" | "get_arity" | "has_guard" | "get_guard"
        | "has_parse_tree" | "get_parse_tree" | "call_exists" | "type" | "name" | "get_type_info" | "add_type_conversion" | "get_state" | "set_state" | "get_locals" | "set_locals" => "a script cannot look inside the engine that runs it",
        "add_global" | "add_global_const" | "set_global" => "declare a global variable with the word global",
        "async" | "future" => "a script runs on its own, without threads",
        "from_json" | "to_json" => "JSON is not available",
        "bind" | "call" => "binding the arguments of a function is not available",
        "Dynamic_Object" | "get_attr" | "get_attrs" | "has_attr" | "set_explicit" | "is_explicit" | "method_missing" | "get_type_name" | "clone_var_attrs"
        | "copy_var_attrs" | "get_var_attr" => "objects and classes are not available",
        "retro" => "use reverse(...) to go through something backwards",
        "version" | "version_major" | "version_minor" | "version_patch" | "compiler_version" | "compiler_name" | "compiler_id" | "debug_build" => {
            "there is no ChaiScript library behind a Ditto-RS script to describe"
        }
        _ => return None,
    };
    Some(format!("'{name}' is part of ChaiScript but not of Ditto-RS scripts: {why}"))
}

/// Items to go through one by one: a snapshot, so that a script may change the container
/// while it goes through it.
pub(crate) enum Seq {
    Slots(List),
    Chars(Text),
}

impl Seq {
    pub fn len(&self) -> usize {
        match self {
            Seq::Slots(slots) => slots.len(),
            Seq::Chars(chars) => chars.len(),
        }
    }

    /// The item at `index`, which must exist. An element of a container is the element
    /// itself, not a copy.
    pub fn get(&self, index: usize) -> Val {
        match self {
            Seq::Slots(slots) => Val::Ref(slots[index].clone()),
            Seq::Chars(chars) => Val::Temp(Value::char(chars.chars()[index])),
        }
    }

    fn is_text(&self) -> bool {
        matches!(self, Seq::Chars(_))
    }
}

fn pair_slots(entries: &Entries) -> List {
    List::from_vec(entries.iter().map(|(key, value)| Slot::new(Value::Pair(Slot::new(Value::Str(key.clone())), value.clone()))).collect())
}

/// What [`pair_slots`] makes of a Map costs.
fn pairs_cost(entries: &Entries) -> usize {
    value::slot_bytes(entries.len().saturating_mul(2)).saturating_add(value::place_bytes(entries.len())).saturating_add(entries.copy_cost())
}

/// What `for (x : value)` and the algorithms go through: the elements of a Vector, the
/// characters of a string, the key and value pairs of a Map, what is left of a range.
pub(crate) fn sequence(it: &mut Interp<'_>, pos: Pos, source: &Val) -> Eval<Seq> {
    let seq = match &*source.get() {
        Value::Vector(items) => Seq::Slots(items.clone()),
        Value::Str(text) => Seq::Chars(text.clone()),
        Value::Map(entries) => {
            it.reserve(pos, pairs_cost(entries))?;
            Seq::Slots(pair_slots(entries))
        }
        Value::Range(range) => match &range.items {
            RangeItems::Slots(slots) => Seq::Slots(List::copy_of(slots.get(range.front..range.back).unwrap_or_default())),
            RangeItems::Chars(text) => Seq::Chars(Text::copy_of(text.chars().get(range.front..range.back).unwrap_or_default())),
        },
        other => return Err(eval_fault(pos, format!("{} cannot be gone through item by item (a Vector, a Map, a string or a range can)", capitalised(&other.describe())))),
    };
    it.work(pos, seq.len())?;
    Ok(seq)
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn make_range(it: &mut Interp<'_>, pos: Pos, source: &Val) -> Eval<RangeVal> {
    let items = match &*source.get() {
        Value::Vector(items) => RangeItems::Slots(Rc::new(items.clone())),
        Value::Str(text) => RangeItems::Chars(Rc::new(text.clone())),
        Value::Map(entries) => {
            it.reserve(pos, pairs_cost(entries))?;
            RangeItems::Slots(Rc::new(pair_slots(entries)))
        }
        Value::Range(range) => return Ok(range.clone()),
        other => return Err(eval_fault(pos, format!("Error with function dispatch for function 'range': there is no range over {}", other.describe()))),
    };
    let back = match &items {
        RangeItems::Slots(slots) => slots.len(),
        RangeItems::Chars(text) => text.len(),
    };
    it.work(pos, back)?;
    Ok(RangeVal { items, front: 0, back })
}

/// `[first..last]`: the numbers from first to last, both included (the prelude's `generate_range`).
pub(crate) fn generate_range(it: &mut Interp<'_>, pos: Pos, first: &Val, last: &Val) -> Eval {
    let (Some(mut current), Some(end)) = (number(first), number(last)) else {
        return Err(eval_fault(pos, "Unable to generate range vector: [a..b] needs a number on each side"));
    };
    let mut items = Vec::new();
    let mut held = Held::new();
    while matches!(Num::binary(BinOp::Le, current, end), Ok(Value::Bool(true))) {
        it.work(pos, 16)?;
        it.reserve(pos, value::slot_bytes(1) + value::place_bytes(1))?;
        held.add(value::place_bytes(1));
        items.push(Slot::new(Value::Num(current)));
        current = current.step(true).map_err(|e| arith_fault(pos, "++", e))?;
    }
    drop(held);
    Ok(Val::Temp(Value::Vector(List::from_vec(items))))
}

/// What `to_string(value)` gives, which is also what `print` shows and `"${...}"` inserts.
pub(crate) fn to_text(it: &mut Interp<'_>, pos: Pos, source: &Val) -> Eval<Vec<char>> {
    let mut out = Vec::new();
    write_text(it, pos, &source.get(), &mut out, 0)?;
    Ok(out)
}

fn write_text(it: &mut Interp<'_>, pos: Pos, source: &Value, out: &mut Vec<char>, depth: u32) -> Eval<()> {
    if depth > MAX_VALUE_DEPTH {
        return Err(limit_fault(pos, "The script was stopped: the value to turn into text is nested too deeply"));
    }
    it.reserve(pos, value::text_bytes(out.len()))?;
    match source {
        Value::Str(text) => {
            it.reserve(pos, value::text_bytes(out.len() + text.len()))?;
            it.work(pos, text.len())?;
            out.extend_from_slice(text.chars());
        }
        Value::Bool(b) => out.extend(if *b { "true" } else { "false" }.chars()),
        Value::Num(n) => out.extend(n.to_string().chars()),
        // The prelude's to_string for containers and pairs.
        Value::Vector(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.extend(", ".chars());
                }
                it.work(pos, 16)?;
                write_text(it, pos, &item.get(), out, depth + 1)?;
            }
            out.push(']');
        }
        Value::Map(entries) => {
            out.push('[');
            for (index, (key, item)) in entries.iter().enumerate() {
                out.extend(if index > 0 { ", <" } else { "<" }.chars());
                it.work(pos, 16 + key.len())?;
                out.extend_from_slice(key.chars());
                out.extend(", ".chars());
                write_text(it, pos, &item.get(), out, depth + 1)?;
                out.push('>');
            }
            out.push(']');
        }
        Value::Pair(first, second) => {
            out.push('<');
            write_text(it, pos, &first.get(), out, depth + 1)?;
            out.extend(", ".chars());
            write_text(it, pos, &second.get(), out, depth + 1)?;
            out.push('>');
        }
        Value::Range(range) => {
            out.push('[');
            for index in range.front..range.back {
                if index > range.front {
                    out.extend(", ".chars());
                }
                it.work(pos, 16)?;
                write_text(it, pos, &range.item(index).get(), out, depth + 1)?;
            }
            out.push(']');
        }
        other => return Err(eval_fault(pos, format!("Error with function dispatch for function 'to_string': {} cannot be turned into text", other.describe()))),
    }
    Ok(())
}

// ---- arguments ------------------------------------------------------------------------

fn take(args: &mut [Val], index: usize) -> Val {
    std::mem::replace(&mut args[index], Val::void())
}

fn number(source: &Val) -> Option<Num> {
    match &*source.get() {
        Value::Num(n) => Some(*n),
        _ => None,
    }
}

/// A number as `size_t`: a negative one becomes very large, as in C++.
fn size_arg(source: &Val) -> Option<usize> {
    number(source).map(|n| usize::try_from(n.to_u64()).unwrap_or(usize::MAX))
}

/// A number as `int`.
fn int_arg(source: &Val) -> Option<i64> {
    number(source).map(|n| match n.cast(NumKind::Int) {
        Num::Int(i) => i64::from(i),
        _ => 0,
    })
}

fn char_arg(source: &Val) -> Option<char> {
    number(source).map(|n| match n.cast(NumKind::Char) {
        Num::Char(c) => c,
        _ => char::REPLACEMENT_CHARACTER,
    })
}

fn chars_arg(source: &Val) -> Option<Vec<char>> {
    match &*source.get() {
        Value::Str(text) => Some(text.chars().to_vec()),
        _ => None,
    }
}

/// Something to look for in a string: a string or a single character.
fn needle_arg(source: &Val) -> Option<Vec<char>> {
    match &*source.get() {
        Value::Str(text) => Some(text.chars().to_vec()),
        Value::Num(Num::Char(c)) => Some(vec![*c]),
        _ => None,
    }
}

fn string_arg(source: &Val) -> Option<String> {
    match &*source.get() {
        Value::Str(text) => Some(text.to_string()),
        _ => None,
    }
}

fn is_function(source: &Val) -> bool {
    matches!(&*source.get(), Value::Func(_))
}

fn size_value(n: usize) -> Val {
    Val::Temp(Value::size(n))
}

fn text_value(it: &mut Interp<'_>, pos: Pos, chars: Vec<char>) -> Eval {
    it.reserve(pos, value::text_bytes(chars.len()))?;
    Ok(Val::Temp(Value::Str(Text::from_chars(chars))))
}

fn no_match(name: &str, args: &[Val], pos: Pos) -> Stop {
    let given: Vec<&str> = args.iter().map(|a| a.get().type_name()).collect();
    let hint = match name {
        "substr" => ": it is text.substr(position, length)",
        "find" | "rfind" => ": it is text.find(\"what\") or text.find(\"what\", from position)",
        "replace" => ": it is text.replace(\"from\", \"to\")",
        "push_back" => ": a Vector takes any value, a string takes a character such as 'a'",
        "join" => ": it is join(container, \"separator\")",
        "to_string" => "",
        _ => "",
    };
    eval_fault(pos, format!("Error with function dispatch for function '{name}': it has no version for ({}){hint}", given.join(", ")))
}

// ---- text -----------------------------------------------------------------------------

const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];

/// The first place at or after `from` where `needle` starts (Knuth, Morris and Pratt, so
/// that no text and needle take longer than their lengths added together).
fn find(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if from > hay.len() {
        return None;
    }
    if needle.is_empty() {
        return Some(from);
    }
    if needle.len() > hay.len() - from {
        return None;
    }
    let mut fallback = vec![0usize; needle.len()];
    let mut matched = 0;
    for index in 1..needle.len() {
        while matched > 0 && needle[index] != needle[matched] {
            matched = fallback[matched - 1];
        }
        if needle[index] == needle[matched] {
            matched += 1;
        }
        fallback[index] = matched;
    }
    matched = 0;
    for (index, c) in hay.iter().enumerate().skip(from) {
        while matched > 0 && *c != needle[matched] {
            matched = fallback[matched - 1];
        }
        if *c == needle[matched] {
            matched += 1;
        }
        if matched == needle.len() {
            return Some(index + 1 - matched);
        }
    }
    None
}

/// The last place at or before `upto` where `needle` starts.
fn rfind(hay: &[char], needle: &[char], upto: usize) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    let last_start = upto.min(hay.len() - needle.len());
    if needle.is_empty() {
        return Some(last_start);
    }
    // The first match in the text read backwards is the last one read forwards.
    let end = last_start + needle.len();
    let reversed_hay: Vec<char> = hay[..end].iter().rev().copied().collect();
    let reversed_needle: Vec<char> = needle.iter().rev().copied().collect();
    find(&reversed_hay, &reversed_needle, 0).map(|index| end - index - needle.len())
}

/// `find_first_of` and its three relations: the first or last character that is, or is not, in `set`.
fn find_in_set(hay: &[char], set: &[char], from: usize, backwards: bool, wanted: bool) -> Option<usize> {
    let large: Option<HashSet<char>> = (set.len() > 8).then(|| set.iter().copied().collect());
    let hit = |c: &char| large.as_ref().map_or_else(|| set.contains(c), |all| all.contains(c)) == wanted;
    if backwards {
        if hay.is_empty() {
            return None;
        }
        let start = from.min(hay.len() - 1);
        (0..=start).rev().find(|index| hit(&hay[*index]))
    } else {
        (from..hay.len()).find(|index| hit(&hay[*index]))
    }
}

/// What `std::stringstream >> number` reads from text: white space is skipped, then as much
/// as makes a number is read. Nothing readable gives 0, too large a number the largest.
fn read_number(text: &[char], kind: NumKind) -> Num {
    let start = text.iter().position(|c| !matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}')).unwrap_or(text.len());
    let rest = &text[start..];
    if kind == NumKind::Char {
        return Num::Char(rest.first().copied().unwrap_or('\0'));
    }
    let (negative, unsigned) = match rest.first() {
        Some('-') => (true, &rest[1..]),
        Some('+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    if kind == NumKind::Double {
        let digits = |from: usize| unsigned[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        let whole = digits(0);
        let mut end = whole;
        let mut fraction = 0;
        if unsigned.get(end) == Some(&'.') {
            fraction = digits(end + 1);
            end += 1 + fraction;
        }
        if whole + fraction == 0 {
            return Num::Double(0.0);
        }
        if matches!(unsigned.get(end), Some('e' | 'E')) {
            let sign = usize::from(matches!(unsigned.get(end + 1), Some('+' | '-')));
            let exponent = digits(end + 1 + sign);
            if exponent > 0 {
                end += 1 + sign + exponent;
            }
        }
        let literal: String = unsigned[..end].iter().collect();
        let value = literal.parse::<f64>().unwrap_or(0.0);
        return Num::Double(if negative { -value } else { value });
    }
    let digits: Vec<u32> = unsigned.iter().map_while(|c| c.to_digit(10)).collect();
    let magnitude = digits.iter().fold(0u128, |total, digit| total.saturating_mul(10).saturating_add(u128::from(*digit)));
    match kind {
        NumKind::Int => Num::Int(if negative { -(magnitude.min(1 << 31) as i64) as i32 } else { magnitude.min(i32::MAX as u128) as i32 }),
        NumKind::Long => Num::Long(if negative { (magnitude.min(1 << 63) as u64).wrapping_neg() as i64 } else { magnitude.min(i64::MAX as u128) as i64 }),
        NumKind::UInt => {
            let value = u32::try_from(magnitude).unwrap_or(u32::MAX);
            Num::UInt(if negative && magnitude <= u128::from(u32::MAX) { value.wrapping_neg() } else { value })
        }
        _ => {
            let value = u64::try_from(magnitude).unwrap_or(u64::MAX);
            Num::ULong(if negative && magnitude <= u128::from(u64::MAX) { value.wrapping_neg() } else { value })
        }
    }
}

fn edit_text<R>(target: &mut Val, change: impl FnOnce(&mut Text) -> R) -> Option<R> {
    match target {
        Val::Temp(Value::Str(text)) => Some(change(text)),
        Val::Ref(slot) => match &mut *slot.get_mut() {
            Value::Str(text) => Some(change(text)),
            _ => None,
        },
        _ => None,
    }
}

fn edit_vector<R>(target: &mut Val, change: impl FnOnce(&mut Vec<Ref>) -> R) -> Option<R> {
    match target {
        Val::Temp(Value::Vector(items)) => Some(items.edit(change)),
        Val::Ref(slot) => match &mut *slot.get_mut() {
            Value::Vector(items) => Some(items.edit(change)),
            _ => None,
        },
        _ => None,
    }
}

fn edit_map<R>(target: &mut Val, change: impl FnOnce(&mut Entries) -> R) -> Option<R> {
    match target {
        Val::Temp(Value::Map(entries)) => Some(change(entries)),
        Val::Ref(slot) => match &mut *slot.get_mut() {
            Value::Map(entries) => Some(change(entries)),
            _ => None,
        },
        _ => None,
    }
}

fn edit_range<R>(target: &mut Val, change: impl FnOnce(&mut RangeVal) -> R) -> Option<R> {
    match target {
        Val::Temp(Value::Range(range)) => Some(change(range)),
        Val::Ref(slot) => match &mut *slot.get_mut() {
            Value::Range(range) => Some(change(range)),
            _ => None,
        },
        _ => None,
    }
}

fn length(source: &Val) -> usize {
    match &*source.get() {
        Value::Str(text) => text.len(),
        Value::Vector(items) => items.len(),
        Value::Map(entries) => entries.len(),
        Value::Range(range) => range.back.saturating_sub(range.front),
        _ => 0,
    }
}

/// The functions of a string. `Ok(None)`: not one of them, or not with these arguments.
fn string_fn(it: &mut Interp<'_>, name: &str, args: &mut [Val], pos: Pos) -> Eval<Option<Val>> {
    let count = args.len();
    // Those that change the string first.
    match (name, count) {
        ("clear", 1) => {
            edit_text(&mut args[0], Text::clear);
            return Ok(Some(Val::void()));
        }
        ("push_back", 2) => {
            let Some(c) = char_arg(&args[1]) else { return Ok(None) };
            it.reserve(pos, value::text_bytes(1))?;
            edit_text(&mut args[0], |text| text.push(c));
            return Ok(Some(Val::void()));
        }
        ("insert_at", 3) => {
            let (Some(at), Some(c)) = (int_arg(&args[1]), char_arg(&args[2])) else { return Ok(None) };
            let Some(at) = usize::try_from(at).ok().filter(|at| *at <= length(&args[0])) else {
                return Err(fault(ErrorClass::Runtime, pos, "Cannot insert past end of range"));
            };
            it.reserve(pos, value::text_bytes(1))?;
            it.work(pos, length(&args[0]))?;
            edit_text(&mut args[0], |text| text.insert(at, c));
            return Ok(Some(Val::void()));
        }
        ("erase_at", 2) => {
            let Some(at) = int_arg(&args[1]) else { return Ok(None) };
            let Some(at) = usize::try_from(at).ok().filter(|at| *at < length(&args[0])) else {
                return Err(fault(ErrorClass::Runtime, pos, "Cannot erase past end of range"));
            };
            it.work(pos, length(&args[0]))?;
            edit_text(&mut args[0], |text| text.remove(at));
            return Ok(Some(Val::void()));
        }
        // Ditto's addition to ChaiScript turns a string variable round where it is.
        ("reverse", 1) if !args[0].is_temporary() => {
            it.work(pos, length(&args[0]))?;
            edit_text(&mut args[0], Text::reverse);
            return Ok(Some(Val::void()));
        }
        _ => {}
    }
    let guard = args[0].get();
    let Value::Str(text) = &*guard else { return Ok(None) };
    let chars = text.chars();
    let found = match (name, count) {
        ("size" | "length", 1) => size_value(chars.len()),
        ("empty", 1) => Val::bool(chars.is_empty()),
        ("c_str" | "data", 1) => text_value(it, pos, chars.to_vec())?,
        ("find" | "rfind" | "find_first_of" | "find_last_of" | "find_first_not_of" | "find_last_not_of", 2 | 3) => {
            let backwards = matches!(name, "rfind" | "find_last_of" | "find_last_not_of");
            let Some(what) = needle_arg(&args[1]) else { return Ok(None) };
            let from = match args.get(2) {
                Some(position) => match size_arg(position) {
                    Some(from) => from,
                    None => return Ok(None),
                },
                None if backwards => usize::MAX,
                None => 0,
            };
            it.work(pos, chars.len() + what.len())?;
            let place = match name {
                "find" => find(chars, &what, from),
                "rfind" => rfind(chars, &what, from),
                "find_first_of" => find_in_set(chars, &what, from, false, true),
                "find_last_of" => find_in_set(chars, &what, from, true, true),
                "find_first_not_of" => find_in_set(chars, &what, from, false, false),
                _ => find_in_set(chars, &what, from, true, false),
            };
            // Not found is the largest size there is (C++'s npos), which equals -1 when compared.
            Val::Temp(Value::Num(Num::ULong(place.map_or(u64::MAX, |index| index as u64))))
        }
        ("substr", 2 | 3) => {
            let Some(from) = size_arg(&args[1]) else { return Ok(None) };
            let len = match args.get(2) {
                Some(len) => match size_arg(len) {
                    Some(len) => len,
                    None => return Ok(None),
                },
                None => usize::MAX,
            };
            if from > chars.len() {
                let size = if chars.len() == 1 { "1 character".to_string() } else { format!("{} characters", chars.len()) };
                return Err(fault(ErrorClass::OutOfRange, pos, format!("substr: position {from} is past the end of the string, which has {size}")));
            }
            let end = from.saturating_add(len).min(chars.len());
            it.work(pos, end - from)?;
            text_value(it, pos, chars[from..end].to_vec())?
        }
        ("replace", 3) => {
            let (Some(from), Some(to)) = (chars_arg(&args[1]), chars_arg(&args[2])) else { return Ok(None) };
            if from.is_empty() {
                return Err(eval_fault(pos, "replace: the text to look for is empty"));
            }
            let mut out = Vec::with_capacity(chars.len());
            let mut copied = 0;
            while let Some(at) = find(chars, &from, copied) {
                out.extend_from_slice(&chars[copied..at]);
                out.extend_from_slice(&to);
                copied = at + from.len();
                it.reserve(pos, value::text_bytes(out.len()))?;
                it.work(pos, from.len() + to.len())?;
            }
            out.extend_from_slice(&chars[copied..]);
            it.work(pos, chars.len())?;
            text_value(it, pos, out)?
        }
        ("reverse", 1) => {
            it.work(pos, chars.len())?;
            text_value(it, pos, chars.iter().rev().copied().collect())?
        }
        ("ltrim" | "rtrim" | "trim", 1) => {
            let start = if name == "rtrim" { 0 } else { chars.iter().position(|c| !BLANKS.contains(c)).unwrap_or(chars.len()) };
            let end = if name == "ltrim" { chars.len() } else { chars.iter().rposition(|c| !BLANKS.contains(c)).map_or(start, |last| last + 1) };
            it.work(pos, chars.len())?;
            text_value(it, pos, chars[start..end.max(start)].to_vec())?
        }
        _ => return Ok(None),
    };
    Ok(Some(found))
}

fn vector_fn(it: &mut Interp<'_>, name: &str, args: &mut [Val], pos: Pos) -> Eval<Option<Val>> {
    let count = args.len();
    let len = length(&args[0]);
    let found = match (name, count) {
        ("size" | "capacity", 1) => size_value(len),
        ("empty", 1) => Val::bool(len == 0),
        ("clear", 1) => {
            let old = edit_vector(&mut args[0], std::mem::take);
            drop(old);
            Val::void()
        }
        // ChaiScript's push_back stores a copy; push_back_ref the value itself.
        ("push_back" | "push_back_ref", 2) => {
            it.reserve(pos, value::slot_bytes(1) + value::place_bytes(1))?;
            let item = if name == "push_back" { take(args, 1).into_own_slot() } else { take(args, 1).into_shared_slot() };
            edit_vector(&mut args[0], |items| items.push(item));
            Val::void()
        }
        ("pop_back", 1) => {
            let Some(Some(last)) = edit_vector(&mut args[0], Vec::pop) else {
                return Err(fault(ErrorClass::Runtime, pos, "pop_back: the Vector is empty"));
            };
            drop(last);
            Val::void()
        }
        ("front" | "back", 1) => {
            let element = match &*args[0].get() {
                Value::Vector(items) => (if name == "front" { items.first() } else { items.last() }).cloned(),
                _ => None,
            };
            Val::Ref(element.ok_or_else(|| fault(ErrorClass::Runtime, pos, "Container empty"))?)
        }
        ("insert_at" | "insert_ref_at", 3) => {
            let Some(at) = int_arg(&args[1]) else { return Ok(None) };
            let Some(at) = usize::try_from(at).ok().filter(|at| *at <= len) else {
                return Err(fault(ErrorClass::Runtime, pos, "Cannot insert past end of range"));
            };
            it.reserve(pos, value::slot_bytes(1) + value::place_bytes(1))?;
            it.work(pos, len)?;
            let item = if name == "insert_at" { take(args, 2).into_own_slot() } else { take(args, 2).into_shared_slot() };
            edit_vector(&mut args[0], |items| items.insert(at, item));
            Val::void()
        }
        ("erase_at", 2) => {
            let Some(at) = int_arg(&args[1]) else { return Ok(None) };
            let Some(at) = usize::try_from(at).ok().filter(|at| *at < len) else {
                return Err(fault(ErrorClass::Runtime, pos, "Cannot erase past end of range"));
            };
            it.work(pos, len)?;
            let removed = edit_vector(&mut args[0], |items| items.remove(at));
            drop(removed);
            Val::void()
        }
        ("resize", 2 | 3) => {
            let Some(wanted) = size_arg(&args[1]) else { return Ok(None) };
            if wanted > len {
                let added = wanted - len;
                // Every new element is a copy of its own of the filler.
                let each = args.get(2).map_or(0, |filler| copy_cost(&filler.get()));
                it.reserve(pos, value::slot_bytes(added).saturating_add(value::place_bytes(added)).saturating_add(each.saturating_mul(added)))?;
                it.work(pos, added.saturating_mul(16).saturating_add(each.saturating_mul(added) / 4))?;
                let fill = args.get(2).map(|filler| filler.get().clone());
                let added: Vec<Ref> = (len..wanted).map(|_| Slot::new(fill.clone().unwrap_or(Value::Undef))).collect();
                edit_vector(&mut args[0], |items| items.extend(added));
            } else {
                let cut = edit_vector(&mut args[0], |items| items.split_off(wanted));
                drop(cut);
            }
            Val::void()
        }
        ("reserve", 2) => {
            let Some(wanted) = size_arg(&args[1]) else { return Ok(None) };
            it.reserve(pos, wanted.saturating_mul(std::mem::size_of::<Ref>()))?;
            Val::void()
        }
        _ => return Ok(None),
    };
    Ok(Some(found))
}

fn map_fn(it: &mut Interp<'_>, name: &str, args: &mut [Val], pos: Pos) -> Eval<Option<Val>> {
    let count = args.len();
    let len = length(&args[0]);
    let key = |args: &[Val]| -> Option<Text> {
        match &*args.get(1)?.get() {
            Value::Str(text) => Some(text.clone()),
            _ => None,
        }
    };
    let found = match (name, count) {
        ("size", 1) => size_value(len),
        ("empty", 1) => Val::bool(len == 0),
        ("clear", 1) => {
            let old = edit_map(&mut args[0], std::mem::take);
            drop(old);
            Val::void()
        }
        ("count", 2) => {
            let Some(key) = key(args) else { return Ok(None) };
            let present = matches!(&*args[0].get(), Value::Map(entries) if entries.contains_key(&key));
            size_value(usize::from(present))
        }
        ("erase", 2) => {
            let Some(key) = key(args) else { return Ok(None) };
            let removed = edit_map(&mut args[0], |entries| entries.remove(&key)).flatten();
            size_value(usize::from(removed.is_some()))
        }
        ("at", 2) => {
            let Some(key) = key(args) else { return Ok(None) };
            let element = match &*args[0].get() {
                Value::Map(entries) => entries.get(&key).cloned(),
                _ => None,
            };
            Val::Ref(element.ok_or_else(|| fault(ErrorClass::OutOfRange, pos, format!("at: the Map has no entry \"{key}\"")))?)
        }
        // Like std::map::insert: an entry that is already there is kept.
        ("insert", 2) => {
            let mut others = match &*args[1].get() {
                Value::Map(entries) => entries.clone(),
                _ => return Ok(None),
            };
            it.work(pos, others.len().saturating_mul(16))?;
            edit_map(&mut args[0], |entries| {
                for (key, item) in std::mem::take(&mut *others) {
                    entries.entry(key).or_insert(item);
                }
            });
            Val::void()
        }
        ("insert_ref", 2) => {
            let pair = match &*args[1].get() {
                Value::Pair(first, second) => match &*first.get() {
                    Value::Str(key) => Some((key.clone(), second.clone())),
                    _ => None,
                },
                _ => None,
            };
            let Some((key, item)) = pair else { return Ok(None) };
            edit_map(&mut args[0], |entries| {
                entries.entry(key).or_insert(item);
            });
            Val::void()
        }
        _ => return Ok(None),
    };
    Ok(Some(found))
}

fn range_fn(name: &str, args: &mut [Val], pos: Pos) -> Eval<Option<Val>> {
    if args.len() != 1 {
        return Ok(None);
    }
    let empty = length(&args[0]) == 0;
    let found = match name {
        "empty" => Val::bool(empty),
        "front" | "back" | "pop_front" | "pop_back" if empty => return Err(fault(ErrorClass::Runtime, pos, "Range empty")),
        "front" | "back" => match &*args[0].get() {
            Value::Range(range) => range.item(if name == "front" { range.front } else { range.back - 1 }),
            _ => return Ok(None),
        },
        "pop_front" => {
            edit_range(&mut args[0], |range| range.front += 1);
            Val::void()
        }
        "pop_back" => {
            edit_range(&mut args[0], |range| range.back -= 1);
            Val::void()
        }
        _ => return Ok(None),
    };
    Ok(Some(found))
}

/// What `throw(value)` raises.
fn thrown(pos: Pos, what: Value) -> Stop {
    let (class, message) = match &what {
        Value::Error(error) => (error.class, error.message.clone()),
        Value::Str(text) => {
            // What a script throws is its own message, shown as it is but not without end.
            let start: String = text.chars().iter().take(200).collect();
            let more = if text.len() > 200 { "..." } else { "" };
            (ErrorClass::Runtime, format!("The script threw \"{start}{more}\""))
        }
        other => (ErrorClass::Runtime, format!("The script threw {}", other.describe())),
    };
    Stop::Fault(Box::new(Fault { kind: FaultKind::Error(class), pos, message, thrown: Some(what) }))
}

/// Values a function of the prelude gathers before it makes a container of them.
struct Gathered {
    items: Vec<Val>,
    held: Held,
}

impl Gathered {
    fn new() -> Self {
        Gathered { items: Vec::new(), held: Held::new() }
    }

    /// The elements of `seq` at `places`, all at once.
    fn pick(it: &mut Interp<'_>, pos: Pos, seq: &Seq, places: impl ExactSizeIterator<Item = usize>) -> Eval<Self> {
        let mut gathered = Self::new();
        it.reserve(pos, value::val_bytes(places.len()))?;
        gathered.held.add(value::val_bytes(places.len()));
        gathered.items.extend(places.map(|index| seq.get(index)));
        Ok(gathered)
    }

    fn push(&mut self, item: Val) {
        self.held.add(value::val_bytes(1));
        self.items.push(item);
    }
}

/// Build what `map`, `filter` and their relations return: a string from a string, else a Vector.
fn collect(it: &mut Interp<'_>, pos: Pos, as_text: bool, gathered: Gathered) -> Eval {
    let Gathered { items, held: _held } = gathered;
    if !as_text {
        it.reserve(pos, value::slot_bytes(items.len()) + value::place_bytes(items.len()))?;
        return Ok(Val::Temp(Value::Vector(List::from_vec(items.into_iter().map(Val::into_own_slot).collect()))));
    }
    it.reserve(pos, value::text_bytes(items.len()))?;
    let mut chars = Vec::with_capacity(items.len());
    for item in &items {
        match char_arg(item) {
            Some(c) => chars.push(c),
            None => return Err(eval_fault(pos, format!("Only characters can be added to a string: this is {}", item.get().describe()))),
        }
    }
    text_value(it, pos, chars)
}

/// What a copy of `source` costs, to check before making one.
fn copy_cost(source: &Value) -> usize {
    match source {
        Value::Str(text) => value::text_bytes(text.len()),
        Value::Vector(items) => value::place_bytes(items.len()),
        Value::Map(entries) => entries.copy_cost(),
        _ => 0,
    }
}

fn copy_of(it: &mut Interp<'_>, pos: Pos, source: &Val) -> Eval<Value> {
    let guard = source.get();
    it.reserve(pos, copy_cost(&guard))?;
    it.work(pos, copy_cost(&guard) / 4)?;
    Ok(guard.clone())
}

/// The functions that are not tied to one type: conversions, output and the prelude's
/// algorithms.
fn general_fn(it: &mut Interp<'_>, name: &str, args: &mut [Val], pos: Pos) -> Eval<Option<Val>> {
    let count = args.len();
    let found = match (name, count) {
        ("to_string", 1) => {
            let chars = to_text(it, pos, &args[0])?;
            text_value(it, pos, chars)?
        }
        ("print" | "puts", 1) => {
            let mut text: String = to_text(it, pos, &args[0])?.into_iter().collect();
            if name == "print" {
                text.push('\n');
            }
            it.print(&text);
            Val::void()
        }
        ("print_string" | "println_string", 1) => {
            let Some(mut text) = string_arg(&args[0]) else { return Ok(None) };
            if name == "println_string" {
                text.push('\n');
            }
            it.print(&text);
            Val::void()
        }
        ("clone", 1) => Val::Temp(copy_of(it, pos, &args[0])?),
        ("type_name", 1) => {
            let type_name = args[0].get().type_name();
            text_value(it, pos, type_name.chars().collect())?
        }
        ("is_type", 2) => {
            let Some(wanted) = string_arg(&args[1]) else { return Ok(None) };
            Val::bool(args[0].get().is_type(&wanted))
        }
        ("is_var_undef", 1) => Val::bool(matches!(&*args[0].get(), Value::Undef)),
        ("is_var_null" | "is_var_const" | "is_var_reference" | "is_var_pointer", 1) => Val::bool(false),
        ("is_var_return_value", 1) => Val::bool(args[0].is_temporary()),
        ("function_exists", 1) => {
            let Some(wanted) = string_arg(&args[0]) else { return Ok(None) };
            Val::bool(it.has_function(&wanted))
        }
        ("eq", 2) => {
            let same = it.equal(pos, &args[0].get(), &args[1].get(), 0)?;
            Val::bool(same == Some(true))
        }
        // The prelude's lt and gt: by value where the two can be compared, else by the names of their types.
        ("lt" | "gt", 2) => match it.binary_op(pos, if name == "lt" { BinOp::Lt } else { BinOp::Gt }, &args[0], &args[1]) {
            Ok(result) => result,
            Err(Stop::Fault(failed)) if matches!(failed.kind, FaultKind::Error(_)) => {
                let (left, right) = (args[0].get().type_name(), args[1].get().type_name());
                Val::bool(if name == "lt" { left < right } else { left > right })
            }
            Err(other) => return Err(other),
        },
        ("max" | "min", 2) => {
            let compared = it.binary_op(pos, if name == "max" { BinOp::Gt } else { BinOp::Lt }, &args[0], &args[1])?;
            let first = it.truth(pos, &compared, "the comparison")?;
            take(args, usize::from(!first))
        }
        ("odd" | "even", 1) => {
            let Some(n) = number(&args[0]) else { return Ok(None) };
            let Value::Num(rest) = Num::binary(BinOp::Rem, n, Num::Int(2)).map_err(|e| arith_fault(pos, "%", e))? else { return Ok(None) };
            // As the prelude writes it: x % 2 == 1, so a negative odd number is not "odd".
            Val::bool(rest.to_i64() == i64::from(name == "odd"))
        }
        ("throw", 1) => return Err(thrown(pos, take(args, 0).into_value())),
        ("runtime_error", 1) => {
            let Some(message) = string_arg(&args[0]) else { return Ok(None) };
            Val::Temp(Value::Error(Rc::new(ErrorInfo { class: ErrorClass::Runtime, message })))
        }
        ("what", 1) => {
            let message: Vec<char> = match &*args[0].get() {
                Value::Error(error) => error.message.chars().collect(),
                _ => return Ok(None),
            };
            text_value(it, pos, message)?
        }
        ("bool", 0) => Val::bool(false),
        ("bool", 1) => match &*args[0].get() {
            Value::Bool(b) => Val::bool(*b),
            _ => return Ok(None),
        },
        ("string", 0) => Val::Temp(Value::Str(Text::new())),
        ("Vector", 0) => Val::Temp(Value::Vector(List::new())),
        ("Map", 0) => Val::Temp(Value::Map(Entries::default())),
        ("Pair" | "Map_Pair", 0) => Val::Temp(Value::Pair(Slot::new(Value::Undef), Slot::new(Value::Undef))),
        ("Pair" | "Map_Pair", 2) => {
            let second = take(args, 1).into_own_slot();
            let first = take(args, 0).into_own_slot();
            Val::Temp(Value::Pair(first, second))
        }
        // The copy constructors.
        ("string" | "Vector" | "Map" | "Pair" | "Map_Pair", 1) => {
            let fits = matches!((&*args[0].get(), name), (Value::Str(_), "string") | (Value::Vector(_), "Vector") | (Value::Map(_), "Map") | (Value::Pair(..), "Pair" | "Map_Pair"));
            if !fits {
                return Ok(None);
            }
            Val::Temp(copy_of(it, pos, &args[0])?)
        }
        ("first" | "second", 1) => match &*args[0].get() {
            Value::Pair(first, second) => Val::Ref(if name == "first" { first.clone() } else { second.clone() }),
            _ => return Ok(None),
        },
        // An empty value of the same type (the prelude's `new`).
        ("new", 1) => match &*args[0].get() {
            Value::Str(_) => Val::Temp(Value::Str(Text::new())),
            Value::Vector(_) => Val::Temp(Value::Vector(List::new())),
            Value::Map(_) => Val::Temp(Value::Map(Entries::default())),
            _ => return Ok(None),
        },
        ("range", 1) => Val::Temp(Value::Range(make_range(it, pos, &args[0])?)),
        ("generate_range", 2) => generate_range(it, pos, &args[0], &args[1])?,
        ("collate", 2) => {
            let second = take(args, 1).into_own_slot();
            let first = take(args, 0).into_own_slot();
            Val::Temp(Value::Vector(List::from_vec(vec![first, second])))
        }
        ("for_each", 2) if is_function(&args[1]) => {
            let items = sequence(it, pos, &args[0])?;
            for index in 0..items.len() {
                it.call_value(pos, &args[1], vec![items.get(index)])?;
            }
            Val::void()
        }
        ("any_of" | "all_of", 2) if is_function(&args[1]) => {
            let items = sequence(it, pos, &args[0])?;
            let any = name == "any_of";
            let mut answer = !any;
            for index in 0..items.len() {
                let result = it.call_value(pos, &args[1], vec![items.get(index)])?;
                if it.truth(pos, &result, "what the function answered")? == any {
                    answer = any;
                    break;
                }
            }
            Val::bool(answer)
        }
        ("contains", 2 | 3) => {
            let items = sequence(it, pos, &args[0])?;
            let wanted = take(args, 1).into_shared_slot();
            let mut found = false;
            for index in 0..items.len() {
                let item = items.get(index);
                let same = match args.get(2) {
                    Some(compare) => {
                        let result = it.call_value(pos, compare, vec![item, Val::Ref(wanted.clone())])?;
                        it.truth(pos, &result, "what the function answered")?
                    }
                    None => it.equal(pos, &item.get(), &wanted.get(), 0)? == Some(true),
                };
                if same {
                    found = true;
                    break;
                }
            }
            Val::bool(found)
        }
        ("map", 2) if is_function(&args[1]) => {
            let items = sequence(it, pos, &args[0])?;
            let mut out = Gathered::new();
            for index in 0..items.len() {
                out.push(it.call_value(pos, &args[1], vec![items.get(index)])?);
            }
            collect(it, pos, items.is_text(), out)?
        }
        ("filter" | "take_while" | "drop_while", 2) if is_function(&args[1]) => {
            let items = sequence(it, pos, &args[0])?;
            let mut out = Gathered::new();
            // drop_while keeps everything from the first item the function says no to.
            let mut dropping = name == "drop_while";
            for index in 0..items.len() {
                if name == "drop_while" && !dropping {
                    out.push(items.get(index));
                    continue;
                }
                let result = it.call_value(pos, &args[1], vec![items.get(index)])?;
                let yes = it.truth(pos, &result, "what the function answered")?;
                match name {
                    "filter" if yes => out.push(items.get(index)),
                    "take_while" if yes => out.push(items.get(index)),
                    "take_while" => break,
                    "drop_while" if !yes => {
                        dropping = false;
                        out.push(items.get(index));
                    }
                    _ => {}
                }
            }
            collect(it, pos, items.is_text(), out)?
        }
        ("take" | "drop", 2) => {
            let Some(n) = number(&args[1]) else { return Ok(None) };
            let items = sequence(it, pos, &args[0])?;
            let n = usize::try_from(n.to_i64()).unwrap_or(0).min(items.len());
            let kept = if name == "take" { 0..n } else { n..items.len() };
            let picked = Gathered::pick(it, pos, &items, kept)?;
            collect(it, pos, items.is_text(), picked)?
        }
        ("reverse", 1) => {
            let items = sequence(it, pos, &args[0])?;
            let picked = Gathered::pick(it, pos, &items, (0..items.len()).rev())?;
            collect(it, pos, items.is_text(), picked)?
        }
        ("concat", 2) => {
            let first = sequence(it, pos, &args[0])?;
            let second = sequence(it, pos, &args[1])?;
            let mut all = Gathered::pick(it, pos, &first, 0..first.len())?;
            let mut rest = Gathered::pick(it, pos, &second, 0..second.len())?;
            all.held.add(value::val_bytes(rest.items.len()));
            all.items.append(&mut rest.items);
            collect(it, pos, first.is_text(), all)?
        }
        ("foldl", 3) if is_function(&args[1]) => {
            let items = sequence(it, pos, &args[0])?;
            // The prelude's `auto retval = initial`: a copy that keeps its type from then on.
            let total = take(args, 2).into_own_slot();
            for index in 0..items.len() {
                let next = it.call_value(pos, &args[1], vec![items.get(index), Val::Ref(total.clone())])?;
                it.assign(pos, Val::Ref(total.clone()), next)?;
            }
            Val::Ref(total)
        }
        ("sum" | "product", 1) => {
            let items = sequence(it, pos, &args[0])?;
            let (op, start) = if name == "sum" { (BinOp::Add, 0.0) } else { (BinOp::Mul, 1.0) };
            let mut total = Val::Temp(Value::Num(Num::Double(start)));
            for index in 0..items.len() {
                let next = it.binary_op(pos, op, &items.get(index), &total)?;
                // The total began as a double and stays one.
                total = match number(&next) {
                    Some(n) => Val::Temp(Value::Num(n.cast(NumKind::Double))),
                    None => return Err(no_match(name, args, pos)),
                };
            }
            total
        }
        ("reduce", 2) if is_function(&args[1]) => {
            let items = sequence(it, pos, &args[0])?;
            if items.len() < 2 {
                return Err(eval_fault(pos, "Error with function dispatch for function 'reduce': it needs at least two items"));
            }
            let total = items.get(0).into_own_slot();
            for index in 1..items.len() {
                let next = it.call_value(pos, &args[1], vec![Val::Ref(total.clone()), items.get(index)])?;
                it.assign(pos, Val::Ref(total.clone()), next)?;
            }
            Val::Ref(total)
        }
        ("join", 2) => {
            let Some(separator) = needle_arg(&args[1]) else { return Ok(None) };
            let items = sequence(it, pos, &args[0])?;
            let mut out = Vec::new();
            for index in 0..items.len() {
                if index > 0 {
                    out.extend_from_slice(&separator);
                }
                out.extend(to_text(it, pos, &items.get(index))?);
                it.reserve(pos, value::text_bytes(out.len()))?;
            }
            text_value(it, pos, out)?
        }
        ("zip_with", 3) if is_function(&args[0]) => {
            let first = sequence(it, pos, &args[1])?;
            let second = sequence(it, pos, &args[2])?;
            let mut out = Gathered::new();
            for index in 0..first.len().min(second.len()) {
                out.push(it.call_value(pos, &args[0], vec![first.get(index), second.get(index)])?);
            }
            collect(it, pos, false, out)?
        }
        ("zip", 2) => {
            let first = sequence(it, pos, &args[0])?;
            let second = sequence(it, pos, &args[1])?;
            let count = first.len().min(second.len());
            it.reserve(pos, value::slot_bytes(count * 3).saturating_add(value::place_bytes(count * 3)).saturating_add(value::val_bytes(count)))?;
            let mut pairs = Gathered::new();
            for index in 0..count {
                pairs.push(Val::Temp(Value::Vector(List::from_vec(vec![first.get(index).into_own_slot(), second.get(index).into_own_slot()]))));
            }
            collect(it, pos, false, pairs)?
        }
        // The prelude's find over a container: a range that starts at the first match, or an empty one.
        ("find", 2 | 3) => {
            let mut range = make_range(it, pos, &args[0])?;
            let wanted = take(args, 1).into_shared_slot();
            while !range.is_empty() {
                let item = range.item(range.front);
                let same = match args.get(2) {
                    Some(compare) => {
                        let result = it.call_value(pos, compare, vec![item, Val::Ref(wanted.clone())])?;
                        it.truth(pos, &result, "what the function answered")?
                    }
                    None => it.equal(pos, &item.get(), &wanted.get(), 0)? == Some(true),
                };
                if same {
                    break;
                }
                it.work(pos, 16)?;
                range.front += 1;
            }
            Val::Temp(Value::Range(range))
        }
        _ => return Ok(None),
    };
    Ok(Some(found))
}

/// `int()`, `int(x)`, `double(x)`, `size_t(x)`, `char(x)` and the rest: a number as another type.
fn number_constructor(name: &str, kind: NumKind, args: &[Val], pos: Pos) -> Eval {
    let source = match args {
        [] => return Ok(Val::Temp(Value::Num(Num::Int(0).cast(kind)))),
        [source] => source.get(),
        _ => return Err(no_match(name, args, pos)),
    };
    match &*source {
        Value::Num(n) => Ok(Val::Temp(Value::Num(n.cast(kind)))),
        Value::Str(_) => Err(eval_fault(pos, format!("Error with function dispatch for function '{name}': {name}(...) converts a number. To read a number out of text, use to_{name}(...)"))),
        Value::Bool(_) => Err(eval_fault(pos, format!("Error with function dispatch for function '{name}': true and false are not numbers in ChaiScript"))),
        _ => Err(no_match(name, args, pos)),
    }
}

/// Call the built-in function `name`. `Ok(None)`: there is no such function.
pub(crate) fn call(it: &mut Interp<'_>, name: &str, mut args: Vec<Val>, pos: Pos) -> Eval<Option<Val>> {
    if let Some(result) = clip::call(it, name, &args, pos)? {
        return Ok(Some(result));
    }
    if let Some(kind) = number_kind(name) {
        return number_constructor(name, kind, &args, pos).map(Some);
    }
    if let Some(kind) = name.strip_prefix("to_").and_then(number_kind) {
        // to_int("12") and its relations read a number out of text.
        let text = match args.as_slice() {
            [source] => chars_arg(source),
            _ => None,
        };
        let Some(text) = text else { return Err(no_match(name, &args, pos)) };
        it.work(pos, text.len())?;
        return Ok(Some(Val::Temp(Value::Num(read_number(&text, kind)))));
    }
    if !NAMES.contains(&name) {
        return match unsupported(name) {
            Some(why) => Err(eval_fault(pos, why)),
            None => Ok(None),
        };
    }
    #[derive(Clone, Copy)]
    enum Receiver {
        Str,
        Vector,
        Map,
        Range,
        Other,
    }
    let receiver = match args.first().map(|first| first.get()).as_deref() {
        Some(Value::Str(_)) => Receiver::Str,
        Some(Value::Vector(_)) => Receiver::Vector,
        Some(Value::Map(_)) => Receiver::Map,
        Some(Value::Range(_)) => Receiver::Range,
        _ => Receiver::Other,
    };
    let own = match receiver {
        Receiver::Str => string_fn(it, name, &mut args, pos)?,
        Receiver::Vector => vector_fn(it, name, &mut args, pos)?,
        Receiver::Map => map_fn(it, name, &mut args, pos)?,
        Receiver::Range => range_fn(name, &mut args, pos)?,
        Receiver::Other => None,
    };
    let found = match own {
        Some(found) => Some(found),
        None => general_fn(it, name, &mut args, pos)?,
    };
    match found {
        Some(found) => Ok(Some(found)),
        None => Err(no_match(name, &args, pos)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn find_and_rfind_follow_std_string() {
        let hay = chars("abcabcabc");
        assert_eq!(find(&hay, &chars("abc"), 0), Some(0));
        assert_eq!(find(&hay, &chars("abc"), 1), Some(3));
        assert_eq!(find(&hay, &chars("abc"), 7), None);
        assert_eq!(find(&hay, &chars("c"), 0), Some(2));
        assert_eq!(find(&hay, &chars("cab"), 0), Some(2));
        assert_eq!(find(&hay, &chars("x"), 0), None);
        assert_eq!(find(&hay, &chars(""), 4), Some(4));
        assert_eq!(find(&hay, &chars(""), 9), Some(9));
        assert_eq!(find(&hay, &chars(""), 10), None);
        assert_eq!(find(&hay, &chars("abcabcabcabc"), 0), None);
        assert_eq!(find(&chars("aaaaab"), &chars("aab"), 0), Some(3));
        assert_eq!(find(&chars("日本語の本"), &chars("本"), 2), Some(4));

        assert_eq!(rfind(&hay, &chars("abc"), usize::MAX), Some(6));
        assert_eq!(rfind(&hay, &chars("abc"), 5), Some(3));
        assert_eq!(rfind(&hay, &chars("abc"), 0), Some(0));
        assert_eq!(rfind(&hay, &chars("bc"), 0), None);
        assert_eq!(rfind(&hay, &chars(""), usize::MAX), Some(9));
        assert_eq!(rfind(&hay, &chars(""), 2), Some(2));
        assert_eq!(rfind(&hay, &chars("x"), usize::MAX), None);
        assert_eq!(rfind(&chars("ab"), &chars("abc"), usize::MAX), None);
        assert_eq!(rfind(&chars(""), &chars(""), usize::MAX), Some(0));
    }

    #[test]
    fn the_first_of_and_last_of_family() {
        let hay = chars("key = value; other");
        assert_eq!(find_in_set(&hay, &chars("=;"), 0, false, true), Some(4));
        assert_eq!(find_in_set(&hay, &chars("=;"), 5, false, true), Some(11));
        assert_eq!(find_in_set(&hay, &chars("=;"), usize::MAX, true, true), Some(11));
        assert_eq!(find_in_set(&hay, &chars("=;"), 10, true, true), Some(4));
        assert_eq!(find_in_set(&hay, &chars("key"), 0, false, false), Some(3));
        assert_eq!(find_in_set(&hay, &chars("rehto"), usize::MAX, true, false), Some(12));
        assert_eq!(find_in_set(&hay, &chars(""), 0, false, true), None);
        assert_eq!(find_in_set(&hay, &chars(""), 0, false, false), Some(0));
        assert_eq!(find_in_set(&chars(""), &chars("a"), usize::MAX, true, false), None);
        assert_eq!(find_in_set(&hay, &chars("abcdefghijklmnopqrstuvwxyz"), 0, false, false), Some(3), "a large set is looked up, not scanned");
        assert_eq!(find_in_set(&hay, &chars("x"), 99, false, true), None);
    }

    #[test]
    fn numbers_are_read_out_of_text_as_a_cpp_stream_reads_them() {
        let int = |s: &str| read_number(&chars(s), NumKind::Int);
        assert_eq!(int("42"), Num::Int(42));
        assert_eq!(int("  -7 apples"), Num::Int(-7));
        assert_eq!(int("+5"), Num::Int(5));
        assert_eq!(int("3.9"), Num::Int(3));
        assert_eq!(int("abc"), Num::Int(0));
        assert_eq!(int(""), Num::Int(0));
        assert_eq!(int("-"), Num::Int(0));
        assert_eq!(int("99999999999"), Num::Int(i32::MAX));
        assert_eq!(int("-99999999999"), Num::Int(i32::MIN));
        assert_eq!(int("-2147483648"), Num::Int(i32::MIN));
        assert_eq!(int("0x1F"), Num::Int(0), "a stream reads decimal digits only");
        assert_eq!(read_number(&chars("-9223372036854775808"), NumKind::Long), Num::Long(i64::MIN));
        assert_eq!(read_number(&chars("99999999999999999999999999"), NumKind::Long), Num::Long(i64::MAX));
        assert_eq!(read_number(&chars("-1"), NumKind::ULong), Num::ULong(u64::MAX));
        assert_eq!(read_number(&chars("99999999999999999999999999"), NumKind::ULong), Num::ULong(u64::MAX));
        assert_eq!(read_number(&chars("-1"), NumKind::UInt), Num::UInt(u32::MAX));
        assert_eq!(read_number(&chars("4294967296"), NumKind::UInt), Num::UInt(u32::MAX));
        assert_eq!(read_number(&chars(" x"), NumKind::Char), Num::Char('x'));
        assert_eq!(read_number(&chars(""), NumKind::Char), Num::Char('\0'));

        let double = |s: &str| read_number(&chars(s), NumKind::Double);
        assert_eq!(double("1.5"), Num::Double(1.5));
        assert_eq!(double(" -2.25e2 kg"), Num::Double(-225.0));
        assert_eq!(double(".5"), Num::Double(0.5));
        assert_eq!(double("5."), Num::Double(5.0));
        assert_eq!(double("1e"), Num::Double(1.0));
        assert_eq!(double("1e+"), Num::Double(1.0));
        assert_eq!(double("1E3"), Num::Double(1000.0));
        assert_eq!(double("abc"), Num::Double(0.0));
        assert_eq!(double("."), Num::Double(0.0));
        assert_eq!(double("-"), Num::Double(0.0));
        assert!(matches!(double("1e999"), Num::Double(d) if d.is_infinite()));
    }

    #[test]
    fn every_listed_name_is_known_and_none_twice() {
        let mut all: Vec<&str> = NAMES.to_vec();
        assert!(all.iter().all(|name| exists(name)));
        all.sort_unstable();
        let before = all.len();
        all.dedup();
        assert_eq!(all.len(), before);
        for name in ["GetAsciiString", "FormatCurrentTime", "int", "size_t", "to_int", "to_double", "to_char", "long_long"] {
            assert!(exists(name), "{name}");
        }
        for name in ["eval", "use", "load_module", "to_json", "nothing", "to_", "to_string_", "clip"] {
            assert!(!exists(name), "{name}");
        }
        assert!(unsupported("eval_file").is_some_and(|why| why.contains("cannot load or run other code")));
        assert!(unsupported("size").is_none());
    }
}
