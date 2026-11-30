//! The built-in functions: strings, conversions, Vectors, Maps and the prelude's algorithms.

use super::*;

#[test]
fn the_functions_of_a_string() {
    for (expression, value) in [
        ("\"hello\".size()", "5"),
        ("\"hello\".length()", "5"),
        ("size(\"hello\")", "5"),
        ("\"\".empty()", "true"),
        ("\"x\".empty()", "false"),
        ("\"hello world\".find(\"o\")", "4"),
        ("\"hello world\".find(\"o\", 5)", "7"),
        ("\"hello world\".find('w')", "6"),
        ("\"hello world\".find(\"xyz\")", "18446744073709551615"),
        ("\"hello world\".find(\"xyz\") == -1", "true"),
        ("\"hello world\".rfind(\"o\")", "7"),
        ("\"hello world\".rfind(\"o\", 6)", "4"),
        ("\"hello world\".find_first_of(\"aeiou\")", "1"),
        ("\"hello world\".find_last_of(\"aeiou\")", "7"),
        ("\"hello world\".find_first_not_of(\"hel\")", "4"),
        ("\"hello world\".find_last_not_of(\"dl\")", "8"),
        ("\"hello world\".substr(6, 5)", "world"),
        ("\"hello world\".substr(6, 100)", "world"),
        ("\"hello world\".substr(6)", "world"),
        ("\"hello world\".substr(0, -1)", "hello world"),
        ("\"hello world\".substr(11, 1)", ""),
        ("\"a-b-c\".replace(\"-\", \" + \")", "a + b + c"),
        ("\"aaa\".replace(\"a\", \"aa\")", "aaaaaa"),
        ("\"abc\".replace(\"x\", \"y\")", "abc"),
        ("\"  hi \t\r\n\".trim()", "hi"),
        ("\"  hi  \".ltrim().size()", "4"),
        ("\"  hi  \".rtrim().size()", "4"),
        ("\"   \".trim().empty()", "true"),
        ("\"abc\"[1]", "b"),
        ("\"xyz\".reverse()", "zyx"),
        ("\"abc\".c_str()", "abc"),
        ("to_string(\"s\")", "s"),
        ("\"日本語\".substr(1, 1)", "本"),
        ("\"日本語\".find(\"語\")", "2"),
        ("\"日本語\".size()", "3"),
    ] {
        assert_eq!(show(expression), value, "{expression}");
    }
    // The usual way to ask whether one text contains another.
    assert_eq!(out("var s = \"hello\"\nif (s.find(\"ll\") != -1) { print(\"found\") }\nif (s.find(\"zz\") == -1) { print(\"missing\") }"), "found\nmissing");
    // trim gives a new string and leaves the variable alone (in Ditto it fails on a variable).
    assert_eq!(out("var s = \"  x  \"\nprint(\"[\" + s.trim() + \"]\")\nprint(\"[\" + s + \"]\")"), "[x]\n[  x  ]");
    // Ditto's reverse turns a variable round where it is.
    assert_eq!(out("var s = \"abc\"\ns.reverse()\nprint(s)"), "cba");
    assert_eq!(out("var s = \"ab\"\ns.push_back('c')\ns += \"d\"\ns += 'e'\nprint(s)"), "abcde");
    assert_eq!(out("var s = \"abc\"\ns[0] = 'X'\ns[2] = 'Z'\nprint(s)"), "XbZ");
    assert_eq!(out("var s = \"ac\"\ns.insert_at(1, 'b')\nprint(s)\ns.erase_at(0)\nprint(s)\ns.clear()\nprint(s.empty())"), "abc\nbc\ntrue");
    assert_eq!(out("var s = \"a1\"\nif (s[1] >= '0' && s[1] <= '9') { print(\"digit\") }"), "digit");
    assert_eq!(out("var s = \"x\"\ns += s\ns += s\nprint(s)"), "xxxx");
    fails_with("\"abc\"[3]", "Position 3 is outside the string, which has 3 characters");
    fails_with("\"abc\"[-1]", "outside the string");
    fails_with("\"abc\".substr(4, 1)", "substr: position 4 is past the end");
    fails_with("\"abc\".replace(\"\", \"x\")", "the text to look for is empty");
    fails_with("var s = \"a\"\ns.insert_at(5, 'x')", "Cannot insert past end of range");
    fails_with("var s = \"a\"\ns.erase_at(1)", "Cannot erase past end of range");
    fails_with("var s = \"a\"\ns[0] = \"long\"", "takes a character");
    fails_with("\"abc\".substr(\"1\", 2)", "text.substr(position, length)");
    fails_with("\"abc\".nothing()", "'nothing' is not a function.");
    fails_with("5.size()", "Error with function dispatch for function 'size'");
}

#[test]
fn conversions_between_text_and_numbers() {
    for (expression, value) in [
        ("to_string(42)", "42"),
        ("to_string(1.5)", "1.5"),
        ("to_string(true)", "true"),
        ("to_string('x')", "x"),
        ("to_string([1, 2])", "[1, 2]"),
        ("to_string([\"a\": 1, \"b\": \"two\"])", "[<a, 1>, <b, two>]"),
        ("42.to_string() + \"!\"", "42!"),
        ("to_int(\"42\") + 1", "43"),
        ("to_int(\"12abc\")", "12"),
        ("to_int(\"abc\")", "0"),
        ("to_int(\" -7\")", "-7"),
        ("to_double(\"1.5\") + 1", "2.5"),
        ("to_size_t(\"7\")", "7"),
        ("to_char(\"xyz\")", "x"),
        ("to_long_long(\"5000000000\")", "5000000000"),
        ("to_long(\"5000000000\")", "2147483647"),
        ("int(3.9)", "3"),
        ("int(-3.9)", "-3"),
        ("double(3) / 2", "1.5"),
        ("size_t(-1)", "18446744073709551615"),
        ("char(65)", "A"),
        ("int('A')", "65"),
        ("int()", "0"),
        ("double()", "0"),
        ("string()", ""),
        ("string(\"copy\")", "copy"),
        ("bool()", "false"),
        ("type_name(1)", "int"),
        ("type_name(1.5)", "double"),
        ("type_name(\"s\")", "string"),
        ("type_name(true)", "bool"),
        ("type_name('c')", "char"),
        ("type_name([1])", "Vector"),
        ("type_name([\"a\": 1])", "Map"),
        ("type_name(\"abc\".size())", "size_t"),
        ("type_name(5000000000)", "long_long"),
        ("type_name(5ll)", "long_long"),
        ("type_name(5l)", "int"),
        ("type_name(5u)", "unsigned_int"),
        ("type_name(5ull)", "size_t"),
        ("type_name(0xFFFFFFFF)", "unsigned_int"),
        ("2147483647ll + 1", "2147483648"),
        ("1.is_type(\"int\")", "true"),
        ("is_type(\"s\", \"string\")", "true"),
        ("is_type(\"s\", \"int\")", "false"),
        ("function_exists(\"print\")", "true"),
        ("function_exists(\"no_such_thing\")", "false"),
    ] {
        assert_eq!(show(expression), value, "{expression}");
    }
    assert_eq!(out("def mine() { 1 }\nprint(function_exists(\"mine\"))"), "true");
    let error = fails_with("int(\"5\")", "Error with function dispatch for function 'int'");
    assert!(error.message.contains("to_int"), "{error}");
    fails_with("to_int(5)", "Error with function dispatch for function 'to_int'");
    fails_with("int(true)", "true and false are not numbers");
    fails_with("to_string(clip)", "cannot be turned into text");
}

#[test]
fn vectors() {
    assert_eq!(out("var v = [1, 2, 3]\nv.push_back(4)\nprint(v)\nv.pop_back()\nprint(v.size())\nprint(v.front() + v.back())"), "[1, 2, 3, 4]\n3\n4");
    assert_eq!(
        out("var v = [1, 2, 3]\nv.insert_at(1, 9)\nprint(v)\nv.erase_at(0)\nprint(v)\nv[1] = 7\nprint(v)\nv.clear()\nprint(v.empty())"),
        "[1, 9, 2, 3]\n[9, 2, 3]\n[9, 7, 3]\ntrue"
    );
    assert_eq!(out("var v = Vector()\nv.push_back(\"a\")\nv.push_back(2)\nprint(v)"), "[a, 2]");
    assert_eq!(out("var grid = [[1, 2], [3]]\nprint(grid[0][1] + grid[1][0])\ngrid[1].push_back(4)\nprint(grid)"), "5\n[[1, 2], [3, 4]]");
    assert_eq!(out("var v = [1]\nv.resize(3, 0)\nprint(v)\nv.resize(1)\nprint(v)"), "[1, 0, 0]\n[1]");
    assert_eq!(out("var v = [1, 2]\nv.front() = 10\nv.back() += 5\nprint(v)"), "[10, 7]");
    assert_eq!(show("[10, 20, 30][\"abc\".size() - 1]"), "30");
    assert_eq!(show("[1, 2, 3].capacity() >= 3"), "true");
    assert_eq!(show("[].empty()"), "true");
    assert_eq!(show("[1, [2, [3, [4]]]]"), "[1, [2, [3, [4]]]]");
    fails_with("var v = [1]\nv[0] = \"a\"", "Unable to find appropriate '=' operator");
    fails_with("[1, 2][2]", "Position 2 is outside the Vector, which has 2 elements");
    fails_with("[1][-1]", "outside the Vector, which has 1 element");
    fails_with("var v = []\nv.pop_back()", "the Vector is empty");
    fails_with("[].front()", "Container empty");
    fails_with("[].back()", "Container empty");
    fails_with("var v = [1]\nv.insert_at(3, 0)", "Cannot insert past end of range");
    fails_with("var v = [1]\nv.erase_at(1)", "Cannot erase past end of range");
    fails_with("[1][\"a\"]", "a position must be a number");
    fails_with("5[0]", "Can not find appropriate array lookup operator '[]'");
}

#[test]
fn maps_and_pairs() {
    assert_eq!(out("var m = [\"one\": 1, \"two\": 2]\nprint(m[\"one\"] + m[\"two\"])\nprint(m.size())\nprint(m.count(\"one\"))\nprint(m.count(\"three\"))"), "3\n2\n1\n0");
    assert_eq!(out("var m = Map()\nm[\"a\"] = 1\nm[\"b\"] = \"text\"\nprint(m)\nm[\"a\"] = 5\nprint(m.at(\"a\"))"), "[<a, 1>, <b, text>]\n5");
    // As in C++, asking for a key that is not there adds it.
    assert_eq!(out("var m = Map()\nvar x = m[\"k\"]\nprint(m.size())"), "1");
    assert_eq!(out("var m = [\"a\": 1, \"b\": 2]\nprint(m.erase(\"a\"))\nprint(m.erase(\"a\"))\nprint(m)\nm.clear()\nprint(m.empty())"), "1\n0\n[<b, 2>]\ntrue");
    assert_eq!(out("var a = [\"x\": 1]\nvar b = [\"x\": 9, \"y\": 2]\na.insert(b)\nprint(a)"), "[<x, 1>, <y, 2>]");
    assert_eq!(out("var m = [\"list\": [1, 2]]\nm[\"list\"].push_back(3)\nprint(m[\"list\"].size())"), "3");
    // Counting, the way a script would.
    let count = "var counts = Map()\nfor (w : [\"a\", \"b\", \"a\"]) { if (counts.count(w) == 0) { counts[w] = 0 } counts[w] += 1 }\nprint(counts)";
    assert_eq!(out(count), "[<a, 2>, <b, 1>]");
    assert_eq!(out("var p = Pair(\"k\", 5)\nprint(p.first)\nprint(p.second)\nprint(p)\np.second = 6\nprint(p.second)"), "k\n5\n<k, 5>\n6");
    assert_eq!(out("var m = Map()\nm.insert_ref(Pair(\"k\", 1))\nprint(m)"), "[<k, 1>]");
    // The keys come in order.
    assert_eq!(out("var m = [\"b\": 1, \"a\": 2, \"C\": 3]\nfor (p : m) { puts(p.first) }"), "Cab");
    fails_with("[\"a\": 1].at(\"z\")", "the Map has no entry \"z\"");
    fails_with("[1: 2]", "The key of a Map entry must be a string");
    fails_with("var m = [\"a\": 1]\nm[1]", "the key of a Map is a string");
    fails_with("var m = [\"a\": 1]\nm[\"a\"] = \"text\"", "Unable to find appropriate '=' operator");
}

#[test]
fn the_algorithms_of_the_prelude() {
    for (expression, value) in [
        ("map([1, 2, 3], fun(x) { x * x })", "[1, 4, 9]"),
        ("filter([1, 2, 3, 4], fun(x) { x % 2 == 0 })", "[2, 4]"),
        ("filter([1, 2, 3, 4], even)", "[2, 4]"),
        ("foldl([1, 2, 3, 4], fun(x, total) { x + total }, 0)", "10"),
        ("foldl([\"a\", \"b\"], fun(x, joined) { joined + x }, \"\")", "ab"),
        ("sum([1, 2, 3])", "6"),
        ("sum([1.5, 2])", "3.5"),
        ("sum([])", "0"),
        ("product([2, 3, 4])", "24"),
        ("join([1, 2, 3], \", \")", "1, 2, 3"),
        ("[\"a\", \"b\"].join(\"-\")", "a-b"),
        ("join([], \",\")", ""),
        ("any_of([1, 2, 3], fun(x) { x > 2 })", "true"),
        ("all_of([1, 2, 3], fun(x) { x > 2 })", "false"),
        ("all_of([], fun(x) { false })", "true"),
        ("any_of([], fun(x) { true })", "false"),
        ("contains([1, 2, 3], 2)", "true"),
        ("[\"a\", \"b\"].contains(\"c\")", "false"),
        ("contains([1, 2, 3], 4, fun(a, b) { a * 2 == b })", "true"),
        ("concat([1, 2], [3])", "[1, 2, 3]"),
        ("concat(\"ab\", \"cd\")", "abcd"),
        ("take([1, 2, 3, 4], 2)", "[1, 2]"),
        ("drop([1, 2, 3, 4], 2)", "[3, 4]"),
        ("take([1], 5)", "[1]"),
        ("drop([1], 5)", "[]"),
        ("take(\"hello\", 2)", "he"),
        ("drop(\"hello\", 3)", "lo"),
        ("take_while([1, 2, 5, 1], fun(x) { x < 3 })", "[1, 2]"),
        ("drop_while([1, 2, 5, 1], fun(x) { x < 3 })", "[5, 1]"),
        ("zip([1, 2], [\"a\", \"b\"])", "[[1, a], [2, b]]"),
        ("zip_with(fun(a, b) { a + b }, [1, 2], [10, 20, 30])", "[11, 22]"),
        ("collate(1, 2)", "[1, 2]"),
        ("reduce([1, 2, 3, 4], fun(a, b) { a + b })", "10"),
        ("generate_range(1, 5)", "[1, 2, 3, 4, 5]"),
        ("[3..1]", "[]"),
        ("['a'..'e']", "[a, b, c, d, e]"),
        ("max(3, 7)", "7"),
        ("min(3, 7)", "3"),
        ("max(\"a\", \"b\")", "b"),
        ("odd(3)", "true"),
        ("even(3)", "false"),
        ("odd(-3)", "false"),
        ("map(\"abc\", fun(c) { char(c + 1) })", "bcd"),
        ("filter(\"a1b2\", fun(c) { c >= 'a' })", "ab"),
        ("reverse([1, 2, 3])", "[3, 2, 1]"),
        ("eq(1, 1.0)", "true"),
        ("eq(1, \"1\")", "false"),
        ("lt(1, 2)", "true"),
        ("gt(\"b\", \"a\")", "true"),
        ("lt(1, \"a\")", "true"),
        ("new(\"abc\").size()", "0"),
        ("new([1, 2])", "[]"),
    ] {
        assert_eq!(show(expression), value, "{expression}");
    }
    assert_eq!(out("for_each([1, 2, 3], fun(x) { print(x * 2) })"), "2\n4\n6");
    assert_eq!(out("var n = 0\nfor_each(\"hello\", fun[n](c) { if (c == 'l') { ++n } })\nprint(n)"), "2");
    assert_eq!(out("var v = [1, 2, 3]\nprint(reverse(v))\nprint(v)"), "[3, 2, 1]\n[1, 2, 3]");
    assert_eq!(out("var a = [1]\nvar b = clone(a)\nb.push_back(2)\nprint(a.size())"), "1");
    // for_each hands over the elements themselves; map and filter make copies.
    assert_eq!(out("var v = [1, 2]\nfor_each(v, fun(x) { x = x + 10 })\nprint(v)"), "[11, 12]");
    assert_eq!(out("var v = [1, 2]\nvar w = filter(v, fun(x) { true })\nw[0] = 9\nprint(v)"), "[1, 2]");
    fails_with("for_each([1], 5)", "Error with function dispatch for function 'for_each'");
    fails_with("filter([1], fun(x) { x })", "Condition not boolean");
    fails_with("reduce([1], fun(a, b) { a })", "at least two items");
    fails_with("map(\"abc\", fun(c) { \"long\" })", "Only characters can be added to a string");
    fails_with("map(5, fun(x) { x })", "cannot be gone through item by item");
    fails_with("sum([\"a\"])", "Can not find appropriate '+' operator");
    fails_with("[1..\"a\"]", "needs a number on each side");
}

#[test]
fn ranges() {
    assert_eq!(out("var r = range([1, 2, 3])\nvar total = 0\nwhile (!r.empty()) { total += r.front(); r.pop_front() }\nprint(total)"), "6");
    assert_eq!(out("var r = range(\"abc\")\nprint(r.back())\nr.pop_back()\nprint(r.back())\nprint(r.front())"), "c\nb\na");
    assert_eq!(out("var r = range([\"k\": 1])\nprint(r.front().first)\nprint(r.front().second)"), "k\n1");
    assert_eq!(out("var r = find([5, 6, 7], 6)\nprint(r.empty())\nprint(r.front())\nprint(find([5, 6], 9).empty())"), "false\n6\ntrue");
    assert_eq!(out("var v = [1, 2]\nvar r = range(v)\nr.front() = 9\nprint(v)"), "[9, 2]");
    assert_eq!(out("var r = range([1, 2, 3])\nr.pop_front()\nfor (x : r) { print(x) }"), "2\n3");
    assert_eq!(show("range([1, 2])"), "[1, 2]");
    assert_eq!(show("type_name(range([1]))"), "Range");
    fails_with("var r = range([])\nr.front()", "Range empty");
    fails_with("var r = range([])\nr.pop_front()", "Range empty");
    fails_with("var r = range([1])\nr.pop_back()\nr.pop_back()", "Range empty");
    fails_with("range(5)", "there is no range over the int 5");
}
