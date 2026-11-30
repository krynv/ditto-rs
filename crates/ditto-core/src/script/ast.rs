//! The syntax tree of a script. As in ChaiScript every construct is an expression with a
//! value: a block is worth its last statement, an `if` the branch it took, a loop nothing.

use std::collections::HashMap;
use std::rc::Rc;

use super::value::Num;

/// Where something is in the script text, counted from 1 in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Pos {
    pub line: u32,
    pub col: u32,
}

impl Pos {
    pub const START: Pos = Pos { line: 1, col: 1 };
}

/// An identifier, interned so that looking a variable up compares numbers, not text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Sym(pub u32);

#[derive(Default)]
pub(crate) struct Interner {
    names: Vec<Rc<str>>,
    ids: HashMap<Rc<str>, Sym>,
}

impl Interner {
    pub fn intern(&mut self, name: &str) -> Sym {
        if let Some(&sym) = self.ids.get(name) {
            return sym;
        }
        let sym = Sym(self.names.len() as u32);
        let name: Rc<str> = Rc::from(name);
        self.names.push(name.clone());
        self.ids.insert(name, sym);
        sym
    }

    /// The symbol of `name`, if the script mentions it anywhere.
    pub fn find(&self, name: &str) -> Option<Sym> {
        self.ids.get(name).copied()
    }

    pub fn name(&self, sym: Sym) -> &str {
        self.names.get(sym.0 as usize).map_or("?", |n| n)
    }
}

/// Operators with two operands, in ChaiScript's spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
        }
    }

    pub fn from_symbol(symbol: &str) -> Option<BinOp> {
        Some(match symbol {
            "+" => BinOp::Add,
            "-" => BinOp::Sub,
            "*" => BinOp::Mul,
            "/" => BinOp::Div,
            "%" => BinOp::Rem,
            "<<" => BinOp::Shl,
            ">>" => BinOp::Shr,
            "&" => BinOp::BitAnd,
            "|" => BinOp::BitOr,
            "^" => BinOp::BitXor,
            "==" => BinOp::Eq,
            "!=" => BinOp::Ne,
            "<" => BinOp::Lt,
            "<=" => BinOp::Le,
            ">" => BinOp::Gt,
            ">=" => BinOp::Ge,
            _ => return None,
        })
    }

    pub fn is_comparison(self) -> bool {
        matches!(self, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnOp {
    Not,
    Neg,
    Plus,
    BitNot,
    Inc,
    Dec,
}

impl UnOp {
    pub fn symbol(self) -> &'static str {
        match self {
            UnOp::Not => "!",
            UnOp::Neg => "-",
            UnOp::Plus => "+",
            UnOp::BitNot => "~",
            UnOp::Inc => "++",
            UnOp::Dec => "--",
        }
    }
}

/// `=`, `:=` and the compound assignments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AssignOp {
    Set,
    /// `:=` makes the left side another name for the right side's value.
    Alias,
    Compound(BinOp),
}

#[cfg(test)]
impl AssignOp {
    pub fn symbol(self) -> String {
        match self {
            AssignOp::Set => "=".into(),
            AssignOp::Alias => ":=".into(),
            AssignOp::Compound(op) => format!("{}=", op.symbol()),
        }
    }
}

/// A piece of a double-quoted string: text, or `${...}` whose value is turned into text.
pub(crate) enum StrPiece {
    Text(Rc<[char]>),
    Code(Vec<Node>),
}

pub(crate) struct Param {
    pub name: Sym,
    /// `def f(string s)`: the argument must be of this type for the function to apply.
    pub ty: Option<Sym>,
}

/// A `def` or a `fun` lambda.
pub(crate) struct FnDef {
    /// `None` for a lambda.
    pub name: Option<Sym>,
    pub params: Vec<Param>,
    /// `def f(x) : x > 0 { ... }`: the function only applies while the guard holds.
    pub guard: Option<Node>,
    /// `fun[a, b](x) { ... }`: variables the lambda keeps hold of.
    pub captures: Vec<(Sym, Pos)>,
    pub body: Node,
}

pub(crate) struct IfBranch {
    /// `if (var x = f(); x > 2)`: run first, in a scope of its own.
    pub init: Option<Node>,
    pub cond: Node,
    pub block: Node,
}

pub(crate) struct Catch {
    /// `catch (e)` or `catch (runtime_error e)`; plain `catch` catches everything.
    pub var: Option<Param>,
    pub guard: Option<Node>,
    pub block: Node,
}

pub(crate) enum CaseKind {
    Case(Node),
    Default,
}

pub(crate) struct Case {
    pub kind: CaseKind,
    pub block: Node,
}

pub(crate) struct Node {
    pub pos: Pos,
    /// How deep the tree is below this node, so that neither running nor freeing a script can
    /// exhaust the stack.
    pub depth: u16,
    pub kind: Expr,
}

pub(crate) enum Expr {
    Bool(bool),
    Num(Num),
    Str(Rc<[char]>),
    /// A string with `${...}` in it.
    Interpolated(Vec<StrPiece>),
    Id(Sym),
    /// `var x` / `auto x`.
    Var(Sym),
    /// `var &x` / `auto &x`: assigning to it binds the name to the value itself, not a copy.
    VarRef(Sym),
    /// `global x`.
    Global(Sym),
    Unary(UnOp, Box<Node>),
    Binary(BinOp, Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Ternary(Box<Node>, Box<Node>, Box<Node>),
    Assign(AssignOp, Box<Node>, Box<Node>),
    Call(Box<Node>, Vec<Node>),
    /// `a.f(b)` is `f(a, b)`; `a.f` (no brackets) is `f(a)`.
    Method(Box<Node>, Sym, Vec<Node>),
    Index(Box<Node>, Box<Node>),
    Vector(Vec<Node>),
    Map(Vec<(Node, Node)>),
    /// `[a..b]`.
    Range(Box<Node>, Box<Node>),
    Lambda(Rc<FnDef>),
    Def(Rc<FnDef>),
    Block(Vec<Node>),
    If(Vec<IfBranch>, Option<Box<Node>>),
    While(Box<Node>, Box<Node>),
    For(Option<Box<Node>>, Option<Box<Node>>, Option<Box<Node>>, Box<Node>),
    ForEach(Sym, Box<Node>, Box<Node>),
    Switch(Box<Node>, Vec<Case>),
    Try(Box<Node>, Vec<Catch>, Option<Box<Node>>),
    Return(Option<Box<Node>>),
    Break,
    Continue,
}

impl Expr {
    /// The depth of the deepest direct child.
    pub fn child_depth(&self) -> u16 {
        fn of(nodes: &[Node]) -> u16 {
            nodes.iter().map(|n| n.depth).max().unwrap_or(0)
        }
        fn opt(node: &Option<Box<Node>>) -> u16 {
            node.as_ref().map_or(0, |n| n.depth)
        }
        match self {
            Expr::Bool(_) | Expr::Num(_) | Expr::Str(_) | Expr::Id(_) | Expr::Var(_) | Expr::VarRef(_) | Expr::Global(_) => 0,
            Expr::Break | Expr::Continue => 0,
            Expr::Interpolated(pieces) => pieces.iter().map(|p| match p { StrPiece::Text(_) => 0, StrPiece::Code(nodes) => of(nodes) }).max().unwrap_or(0),
            Expr::Unary(_, a) => a.depth,
            Expr::Binary(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) | Expr::Assign(_, a, b) | Expr::Index(a, b) | Expr::Range(a, b) => a.depth.max(b.depth),
            Expr::While(a, b) | Expr::ForEach(_, a, b) => a.depth.max(b.depth),
            Expr::Ternary(a, b, c) => a.depth.max(b.depth).max(c.depth),
            Expr::Call(callee, args) => callee.depth.max(of(args)),
            Expr::Method(receiver, _, args) => receiver.depth.max(of(args)),
            Expr::Vector(items) | Expr::Block(items) => of(items),
            Expr::Map(pairs) => pairs.iter().map(|(k, v)| k.depth.max(v.depth)).max().unwrap_or(0),
            Expr::Lambda(def) | Expr::Def(def) => def.body.depth.max(def.guard.as_ref().map_or(0, |g| g.depth)),
            Expr::If(branches, otherwise) => branches
                .iter()
                .map(|b| b.cond.depth.max(b.block.depth).max(b.init.as_ref().map_or(0, |i| i.depth)))
                .max()
                .unwrap_or(0)
                .max(opt(otherwise)),
            Expr::For(init, cond, step, body) => opt(init).max(opt(cond)).max(opt(step)).max(body.depth),
            Expr::Switch(subject, cases) => cases
                .iter()
                .map(|c| c.block.depth.max(match &c.kind { CaseKind::Case(n) => n.depth, CaseKind::Default => 0 }))
                .max()
                .unwrap_or(0)
                .max(subject.depth),
            Expr::Try(block, catches, finally) => catches
                .iter()
                .map(|c| c.block.depth.max(c.guard.as_ref().map_or(0, |g| g.depth)))
                .max()
                .unwrap_or(0)
                .max(block.depth)
                .max(opt(finally)),
            Expr::Return(value) => opt(value),
        }
    }
}

/// A parsed script.
pub(crate) struct Program {
    pub body: Vec<Node>,
    pub syms: Interner,
}
