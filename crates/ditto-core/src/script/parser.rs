//! Turns tokens into a syntax tree by ChaiScript's grammar (chaiscript_parser.hpp).
//!
//! What matters for scripts written for Ditto, and is easy to get wrong:
//!
//! * Operators, weakest first: `?:`, `||`, `&&`, `|`, `^`, `&`, `== !=`, `< <= > >=`,
//!   `<< >>`, `+ -`, `* / %`, then the prefixes `++ -- - + ! ~`. All group to the left,
//!   `a ? b : c ? d : e` included. There is no postfix `++`.
//! * Statements end at a line break or `;`. A line break is skipped after an operator, an
//!   opening bracket of a call or container, a comma and `=`, so an expression continues on
//!   the next line only there.
//! * `if`, `while`, `for` and functions need braces, and `else` may follow on a later line.
//! * An assignment is not an operand: `(a = b)` and `[a = b]` are errors, `f(a = b)` is not.

use std::rc::Rc;

use super::ScriptError;
use super::ast::{AssignOp, BinOp, Case, CaseKind, Catch, Expr, FnDef, IfBranch, Interner, Node, Param, Pos, Program, StrPiece, Sym, UnOp};
use super::lexer::{self, Kw, P, StrPart, Tok, Token};
use super::value::Num;

/// Longest script text accepted.
pub(crate) const MAX_SOURCE_BYTES: usize = 256 * 1024;
/// How deep brackets, blocks and function literals may nest.
const MAX_NESTING: u32 = 100;
/// How deep the finished tree may be: a long `a + b + c + ...` is deep without any nesting.
pub(crate) const MAX_DEPTH: u16 = 400;

type Parsed<T = Node> = Result<T, ScriptError>;

struct Parser {
    toks: Vec<Token>,
    i: usize,
    nesting: u32,
    syms: Interner,
}

pub(crate) fn parse(source: &str) -> Parsed<Program> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(ScriptError::syntax(Pos::START, format!("The script is too long: it has {} KB and the limit is {} KB", source.len() / 1024, MAX_SOURCE_BYTES / 1024)));
    }
    let mut parser = Parser { toks: lexer::tokenize(source, Pos::START)?, i: 0, nesting: 0, syms: Interner::default() };
    let body = parser.statements()?;
    parser.expect_end()?;
    Ok(Program { body, syms: parser.syms })
}

fn describe(tok: &Tok) -> String {
    match tok {
        Tok::Num(n) => format!("the number {n}"),
        Tok::Str(_) => "a string".into(),
        Tok::Char(_) => "a character".into(),
        Tok::Id(name) => format!("'{name}'"),
        Tok::Quoted(name) => format!("`{name}`"),
        Tok::Kw(kw) => format!("'{}'", kw.word()),
        Tok::P(p) => format!("'{}'", p.symbol()),
        Tok::Newline => "the end of the line".into(),
        Tok::Semi => "';'".into(),
        Tok::Eof => "the end of the script".into(),
    }
}

fn unsupported(pos: Pos, what: &str) -> ScriptError {
    ScriptError::syntax(pos, format!("{what} are part of ChaiScript but not of Ditto-RS scripts"))
}

impl Parser {
    // ---- tokens -----------------------------------------------------------------------

    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    /// The token `ahead` places on; the last token (the end of the script) repeats.
    fn peek_at(&self, ahead: usize) -> &Tok {
        &self.toks[(self.i + ahead).min(self.toks.len() - 1)].tok
    }

    fn pos(&self) -> Pos {
        self.toks[self.i].pos
    }

    fn advance(&mut self) {
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
    }

    fn at(&self, p: P) -> bool {
        *self.peek() == Tok::P(p)
    }

    fn eat(&mut self, p: P) -> bool {
        let found = self.at(p);
        if found {
            self.advance();
        }
        found
    }

    fn at_word(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Id(name) if name == word)
    }

    /// Line breaks only (ChaiScript's `SkipWS(true)`).
    fn skip_newlines(&mut self) {
        while *self.peek() == Tok::Newline {
            self.advance();
        }
    }

    /// Line breaks and semicolons (ChaiScript's `while (Eol()) {}`).
    fn skip_eols(&mut self) {
        while matches!(self.peek(), Tok::Newline | Tok::Semi) {
            self.advance();
        }
    }

    fn at_eol(&self) -> bool {
        matches!(self.peek(), Tok::Newline | Tok::Semi)
    }

    fn at_statement_end(&self) -> bool {
        matches!(self.peek(), Tok::Newline | Tok::Semi | Tok::Eof | Tok::P(P::RBrace))
    }

    fn error(&self, message: impl Into<String>) -> ScriptError {
        ScriptError::syntax(self.pos(), message)
    }

    /// `Expected X, found Y` at the current token.
    fn expected(&self, what: &str) -> ScriptError {
        self.error(format!("Expected {what}, found {}", describe(self.peek())))
    }

    fn expect(&mut self, p: P, what: &str) -> Parsed<()> {
        if self.eat(p) { Ok(()) } else { Err(self.expected(what)) }
    }

    fn name(&mut self, what: &str) -> Parsed<Sym> {
        match &self.toks[self.i].tok {
            Tok::Id(name) => {
                let sym = self.syms.intern(name);
                self.advance();
                Ok(sym)
            }
            Tok::Kw(kw) => Err(self.error(format!("'{}' is a reserved word and cannot be used as {what}", kw.word()))),
            _ => Err(self.expected(what)),
        }
    }

    fn expect_end(&mut self) -> Parsed<()> {
        match self.peek() {
            Tok::Eof => Ok(()),
            Tok::P(P::RBrace) => Err(self.error("This '}' closes nothing: there is no '{' before it")),
            other => Err(self.error(format!("Unexpected {}", describe(other)))),
        }
    }

    fn enter(&mut self) -> Parsed<()> {
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            return Err(self.error(format!("The script is nested too deeply here (more than {MAX_NESTING} levels)")));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.nesting -= 1;
    }

    fn node(&self, pos: Pos, kind: Expr) -> Parsed {
        let depth = kind.child_depth() + 1;
        if depth > MAX_DEPTH {
            return Err(ScriptError::syntax(pos, format!("This expression is too long or too deeply nested (more than {MAX_DEPTH} levels): split it into several statements")));
        }
        Ok(Node { pos, depth, kind })
    }

    // ---- statements -------------------------------------------------------------------

    /// Statements up to the end of the script or a closing brace.
    fn statements(&mut self) -> Parsed<Vec<Node>> {
        let mut out = Vec::new();
        let mut separated = true;
        loop {
            match self.peek() {
                Tok::Newline | Tok::Semi => {
                    self.advance();
                    separated = true;
                    continue;
                }
                Tok::Eof | Tok::P(P::RBrace) => return Ok(out),
                _ => {}
            }
            if !separated {
                return Err(self.error(format!("Expected a new line or ';' before {}", describe(self.peek()))));
            }
            let node = self.statement()?;
            // After a statement that ends in a block, the next one may follow on the same line.
            separated = matches!(node.kind, Expr::Def(_) | Expr::If(..) | Expr::While(..) | Expr::For(..) | Expr::ForEach(..) | Expr::Switch(..) | Expr::Try(..) | Expr::Block(_));
            out.push(node);
        }
    }

    fn statement(&mut self) -> Parsed {
        let pos = self.pos();
        match self.peek() {
            Tok::Kw(Kw::Def) => self.def(),
            Tok::Kw(Kw::If) => self.if_statement(),
            Tok::Kw(Kw::While) => self.while_statement(),
            Tok::Kw(Kw::For) => self.for_statement(),
            Tok::Kw(Kw::Class) => Err(unsupported(pos, "Classes")),
            Tok::Kw(Kw::Attr) => Err(unsupported(pos, "Attributes (attr)")),
            Tok::Kw(Kw::Else) => Err(self.error("This 'else' has no 'if' before it")),
            Tok::Kw(Kw::Return) => {
                self.advance();
                let value = if self.at_statement_end() { None } else { Some(Box::new(self.operator()?)) };
                self.node(pos, Expr::Return(value))
            }
            Tok::Kw(Kw::Break) => {
                self.advance();
                self.node(pos, Expr::Break)
            }
            Tok::Id(word) if word == "continue" && matches!(self.peek_at(1), Tok::Newline | Tok::Semi | Tok::Eof | Tok::P(P::RBrace)) => {
                self.advance();
                self.node(pos, Expr::Continue)
            }
            Tok::Id(word) if word == "try" && self.block_follows() => self.try_statement(),
            Tok::Id(word) if word == "switch" && *self.peek_at(1) == Tok::P(P::LParen) => self.switch_statement(),
            Tok::Id(word) if (word == "catch" || word == "finally") && matches!(self.peek_at(1), Tok::P(P::LParen | P::LBrace)) => {
                Err(self.error(format!("This '{word}' has no 'try' block before it")))
            }
            Tok::P(P::LBrace) => self.block(),
            _ => self.equation(),
        }
    }

    /// Whether the word at the cursor is followed by `{`, possibly on a later line.
    fn block_follows(&self) -> bool {
        let mut ahead = 1;
        while matches!(self.peek_at(ahead), Tok::Newline | Tok::Semi) {
            ahead += 1;
        }
        *self.peek_at(ahead) == Tok::P(P::LBrace)
    }

    fn block(&mut self) -> Parsed {
        let pos = self.pos();
        self.advance();
        self.enter()?;
        let body = self.statements()?;
        self.leave();
        if !self.eat(P::RBrace) {
            return Err(self.error(format!("Incomplete block: expected '}}' to close the '{{' on line {}, found {}", pos.line, describe(self.peek()))));
        }
        self.node(pos, Expr::Block(body))
    }

    /// The block of an `if`, a loop or a function. ChaiScript has no statement without braces there.
    fn braced(&mut self, after: &str) -> Parsed {
        self.skip_eols();
        if !self.at(P::LBrace) {
            return Err(self.error(format!("Expected '{{' after {after}, found {}: ChaiScript needs braces here, even around a single statement", describe(self.peek()))));
        }
        self.block()
    }

    fn if_statement(&mut self) -> Parsed {
        let pos = self.pos();
        let mut branches = Vec::new();
        let mut otherwise = None;
        loop {
            self.advance();
            self.expect(P::LParen, "'(' after 'if'")?;
            let first = self.equation()?;
            // `if (var x = f(); x > 0)`.
            let (init, cond) = if self.at_eol() {
                self.advance();
                (Some(first), self.equation()?)
            } else {
                (None, first)
            };
            self.expect(P::RParen, "')' after the condition of 'if'")?;
            let block = self.braced("if (...)")?;
            branches.push(IfBranch { init, cond, block });
            let after_block = self.i;
            self.skip_eols();
            if *self.peek() != Tok::Kw(Kw::Else) {
                self.i = after_block;
                break;
            }
            self.advance();
            if *self.peek() != Tok::Kw(Kw::If) {
                otherwise = Some(Box::new(self.braced("else")?));
                break;
            }
        }
        self.node(pos, Expr::If(branches, otherwise))
    }

    fn while_statement(&mut self) -> Parsed {
        let pos = self.pos();
        self.advance();
        self.expect(P::LParen, "'(' after 'while'")?;
        let cond = self.operator()?;
        self.expect(P::RParen, "')' after the condition of 'while'")?;
        let body = self.braced("while (...)")?;
        self.node(pos, Expr::While(Box::new(cond), Box::new(body)))
    }

    fn for_statement(&mut self) -> Parsed {
        let pos = self.pos();
        self.advance();
        self.expect(P::LParen, "'(' after 'for'")?;
        // `for (x : container)`, also written with `var` or `auto`.
        let ranged = match (self.peek(), self.peek_at(1), self.peek_at(2)) {
            (Tok::Id(_), Tok::P(P::Colon), _) => Some(false),
            (Tok::Kw(Kw::Var | Kw::Auto), Tok::Id(_), Tok::P(P::Colon)) => Some(true),
            _ => None,
        };
        if let Some(declared) = ranged {
            if declared {
                self.advance();
            }
            let var = self.name("the name of the loop variable")?;
            self.advance();
            let container = self.equation()?;
            self.expect(P::RParen, "')' after the container of 'for'")?;
            let body = self.braced("for (...)")?;
            return self.node(pos, Expr::ForEach(var, Box::new(container), Box::new(body)));
        }
        let init = if self.at_eol() { None } else { Some(Box::new(self.equation()?)) };
        if !self.at_eol() {
            return Err(self.expected("';' after the first part of 'for' (or ':' and a container)"));
        }
        self.advance();
        let cond = if self.at_eol() { None } else { Some(Box::new(self.equation()?)) };
        if !self.at_eol() {
            return Err(self.expected("';' after the condition of 'for'"));
        }
        self.advance();
        let step = if self.at(P::RParen) { None } else { Some(Box::new(self.equation()?)) };
        if matches!(self.peek(), Tok::P(P::PlusPlus | P::MinusMinus)) {
            return Err(self.postfix_error());
        }
        self.expect(P::RParen, "')' after the three parts of 'for'")?;
        let body = self.braced("for (...)")?;
        self.node(pos, Expr::For(init, cond, step, Box::new(body)))
    }

    fn switch_statement(&mut self) -> Parsed {
        let pos = self.pos();
        self.advance();
        self.expect(P::LParen, "'(' after 'switch'")?;
        let subject = self.operator()?;
        self.expect(P::RParen, "')' after the value of 'switch'")?;
        self.skip_eols();
        self.expect(P::LBrace, "'{' after switch (...)")?;
        let mut cases = Vec::new();
        loop {
            self.skip_eols();
            if self.at_word("case") {
                self.advance();
                self.expect(P::LParen, "'(' after 'case'")?;
                let value = self.operator()?;
                self.expect(P::RParen, "')' after the value of 'case'")?;
                let block = self.braced("case (...)")?;
                cases.push(Case { kind: CaseKind::Case(value), block });
            } else if self.at_word("default") {
                self.advance();
                let block = self.braced("default")?;
                cases.push(Case { kind: CaseKind::Default, block });
            } else {
                break;
            }
        }
        self.expect(P::RBrace, "'case (...) { }', 'default { }' or '}' in the 'switch'")?;
        self.node(pos, Expr::Switch(Box::new(subject), cases))
    }

    fn try_statement(&mut self) -> Parsed {
        let pos = self.pos();
        self.advance();
        let block = self.braced("try")?;
        let mut catches = Vec::new();
        loop {
            let after_block = self.i;
            self.skip_eols();
            if !self.at_word("catch") {
                self.i = after_block;
                break;
            }
            self.advance();
            let var = if self.eat(P::LParen) {
                let param = self.param()?;
                self.expect(P::RParen, "')' after the name in 'catch'")?;
                Some(param)
            } else {
                None
            };
            let guard = if var.is_some() && self.eat(P::Colon) { Some(self.operator()?) } else { None };
            let block = self.braced("catch")?;
            catches.push(Catch { var, guard, block });
        }
        let after_catches = self.i;
        self.skip_eols();
        let finally = if self.at_word("finally") && self.block_follows() {
            self.advance();
            Some(Box::new(self.braced("finally")?))
        } else {
            self.i = after_catches;
            None
        };
        self.node(pos, Expr::Try(Box::new(block), catches, finally))
    }

    /// `name` or `type name`.
    fn param(&mut self) -> Parsed<Param> {
        let first = self.name("the name of a parameter")?;
        if matches!(self.peek(), Tok::Id(_)) {
            let name = self.name("the name of a parameter")?;
            Ok(Param { name, ty: Some(first) })
        } else {
            Ok(Param { name: first, ty: None })
        }
    }

    /// The parameters between `(` and `)`.
    fn params(&mut self) -> Parsed<Vec<Param>> {
        let mut params = Vec::new();
        self.skip_newlines();
        if !self.at(P::RParen) {
            loop {
                params.push(self.param()?);
                self.skip_eols();
                if !self.eat(P::Comma) {
                    break;
                }
                self.skip_eols();
            }
        }
        self.skip_newlines();
        self.expect(P::RParen, "',' or ')' in the list of parameters")?;
        Ok(params)
    }

    fn def(&mut self) -> Parsed {
        let pos = self.pos();
        self.advance();
        let name = self.name("the name of the function after 'def'")?;
        if self.at(P::ColonColon) {
            return Err(unsupported(self.pos(), "Methods (def Type::name)"));
        }
        let params = if self.eat(P::LParen) { self.params()? } else { Vec::new() };
        self.skip_newlines();
        let guard = if self.eat(P::Colon) { Some(self.operator()?) } else { None };
        let body = self.braced("the parameters of the function")?;
        self.node(pos, Expr::Def(Rc::new(FnDef { name: Some(name), params, guard, captures: Vec::new(), body })))
    }

    fn lambda(&mut self) -> Parsed {
        let pos = self.pos();
        self.advance();
        let mut captures = Vec::new();
        if self.eat(P::LBracket) {
            self.skip_newlines();
            while !self.at(P::RBracket) {
                let at = self.pos();
                if self.at_word("this") {
                    return Err(unsupported(at, "Classes (capturing 'this')"));
                }
                captures.push((self.name("the name of a variable to capture")?, at));
                self.skip_eols();
                if !self.eat(P::Comma) {
                    break;
                }
                self.skip_eols();
            }
            self.skip_newlines();
            self.expect(P::RBracket, "',' or ']' in the list of captured variables")?;
        }
        self.expect(P::LParen, "'(' after 'fun'")?;
        let params = self.params()?;
        let body = self.braced("fun (...)")?;
        self.node(pos, Expr::Lambda(Rc::new(FnDef { name: None, params, guard: None, captures, body })))
    }

    // ---- expressions ------------------------------------------------------------------

    /// An expression that may be an assignment.
    fn equation(&mut self) -> Parsed {
        let pos = self.pos();
        let target = self.operator()?;
        let op = match self.peek() {
            Tok::P(P::Assign) => AssignOp::Set,
            Tok::P(P::ColonAssign) => AssignOp::Alias,
            Tok::P(P::PlusAssign) => AssignOp::Compound(BinOp::Add),
            Tok::P(P::MinusAssign) => AssignOp::Compound(BinOp::Sub),
            Tok::P(P::StarAssign) => AssignOp::Compound(BinOp::Mul),
            Tok::P(P::SlashAssign) => AssignOp::Compound(BinOp::Div),
            Tok::P(P::PercentAssign) => AssignOp::Compound(BinOp::Rem),
            Tok::P(P::ShlAssign) => AssignOp::Compound(BinOp::Shl),
            Tok::P(P::ShrAssign) => AssignOp::Compound(BinOp::Shr),
            Tok::P(P::AndAssign) => AssignOp::Compound(BinOp::BitAnd),
            Tok::P(P::XorAssign) => AssignOp::Compound(BinOp::BitXor),
            Tok::P(P::OrAssign) => AssignOp::Compound(BinOp::BitOr),
            _ => return Ok(target),
        };
        self.advance();
        self.skip_newlines();
        self.enter()?;
        let value = self.equation();
        self.leave();
        self.node(pos, Expr::Assign(op, Box::new(target), Box::new(value?)))
    }

    /// An expression without assignment: `?:` and everything that binds tighter.
    fn operator(&mut self) -> Parsed {
        let pos = self.pos();
        let mut node = self.binary(1)?;
        while self.eat(P::Question) {
            self.skip_eols();
            let yes = self.binary(1)?;
            self.expect(P::Colon, "':' and the other value of the '?' expression")?;
            let no = self.binary(1)?;
            node = self.node(pos, Expr::Ternary(Box::new(node), Box::new(yes), Box::new(no)))?;
        }
        Ok(node)
    }

    /// The level of the operator at the cursor (1 binds weakest) and how to build its node.
    fn binary_operator(&self) -> Option<(u8, Option<BinOp>)> {
        let Tok::P(p) = self.peek() else { return None };
        Some(match p {
            P::OrOr => (1, None),
            P::AndAnd => (2, None),
            P::Pipe => (3, Some(BinOp::BitOr)),
            P::Caret => (4, Some(BinOp::BitXor)),
            P::Amp => (5, Some(BinOp::BitAnd)),
            P::EqEq => (6, Some(BinOp::Eq)),
            P::NotEq => (6, Some(BinOp::Ne)),
            P::Lt => (7, Some(BinOp::Lt)),
            P::Le => (7, Some(BinOp::Le)),
            P::Gt => (7, Some(BinOp::Gt)),
            P::Ge => (7, Some(BinOp::Ge)),
            P::Shl => (8, Some(BinOp::Shl)),
            P::Shr => (8, Some(BinOp::Shr)),
            P::Plus => (9, Some(BinOp::Add)),
            P::Minus => (9, Some(BinOp::Sub)),
            P::Star => (10, Some(BinOp::Mul)),
            P::Slash => (10, Some(BinOp::Div)),
            P::Percent => (10, Some(BinOp::Rem)),
            _ => return None,
        })
    }

    fn binary(&mut self, weakest: u8) -> Parsed {
        let pos = self.pos();
        let mut left = self.value()?;
        while let Some((level, op)) = self.binary_operator().filter(|(level, _)| *level >= weakest) {
            self.advance();
            self.skip_eols();
            let right = self.binary(level + 1)?;
            let (left_box, right_box) = (Box::new(left), Box::new(right));
            left = self.node(pos, match op {
                Some(op) => Expr::Binary(op, left_box, right_box),
                None if level == 1 => Expr::Or(left_box, right_box),
                None => Expr::And(left_box, right_box),
            })?;
        }
        Ok(left)
    }

    /// A declaration, a prefixed value or a value with what follows it.
    fn value(&mut self) -> Parsed {
        self.enter()?;
        let result = self.value_inner();
        self.leave();
        result
    }

    fn value_inner(&mut self) -> Parsed {
        let pos = self.pos();
        let prefix = match self.peek() {
            Tok::Kw(Kw::Var | Kw::Auto) => {
                self.advance();
                let by_reference = self.eat(P::Amp);
                let name = self.name("the name of the variable")?;
                return self.node(pos, if by_reference { Expr::VarRef(name) } else { Expr::Var(name) });
            }
            Tok::Kw(Kw::Global) => {
                self.advance();
                let _ = self.eat(P::Amp);
                let name = self.name("the name of the global variable")?;
                return self.node(pos, Expr::Global(name));
            }
            Tok::Kw(Kw::Attr) => return Err(unsupported(pos, "Attributes (attr)")),
            Tok::P(P::PlusPlus) => UnOp::Inc,
            Tok::P(P::MinusMinus) => UnOp::Dec,
            Tok::P(P::Minus) => UnOp::Neg,
            Tok::P(P::Plus) => UnOp::Plus,
            Tok::P(P::Not) => UnOp::Not,
            Tok::P(P::Tilde) => UnOp::BitNot,
            _ => return self.postfix(),
        };
        self.advance();
        if self.at_statement_end() {
            return Err(self.error(format!("Incomplete prefix '{}' expression: a value must follow it", prefix.symbol())));
        }
        let operand = self.value()?;
        self.node(pos, Expr::Unary(prefix, Box::new(operand)))
    }

    fn postfix_error(&self) -> ScriptError {
        let symbol = if self.at(P::PlusPlus) { "++" } else { "--" };
        self.error(format!("ChaiScript has no '{symbol}' after a value: write it in front, as in {symbol}i"))
    }

    /// A value followed by any number of calls `(...)`, positions `[...]` and `.name`s.
    fn postfix(&mut self) -> Parsed {
        let pos = self.pos();
        let mut node = self.primary()?;
        // Whether `node` is `a.name` that has not been called yet.
        let mut attribute = false;
        loop {
            match self.peek() {
                Tok::P(P::LParen) => {
                    self.advance();
                    let args = self.call_args()?;
                    self.expect(P::RParen, "',' or ')' in the call")?;
                    let kind = match node.kind {
                        // `a.f(b)` is the function f called with a and b.
                        Expr::Method(receiver, name, _) if attribute => Expr::Method(receiver, name, args),
                        kind => Expr::Call(Box::new(Node { pos: node.pos, depth: node.depth, kind }), args),
                    };
                    node = self.node(pos, kind)?;
                    attribute = false;
                }
                Tok::P(P::LBracket) => {
                    self.advance();
                    let index = self.operator()?;
                    self.expect(P::RBracket, "']' after the position")?;
                    node = self.node(pos, Expr::Index(Box::new(node), Box::new(index)))?;
                    attribute = false;
                }
                Tok::P(P::Dot) => {
                    self.advance();
                    let name = self.name("the name of a function after '.'")?;
                    node = self.node(pos, Expr::Method(Box::new(node), name, Vec::new()))?;
                    attribute = true;
                }
                Tok::P(P::PlusPlus | P::MinusMinus) => return Err(self.postfix_error()),
                _ => return Ok(node),
            }
        }
    }

    fn call_args(&mut self) -> Parsed<Vec<Node>> {
        let mut args = Vec::new();
        self.skip_newlines();
        if !self.at(P::RParen) {
            loop {
                args.push(self.equation()?);
                self.skip_eols();
                if !self.eat(P::Comma) {
                    break;
                }
                self.skip_eols();
            }
        }
        self.skip_newlines();
        Ok(args)
    }

    fn primary(&mut self) -> Parsed {
        let pos = self.pos();
        let kind = match &self.toks[self.i].tok {
            Tok::Num(n) => Expr::Num(*n),
            Tok::Char(c) => Expr::Num(Num::Char(*c)),
            Tok::Kw(Kw::True) => Expr::Bool(true),
            Tok::Kw(Kw::False) => Expr::Bool(false),
            Tok::Kw(Kw::Fun) => return self.lambda(),
            Tok::Kw(Kw::Class) => return Err(unsupported(pos, "Classes")),
            Tok::Str(_) => {
                let Tok::Str(parts) = std::mem::replace(&mut self.toks[self.i].tok, Tok::Newline) else { unreachable!("a string was peeked") };
                self.advance();
                return self.string(pos, parts);
            }
            Tok::P(P::LParen) => {
                self.advance();
                let inner = self.operator()?;
                if matches!(self.peek(), Tok::P(P::Assign | P::ColonAssign)) {
                    return Err(self.error("An assignment cannot be put in brackets in ChaiScript: assign on a line of its own"));
                }
                self.expect(P::RParen, "an operator or the closing ')'")?;
                return Ok(inner);
            }
            Tok::P(P::LBracket) => {
                self.advance();
                return self.container(pos);
            }
            Tok::Quoted(name) => Expr::Id(self.syms.intern(name)),
            Tok::Id(name) => match name.as_str() {
                "Infinity" => Expr::Num(Num::Double(f64::INFINITY)),
                "NaN" => Expr::Num(Num::Double(f64::NAN)),
                "__LINE__" => Expr::Num(Num::Int(pos.line as i32)),
                "__FILE__" => Expr::Str(Rc::from("__EVAL__".chars().collect::<Vec<_>>())),
                "_" => return Err(unsupported(pos, "Placeholders (_) for bind")),
                "this" => return Err(unsupported(pos, "Classes ('this')")),
                _ => Expr::Id(self.syms.intern(name)),
            },
            other => return Err(self.error(format!("Expected a value, found {}", describe(other)))),
        };
        self.advance();
        self.node(pos, kind)
    }

    /// `[a, b]`, `["key": value]`, `[first..last]`; the opening bracket is already read.
    fn container(&mut self, pos: Pos) -> Parsed {
        self.skip_newlines();
        if self.eat(P::RBracket) {
            return self.node(pos, Expr::Vector(Vec::new()));
        }
        let first = self.operator()?;
        if self.eat(P::DotDot) {
            let last = self.operator()?;
            self.skip_newlines();
            self.expect(P::RBracket, "']' after the range")?;
            return self.node(pos, Expr::Range(Box::new(first), Box::new(last)));
        }
        if self.eat(P::Colon) {
            let mut pairs = vec![(first, self.operator()?)];
            loop {
                self.skip_eols();
                if !self.eat(P::Comma) {
                    break;
                }
                self.skip_eols();
                let key = self.operator()?;
                self.expect(P::Colon, "':' and a value (every entry of a Map is \"key\": value)")?;
                pairs.push((key, self.operator()?));
            }
            self.skip_newlines();
            self.expect(P::RBracket, "',' or the closing ']' of the Map")?;
            return self.node(pos, Expr::Map(pairs));
        }
        let mut items = vec![first];
        loop {
            self.skip_eols();
            if !self.eat(P::Comma) {
                break;
            }
            self.skip_eols();
            items.push(self.operator()?);
        }
        self.skip_newlines();
        if self.at(P::Assign) {
            return Err(self.error("An assignment cannot be an element of a Vector in ChaiScript"));
        }
        self.expect(P::RBracket, "',' or the closing ']' of the Vector")?;
        self.node(pos, Expr::Vector(items))
    }

    /// A double-quoted string: plain text, or text with `${...}` pieces to evaluate.
    fn string(&mut self, pos: Pos, mut parts: Vec<StrPart>) -> Parsed {
        if let [StrPart::Text(_)] = parts.as_slice() {
            let Some(StrPart::Text(text)) = parts.pop() else { unreachable!("one text part") };
            return self.node(pos, Expr::Str(Rc::from(text)));
        }
        let mut pieces = Vec::new();
        for part in parts {
            match part {
                StrPart::Text(text) => pieces.push(StrPiece::Text(Rc::from(text))),
                StrPart::Code { source, pos: code_pos } => {
                    // The inside of ${ } is a small script of its own, as in ChaiScript.
                    let inner = lexer::tokenize(&source, code_pos)?;
                    let outer = std::mem::replace(&mut self.toks, inner);
                    let outer_i = std::mem::replace(&mut self.i, 0);
                    self.enter()?;
                    let body = self.statements().and_then(|body| self.expect_end().map(|()| body));
                    self.leave();
                    self.toks = outer;
                    self.i = outer_i;
                    pieces.push(StrPiece::Code(body?));
                }
            }
        }
        self.node(pos, Expr::Interpolated(pieces))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree written out with every grouping shown.
    fn show(node: &Node, syms: &Interner) -> String {
        let list = |nodes: &[Node]| nodes.iter().map(|n| show(n, syms)).collect::<Vec<_>>().join(", ");
        let block = |nodes: &[Node]| nodes.iter().map(|n| show(n, syms)).collect::<Vec<_>>().join("; ");
        match &node.kind {
            Expr::Bool(b) => b.to_string(),
            Expr::Num(Num::Char(c)) => format!("'{c}'"),
            Expr::Num(n) => n.to_string(),
            Expr::Str(s) => format!("{:?}", s.iter().collect::<String>()),
            Expr::Interpolated(pieces) => {
                let inner: Vec<String> = pieces
                    .iter()
                    .map(|p| match p {
                        StrPiece::Text(t) => format!("{:?}", t.iter().collect::<String>()),
                        StrPiece::Code(nodes) => format!("${{{}}}", block(nodes)),
                    })
                    .collect();
                format!("interp({})", inner.join(" "))
            }
            Expr::Id(s) => syms.name(*s).to_string(),
            Expr::Var(s) => format!("var {}", syms.name(*s)),
            Expr::VarRef(s) => format!("var &{}", syms.name(*s)),
            Expr::Global(s) => format!("global {}", syms.name(*s)),
            Expr::Unary(op, a) => format!("({}{})", op.symbol(), show(a, syms)),
            Expr::Binary(op, a, b) => format!("({} {} {})", show(a, syms), op.symbol(), show(b, syms)),
            Expr::And(a, b) => format!("({} && {})", show(a, syms), show(b, syms)),
            Expr::Or(a, b) => format!("({} || {})", show(a, syms), show(b, syms)),
            Expr::Ternary(a, b, c) => format!("({} ? {} : {})", show(a, syms), show(b, syms), show(c, syms)),
            Expr::Assign(op, a, b) => format!("({} {} {})", show(a, syms), op.symbol(), show(b, syms)),
            Expr::Call(f, args) => format!("{}({})", show(f, syms), list(args)),
            Expr::Method(r, name, args) => format!("{}.{}({})", show(r, syms), syms.name(*name), list(args)),
            Expr::Index(a, i) => format!("{}[{}]", show(a, syms), show(i, syms)),
            Expr::Vector(items) => format!("[{}]", list(items)),
            Expr::Map(pairs) => format!("[{}]", pairs.iter().map(|(k, v)| format!("{}: {}", show(k, syms), show(v, syms))).collect::<Vec<_>>().join(", ")),
            Expr::Range(a, b) => format!("[{}..{}]", show(a, syms), show(b, syms)),
            Expr::Lambda(def) => format!(
                "fun[{}]({}) {}",
                def.captures.iter().map(|(s, _)| syms.name(*s)).collect::<Vec<_>>().join(", "),
                params(&def.params, syms),
                show(&def.body, syms)
            ),
            Expr::Def(def) => format!(
                "def {}({}){} {}",
                syms.name(def.name.unwrap()),
                params(&def.params, syms),
                def.guard.as_ref().map(|g| format!(" : {}", show(g, syms))).unwrap_or_default(),
                show(&def.body, syms)
            ),
            Expr::Block(nodes) => format!("{{ {} }}", block(nodes)),
            Expr::If(branches, otherwise) => {
                let mut out = String::new();
                for (k, b) in branches.iter().enumerate() {
                    out.push_str(if k == 0 { "if (" } else { " else if (" });
                    if let Some(init) = &b.init {
                        out.push_str(&format!("{}; ", show(init, syms)));
                    }
                    out.push_str(&format!("{}) {}", show(&b.cond, syms), show(&b.block, syms)));
                }
                if let Some(e) = otherwise {
                    out.push_str(&format!(" else {}", show(e, syms)));
                }
                out
            }
            Expr::While(c, b) => format!("while ({}) {}", show(c, syms), show(b, syms)),
            Expr::For(a, b, c, body) => {
                let part = |n: &Option<Box<Node>>| n.as_ref().map(|n| show(n, syms)).unwrap_or_default();
                format!("for ({}; {}; {}) {}", part(a), part(b), part(c), show(body, syms))
            }
            Expr::ForEach(v, c, body) => format!("for ({} : {}) {}", syms.name(*v), show(c, syms), show(body, syms)),
            Expr::Switch(subject, cases) => format!(
                "switch ({}) {{ {} }}",
                show(subject, syms),
                cases
                    .iter()
                    .map(|c| match &c.kind {
                        CaseKind::Case(v) => format!("case ({}) {}", show(v, syms), show(&c.block, syms)),
                        CaseKind::Default => format!("default {}", show(&c.block, syms)),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            Expr::Try(b, catches, finally) => format!(
                "try {}{}{}",
                show(b, syms),
                catches
                    .iter()
                    .map(|c| format!(
                        " catch({}){} {}",
                        c.var.as_ref().map(|p| params(std::slice::from_ref(p), syms)).unwrap_or_default(),
                        c.guard.as_ref().map(|g| format!(" : {}", show(g, syms))).unwrap_or_default(),
                        show(&c.block, syms)
                    ))
                    .collect::<String>(),
                finally.as_ref().map(|f| format!(" finally {}", show(f, syms))).unwrap_or_default()
            ),
            Expr::Return(v) => v.as_ref().map_or("return".to_string(), |v| format!("return {}", show(v, syms))),
            Expr::Break => "break".into(),
            Expr::Continue => "continue".into(),
        }
    }

    fn params(params: &[Param], syms: &Interner) -> String {
        params
            .iter()
            .map(|p| match p.ty {
                Some(ty) => format!("{} {}", syms.name(ty), syms.name(p.name)),
                None => syms.name(p.name).to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn tree(source: &str) -> String {
        let program = parse(source).unwrap_or_else(|e| panic!("{source}: {e}"));
        program.body.iter().map(|n| show(n, &program.syms)).collect::<Vec<_>>().join("; ")
    }

    fn error(source: &str) -> ScriptError {
        match parse(source) {
            Ok(_) => panic!("{source}: parsed"),
            Err(e) => e,
        }
    }

    #[test]
    fn operators_bind_as_in_chaiscript() {
        assert_eq!(tree("1 + 2 * 3"), "(1 + (2 * 3))");
        assert_eq!(tree("1 * 2 + 3"), "((1 * 2) + 3)");
        assert_eq!(tree("1 - 2 - 3"), "((1 - 2) - 3)");
        assert_eq!(tree("8 / 4 / 2 % 3"), "(((8 / 4) / 2) % 3)");
        assert_eq!(tree("a || b && c"), "(a || (b && c))");
        assert_eq!(tree("a && b || c && d"), "((a && b) || (c && d))");
        assert_eq!(tree("a == b && c != d"), "((a == b) && (c != d))");
        assert_eq!(tree("a < b == c > d"), "((a < b) == (c > d))");
        assert_eq!(tree("a + 1 < b - 1"), "((a + 1) < (b - 1))");
        assert_eq!(tree("a << 1 + 2"), "(a << (1 + 2))");
        assert_eq!(tree("a < b << c"), "(a < (b << c))");
        assert_eq!(tree("a | b ^ c & d"), "(a | (b ^ (c & d)))");
        assert_eq!(tree("a & b == c"), "(a & (b == c))");
        assert_eq!(tree("a || b | c"), "(a || (b | c))");
        assert_eq!(tree("-a * b"), "((-a) * b)");
        assert_eq!(tree("!a == b"), "((!a) == b)");
        assert_eq!(tree("- -a"), "(-(-a))");
        assert_eq!(tree("!f(x).g"), "(!f(x).g())");
        assert_eq!(tree("-a.size()"), "(-a.size())");
        assert_eq!(tree("~a + ++b"), "((~a) + (++b))");
        assert_eq!(tree("(1 + 2) * 3"), "((1 + 2) * 3)");
    }

    #[test]
    fn the_conditional_operator_groups_to_the_left() {
        assert_eq!(tree("a ? b : c"), "(a ? b : c)");
        assert_eq!(tree("a || b ? c + 1 : d * 2"), "((a || b) ? (c + 1) : (d * 2))");
        // Unlike C: the second `?` applies to the whole first expression.
        assert_eq!(tree("a ? b : c ? d : e"), "((a ? b : c) ? d : e)");
        assert!(error("a ? b").message.contains("':'"));
    }

    #[test]
    fn assignments_group_to_the_right_and_are_not_operands() {
        assert_eq!(tree("a = b = c"), "(a = (b = c))");
        assert_eq!(tree("var x = 1 + 2"), "(var x = (1 + 2))");
        assert_eq!(tree("auto &y = x"), "(var &y = x)");
        assert_eq!(tree("global g = 5"), "(global g = 5)");
        assert_eq!(tree("x += 1; x -= 1; x *= 2; x /= 2; x %= 2"), "(x += 1); (x -= 1); (x *= 2); (x /= 2); (x %= 2)");
        assert_eq!(tree("x <<= 1; x >>= 1; x &= 1; x |= 1; x ^= 1"), "(x <<= 1); (x >>= 1); (x &= 1); (x |= 1); (x ^= 1)");
        assert_eq!(tree("x := y"), "(x := y)");
        assert_eq!(tree("v[0] = m[\"k\"] = 1"), "(v[0] = (m[\"k\"] = 1))");
        assert_eq!(tree("f(a = 1, b)"), "f((a = 1), b)");
        assert_eq!(tree("x =\n  5"), "(x = 5)");
        assert!(error("(a = 1)").message.contains("cannot be put in brackets"));
        assert!(error("[a = 1]").message.contains("cannot be an element"));
        assert!(error("x = ").message.contains("Expected a value"));
    }

    #[test]
    fn calls_positions_and_method_calls_chain() {
        assert_eq!(tree("f()"), "f()");
        assert_eq!(tree("f(1, \"a\", x)"), "f(1, \"a\", x)");
        assert_eq!(tree("a.f(b)"), "a.f(b)");
        assert_eq!(tree("a.b.c"), "a.b().c()");
        assert_eq!(tree("a.b(1).c(2)[3]"), "a.b(1).c(2)[3]");
        assert_eq!(tree("clip.GetAsciiString().size()"), "clip.GetAsciiString().size()");
        assert_eq!(tree("v[0][1]"), "v[0][1]");
        assert_eq!(tree("f(1)(2)"), "f(1)(2)");
        assert_eq!(tree("v[0](x)"), "v[0](x)");
        assert_eq!(tree("\"abc\".size()"), "\"abc\".size()");
        assert_eq!(tree("5.to_string()"), "5.to_string()");
        assert_eq!(tree("(a + b).size()"), "(a + b).size()");
        assert_eq!(tree("[1, 2].size()"), "[1, 2].size()");
        assert_eq!(tree("p.first"), "p.first()");
        assert_eq!(tree("m.at(\"k\").second[0]"), "m.at(\"k\").second()[0]");
        assert_eq!(tree("f(\n  1,\n  2\n)"), "f(1, 2)");
        assert_eq!(tree("`+`(1, 2)"), "+(1, 2)");
        assert!(error("f(1, 2").message.contains("')'"));
        assert!(error("a.").message.contains("name of a function after '.'"));
        assert!(error("v[1").message.contains("']'"));
    }

    #[test]
    fn containers() {
        assert_eq!(tree("[]"), "[]");
        assert_eq!(tree("[1, 2 + 3, [4]]"), "[1, (2 + 3), [4]]");
        assert_eq!(tree("[\"a\": 1, \"b\": [2]]"), "[\"a\": 1, \"b\": [2]]");
        assert_eq!(tree("[1..10]"), "[1..10]");
        assert_eq!(tree("[x ? 1 : 2]"), "[(x ? 1 : 2)]");
        assert_eq!(tree("[\n  1,\n  2\n]"), "[1, 2]");
        assert_eq!(tree("[\"a\": 1,\n \"b\": 2]"), "[\"a\": 1, \"b\": 2]");
        assert!(error("[1, 2").message.contains("']'"));
        assert!(error("[\"a\": 1, 2]").message.contains("every entry of a Map"));
        assert!(error("[1, ]").message.contains("Expected a value"));
    }

    #[test]
    fn strings_with_code_in_them() {
        assert_eq!(tree("\"plain\""), "\"plain\"");
        assert_eq!(tree("\"a${x + 1}b\""), "interp(\"a\" ${(x + 1)} \"b\")");
        assert_eq!(tree("\"${f(\"q\")}\""), "interp(\"\" ${f(\"q\")} \"\")");
        let e = error("\"abc ${1 +} def\"");
        assert!(e.message.contains("Expected a value"), "{}", e.message);
        assert_eq!((e.line, e.column), (1, 11), "the position is inside the string");
    }

    #[test]
    fn statements_need_a_line_break_or_semicolon_between_them() {
        assert_eq!(tree("a = 1; b = 2\nc = 3"), "(a = 1); (b = 2); (c = 3)");
        assert_eq!(tree("\n\n;;a\n;\n"), "a");
        assert_eq!(tree(""), "");
        assert_eq!(tree("// only a comment"), "");
        assert_eq!(tree("if (a) { b } c"), "if (a) { b }; c");
        assert_eq!(tree("{ a } { b }"), "{ a }; { b }");
        let e = error("a = 1 b = 2");
        assert!(e.message.contains("Expected a new line or ';' before 'b'"), "{}", e.message);
        assert_eq!((e.line, e.column), (1, 7));
        assert!(error("a = 1 if (a) { }").message.contains("Expected a new line or ';'"));
        // An operator at the start of a line does not continue the line before it.
        assert_eq!(tree("a = 1\n- 2"), "(a = 1); (-2)");
        assert_eq!(tree("a = 1 -\n2"), "(a = (1 - 2))");
        assert_eq!(tree("x = a &&\n    b ||\n    c"), "(x = ((a && b) || c))");
    }

    #[test]
    fn if_else_chains() {
        assert_eq!(tree("if (a) { 1 }"), "if (a) { 1 }");
        assert_eq!(tree("if (a) { 1 } else { 2 }"), "if (a) { 1 } else { 2 }");
        assert_eq!(tree("if (a) { 1 } else if (b) { 2 } else if (c) { 3 } else { 4 }"), "if (a) { 1 } else if (b) { 2 } else if (c) { 3 } else { 4 }");
        assert_eq!(tree("if (a)\n{\n  1\n}\nelse\n{\n  2\n}"), "if (a) { 1 } else { 2 }");
        assert_eq!(tree("if (var x = f(); x > 0) { x }"), "if ((var x = f()); (x > 0)) { x }");
        assert_eq!(tree("if (a) { } \n\n x"), "if (a) {  }; x");
        let e = error("if (a) return true");
        assert!(e.message.contains("needs braces"), "{}", e.message);
        assert!(error("if a { }").message.contains("'(' after 'if'"));
        assert!(error("if (a { }").message.contains("')' after the condition"));
        assert!(error("else { }").message.contains("no 'if' before it"));
        assert!(error("if (a) { 1 ").message.contains("Incomplete block"));
    }

    #[test]
    fn loops() {
        assert_eq!(tree("while (i < 3) { ++i }"), "while ((i < 3)) { (++i) }");
        assert_eq!(tree("for (var i = 0; i < 3; ++i) { f(i) }"), "for ((var i = 0); (i < 3); (++i)) { f(i) }");
        assert_eq!(tree("for (;;) { break }"), "for (; ; ) { break }");
        assert_eq!(tree("for (i = 0; i < 3; i += 1)\n{\n continue\n}"), "for ((i = 0); (i < 3); (i += 1)) { continue }");
        assert_eq!(tree("for (x : v) { x }"), "for (x : v) { x }");
        assert_eq!(tree("for (var x : [1, 2]) { x }"), "for (x : [1, 2]) { x }");
        assert_eq!(tree("for (auto c : s.trim()) { c }"), "for (c : s.trim()) { c }");
        let e = error("for (var i = 0; i < 3; i++) { }");
        assert!(e.message.contains("no '++' after a value"), "{}", e.message);
        assert_eq!((e.line, e.column), (1, 25));
        assert!(error("i++").message.contains("write it in front"));
        assert!(error("while (true) x = 1").message.contains("needs braces"));
        assert!(error("for (x) { }").message.contains("';' after the first part"));
    }

    #[test]
    fn functions_and_lambdas() {
        assert_eq!(tree("def f() { 1 }"), "def f() { 1 }");
        assert_eq!(tree("def add(a, b) { return a + b }"), "def add(a, b) { return (a + b) }");
        assert_eq!(tree("def f(int a, string s) : a > 0 { s }"), "def f(int a, string s) : (a > 0) { s }");
        assert_eq!(tree("def f(a)\n{\n  a\n}"), "def f(a) { a }");
        assert_eq!(tree("var f = fun(x) { x * 2 }"), "(var f = fun[](x) { (x * 2) })");
        assert_eq!(tree("fun[a, b](x, y) { a }"), "fun[a, b](x, y) { a }");
        assert_eq!(tree("for_each(v, fun(x) { print(x) })"), "for_each(v, fun[](x) { print(x) })");
        assert_eq!(tree("fun() { 1 }()"), "fun[]() { 1 }()");
        assert!(error("def f(a) a").message.contains("needs braces"));
        assert!(error("def (a) { }").message.contains("name of the function"));
        assert!(error("def if() { }").message.contains("reserved word"));
        assert!(error("var return = 1").message.contains("reserved word"));
        assert!(error("def A::f() { }").message.contains("not of Ditto-RS scripts"));
        assert!(error("class A { }").message.contains("Classes"));
        assert!(error("fun(x) x").message.contains("needs braces"));
    }

    #[test]
    fn switch_try_and_the_words_that_are_only_sometimes_keywords() {
        assert_eq!(tree("switch (x) { case (1) { a } case (2) { b; break } default { c } }"), "switch (x) { case (1) { a } case (2) { b; break } default { c } }");
        assert_eq!(tree("try { f() } catch (e) { g(e) } finally { h() }"), "try { f() } catch(e) { g(e) } finally { h() }");
        assert_eq!(tree("try { f() }\ncatch (runtime_error e) : e.what() == \"x\" { 1 }\ncatch { 2 }"), "try { f() } catch(runtime_error e) : (e.what() == \"x\") { 1 } catch() { 2 }");
        assert_eq!(tree("try { f() }"), "try { f() }");
        // As plain names they still work.
        assert_eq!(tree("var default = 1; case = default; try = 2; switch = 3"), "(var default = 1); (case = default); (try = 2); (switch = 3)");
        assert!(error("catch (e) { }").message.contains("no 'try' block"));
        assert!(error("switch (x) { 1 }").message.contains("'case (...) { }'"));
    }

    #[test]
    fn return_break_and_special_names() {
        assert_eq!(tree("return"), "return");
        assert_eq!(tree("return true"), "return true");
        assert_eq!(tree("return a == b"), "return (a == b)");
        assert_eq!(tree("{ return }"), "{ return }");
        assert_eq!(tree("return\n5"), "return; 5");
        assert_eq!(tree("true; false; 'c'; 1.5; Infinity"), "true; false; 'c'; 1.5; inf");
        assert_eq!(tree("__LINE__\n__LINE__"), "1; 2");
        assert!(error("x = _").message.contains("Placeholders"));
        assert!(error("this.x").message.contains("Classes"));
        assert!(error("attr A::x").message.contains("Attributes"));
    }

    #[test]
    fn errors_name_what_was_found_and_where() {
        for (source, line, column, part) in [
            ("x = )", 1, 5, "Expected a value, found ')'"),
            ("x = 1\ny = (2", 2, 7, "the closing ')'"),
            ("}", 1, 1, "closes nothing"),
            ("x = 1 +", 1, 8, "Expected a value, found the end of the script"),
            ("f(1,\n\n  ]", 3, 3, "Expected a value, found ']'"),
            ("-", 1, 2, "Incomplete prefix '-' expression"),
            ("var 5", 1, 5, "Expected the name of the variable, found the number 5"),
            ("x = \"abc", 1, 5, "Unclosed quoted string"),
        ] {
            let e = error(source);
            assert!(e.message.contains(part), "{source}: {}", e.message);
            assert_eq!((e.line, e.column), (line, column), "{source}: {}", e.message);
        }
    }

    #[test]
    fn nesting_and_length_are_limited_without_overflowing_the_stack() {
        let deep = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
        assert!(error(&deep).message.contains("nested too deeply"));
        let blocks = format!("{}{}", "{".repeat(5000), "}".repeat(5000));
        assert!(error(&blocks).message.contains("nested too deeply"));
        let prefixes = format!("{}1", "-".repeat(5000));
        assert!(error(&prefixes).message.contains("nested too deeply"));
        let assignments = "a = ".repeat(5000) + "1";
        assert!(error(&assignments).message.contains("nested too deeply"));
        // A long chain is deep without any brackets.
        let chain = vec!["a"; 5000].join(" + ");
        assert!(error(&chain).message.contains("too long or too deeply nested"));
        let calls = format!("a{}", ".f()".repeat(5000));
        assert!(error(&calls).message.contains("too long or too deeply nested"));
        // What people write is far inside the limits.
        assert!(parse(&vec!["\"part\""; 200].join(" + ")).is_ok());
        assert!(parse(&format!("{}1{}", "(".repeat(40), ")".repeat(40))).is_ok());
        let huge = "x = 1\n".repeat(60_000);
        assert!(error(&huge).message.contains("too long"));
    }
}
