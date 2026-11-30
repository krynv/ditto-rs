//! The language itself: every construct, with the rules ChaiScript has for it.

use super::*;

#[test]
fn numbers_and_arithmetic() {
    assert_eq!(show("2 + 3 * 4 - 1"), "13");
    assert_eq!(show("(2 + 3) * 4"), "20");
    // Whole numbers stay whole, as in C++.
    assert_eq!(show("7 / 2"), "3");
    assert_eq!(show("-7 / 2"), "-3");
    assert_eq!(show("7 % 3"), "1");
    assert_eq!(show("-7 % 3"), "-1");
    assert_eq!(show("7 / 2.0"), "3.5");
    assert_eq!(show("1.5 + 1"), "2.5");
    assert_eq!(show("0.1 + 0.2"), "0.3");
    assert_eq!(show("1.0"), "1");
    assert_eq!(show("1e3"), "1000");
    assert_eq!(show("1000000.0"), "1e+06");
    assert_eq!(show("2.0 / 3"), "0.666667");
    assert_eq!(show("0x10 + 010 + 0b11"), "27");
    assert_eq!(show("-5"), "-5");
    assert_eq!(show("- -5"), "5");
    assert_eq!(show("+5"), "5");
    assert_eq!(show("~0"), "-1");
    assert_eq!(show("1 << 4"), "16");
    assert_eq!(show("256 >> 2"), "64");
    assert_eq!(show("6 & 3"), "2");
    assert_eq!(show("6 | 3"), "7");
    assert_eq!(show("6 ^ 3"), "5");
    // An int wraps round; a literal too large for an int is a long long.
    assert_eq!(show("2147483647 + 1"), "-2147483648");
    assert_eq!(show("5000000000 + 1"), "5000000001");
    assert_eq!(show("1000000 * 1000000"), "-727379968");
    // A size is unsigned, so it never goes below nothing.
    assert_eq!(show("\"abc\".size() + 1"), "4");
    assert_eq!(show("\"abc\".size() - 5"), "18446744073709551614");
    assert_eq!(show("\"abc\".size() == 3"), "true");
    assert_eq!(show("1 / 0.0"), "inf");
    assert_eq!(show("-1 / 0.0"), "-inf");
    assert_eq!(show("0.0 / 0.0"), "nan");
    assert_eq!(show("Infinity"), "inf");
    fails_with("1 / 0", "Arithmetic error: divide by zero");
    fails_with("1 % 0", "Arithmetic error: divide by zero");
    fails_with("1.5 % 2", "whole numbers only");
    fails_with("~1.5", "whole numbers only");
    // Characters are small numbers.
    assert_eq!(show("'a'"), "a");
    assert_eq!(show("'a' + 1"), "98");
    assert_eq!(show("char('a' + 1)"), "b");
    assert_eq!(show("'a' < 'b'"), "true");
    assert_eq!(show("'a' == 97"), "true");
    fails_with("true + 1", "Can not find appropriate '+' operator");
    fails_with("\"a\" * 2", "Can not find appropriate '*' operator");
}

#[test]
fn comparison_and_logic_want_real_booleans() {
    for (expression, value) in [
        ("1 < 2", "true"),
        ("2 <= 2", "true"),
        ("3 > 4", "false"),
        ("3 >= 4", "false"),
        ("1 == 1.0", "true"),
        ("1 != 2", "true"),
        ("true && false", "false"),
        ("true || false", "true"),
        ("!true", "false"),
        ("!(1 == 2)", "true"),
        ("true == true", "true"),
        ("true != false", "true"),
        ("1 < 2 ? \"yes\" : \"no\"", "yes"),
        ("1 > 2 ? \"yes\" : \"no\"", "no"),
        ("\"a\" == \"a\"", "true"),
        ("\"a\" != \"a\"", "false"),
        ("\"abc\" < \"abd\"", "true"),
        ("\"Z\" < \"a\"", "true"),
        ("\"b\" >= \"a\"", "true"),
        ("[1, 2] == [1, 2]", "true"),
        ("[1, 2] == [1, 3]", "false"),
        ("[1, 2] == [1, 2, 3]", "false"),
        ("[1, \"a\"] == [1, \"a\"]", "true"),
        ("[1, 2] != [1, 2]", "false"),
        ("[\"a\": 1] == [\"a\": 1]", "true"),
        ("[\"a\": 1] == [\"b\": 1]", "false"),
    ] {
        assert_eq!(show(expression), value, "{expression}");
    }
    // The right side is only looked at when it decides the answer.
    assert_eq!(out("def f() { print(\"called\"); true }\nprint(false && f())\nprint(true || f())\nprint(true && f())"), "false\ntrue\ncalled\ntrue");
    // A number is not a condition in ChaiScript, and the message says what to do.
    let error = fails_with("if (1) { }", "Condition not boolean");
    assert!(error.message.contains("== 1 or != 0"), "{error}");
    assert_eq!((error.line, error.column), (1, 5));
    fails_with("while (\"x\") { }", "Condition not boolean");
    fails_with("1 && true", "Condition not boolean: the left side of &&");
    fails_with("true && 0", "Condition not boolean: the right side of &&");
    fails_with("false || 0", "Condition not boolean: the right side of ||");
    fails_with("1 ? 2 : 3", "Condition not boolean");
    fails_with("!5", "Error with prefix operator evaluation: '!'");
    let error = fails_with("true == 1", "Can not find appropriate '==' operator");
    assert!(error.message.contains("compare with 1 or 0"), "{error}");
    fails_with("\"a\" == 1", "Can not find appropriate '==' operator");
    fails_with("\"a\" < 1", "Can not find appropriate '<' operator");
    fails_with("[1] < [2]", "Can not find appropriate '<' operator");
}

#[test]
fn strings_join_and_take_values_in() {
    assert_eq!(show("\"ab\" + \"cd\""), "abcd");
    assert_eq!(show("\"ab\" + 'c'"), "abc");
    assert_eq!(show("\"n = \" + to_string(5)"), "n = 5");
    let error = fails_with("\"n = \" + 5", "Can not find appropriate '+' operator");
    assert!(error.message.contains("to_string"), "{error}");
    assert_eq!(out("var n = 4\nprint(\"n is ${n}, twice ${n * 2}, text ${\"in\" + \"side\"}\")"), "n is 4, twice 8, text inside");
    assert_eq!(show("\"${1 + 1}\""), "2");
    assert_eq!(show("\"${true} ${1.5} ${'c'} ${[1, 2]}\""), "true 1.5 c [1, 2]");
    assert_eq!(show(r#""a\${b} \\ \"q\"""#), "a${b} \\ \"q\"");
    assert_eq!(show(r#""tab\there""#), "tab\there");
    assert_eq!(show("\"cost: 5$\""), "cost: 5$");
    assert_eq!(show("\"two\nlines\""), "two\nlines");
    assert_eq!(show("\"héllo wörld\".size()"), "11");
    fails_with("\"${nope}\"", "Can not find object: nope");
    fails_with("\"${}\"", "cannot be turned into text");
}

#[test]
fn a_variable_keeps_the_type_of_its_first_value() {
    assert_eq!(out("var i = 1\ni = 2.7\nprint(i)"), "2");
    assert_eq!(out("var d = 1.5\nd = 2\nprint(d / 4)"), "0.5");
    assert_eq!(out("var i = 5\ni /= 2\nprint(i)\ni += 2.6\nprint(i)"), "2\n4");
    assert_eq!(out("var n = \"abc\".size()\nn = -1\nprint(n)"), "18446744073709551615");
    assert_eq!(out("var c = 'a'\nc = 98\nprint(c)"), "b");
    assert_eq!(out("var x\nx = \"text\"\nprint(x)"), "text");
    assert_eq!(out("auto a = 1; var b = 2; print(a + b)"), "3");
    assert_eq!(out("var a\nvar b\na = b = 5\nprint(a + b)"), "10");
    assert_eq!(out("var i = 5\n++i\n--i\n--i\nprint(i)\nprint(++i)"), "4\n5");
    assert_eq!(out("var x = 10\nx -= 3\nx *= 2\nx %= 5\nprint(x)"), "4");
    assert_eq!(out("var b = 6\nb &= 3\nb |= 8\nb ^= 1\nb <<= 2\nb >>= 1\nprint(b)"), "22");
    assert_eq!(out("var d = 1.5\n++d\nprint(d)"), "2.5");
    let error = fails_with("var i = 1\ni = \"text\"", "Unable to find appropriate '=' operator");
    assert!(error.message.contains("keeps the type of its first value"), "{error}");
    assert_eq!((error.line, error.column), (2, 1));
    fails_with("var s = \"a\"\ns = 5", "Unable to find appropriate '=' operator");
    fails_with("var v = [1]\nv = \"text\"", "Unable to find appropriate '=' operator");
    fails_with("var x = 1\nvar x = 2", "Variable redefined 'x'");
    fails_with("print(nope)", "Can not find object: nope");
    fails_with("++5", "needs a variable to change");
    fails_with("var s = \"a\"\n++s", "Error with prefix operator evaluation: '++'");
    fails_with("var s = \"a\"\ns -= \"b\"", "Unable to find appropriate '-=' operator");
    let error = fails_with("var s = \"n\"\ns += 5", "Unable to find appropriate '+=' operator");
    assert!(error.message.contains("to_string"), "{error}");
    fails_with("5 = 3", "cannot assign to temporary value");
    fails_with("var x\nprint(x + 1)", "Can not find appropriate '+' operator");
}

#[test]
fn copies_and_other_names_for_the_same_value() {
    // `var b = a` copies.
    assert_eq!(out("var a = \"x\"\nvar b = a\nb += \"y\"\nprint(a)\nprint(b)"), "x\nxy");
    assert_eq!(out("var a = 1\nvar b = a\n++b\nprint(a)"), "1");
    // `:=` and `var &` make another name for the same value.
    assert_eq!(out("var a = 1\nvar b := a\nb = 5\nprint(a)"), "5");
    assert_eq!(out("var a = 1\nauto &r = a\n++r\nprint(a)"), "2");
    assert_eq!(out("var a = 1\nvar b = 2\nb := a\n++b\nprint(a)"), "2");
    fails_with("var a = 1\nvar s = \"x\"\na := s", "Mismatched types in equation");
    fails_with("var v = [1]\nv[0] := 2", "The left side of := must be the name of a variable");
    // A function works on the caller's value.
    assert_eq!(out("def bump(n) { ++n }\nvar a = 1\nbump(a)\nprint(a)"), "2");
    assert_eq!(out("def add(v) { v.push_back(4) }\nvar v = [1, 2, 3]\nadd(v)\nprint(v.size())"), "4");
    assert_eq!(out("def change(s) { s += \"!\" }\nvar s = \"hi\"\nchange(s)\nprint(s)"), "hi!");
    // What goes into a Vector is a copy.
    assert_eq!(out("var x = 1\nvar v = []\nv.push_back(x)\nx = 2\nprint(v[0])"), "1");
    assert_eq!(out("var x = 1\nvar v = [x]\nx = 2\nprint(v[0])"), "1");
    // As in ChaiScript, a copy of a Vector is a list of its own that shares the elements.
    assert_eq!(out("var a = [1, 2]\nvar b = a\nb.push_back(3)\nprint(a.size())\nb[0] = 9\nprint(a[0])"), "2\n9");
}

#[test]
fn what_a_block_a_function_and_a_loop_can_see() {
    assert_eq!(out("var x = 1\n{ var x = 2; print(x) }\nprint(x)"), "2\n1");
    assert_eq!(out("var x = 1\nif (true) { x = 5 }\nprint(x)"), "5");
    fails_with("{ var inner = 1 }\nprint(inner)", "Can not find object: inner");
    fails_with("for (var i = 0; i < 2; ++i) { }\nprint(i)", "Can not find object: i");
    fails_with("for (x : [1]) { }\nprint(x)", "Can not find object: x");
    assert_eq!(out("if (var n = 5; n > 3) { print(n) } else { print(0 - n) }"), "5");
    assert_eq!(out("if (var n = 2; n > 3) { print(n) } else { print(0 - n) }"), "-2");
    fails_with("if (var n = 5; n > 3) { }\nprint(n)", "Can not find object: n");
    // A function sees its parameters, its own variables and globals: nothing of its caller.
    let error = fails_with("var top = 1\ndef f() { return top }\nf()", "Can not find object: top");
    assert!(error.message.contains("does not see the variables outside it"), "{error}");
    assert_eq!((error.line, error.column), (2, 18));
    fails_with("def f() { var local = 1 }\nf()\nprint(local)", "Can not find object: local");
    assert_eq!(out("global g = 10\ndef f() { g = g + 1; return g }\nprint(f())\nprint(g)"), "11\n11");
    assert_eq!(out("def set() { global flag = true }\nset()\nprint(flag)"), "true");
    assert_eq!(out("var x = 1\ndef f(x) { x = x + 1; return x }\nprint(f(10))\nprint(x)"), "11\n1");
    // `clip` is a variable of the script like any other, exactly as Ditto adds it.
    let error = fails_with("def f() { return clip.GetAsciiString() }\nf()", "Can not find object: clip");
    assert!(error.message.contains("hand it over as a parameter"), "{error}");
    assert_eq!(out("def f(c) { return c.GetAsciiString() }\nprint(f(clip))"), "sample");
    fails_with("var clip = 1", "Variable redefined 'clip'");
}

#[test]
fn if_else_and_the_value_of_a_block() {
    assert_eq!(out("if (1 < 2) { print(\"a\") } else { print(\"b\") }"), "a");
    assert_eq!(out("if (1 > 2) { print(\"a\") } else { print(\"b\") }"), "b");
    assert_eq!(out("if (1 > 2) { print(\"a\") }\nprint(\"after\")"), "after");
    let kind = "def kind(n) { if (n < 0) { return \"negative\" } else if (n == 0) { return \"zero\" } else { return \"positive\" } }\n";
    assert_eq!(out(&format!("{kind}print(kind(-1) + \" \" + kind(0) + \" \" + kind(5))")), "negative zero positive");
    // A block is worth its last statement, an if the branch it took.
    assert_eq!(out("def f() { 1; 2; 3 }\nprint(f())"), "3");
    assert_eq!(out("def pick(b) { if (b) { \"yes\" } else { \"no\" } }\nprint(pick(true) + pick(false))"), "yesno");
    assert_eq!(verdict("if (1 < 2) { true } else { false }"), Verdict::Cancel);
    assert_eq!(verdict("if (1 > 2) { true } else { false }"), Verdict::Continue);
    assert_eq!(verdict("if (false) { true }"), Verdict::NotBoolean { found: "nothing (void)".into() });
    assert_eq!(out("if (true)\n{\n  print(1)\n}\nelse\n{\n  print(2)\n}"), "1");
}

#[test]
fn while_and_for_with_break_and_continue() {
    assert_eq!(out("var i = 0\nvar s = \"\"\nwhile (i < 5) { s += to_string(i); ++i }\nprint(s)"), "01234");
    assert_eq!(out("var total = 0\nfor (var i = 1; i <= 10; ++i) { total += i }\nprint(total)"), "55");
    assert_eq!(out("var s = \"\"\nfor (var i = 0; i < 10; ++i) { if (i == 2) { continue } if (i == 5) { break } s += to_string(i) }\nprint(s)"), "0134");
    assert_eq!(out("var n = 0\nfor (;;) { ++n; if (n == 3) { break } }\nprint(n)"), "3");
    assert_eq!(out("var n = 0\nwhile (true) { ++n\n if (n < 4) { continue }\n break }\nprint(n)"), "4");
    assert_eq!(out("var s = 0\nfor (var i = 0; i < 3; ++i)\n{\n  s += i\n}\nprint(s)"), "3");
    // `break` leaves the innermost loop only.
    assert_eq!(out("var n = 0\nfor (var i = 0; i < 3; ++i) { for (var j = 0; j < 10; ++j) { if (j == 2) { break } ++n } }\nprint(n)"), "6");
    assert_eq!(out("var i = 10\nwhile (i < 5) { ++i }\nprint(i)"), "10");
    // A variable declared in the body is new on every round.
    assert_eq!(out("var s = 0\nfor (var i = 0; i < 3; ++i) { var twice = i * 2; s += twice }\nprint(s)"), "6");
    fails_with("break", "Unexpected `break` statement outside of a loop");
    fails_with("continue", "Unexpected `continue` statement outside of a loop");
    fails_with("def f() { break }\nfor (var i = 0; i < 1; ++i) { f() }", "Unexpected `break` statement outside of a loop");
    // A loop is worth nothing, so a script that ends with one has not said true or false.
    assert_eq!(verdict("for (var i = 0; i < 2; ++i) { }"), Verdict::NotBoolean { found: "nothing (void)".into() });
}

#[test]
fn going_through_a_vector_a_string_and_a_map() {
    assert_eq!(out("var total = 0\nfor (x : [1, 2, 3]) { total += x }\nprint(total)"), "6");
    assert_eq!(out("var n = 0\nfor (c : \"a,b,c\") { if (c == ',') { ++n } }\nprint(n)"), "2");
    assert_eq!(out("var m = [\"b\": 2, \"a\": 1]\nfor (p : m) { print(p.first + \"=\" + to_string(p.second)) }"), "a=1\nb=2");
    assert_eq!(out("for (var x : [1, 2]) { print(x) }\nfor (auto y : [3]) { print(y) }"), "1\n2\n3");
    assert_eq!(out("var s = 0\nfor (i : [1..4]) { s += i }\nprint(s)"), "10");
    assert_eq!(out("for (x : [1, 2, 3, 4]) { if (x == 2) { continue } if (x == 4) { break } print(x) }"), "1\n3");
    assert_eq!(out("for (x : []) { print(x) }\nprint(\"none\")"), "none");
    // The loop variable is the element itself.
    assert_eq!(out("var v = [1, 2, 3]\nfor (x : v) { x = x * 10 }\nprint(v)"), "[10, 20, 30]");
    assert_eq!(out("var m = [\"a\": 1]\nfor (p : m) { p.second = 5 }\nprint(m[\"a\"])"), "5");
    // Changing the container while going through it is safe: the loop sees it as it was.
    assert_eq!(out("var v = [1, 2, 3]\nfor (x : v) { v.push_back(x) }\nprint(v.size())"), "6");
    assert_eq!(out("var v = [1, 2, 3]\nvar n = 0\nfor (x : v) { v.clear(); ++n }\nprint(n)"), "3");
    fails_with("for (x : 5) { }", "cannot be gone through item by item");
}

#[test]
fn switch_runs_on_from_a_match_until_a_break() {
    let name = "def name(n) { var s = \"\"\n switch (n) { case (1) { s = \"one\"; break } case (2) { s = \"two\"; break } default { s = \"many\" } }\n return s }\n";
    assert_eq!(out(&format!("{name}print(name(1) + name(2) + name(9))")), "onetwomany");
    assert_eq!(out("var s = \"\"\nswitch (1) { case (1) { s += \"a\" } case (2) { s += \"b\"; break } case (3) { s += \"c\" } }\nprint(s)"), "ab");
    assert_eq!(out("switch (\"x\") {\n  case (\"y\") { print(\"no\") }\n  case (\"x\") { print(\"yes\") }\n}"), "yes");
    assert_eq!(out("switch (5) { case (1) { print(\"no\") } }\nprint(\"after\")"), "after");
    // A break in a switch leaves the switch, not the loop around it; continue goes on with the loop.
    assert_eq!(out("var n = 0\nfor (var i = 0; i < 3; ++i) { switch (i) { case (1) { break } default { ++n } } }\nprint(n)"), "2");
    assert_eq!(out("var n = 0\nfor (var i = 0; i < 3; ++i) { switch (i) { case (1) { continue } }\n ++n }\nprint(n)"), "2");
    fails_with("switch (1) { case (\"a\") { } }", "Can not find appropriate '==' operator");
}

#[test]
fn functions_overloads_and_recursion() {
    assert_eq!(out("def twice(x) { x * 2 }\nprint(twice(21))"), "42");
    assert_eq!(out("def add(a, b) { return a + b }\nprint(add(2, 3))\nprint(add(\"a\", \"b\"))"), "5\nab");
    assert_eq!(out("def fact(n) { if (n <= 1) { return 1 } return n * fact(n - 1) }\nprint(fact(10))"), "3628800");
    assert_eq!(out("def fib(n) { if (n < 2) { return n } return fib(n - 1) + fib(n - 2) }\nprint(fib(15))"), "610");
    assert_eq!(out("def count(n) { if (n == 0) { return 0 } return 1 + count(n - 1) }\nprint(count(60))"), "60");
    assert_eq!(out("def nothing() { }\nnothing()\nprint(\"done\")"), "done");
    assert_eq!(out("def early(x) { if (x) { return \"early\" } \"late\" }\nprint(early(true) + \" \" + early(false))"), "early late");
    // Several functions of one name: by the number of parameters, their types, or a guard.
    assert_eq!(out("def f(a) { \"one\" }\ndef f(a, b) { \"two\" }\nprint(f(1) + f(1, 2))"), "onetwo");
    assert_eq!(out("def f(int x) { \"int\" }\ndef f(string x) { \"string\" }\nprint(f(1) + \" \" + f(\"s\"))"), "int string");
    assert_eq!(out("def half(double x) { x / 2 }\nprint(half(5))"), "2.5");
    assert_eq!(out("def sign(x) : x < 0 { \"minus\" }\ndef sign(x) : x >= 0 { \"plus\" }\nprint(sign(-1) + sign(1))"), "minusplus");
    // A function is a value, and the script's own come before the built-in ones.
    assert_eq!(out("def twice(x) { x * 2 }\nvar g = twice\nprint(g(4))"), "8");
    assert_eq!(out("def size(x) { 99 }\nprint(size(\"abc\"))\nprint(\"abc\".size())"), "99\n99");
    assert_eq!(out("def f()\n{\n  return 7\n}\nprint(f())"), "7");
    fails_with("def f() { 1 }\ndef f() { 2 }", "Function redefined 'f'");
    fails_with("nothing_here(1)", "Can not find object: nothing_here");
    fails_with("f()\ndef f() { 1 }", "Can not find object: f");
    let error = fails_with("def f(a) { a }\nf(1, 2)", "Error with function dispatch for function 'f'");
    assert!(error.message.contains("f(a)") && error.message.contains("(int, int)"), "{error}");
    fails_with("def f(string s) { s }\nf(5)", "Error with function dispatch for function 'f'");
    fails_with("def nothing() { }\nprint(nothing())", "cannot be turned into text");
    fails_with("var n = 5\nn(1)", "does not evaluate to a function");
}

#[test]
fn lambdas_and_what_they_capture() {
    assert_eq!(out("var double_it = fun(x) { x * 2 }\nprint(double_it(4))"), "8");
    assert_eq!(show("fun(a, b) { a + b }(2, 3)"), "5");
    assert_eq!(out("def apply(f, x) { f(x) }\nprint(apply(fun(n) { n + 1 }, 1))"), "2");
    // A captured variable is the variable itself, not a copy.
    assert_eq!(out("var count = 0\nvar inc = fun[count]() { ++count }\ninc()\ninc()\nprint(count)"), "2");
    assert_eq!(out("def counter() { var n = 0; return fun[n]() { ++n; n } }\nvar c = counter()\nc()\nprint(c())"), "2");
    assert_eq!(out("var a = 1\nvar b = 2\nvar f = fun[a, b](x) { a + b + x }\nprint(f(3))"), "6");
    assert_eq!(out("var f = fun(int x) { x + 1 }\nprint(f(2.9))"), "3");
    // Operators can be handed over as functions.
    assert_eq!(show("`+`(2, 3)"), "5");
    assert_eq!(show("foldl([1, 2, 3], `*`, 1)"), "6");
    fails_with("var k = 2\nvar f = fun(x) { x * k }\nf(1)", "Can not find object: k");
    fails_with("var f = fun[nope]() { 1 }", "Can not find object: nope");
    fails_with("var f = fun(x) { x }\nf()", "Error with function dispatch");
    fails_with("var f = fun(string s) { s }\nf(1)", "Error with function dispatch");
}

#[test]
fn a_dot_calls_a_function_with_what_is_before_it() {
    assert_eq!(show("\"abc\".size()"), show("size(\"abc\")"));
    assert_eq!(show("\"abc\".size"), "3");
    assert_eq!(out("def shout(s) { s + \"!\" }\nprint(\"hi\".shout())"), "hi!");
    assert_eq!(out("def wrap(s, a, b) { a + s + b }\nprint(\"x\".wrap(\"[\", \"]\"))"), "[x]");
    assert_eq!(show("\" a,b \".trim().replace(\",\", \";\").size()"), "3");
    assert_eq!(show("5.to_string().size()"), "1");
    assert_eq!(show("[3, 1, 2].size().to_string() + \"!\""), "3!");
    // Only functions known by name can be called with a dot, not a variable that holds one.
    fails_with("var f = fun(x) { x }\n5.f()", "'f' is not a function.");
}

#[test]
fn try_catch_and_throw() {
    assert_eq!(out("try { throw(\"bad\") } catch (e) { print(\"caught \" + e) }"), "caught bad");
    assert_eq!(out("try { var x = 1 / 0 } catch (e) { print(e.what()) }"), "Arithmetic error: divide by zero");
    assert_eq!(out("try { nothing() } catch (e) { print(e.what()) }"), "Can not find object: nothing");
    assert_eq!(out("try { throw(5) } catch (string s) { print(\"string\") } catch (int i) { print(\"int \" + to_string(i)) }"), "int 5");
    assert_eq!(out("try { throw(1) } catch { print(\"any\") }"), "any");
    assert_eq!(out("try { print(\"a\") } finally { print(\"b\") }"), "a\nb");
    assert_eq!(out("try { throw(1) } catch (e) { print(\"c\") } finally { print(\"f\") }"), "c\nf");
    assert_eq!(out("try { throw(runtime_error(\"oops\")) } catch (e) { print(e.what()) }"), "oops");
    assert_eq!(out("try { throw(5) } catch (e) : e > 10 { print(\"big\") } catch (e) : e <= 10 { print(\"small\") }"), "small");
    assert_eq!(out("def f() { try { return 1 } finally { print(\"fin\") } }\nprint(f())"), "fin\n1");
    assert_eq!(out("try\n{\n  throw(1)\n}\ncatch (e)\n{\n  print(e)\n}"), "1");
    // The kinds of error, by the names C++ and ChaiScript give them.
    assert_eq!(out("try { [1][5] } catch (out_of_range e) { print(\"range\") }"), "range");
    assert_eq!(out("try { 1 / 0 } catch (arithmetic_error e) { print(\"arithmetic\") }"), "arithmetic");
    assert_eq!(out("try { nothing() } catch (eval_error e) { print(\"eval\") }"), "eval");
    assert_eq!(out("try { [1][5] } catch (runtime_error e) { print(\"runtime\") } catch (exception e) { print(\"exception\") }"), "exception");
    assert_eq!(out("try { clip.AsciiTextMatchesRegex(\"(\") } catch (runtime_error e) { print(\"bad regex\") }"), "bad regex");
    // As in ChaiScript, an error that no catch takes is dropped.
    assert_eq!(out("try { throw(1) } catch (string s) { print(\"no\") }\nprint(\"after\")"), "after");
    assert_eq!(out("try { throw(1) }\nprint(\"after\")"), "after");
    let error = fails_with("print(1)\nthrow(\"stop here\")", "The script threw \"stop here\"");
    assert_eq!((error.kind, error.line), (ErrorKind::Runtime, 2));
    fails_with("throw(runtime_error(\"told you\"))", "told you");
    fails_with("try { throw(1) } catch (e) { throw(2) }", "The script threw the int 2");
}

#[test]
fn print_and_puts_are_collected_not_written_anywhere() {
    assert_eq!(out("print(1)\nputs(\"a\")\nputs(\"b\")\nprint(\"\")\nprint_string(\"c\")\nprintln_string(\"d\")"), "1\nab\ncd");
    assert_eq!(out("print(\"x\")\nprint([1, \"two\", 3.5, true, 'c'])\nprint([\"k\": [1, 2]])"), "x\n[1, two, 3.5, true, c]\n[<k, [1, 2]>]");
    assert_eq!(out("1.print()"), "1");
    fails_with("print()", "Error with function dispatch for function 'print'");
    fails_with("print(1, 2)", "Error with function dispatch for function 'print'");
}

#[test]
fn comments_and_layout() {
    let script = "// a comment\n# another\n/* a block\n   comment */ var x = 1 // trailing\nvar y = 2; var z = 3;\n\n\tprint(x + y + z)   # done\n";
    assert_eq!(out(script), "6");
    assert_eq!(out("var a = 1\r\nvar b = 2\r\nprint(a + b)\r\n"), "3");
    assert_eq!(out("var total = 1 +\n    2 +\n    3\nprint(total)"), "6");
    assert_eq!(out("print(max(\n  1,\n  2\n))"), "2");
    assert_eq!(out("var v = [\n  1,\n  2\n]\nprint(v.size())"), "2");
    assert_eq!(out("#!/usr/bin/env chai\nprint(1)"), "1");
}

#[test]
fn the_value_of_a_script_is_its_last_statement_or_its_return() {
    assert_eq!(verdict("true"), Verdict::Cancel);
    assert_eq!(verdict("false"), Verdict::Continue);
    assert_eq!(verdict("1 == 1"), Verdict::Cancel);
    assert_eq!(verdict("return 1 == 2"), Verdict::Continue);
    assert_eq!(verdict("return true;"), Verdict::Cancel);
    assert_eq!(verdict("var cancel = true\ncancel"), Verdict::Cancel);
    assert_eq!(verdict("for (var i = 0; i < 5; ++i) { if (i == 3) { return true } }\nreturn false"), Verdict::Cancel);
    assert_eq!(out("print(1)\nreturn false\nprint(2)"), "1");
    // Anything else is neither: Ditto notes an error and carries on, and so do we.
    for (script, found) in [
        ("", "nothing (void)"),
        ("// nothing but a comment", "nothing (void)"),
        ("return", "nothing (void)"),
        ("var x = 5", "the int 5"),
        ("\"text\"", "the string \"text\""),
        ("clip.FormatExists(\"CF_TEXT\")", "the int 1"),
        ("return clip.AsciiTextMatchesRegex(\"sample\")", "the int 1"),
        ("1.5", "the double 1.5"),
        ("[1, 2]", "a Vector of 2"),
        ("var x", "a variable without a value"),
    ] {
        let found_verdict = verdict(script);
        assert_eq!(found_verdict, Verdict::NotBoolean { found: found.into() }, "{script}");
        assert!(found_verdict.message().contains("not with true or false"), "{}", found_verdict.message());
    }
    assert_eq!(Verdict::Continue.message(), "");
    assert_eq!(Verdict::Cancel.message(), "Script returned true, cancelling");
}

#[test]
fn errors_say_where() {
    for (source, line, column, part) in [
        ("var a = 1\nvar b = a + nope", 2, 13, "Can not find object: nope"),
        ("var s = \"x\"\n\n  s.missing()", 3, 3, "'missing' is not a function."),
        ("1 +\n  \"a\"", 1, 1, "Can not find appropriate '+' operator"),
        ("clip.SetAsciiString(5)", 1, 1, "clip.SetAsciiString(\"text\")"),
        ("def f(x) {\n  return x / 0\n}\nf(1)", 2, 10, "divide by zero"),
        ("var v = [1, 2]\nprint(v[7])", 2, 7, "Position 7 is outside the Vector, which has 2 elements"),
        ("if (true) {\n  if (\"no\") { }\n}", 2, 7, "Condition not boolean"),
        ("var f = fun(x) {\n    x.nope()\n}\nf(1)", 2, 5, "'nope' is not a function."),
    ] {
        let error = fails_with(source, part);
        assert_eq!((error.line, error.column), (line, column), "{source}\n=> {error}");
        assert_eq!(error.kind, ErrorKind::Runtime);
    }
    assert_eq!(fails("var a = 1\nvar b = a + nope").to_string(), "Line 2, column 13: Can not find object: nope");
    // A script that cannot be read does not run at all, not even its first line.
    let ran = run_text("print(1)\nclip.SetAsciiString(\"changed\")\nvar = 5", "kept");
    let Verdict::Failed { error } = &ran.verdict else { panic!("it must fail") };
    assert_eq!((error.kind, error.line, error.column), (ErrorKind::Syntax, 3, 5));
    assert_eq!(ran.output, "");
    assert_eq!(ran.clip.content().text(), Some("kept"));
    assert!(check("return false").is_ok());
    assert_eq!(check("return (").unwrap_err().kind, ErrorKind::Syntax);
    assert!(check("this is never run()").is_err());
    assert!(check("nothing_is_looked_up_yet()").is_ok(), "checking does not run the script");
}

#[test]
fn what_is_outside_the_subset_says_so() {
    for (source, part) in [
        ("eval(\"1\")", "'eval' is part of ChaiScript but not of Ditto-RS scripts"),
        ("use(\"other.chai\")", "cannot load or run other code"),
        ("eval_file(\"/etc/passwd\")", "cannot load or run other code"),
        ("load_module(\"evil\")", "cannot load or run other code"),
        ("dump_system()", "cannot look inside the engine"),
        ("from_json(\"{}\")", "JSON is not available"),
        ("async(fun() { 1 })", "without threads"),
        ("bind(print, 1)", "not available"),
        ("add_global(1, \"x\")", "the word global"),
        ("class A { }", "Classes are part of ChaiScript but not of Ditto-RS scripts"),
        ("attr A::x", "Attributes"),
        ("def A::f() { }", "Methods"),
        ("var f = fun[this]() { }", "Classes"),
        ("var x = _", "Placeholders"),
        ("Dynamic_Object()", "objects and classes are not available"),
        ("i++", "ChaiScript has no '++' after a value"),
        ("var s = \"\\d\"", "Unknown escaped sequence in string"),
        ("if (true) print(1)", "ChaiScript needs braces here"),
    ] {
        fails_with(source, part);
    }
}
