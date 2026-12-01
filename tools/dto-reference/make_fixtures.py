#!/usr/bin/env python3
"""Make the reference files for Ditto-RS's tests of exported clips with Ditto's own code.

Run as:  python3 make_fixtures.py <harness> <output folder>

<harness> is the program build.sh makes. For every file of clips it writes three files:

  <name>.dto            what Ditto's export writes
  <name>.import.txt     what Ditto's import adds to the history when it reads that
  <name>.clipboard.txt  what it puts on the clipboard for a file on the command line

This script only chooses the clips. The files in crates/ditto-core/tests/fixtures/dto were made
this way; check.sh makes them again and compares the texts. (The .dto files themselves differ
with the versions of SQLite and zlib.) Only the Python standard library is used.
"""
import os
import struct
import subprocess
import sys
import tempfile

if len(sys.argv) != 3:
    raise SystemExit(__doc__)
harness = os.path.abspath(sys.argv[1])
out = os.path.abspath(sys.argv[2])
os.makedirs(out, exist_ok=True)


def utf16(text):
    return text.encode("utf-16-le") + b"\x00\x00"


def cf_html(fragment):
    head = "Version:0.9\r\nStartHTML:%010d\r\nEndHTML:%010d\r\nStartFragment:%010d\r\nEndFragment:%010d\r\n"
    before, after = "<html><body>\r\n<!--StartFragment-->", "<!--EndFragment-->\r\n</body>\r\n</html>"
    start = len(head % (0, 0, 0, 0))
    first = start + len(before)
    last = first + len(fragment.encode())
    return (head % (start, last + len(after), first, last) + before + fragment + after).encode() + b"\x00"


def dib(width, height):
    """A CF_DIB: a BITMAPINFOHEADER and 24-bit pixels, the bottom row first."""
    row = (width * 3 + 3) // 4 * 4
    pixels = b"".join(
        b"".join(bytes([x * 8 % 256, y * 8 % 256, 200]) for x in range(width)).ljust(row, b"\x00")
        for y in reversed(range(height))
    )
    return struct.pack("<IiiHHIIiiII", 40, width, height, 1, 24, 0, len(pixels), 0, 0, 0, 0) + pixels


def hdrop(*paths):
    return struct.pack("<IiiII", 20, 0, 0, 0, 1) + b"".join(utf16(path) for path in paths) + b"\x00\x00"


def noise(size):
    """Bytes that do not compress, the same every time."""
    value, data = 1, bytearray()
    while len(data) < size:
        value = (value * 1664525 + 1013904223) % (1 << 32)
        data.append(value >> 24)
    return bytes(data)


FILES = {
    "one": [
        ("It's bold - é ✓ 😀\r\nand on two lines \\ with a backslash", [
            ("CF_TEXT", b"It's bold - \xe9\x00"),
            ("CF_UNICODETEXT", utf16("It's bold - é ✓ 😀")),
            ("Rich Text Format", b"{\\rtf1\\ansi It's {\\b bold} - \\'e9}\x00"),
            ("HTML Format", cf_html("It's <b>bold</b> - é ✓ 😀")),
        ]),
    ],
    "several": [
        ("the top of the list", [("CF_UNICODETEXT", utf16("the top of the list")), ("CF_TEXT", b"the top of the list\x00"), ("CF_LOCALE", b"\x09\x04\x00\x00")]),
        ("CF_DIB", [("CF_DIB", dib(19, 7))]),
        ("Copied Files - a.txt - C:\\a.txt\nb c.txt - C:\\dir\\b c.txt\n", [("CF_HDROP", hdrop("C:\\a.txt", "C:\\dir\\b c.txt"))]),
        ("only for one program", [("Some App Private Format", b"\x01\x02\x03")]),
        ("ANSI and nothing else", [("CF_TEXT", b"ANSI and nothing else: caf\xe9\x00")]),
        ("", [("CF_UNICODETEXT", utf16("no description"))]),
        ("the bottom", [("CF_UNICODETEXT", utf16("the bottom\r\nof the list"))]),
    ],
    "large": [
        ("more than a page of the database, and more than that", [
            ("CF_UNICODETEXT", utf16("".join(chr(0x21 + b % 94) for b in noise(5000)))),
            ("Rich Text Format", b"{\\rtf1 " + b"all the same " * 20000 + b"}\x00"),
        ]),
    ],
}


def escaped(text):
    return text.replace("\\", "\\\\").replace("\n", "\\n").replace("\r", "\\r")


def run(*args):
    result = subprocess.run([harness, *args], capture_output=True)
    if result.returncode != 0:
        raise SystemExit(f"harness {args[0]} failed ({result.returncode}): {result.stderr.decode(errors='replace')}")
    return result.stdout


for name, clips in FILES.items():
    path = os.path.join(out, name + ".dto")
    with tempfile.TemporaryDirectory() as work:
        lines = []
        for description, formats in clips:
            lines.append(f"clip\t{escaped(description)}")
            for format_name, data in formats:
                file = os.path.join(work, f"{len(lines)}.data")
                with open(file, "wb") as f:
                    f.write(data)
                lines.append(f"format\t{format_name}\t{file}")
        manifest = os.path.join(work, "list.txt")
        with open(manifest, "w", encoding="utf-8", newline="") as f:
            f.write("\n".join(lines) + "\n")
        run("export", manifest, path)
    for command in ("import", "clipboard"):
        with open(os.path.join(out, f"{name}.{command}.txt"), "wb") as f:
            f.write(run(command, path))
print(f"{len(FILES)} files of exported clips written to {out}")
