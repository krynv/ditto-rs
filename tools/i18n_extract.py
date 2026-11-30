"""List the text Ditto-RS shows to people: the source strings of its translations.

The interface is written in British English, and those strings are the keys of the catalogues in
ui/lang/. This tool finds them in ui/*.js, ui/*.html and the Rust sources and writes the list that
tools/i18n_convert.py matches Ditto's translations against (tools/i18n/strings.json).

The sources can be read in two ways:

  calls     The strings handed to the translation functions: t('...'), tn('...', '...', n) and
            mark('...') in the scripts, data-i18n attributes in the pages, .t("..."),
            .t_with("...", ...), .tn("...", "...", n, ...) and mark("...") in Rust, plus the
            label functions named in LABEL_FUNCTIONS. This is exact, and it is how the interface
            is read: every label a person reads is wrapped.
  literals  Every string literal that reads like text for people, less the ones named in
            tools/i18n/not-translated.json if there is such a file. An approximation, for
            sources that are not wrapped in t(...): it shows what a new script still has to wrap.

Without --mode, the sources are read the way the list on disk was made, or as calls.

In the calls mode the tool also fails, with the place, on what would go wrong in the interface:
a template with a value in it handed to t(); a {name} in a string that the call gives no value
(scripts and Rust); a local name that hides t, tn or mark; a script that calls one of them
without taking it from Ditto; a data-i18n mark on an element that holds other elements or on an
attribute ui/i18n.js does not translate. With --lint it fails on text in a page that has no mark
too (translate="no" on an element says that its text is not for translation).

What a new script has still to wrap is listed by --unwrapped: the literals that read like text
and are not handed to t(), tn() or mark(). It only prints, for a person to read.

Usage: python3 -I tools/i18n_extract.py [--mode calls|literals] [--root DIR] [--out FILE]
                                        [--check] [--where] [--lint] [--unwrapped]
Only the Python standard library is used.
"""
import argparse
import html.parser
import json
import os
import re
import sys

# How the sources are read when there is no list on disk to say so. Otherwise the tool reads them
# the way the list was made (its "mode").
DEFAULT_MODE = "calls"

STRINGS_FILE = "tools/i18n/strings.json"
REVIEW_FILE = "tools/i18n/not-translated.json"

# Rust functions whose string literals are all labels that the interface translates when it
# shows them (the function hands back the English text, which is the key).
LABEL_FUNCTIONS = [
    ("crates/ditto-core/src/transform.rs", "label"),     # Special Paste: t(transform.label) in ui/popup.js
    ("crates/ditto-core/src/copy_buffer.rs", "label"),   # Copy, Paste, Cut of a copy buffer: app/src/copy_buffers.rs
]

# Where the calls mode looks for Rust sources.
RUST_ROOTS = ["app/src", "crates/ditto-core/src", "crates/ditto-platform/src"]


# ---- scripts ---------------------------------------------------------------------------------

class Tok:
    """One token of a script. `kind` is str, tpl, id, num, punct or regex."""

    __slots__ = ("kind", "value", "line", "parts", "start", "end")

    def __init__(self, kind, value, line, parts=None, start=None, end=None):
        self.kind = kind
        self.value = value
        self.line = line
        # For a template literal: its pieces, each a str (text) or a list of Tok (an expression).
        self.parts = parts
        # For a string or template literal: where it is in the source, quotes included.
        self.start = start
        self.end = end

    def __repr__(self):
        return f"Tok({self.kind}, {self.value!r}, {self.line})"


JS_PUNCT = sorted(
    [">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "?.",
     "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "**"],
    key=len, reverse=True,
)
# Words after which a slash starts a regular expression, not a division.
JS_REGEX_AFTER = {"return", "typeof", "case", "in", "of", "delete", "void", "throw", "new", "do", "else", "instanceof", "yield", "await"}
JS_ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "b": "\b", "f": "\f", "v": "\v", "0": "\0"}
# What ends a line in a script: line feed, carriage return, line separator, paragraph separator.
JS_LINE_ENDS = "\n\r" + chr(0x2028) + chr(0x2029)


def _js_escape(src, i):
    """Decode the escape that starts after the backslash at src[i - 1]. Returns (text, next index)."""
    c = src[i] if i < len(src) else ""
    if c == "x" and re.match(r"[0-9a-fA-F]{2}", src[i + 1:i + 3] or ""):
        return chr(int(src[i + 1:i + 3], 16)), i + 3
    if c == "u":
        m = re.match(r"\{([0-9a-fA-F]{1,6})\}|([0-9a-fA-F]{4})", src[i + 1:i + 9])
        if m:
            code = int(m.group(1) or m.group(2), 16)
            return (chr(code) if code <= 0x10FFFF else ""), i + 1 + m.end()
        return "u", i + 1
    if c == "\r" and src[i + 1:i + 2] == "\n":
        return "", i + 2
    if c in JS_LINE_ENDS:
        return "", i + 1  # a line continuation
    return JS_ESCAPES.get(c, c), i + 1


def js_tokens(src, i=0, line=1, in_template=False):
    """Split a script into tokens. With `in_template`, stop at the brace that closes a `${`.

    Returns (tokens, index after the last character read, line). Never raises on odd input: an
    unfinished string or comment simply ends at the end of the text.
    """
    toks = []
    n = len(src)
    depth = 0

    def regex_allowed():
        if not toks:
            return True
        last = toks[-1]
        if last.kind in ("num", "str", "tpl", "regex"):
            return False
        if last.kind == "id":
            return last.value in JS_REGEX_AFTER
        return last.value not in (")", "]", "}")

    while i < n:
        c = src[i]
        if c == "\n":
            line += 1
            i += 1
        elif c.isspace():
            i += 1
        elif src.startswith("//", i):
            end = src.find("\n", i)
            i = n if end < 0 else end
        elif src.startswith("/*", i):
            end = src.find("*/", i + 2)
            end = n if end < 0 else end + 2
            line += src.count("\n", i, end)
            i = end
        elif c in "'\"":
            start_line = line
            start = i
            out = []
            i += 1
            while i < n and src[i] != c:
                if src[i] == "\\":
                    text, i = _js_escape(src, i + 1)
                    out.append(text)
                elif src[i] == "\n":
                    break  # an unfinished string ends with its line
                else:
                    out.append(src[i])
                    i += 1
            if i < n and src[i] == c:
                i += 1  # the closing quote; an unfinished string stops before the end of its line
            toks.append(Tok("str", "".join(out), start_line, start=start, end=i))
        elif c == "`":
            start_line = line
            start = i
            parts = []
            out = []
            i += 1
            while i < n and src[i] != "`":
                if src[i] == "\\":
                    text, i = _js_escape(src, i + 1)
                    out.append(text)
                elif src.startswith("${", i):
                    if out:
                        parts.append("".join(out))
                        out = []
                    inner, i, line = js_tokens(src, i + 2, line, in_template=True)
                    parts.append(inner)
                else:
                    if src[i] == "\n":
                        line += 1
                    out.append(src[i])
                    i += 1
            i = min(n, i + 1)
            if out:
                parts.append("".join(out))
            toks.append(Tok("tpl", None, start_line, parts, start=start, end=i))
        elif c == "/" and regex_allowed():
            j = i + 1
            in_class = False
            while j < n and src[j] != "\n":
                if src[j] == "\\":
                    j += 1
                elif src[j] == "[":
                    in_class = True
                elif src[j] == "]":
                    in_class = False
                elif src[j] == "/" and not in_class:
                    break
                j += 1
            j += 1
            while j < n and (src[j].isalnum() or src[j] in "_$"):
                j += 1
            toks.append(Tok("regex", src[i:j], line))
            i = j
        elif c.isdigit() or (c == "." and src[i + 1:i + 2].isdigit()):
            m = re.compile(r"0[xXbBoO][0-9a-fA-F_]+n?|\d[\d_]*\.?[\d_]*(?:[eE][+-]?\d+)?n?|\.\d[\d_]*(?:[eE][+-]?\d+)?").match(src, i)
            toks.append(Tok("num", m.group(0), line))
            i = m.end()
        elif c.isalpha() or c in "_$" or (ord(c) > 127 and c.isidentifier()):
            j = i + 1
            while j < n and (src[j].isalnum() or src[j] in "_$" or (ord(src[j]) > 127 and ("a" + src[j]).isidentifier())):
                j += 1
            toks.append(Tok("id", src[i:j], line))
            i = j
        else:
            if c == "{":
                depth += 1
            elif c == "}":
                if in_template and depth == 0:
                    return toks, i + 1, line
                depth -= 1
            for p in JS_PUNCT:
                if src.startswith(p, i):
                    toks.append(Tok("punct", p, line))
                    i += len(p)
                    break
            else:
                toks.append(Tok("punct", c, line))
                i += 1
    return toks, i, line


def template_text(parts):
    """A template literal as one string: each `${...}` becomes {0}, {1} and so on."""
    out = []
    k = 0
    for part in parts:
        if isinstance(part, str):
            out.append(part)
        else:
            out.append("{%d}" % k)
            k += 1
    return "".join(out)


class Use:
    """A string literal in a script and how it is used."""

    __slots__ = ("text", "line", "callee", "arg", "first_arg", "prop", "assigned_to", "prev", "next", "plain", "start", "end")

    def __init__(self, text, line, start=None, end=None):
        self.text = text
        self.line = line
        self.start = start       # where the literal is in the source, quotes included
        self.end = end
        self.callee = None       # the function it is an argument of, such as "box.setAttribute"
        self.arg = None          # which argument (0 = the first)
        self.first_arg = None    # the first argument of that call, when it is a string literal
        self.prop = None         # the property it is the value of, in an object literal
        self.assigned_to = None  # the property it is assigned to, as in `node.id = '...'`
        self.prev = None         # the token before it
        self.next = None         # the token after it
        self.plain = True        # False for a template literal with `${...}` in it


JS_KEYWORDS_BEFORE_PAREN = {"if", "for", "while", "switch", "catch", "return", "function", "typeof", "await", "of", "in", "else", "do", "void", "delete", "yield"}
# A "{" after one of these opens a block of statements, not an object literal.
JS_BLOCK_AFTER = {")", "=>", "else", "try", "finally", "do", ";", "}", "{"}


def js_uses(toks):
    """Every string and template literal of a token list (templates' inner expressions too)."""
    uses = []
    # Frames: [opening bracket, callee, argument index, first string argument, current property].
    # The bracket is "(", "[", "{" (an object literal) or "block" (the body of a function, an if...).
    stack = []

    def callee_before(index):
        # The dotted name before the "(" at toks[index]: `a.b.c(` gives "a.b.c".
        j = index - 1
        names = []
        while j >= 0 and toks[j].kind == "id":
            names.append(toks[j].value)
            if j >= 1 and toks[j - 1].kind == "punct" and toks[j - 1].value in (".", "?."):
                j -= 2
            else:
                break
        if not names or (len(names) == 1 and names[0] in JS_KEYWORDS_BEFORE_PAREN):
            return None
        return ".".join(reversed(names))

    for i, tok in enumerate(toks):
        prev = toks[i - 1] if i else None
        nxt = toks[i + 1] if i + 1 < len(toks) else None
        if tok.kind == "punct":
            v = tok.value
            if v == "(":
                stack.append(["(", callee_before(i), 0, None, None])
            elif v == "[":
                stack.append(["[", None, 0, None, None])
            elif v == "{":
                block = prev is None or (prev.kind in ("punct", "id") and prev.value in JS_BLOCK_AFTER)
                stack.append(["block" if block else "{", None, 0, None, None])
            elif v in (")", "]", "}"):
                if stack:
                    stack.pop()
            elif v == "," and stack:
                stack[-1][2] += 1
                stack[-1][4] = None
            elif v == ":" and stack and stack[-1][0] == "{" and prev is not None and prev.kind in ("id", "str", "num"):
                before = toks[i - 2] if i >= 2 else None
                if before is None or (before.kind == "punct" and before.value in ("{", ",")):
                    stack[-1][4] = prev.value if prev.kind != "num" else None
            continue
        if tok.kind not in ("str", "tpl"):
            continue
        inside = []
        if tok.kind == "tpl":
            use = Use(template_text(tok.parts), tok.line, tok.start, tok.end)
            use.plain = all(isinstance(p, str) for p in tok.parts)
            for part in tok.parts:
                if not isinstance(part, str):
                    inside.extend(js_uses(part))
        else:
            use = Use(tok.value, tok.line, tok.start, tok.end)
        use.prev = prev.value if prev is not None and prev.kind != "tpl" else None
        use.next = nxt.value if nxt is not None and nxt.kind != "tpl" else None
        # The innermost call this literal is an argument of, looking out through array and object
        # brackets but not out of a function body: text set inside a click handler is not an
        # argument of addEventListener.
        for depth, frame in enumerate(reversed(stack)):
            if frame[0] == "block":
                break
            if frame[0] == "(" and frame[1] is None:
                continue  # parentheses that only group
            if frame[0] == "(":
                use.callee = frame[1]
                use.arg = frame[2]
                use.first_arg = frame[3]
                if depth == 0 and frame[2] == 0 and frame[3] is None and tok.kind == "str":
                    frame[3] = tok.value
                break
        if stack and stack[-1][0] == "{":
            use.prop = stack[-1][4]
        if prev is not None and prev.kind == "punct" and prev.value == "=" and i >= 2 and toks[i - 2].kind == "id":
            use.assigned_to = toks[i - 2].value
        uses.append(use)
        uses.extend(inside)  # the literals inside a template's ${...}, after the template itself
    return uses


# The translation functions of ui/i18n.js: name -> the arguments that are source strings.
JS_CALLS = {"t": (0,), "tn": (0, 1), "mark": (0,)}
# Which argument holds the values of the {name} placeholders. mark() fills none in.
JS_PARAMETERS = {"t": 1, "tn": 3}


def _object_keys(tokens):
    """The names an object literal gives values to (`{ count: n, path }` gives count and path), or
    None when that cannot be told: not an object literal, a spread, a computed name."""
    if len(tokens) < 2 or tokens[0].kind != "punct" or tokens[0].value != "{" or tokens[-1].kind != "punct" or tokens[-1].value != "}":
        return None
    keys = set()
    depth = 0
    at_start = True
    for tok in tokens[1:-1]:
        if depth == 0 and tok.kind == "punct" and tok.value == ",":
            at_start = True
            continue
        if depth == 0 and at_start:
            if tok.kind not in ("id", "str"):
                return None  # ...spread, [computed], a number
            keys.add(tok.value)
        elif tok.kind == "punct" and tok.value in ("(", "[", "{"):
            depth += 1
        elif tok.kind == "punct" and tok.value in (")", "]", "}"):
            depth -= 1
        at_start = False
    return keys


def js_call_strings(toks, problems, where):
    """The source strings handed to t(), tn() and mark(): [(text, line)].

    A call whose string has a {name} that the call gives no value is a problem: the name would
    be shown as it is written.
    """
    found = []

    def walk(tokens):
        for i, tok in enumerate(tokens):
            if tok.kind == "tpl":
                for part in tok.parts:
                    if not isinstance(part, str):
                        walk(part)
            if tok.kind != "id" or tok.value not in JS_CALLS:
                continue
            if i + 1 >= len(tokens) or tokens[i + 1].value != "(" or tokens[i + 1].kind != "punct":
                continue
            if i and tokens[i - 1].kind == "id" and tokens[i - 1].value in ("function", "async", "get", "set", "static"):
                continue  # where the function is defined
            # Read the arguments at the top level of this call.
            args = [[]]
            depth = 0
            j = i + 2
            while j < len(tokens):
                t = tokens[j]
                if t.kind == "punct" and t.value in ("(", "[", "{"):
                    depth += 1
                elif t.kind == "punct" and t.value in (")", "]", "}"):
                    if depth == 0:
                        break
                    depth -= 1
                elif t.kind == "punct" and t.value == "," and depth == 0:
                    args.append([])
                    j += 1
                    continue
                args[-1].append(t)
                j += 1
            needed = set()
            for index in JS_CALLS[tok.value]:
                if index >= len(args) or len(args[index]) != 1:
                    continue  # a name or an expression: the string is marked where it is written
                arg = args[index][0]
                if arg.kind == "str":
                    found.append((arg.value, arg.line))
                    needed.update(placeholders(arg.value))
                elif arg.kind == "tpl":
                    if all(isinstance(p, str) for p in arg.parts):
                        found.append(("".join(arg.parts), arg.line))
                        needed.update(placeholders("".join(arg.parts)))
                    else:
                        problems.append(f"{where}:{arg.line}: {tok.value}(`...${{...}}...`) cannot be translated: use a {{name}} placeholder and pass the value")
            # The values: t(string, { name: ... }), tn(one, other, count, { name: ... }). A call that
            # is split at its placeholder, t('Press {key} now').split('{key}'), fills the gap itself.
            split = j + 2 < len(tokens) and tokens[j + 1].value == "." and tokens[j + 2].value == "split"
            if needed and tok.value in JS_PARAMETERS and not split:
                given = {"count"} if tok.value == "tn" else set()
                at = JS_PARAMETERS[tok.value]
                keys = _object_keys(args[at]) if at < len(args) and args[at] else set()
                if keys is not None and needed - given - keys:
                    missing = ", ".join("{" + name + "}" for name in sorted(needed - given - keys))
                    problems.append(f"{where}:{tok.line}: {tok.value}(...) gives no value for {missing}")

    walk(toks)
    return found


def js_shadowing(toks, where, depth=0):
    """Places where a script gives the name `t`, `tn` or `mark` to something else, which hides the
    translation function.

    A `const t = ...` at the top of the script (inside its outer function at most) is the script's
    own name for the translation function and is fine; a `let t` further in, or a parameter
    called `t`, is not.
    """
    out = []
    for i, tok in enumerate(toks):
        if tok.kind == "tpl":
            for part in tok.parts:
                if not isinstance(part, str):
                    out.extend(js_shadowing(part, where, depth + 2))
        if tok.kind == "punct" and tok.value == "{":
            depth += 1
        elif tok.kind == "punct" and tok.value == "}":
            depth -= 1
        if tok.kind != "id" or tok.value not in JS_CALLS:
            continue
        prev = toks[i - 1] if i else None
        nxt = toks[i + 1] if i + 1 < len(toks) else None
        declared = prev is not None and prev.kind == "id" and prev.value in ("let", "const", "var") and depth > 1
        parameter = nxt is not None and nxt.kind == "punct" and nxt.value == "=>"
        in_list = (prev is not None and prev.kind == "punct" and prev.value in ("(", ",")
                   and nxt is not None and nxt.kind == "punct" and nxt.value in (")", ",") and _is_parameter_list(toks, i))
        if declared or parameter or in_list:
            out.append(f"{where}:{tok.line}: a local name `{tok.value}` hides the translation function: rename it")
    return out


def js_undeclared(toks, where):
    """Translation functions a script calls by their bare name without having taken them from
    Ditto: `const { t, tn } = D;`, `const { mark } = D.i18n;` or `const t = ...`. Such a call
    would stop the script when it runs."""
    declared = set()
    n = len(toks)
    i = 0
    while i < n:
        tok = toks[i]
        if tok.kind == "id" and tok.value in ("const", "let", "var") and i + 1 < n:
            following = toks[i + 1]
            if following.kind == "id" and following.value in JS_CALLS:
                declared.add(following.value)
            elif following.kind == "punct" and following.value == "{":
                # const { invoke, el: make, t } = D: a name is taken where a comma or the brace follows it.
                j = i + 2
                while j < n and not (toks[j].kind == "punct" and toks[j].value == "}"):
                    if toks[j].kind == "id" and toks[j].value in JS_CALLS and j + 1 < n and toks[j + 1].kind == "punct" and toks[j + 1].value in (",", "}"):
                        declared.add(toks[j].value)
                    j += 1
                i = j
        elif tok.kind == "id" and tok.value == "function" and i + 1 < n and toks[i + 1].kind == "id" and toks[i + 1].value in JS_CALLS:
            declared.add(toks[i + 1].value)
        i += 1
    used = {}

    def walk(tokens):
        for k, tok in enumerate(tokens):
            if tok.kind == "tpl":
                for part in tok.parts:
                    if not isinstance(part, str):
                        walk(part)
            if tok.kind != "id" or tok.value not in JS_CALLS or k + 1 >= len(tokens) or tokens[k + 1].kind != "punct" or tokens[k + 1].value != "(":
                continue
            before = tokens[k - 1] if k else None
            if before is not None and ((before.kind == "punct" and before.value in (".", "?.")) or (before.kind == "id" and before.value in ("function", "async", "get", "set", "static"))):
                continue  # Ditto.t(...), or where a function of that name is defined
            used.setdefault(tok.value, tok.line)

    walk(toks)
    return [f"{where}:{line}: {name}() is called, but the script does not take {name} from Ditto (const {{ {name} }} = ...)"
            for name, line in sorted(used.items()) if name not in declared]


def _is_parameter_list(toks, i):
    # True when toks[i] is inside the parentheses of `function (...)` or `(...) =>`.
    j = i
    depth = 0
    while j >= 0:
        t = toks[j]
        if t.kind == "punct" and t.value == ")":
            depth += 1
        elif t.kind == "punct" and t.value == "(":
            if depth == 0:
                break
            depth -= 1
        j -= 1
    if j < 0:
        return False
    before = toks[j - 1] if j else None
    if before is not None and before.kind == "id" and (before.value == "function" or (j >= 2 and toks[j - 2].kind == "id" and toks[j - 2].value == "function")):
        return True
    k = i
    depth = 0
    while k < len(toks):
        t = toks[k]
        if t.kind == "punct" and t.value == "(":
            depth += 1
        elif t.kind == "punct" and t.value == ")":
            if depth == 0:
                break
            depth -= 1
        k += 1
    return k + 1 < len(toks) and toks[k + 1].kind == "punct" and toks[k + 1].value == "=>"


# -- which literals of a script are text for people (literals mode) --

JS_COMPARE = {"===", "!==", "==", "!="}
# Functions that never take text for people.
JS_TECHNICAL_CALLS = {
    "invoke", "listen", "addEventListener", "removeEventListener", "getElementById", "$", "querySelector", "querySelectorAll", "closest",
    "matches", "createElement", "createElementNS", "icon", "getAttribute", "removeAttribute", "hasAttribute", "execCommand", "setProperty",
    "getPropertyValue", "removeProperty", "split", "replace", "replaceAll", "startsWith", "endsWith", "includes", "indexOf", "lastIndexOf",
    "test", "exec", "match", "Set", "Map", "has", "get", "RegExp", "observe", "getContext", "padStart", "padEnd", "emit", "dispatchEvent",
    "CustomEvent", "Event", "postMessage", "getItem", "setItem", "removeItem", "encodeURIComponent", "decodeURIComponent", "URL", "fetch",
    "import", "require", "scrollIntoView", "toLocaleString", "toLocaleDateString", "localeCompare", "normalize", "at", "charAt", "repeat",
}
# Functions where only some arguments are text: name -> the arguments that are not.
JS_TECHNICAL_ARGS = {
    "el": {0, 1}, "toast": {1}, "updateSaveBar": {1}, "Option": {1}, "call": {0},
    # The form helpers of ui/settings.js take the path of a setting first.
    "check": {0}, "number": {0}, "numberInput": {0}, "checkNumber": {0, 2}, "text": {0}, "select": {0}, "hotkey": {0}, "changed": {0}, "set": {0, 1},
}
# Attributes whose value people read. These are the ones ui/i18n.js translates when a page marks
# them (data-i18n-title and so on): keep the two lists the same.
TEXT_ATTRIBUTES = {"title", "placeholder", "aria-label", "alt"}
# Properties of an object literal whose value is text even when it looks like a name ("days").
JS_TEXT_PROPS = {"label", "title", "message", "confirm", "placeholder", "hint", "suffix", "lead", "tooltip", "caption", "heading", "description"}
# Properties whose value is not translated: shortcuts are key names, the rest are settings.
JS_TECHNICAL_PROPS = {"shortcut", "kind", "op", "combine", "block", "rootMargin", "cls", "item", "type", "role", "id", "mode", "theme", "inline", "behavior"}
JS_TECHNICAL_ASSIGN = {
    "type", "name", "id", "className", "src", "href", "rel", "target", "value", "min", "max", "step", "display", "flexDirection", "gap",
    "innerHTML", "outerHTML", "srcdoc", "theme", "lang", "dir", "cssText", "method", "action", "htmlFor", "role", "accept", "autocomplete",
    "inputMode", "pattern", "width", "height", "position", "overflow", "cursor", "visibility", "whiteSpace", "fontFamily", "fontWeight",
}
IDENTIFIER_LIKE = re.compile(r"^[a-z0-9_$]+(?:[-_.:/][a-z0-9_$]+)*$")


def has_letter(text):
    return any(ch.isalpha() for ch in text)


def strip_placeholders(text):
    return re.sub(r"\{[A-Za-z0-9_]*\}", "", text)


def js_use_is_text(use, shown):
    """Whether a literal of a script is text for people, by the way it is used and what it holds."""
    text = use.text.strip()
    bare = strip_placeholders(text).strip()
    if not bare or not has_letter(bare):
        return False
    if use.prev in JS_COMPARE or use.next in JS_COMPARE or use.prev == "case":
        return False
    if use.next == ":" and use.prev in ("{", ","):
        return False  # the name of a property
    callee = use.callee or ""
    name = callee.rsplit(".", 1)[-1]
    if callee.startswith("console.") or ".classList." in f".{callee}." or ".dataset." in f".{callee}.":
        return False
    if name in JS_TECHNICAL_CALLS:
        return False
    if name == "setAttribute":
        return use.arg == 1 and use.first_arg in TEXT_ATTRIBUTES
    if use.arg in JS_TECHNICAL_ARGS.get(name, ()):
        return False
    if use.prop in JS_TECHNICAL_PROPS or use.assigned_to in JS_TECHNICAL_ASSIGN:
        return False
    if bare[0] in "<.#" or bare.startswith("--") or '="' in bare:
        return False  # markup, a selector or a style property
    if text in shown or use.prop in JS_TEXT_PROPS:
        return True
    if IDENTIFIER_LIKE.match(bare):
        return False  # a name, not a word: 'clip', 'load-more', 'save_settings'
    return True


def js_unwrapped(source):
    """The literals of a script that read like text for people (by the way they are used and what
    they hold) and are not handed to a translation function: [(line, literal as written)].

    For a person to read: the name of a key, a unit, the name of a product is text that stays as
    it is. A single lower-case word ('none') is not listed, because most such literals are names.
    """
    toks, _i, _line = js_tokens(source)
    found = []
    for use in js_uses(toks):
        name = (use.callee or "").rsplit(".", 1)[-1]
        if name in JS_CALLS or use.text == "use strict" or not js_use_is_text(use, ()):
            continue
        written = source[use.start:use.end] if use.start is not None and use.end is not None else use.text
        found.append((use.line, " ".join(written.split())))
    return found


# ---- pages -----------------------------------------------------------------------------------

class _Page(html.parser.HTMLParser):
    """Collects the text of a page that people read, or the parts marked with data-i18n."""

    def __init__(self, marked_only, problems, where):
        super().__init__(convert_charrefs=True)
        self.marked_only = marked_only
        self.problems = problems
        self.where = where
        self.found = []       # (text, line)
        self.unmarked = []    # (text, line): text for people without a data-i18n mark
        self.skip = 0         # inside <script> or <style>
        # For each open element: [tag, marked?, key or None, [text pieces], line, not for translation?]
        self.open = []

    def handle_starttag(self, tag, attrs):
        line = self.getpos()[0]
        attrs = dict((k, v if v is not None else "") for k, v in attrs)
        if tag in ("script", "style"):
            self.skip += 1
        # translate="no" (standard HTML) says that an element and what is in it stay as they are.
        quiet = attrs.get("translate", "").strip().lower() == "no" or bool(self.open and self.open[-1][5])
        for name, value in attrs.items():
            if name.startswith("data-i18n-"):
                target = name[len("data-i18n-"):]
                key = value.strip() or attrs.get(target, "").strip()
                if target not in TEXT_ATTRIBUTES:
                    self.problems.append(f"{self.where}:{line}: {name}: ui/i18n.js translates only {', '.join(sorted(TEXT_ATTRIBUTES))}")
                elif key:
                    self.found.append((key, line))
                else:
                    self.problems.append(f"{self.where}:{line}: {name} has nothing to translate")
        for name in TEXT_ATTRIBUTES:
            if attrs.get(name, "").strip() and not quiet and has_letter(attrs[name]):
                if not self.marked_only:
                    self.found.append((attrs[name].strip(), line))
                elif f"data-i18n-{name}" not in attrs:
                    self.unmarked.append((attrs[name].strip(), line))
        for frame in reversed(self.open):
            if frame[1]:
                # ui/i18n.js writes the text of a marked element, which would take this one out.
                self.problems.append(f"{self.where}:{line}: <{tag}> inside the element marked data-i18n on line {frame[4]}: "
                                     "only an element that holds text alone can be marked (mark the innermost one)")
                break
        marked = "data-i18n" in attrs
        if tag not in ("br", "img", "input", "meta", "link", "hr", "wbr", "source", "area", "base", "col", "embed", "param", "track"):
            self.open.append([tag, marked, attrs.get("data-i18n", "").strip() or None, [], line, quiet])
        elif marked:
            self.problems.append(f"{self.where}:{line}: data-i18n on <{tag}>, which has no text: use data-i18n-<attribute>")

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag in ("script", "style"):
            self.skip -= 1
        elif self.open and self.open[-1][0] == tag:
            self.open.pop()

    def handle_endtag(self, tag):
        if tag in ("script", "style"):
            self.skip = max(0, self.skip - 1)
        if not any(frame[0] == tag for frame in self.open):
            return  # an end tag with nothing to end
        while self.open:
            name, marked, key, pieces, line, _quiet = self.open.pop()
            if marked:
                text = key or " ".join("".join(pieces).split())
                if text:
                    self.found.append((text, line))
                else:
                    self.problems.append(f"{self.where}:{line}: data-i18n on an element with no text")
            if name == tag:
                break

    def handle_data(self, data):
        if self.skip:
            return
        text = " ".join(data.split())
        if not text:
            return
        if self.open and self.open[-1][5]:
            return
        line = self.getpos()[0]
        marked = False
        for frame in reversed(self.open):
            if frame[1]:
                frame[3].append(data)
                marked = True
                break
        if not has_letter(text):
            return  # an arrow, a sign, a number: nothing to translate
        if not self.marked_only:
            self.found.append((text, line))
        elif not marked and not any(frame[0] == "title" for frame in self.open):
            # The <title> is not shown: the program names its own windows.
            self.unmarked.append((text, line))


def page_strings(src, marked_only, problems, where):
    """The text of a page: (found, unmarked), each a list of (text, line)."""
    page = _Page(marked_only, problems, where)
    try:
        page.feed(src)
        page.close()
    except Exception as e:  # html.parser is forgiving, but a page must never stop the run
        problems.append(f"{where}: could not be read: {e}")
    return page.found, page.unmarked


# ---- Rust ------------------------------------------------------------------------------------

RUST_ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}


def rust_tokens(src):
    """Split Rust source into (kind, value, line): str, id, num or punct. Comments are dropped."""
    toks = []
    i, n, line = 0, len(src), 1
    while i < n:
        c = src[i]
        if c == "\n":
            line += 1
            i += 1
        elif c.isspace():
            i += 1
        elif src.startswith("//", i):
            end = src.find("\n", i)
            i = n if end < 0 else end
        elif src.startswith("/*", i):
            depth = 1
            j = i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth += 1
                    j += 2
                elif src.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            line += src.count("\n", i, j)
            i = j
        elif c == '"' or re.compile(r'(?:b|c)?r#*"|[bc]"').match(src, i):
            m = re.compile(r'(?:b|c)?(r)(#*)"|[bc]?"').match(src, i)
            start_line = line
            j = m.end()
            if m.group(1):
                close = '"' + m.group(2)
                end = src.find(close, j)
                end = n if end < 0 else end
                value = src[j:end]
                j = min(n, end + len(close))
            else:
                out = []
                while j < n and src[j] != '"':
                    if src[j] == "\\" and j + 1 < n:
                        e = src[j + 1]
                        if e == "x" and re.match(r"[0-9a-fA-F]{2}", src[j + 2:j + 4]):
                            out.append(chr(int(src[j + 2:j + 4], 16)))
                            j += 4
                        elif e == "u" and re.match(r"\{[0-9a-fA-F_]{1,8}\}", src[j + 2:j + 12]):
                            m2 = re.match(r"\{([0-9a-fA-F_]{1,8})\}", src[j + 2:j + 12])
                            code = int(m2.group(1).replace("_", "") or "0", 16)
                            out.append(chr(code) if code <= 0x10FFFF else "")
                            j += 2 + m2.end()
                        elif e == "\n":
                            j += 2
                            while j < n and src[j].isspace():  # the continuation swallows the indent
                                j += 1
                        else:
                            out.append(RUST_ESCAPES.get(e, e))
                            j += 2
                    else:
                        out.append(src[j])
                        j += 1
                j += 1
                value = "".join(out)
            line += src.count("\n", i, j)
            toks.append(("str", value, start_line))
            i = j
        elif c == "'":
            m = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^'\\\n])'").match(src, i)
            if m:
                i = m.end()  # a character
            else:
                i += 1       # a lifetime: the name follows as an identifier
        elif c.isdigit():
            j = i + 1
            while j < n and (src[j].isalnum() or src[j] in "_."):
                if src[j] == "." and not src[j + 1:j + 2].isdigit():
                    break
                j += 1
            toks.append(("num", src[i:j], line))
            i = j
        elif c.isalpha() or c == "_":
            j = i + 1
            while j < n and (src[j].isalnum() or src[j] == "_"):
                j += 1
            toks.append(("id", src[i:j], line))
            i = j
        elif src.startswith("::", i):
            toks.append(("punct", "::", line))
            i += 2
        else:
            toks.append(("punct", c, line))
            i += 1
    return toks


class RustUse:
    __slots__ = ("text", "line", "function", "callee", "arg", "in_test")

    def __init__(self, text, line):
        self.text = text
        self.line = line
        self.function = None     # the fn (or const) it is written in
        self.callee = None       # the function or macro it is an argument of: "log::warn!", "MenuItem::with_id", ".tooltip"
        self.arg = None
        self.in_test = False


def rust_uses(toks):
    """Every string literal of Rust source, with the function it is in and the call it is handed to."""
    uses = []
    braces = []      # for each open "{": the fn or mod it opens, or None
    parens = []      # for each open "(" or "[": [callee, argument index]
    pending = None   # ("fn"|"mod", name, in a test?) seen, waiting for its "{"
    test_next = False
    const_name = None
    i = 0
    n = len(toks)
    while i < n:
        kind, value, line = toks[i]
        if kind == "punct" and value == "#" and i + 1 < n and toks[i + 1][1] in ("[", "!"):
            # An attribute: #[...] or #![...]. Note #[cfg(test)] and #[test].
            j = i + 1
            if toks[j][1] == "!":
                j += 1
            depth = 0
            names = []
            while j < n:
                k2, v2, _ = toks[j]
                if v2 == "[" and k2 == "punct":
                    depth += 1
                elif v2 == "]" and k2 == "punct":
                    depth -= 1
                    if depth == 0:
                        break
                elif k2 == "id":
                    names.append(v2)
                j += 1
            if names[:2] == ["cfg", "test"] or names[:1] == ["test"]:
                test_next = True
            i = j + 1
            continue
        if kind == "id" and value in ("fn", "mod") and i + 1 < n and toks[i + 1][0] == "id":
            pending = (value, toks[i + 1][1], test_next)
            test_next = False
            i += 2
            continue
        if kind == "id" and value in ("const", "static") and i + 2 < n and toks[i + 1][0] == "id" and toks[i + 2][1] == ":":
            const_name = toks[i + 1][1]
        if kind == "punct":
            if value == "{":
                braces.append(pending)
                pending = None
            elif value == "}":
                if braces:
                    braces.pop()
            elif value == ";":
                if pending and pending[0] == "mod":
                    pending = None  # `mod name;`
                if not parens:
                    const_name = None
                    test_next = False
            elif value in ("(", "["):
                parens.append([_rust_callee(toks, i) if value == "(" else None, 0])
            elif value in (")", "]"):
                if parens:
                    parens.pop()
            elif value == "," and parens:
                parens[-1][1] += 1
            i += 1
            continue
        if kind == "str":
            use = RustUse(value, line)
            for frame in reversed(braces):
                if frame and frame[0] == "fn" and use.function is None:
                    use.function = frame[1]
                if frame and frame[2]:
                    use.in_test = True
            if use.function is None:
                use.function = const_name
            for frame in reversed(parens):
                if frame[0]:
                    use.callee, use.arg = frame
                    break
            uses.append(use)
        i += 1
    return uses


def _rust_callee(toks, index):
    """The path before the "(" at toks[index]: `log::warn!(` gives "log::warn!", `.title(` gives ".title"."""
    j = index - 1
    bang = ""
    if j >= 0 and toks[j][0] == "punct" and toks[j][1] == "!":
        bang = "!"
        j -= 1
    names = []
    while j >= 0 and toks[j][0] == "id":
        names.append(toks[j][1])
        if j >= 1 and toks[j - 1][0] == "punct" and toks[j - 1][1] == "::":
            j -= 2
        else:
            j -= 1
            break
    if not names:
        return None
    path = "::".join(reversed(names)) + bang
    if j >= 0 and toks[j][0] == "punct" and toks[j][1] == ".":
        path = "." + path
    return path


def rust_placeholders(text):
    """A Rust format string as a source string: {} becomes {0}, {name:?} becomes {name}, {{ becomes {."""
    out = []
    k = 0
    i = 0
    while i < len(text):
        if text.startswith("{{", i):
            out.append("{")
            i += 2
        elif text.startswith("}}", i):
            out.append("}")
            i += 2
        elif text[i] == "{":
            end = text.find("}", i)
            if end < 0:
                out.append(text[i:])
                break
            name = text[i + 1:end].split(":", 1)[0].strip()
            if not name:
                name = str(k)
                k += 1
            out.append("{" + name + "}")
            i = end + 1
        else:
            out.append(text[i])
            i += 1
    return "".join(out)


RUST_FORMAT_MACROS = {"format!", "write!", "writeln!", "format_args!", "anyhow!", "bail!"}
# Macros and functions whose strings are never shown in the interface.
RUST_TECHNICAL = re.compile(r"^(?:log::\w+!|(?:e?print(?:ln)?|panic|assert\w*|debug_assert\w*|unreachable|todo|unimplemented|include_\w+|env|cfg|concat|matches|vec)!)$")
# The translation functions of ditto_core::i18n: the methods of its Translator, and mark()
# by any path ("mark", "i18n::mark"). The numbers are the arguments that are source strings.
RUST_CALLS = {".t": (0,), ".t_with": (0,), ".tn": (0, 1), "mark": (0,)}


def rust_call_arguments(callee):
    """Which arguments of a call are source strings, or () when it is not a translation call."""
    if not callee:
        return ()
    if callee.startswith("."):
        return RUST_CALLS.get(callee, ())
    return RUST_CALLS.get(callee.rsplit("::", 1)[-1], ()) if callee.rsplit("::", 1)[-1] == "mark" else ()


def rust_literal_strings(src, functions, shown):
    """Literals mode: the strings in the named functions of a Rust file that people read."""
    found = []
    for use in rust_uses(rust_tokens(src)):
        if use.in_test or use.function not in functions:
            continue
        callee = use.callee or ""
        if RUST_TECHNICAL.match(callee):
            continue
        text = use.text
        if callee in RUST_FORMAT_MACROS and use.arg == 0:
            text = rust_placeholders(text)
        text = " ".join(text.split()) if "\n" not in text.strip() else text.strip()
        bare = strip_placeholders(text).strip()
        if not bare or not has_letter(bare):
            continue
        if text not in shown and IDENTIFIER_LIKE.match(bare):
            continue
        found.append((text, use.line))
    return found


# Which argument of a method of the Translator holds the values of the {name} placeholders.
RUST_PARAMETERS = {"t": None, "t_with": 1, "tn": 3}


def rust_call_problems(src, where):
    """Translation calls whose string has a {name} that the call gives no value: .t("... {name}"),
    or .t_with("... {name} ...", &[("other", &value)])."""
    toks = rust_tokens(src)
    problems = []
    n = len(toks)
    for i, (kind, value, line) in enumerate(toks):
        if kind != "id" or value not in RUST_PARAMETERS or i == 0 or toks[i - 1][1] != "." or i + 1 >= n or toks[i + 1][1] != "(":
            continue
        # The arguments at the top level of the call.
        args = [[]]
        depth = 0
        j = i + 2
        while j < n:
            k, v, _line = toks[j]
            if k == "punct" and v in ("(", "[", "{"):
                depth += 1
            elif k == "punct" and v in (")", "]", "}"):
                if depth == 0:
                    break
                depth -= 1
            elif k == "punct" and v == "," and depth == 0:
                args.append([])
                j += 1
                continue
            args[-1].append(toks[j])
            j += 1
        needed = set()
        for index in ((0, 1) if value == "tn" else (0,)):
            if index < len(args):
                for k, v, _line in args[index]:
                    if k == "str":
                        needed.update(placeholders(v))
        if not needed:
            continue
        given = {"count"} if value == "tn" else set()
        at = RUST_PARAMETERS[value]
        if at is not None and at < len(args):
            pairs = args[at]
            if not any(k == "punct" and v == "[" for k, v, _line in pairs):
                continue  # the values are in a variable: they cannot be read here
            # ("name", &value): a string straight after an opening parenthesis.
            given.update(pairs[a][1] for a in range(1, len(pairs)) if pairs[a][0] == "str" and pairs[a - 1][1] == "(")
        if needed - given:
            missing = ", ".join("{" + name + "}" for name in sorted(needed - given))
            problems.append(f"{where}:{line}: .{value}(...) gives no value for {missing}")
    return problems


def rust_call_strings(src, label_functions):
    """Calls mode: the strings handed to the translation functions, and those of the label functions."""
    found = []
    for use in rust_uses(rust_tokens(src)):
        if use.in_test:
            continue
        if use.function in label_functions and not RUST_TECHNICAL.match(use.callee or ""):
            found.append((use.text, use.line))
        elif use.arg in rust_call_arguments(use.callee):
            found.append((use.text, use.line))
    return found


# ---- the whole tree --------------------------------------------------------------------------

def load_review(root):
    """The reviewed lists of tools/i18n/not-translated.json (used by the literals mode)."""
    path = os.path.join(root, REVIEW_FILE)
    if not os.path.exists(path):
        return {"not_shown": {}, "same_in_every_language": {}, "shown": [], "rust_functions": {}}
    with open(path, encoding="utf-8") as f:
        review = json.load(f)
    for key, empty in (("not_shown", {}), ("same_in_every_language", {}), ("shown", []), ("rust_functions", {})):
        review.setdefault(key, empty)
    return review


def _read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def _ui_files(root, extension):
    folder = os.path.join(root, "ui")
    if not os.path.isdir(folder):
        return []
    # With "/" on every system: these names are compared, listed and written into strings.json.
    return sorted(f"ui/{name}" for name in os.listdir(folder) if name.endswith(extension))


def _rust_files(root):
    out = []
    for base in RUST_ROOTS:
        for folder, _dirs, names in os.walk(os.path.join(root, base)):
            for name in names:
                if name.endswith(".rs"):
                    out.append(os.path.relpath(os.path.join(folder, name), root).replace(os.sep, "/"))
    return sorted(out)


def recorded_mode(path):
    """The mode the list at `path` was made with, or the default when there is no such list."""
    try:
        with open(path, encoding="utf-8") as f:
            mode = json.load(f).get("mode")
    except (OSError, ValueError, AttributeError):
        return DEFAULT_MODE
    return mode if mode in ("calls", "literals") else DEFAULT_MODE


def extract(root, mode=None):
    """Read the sources under `root`. Returns (strings, problems, unmarked).

    `strings` maps each source string to the list of "file:line" places it was found.
    """
    mode = mode or recorded_mode(os.path.join(root, STRINGS_FILE))
    review = load_review(root)
    shown = set(review["shown"])
    dropped = set(review["not_shown"]) | set(review["same_in_every_language"])
    strings = {}
    problems = []
    unmarked = []

    def add(text, where, line):
        text = text.strip()
        place = f"{where}:{line}"
        if text and place not in strings.setdefault(text, []):
            strings[text].append(place)

    for where in _ui_files(root, ".js"):
        toks, _i, _line = js_tokens(_read(os.path.join(root, where)))
        if mode == "calls":
            for text, line in js_call_strings(toks, problems, where):
                add(text, where, line)
            if where != "ui/i18n.js":
                problems.extend(js_shadowing(toks, where))
                problems.extend(js_undeclared(toks, where))
        elif where != "ui/i18n.js":  # the translation code itself shows nothing
            for use in js_uses(toks):
                if js_use_is_text(use, shown) and use.text.strip() not in dropped:
                    add(use.text, where, use.line)
    for where in _ui_files(root, ".html"):
        found, loose = page_strings(_read(os.path.join(root, where)), mode == "calls", problems, where)
        for text, line in found:
            if mode == "calls" or text not in dropped:
                add(text, where, line)
        unmarked.extend(f"{where}:{line}: {text}" for text, line in loose)
    if mode == "calls":
        labels = {}
        for path, function in LABEL_FUNCTIONS:
            labels.setdefault(path, set()).add(function)
        for where in _rust_files(root):
            source = _read(os.path.join(root, where))
            for text, line in rust_call_strings(source, labels.get(where, ())):
                add(text, where, line)
            if where != "crates/ditto-core/src/i18n.rs":  # the translator itself, and its tests of what is left unfilled
                problems.extend(rust_call_problems(source, where))
    else:
        for where, functions in sorted(review["rust_functions"].items()):
            path = os.path.join(root, where)
            if not os.path.exists(path):
                problems.append(f"{REVIEW_FILE}: {where} is listed under rust_functions but does not exist")
                continue
            for text, line in rust_literal_strings(_read(path), set(functions), shown):
                if text not in dropped:
                    add(text, where, line)
    return strings, problems, unmarked


def placeholders(text):
    """The {name} placeholders of a source string, as a sorted list."""
    return sorted(set(re.findall(r"\{([A-Za-z0-9_]+)\}", text)))


def as_document(strings, mode):
    """What is written to tools/i18n/strings.json: each string with the files it is in."""
    listing = {}
    for text in sorted(strings, key=lambda s: (s.lower(), s)):
        listing[text] = sorted(set(place.rsplit(":", 1)[0] for place in strings[text]))
    return {
        "about": "The text Ditto-RS shows to people, as tools/i18n_extract.py finds it in the sources. "
                 "These are the keys of the catalogues in ui/lang/. Do not edit by hand: run the tool.",
        "mode": mode,
        "strings": listing,
    }


def document_text(document):
    """The list as it is written to disk: one string to a line, so a change reads well in a diff."""
    lines = ["{", f'  "about": {json.dumps(document["about"], ensure_ascii=False)},', f'  "mode": {json.dumps(document["mode"])},', '  "strings": {']
    entries = list(document["strings"].items())
    for k, (text, files) in enumerate(entries):
        comma = "," if k + 1 < len(entries) else ""
        lines.append(f"    {json.dumps(text, ensure_ascii=False)}: {json.dumps(files, ensure_ascii=False)}{comma}")
    lines += ["  }", "}"]
    return "\n".join(lines) + "\n"


def main(argv=None):
    parser = argparse.ArgumentParser(description="List the text Ditto-RS shows to people (the source strings of its translations).")
    parser.add_argument("--root", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."), help="the repository (default: the one this tool is in)")
    parser.add_argument("--mode", choices=["calls", "literals"], help=f"how the sources are read (default: as the list on disk was made, or {DEFAULT_MODE})")
    parser.add_argument("--out", help=f"where to write the list (default: {STRINGS_FILE} in the repository)")
    parser.add_argument("--check", action="store_true", help="write nothing: fail when the list on disk is out of date")
    parser.add_argument("--where", action="store_true", help="print every string with the places it was found")
    parser.add_argument("--lint", action="store_true", help="also fail on text in the pages that has no data-i18n mark (calls mode)")
    parser.add_argument("--unwrapped", action="store_true", help="only print the literals of the scripts that read like text and are not handed to t(): for a person to read")
    args = parser.parse_args(argv)
    root = os.path.abspath(args.root)
    if args.unwrapped:
        count = 0
        for where in _ui_files(root, ".js"):
            if where == "ui/i18n.js":
                continue
            for line, literal in js_unwrapped(_read(os.path.join(root, where))):
                print(f"{where}:{line}: {literal}")
                count += 1
        print(f"{count} literal(s) that read like text are not handed to t(), tn() or mark(). Names of keys, units and names of products stay as they are.")
        return 0
    out = args.out or os.path.join(root, STRINGS_FILE)
    mode = args.mode or recorded_mode(out)
    strings, problems, unmarked = extract(root, mode)
    document = as_document(strings, mode)
    status = 0
    for problem in problems:
        print(f"problem: {problem}", file=sys.stderr)
        status = 1
    if args.lint and mode == "calls":
        for line in unmarked:
            print(f"not marked for translation: {line}", file=sys.stderr)
            status = 1
    if args.where:
        for text in document["strings"]:
            print(f"{json.dumps(text, ensure_ascii=False)}  {' '.join(sorted(strings[text]))}")
    if args.check:
        try:
            with open(out, encoding="utf-8") as f:
                on_disk = json.load(f)
        except (OSError, ValueError) as e:
            print(f"{out}: {e}", file=sys.stderr)
            return 1
        if on_disk != document:
            old = set(on_disk.get("strings", {}))
            new = set(document["strings"])
            for text in sorted(new - old):
                print(f"new in the sources: {json.dumps(text, ensure_ascii=False)}", file=sys.stderr)
            for text in sorted(old - new):
                print(f"no longer in the sources: {json.dumps(text, ensure_ascii=False)}", file=sys.stderr)
            if old == new:
                print("the strings are the same, but the files they are in (or the mode) have changed", file=sys.stderr)
            print(f"{out} is out of date: run python3 -I tools/i18n_extract.py", file=sys.stderr)
            return 1
        print(f"{len(document['strings'])} strings, {out} is up to date")
        return status
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(document_text(document))
    print(f"{len(document['strings'])} strings written to {out} ({mode} mode)")
    return status


if __name__ == "__main__":
    # Windows gives a program its own code page for what it prints, and ends lines its own way.
    # The lists hold text in many scripts, so what is printed is UTF-8 with "\n" on every system.
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", newline="\n")
    sys.exit(main())
