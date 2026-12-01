#!/usr/bin/env python3
"""Make the reference files for Ditto-RS's network tests with Ditto's own code.

Run as:  python3 make_fixtures.py <harness> <output folder>

<harness> is the program build.sh makes. Every file is produced by it; this script only
chooses the inputs and writes them down (messages.txt), so that the Rust tests can feed the
same inputs to the Rust code. The files in crates/ditto-core/tests/fixtures/net were made
this way; check.sh makes them again and compares.
"""
import hashlib
import os
import subprocess
import sys
import tempfile

if len(sys.argv) != 3:
    raise SystemExit(__doc__)
harness = os.path.abspath(sys.argv[1])
out = os.path.abspath(sys.argv[2])
os.makedirs(out, exist_ok=True)


def run(*args, ok=(0,), cwd=None):
    result = subprocess.run([harness, *args], capture_output=True, text=True, cwd=cwd)
    if result.returncode not in ok:
        raise SystemExit(f"harness {' '.join(args[:1])} failed ({result.returncode}): {result.stderr}")
    return result.stdout


def path(name):
    return os.path.join(out, name)


def write(name, data):
    with open(path(name), "wb") as f:
        f.write(data)


def read(name):
    with open(path(name), "rb") as f:
        return f.read()


def seeds(label):
    """64 bytes that look random and can be made again: they depend only on the label."""
    return hashlib.sha256(label.encode() + b"/a").digest() + hashlib.sha256(label.encode() + b"/b").digest()


def utf16(text):
    return text.encode("utf-16-le") + b"\x00\x00"


manifest = []


def message(name, password, plain):
    """One encrypted message: <name>.plain -> <name>.enc."""
    write(name + ".plain", plain)
    random = seeds(name).hex()
    run("enc", password, random, path(name + ".plain"), path(name + ".enc"))
    # Ditto's own code must read it back.
    run("dec", password, path(name + ".enc"), path(name + ".check"))
    assert read(name + ".check") == plain, name
    os.remove(path(name + ".check"))
    manifest.append("\t".join([name, password, random]))


# ---- single messages ---------------------------------------------------------------------

UNICODE_TEXT = utf16("Hello from Ditto\r\nGrüße, 你好 ✓")
message("unicode_text", "LetMeIn", UNICODE_TEXT)                      # a CF_UNICODETEXT payload, Ditto's default password
message("one_byte", "x", b"A")
message("fifteen_bytes", "LetMeIn", b"fifteen bytes!!")               # one byte of padding
message("one_block", "LetMeIn", b"0123456789abcdef")                  # a whole block of padding
message("two_blocks_and_one", "a longer pass phrase, with spaces", bytes(range(33)))
message("four_kilobytes", "pässwörd ✓ 密码", bytes((i * 31 + 7) % 256 for i in range(4096)))  # UTF-8 password

# ---- CSendInfo records, as Client.cpp fills them -------------------------------------------

run("sendinfo-start", path("info_start.plain"), "OFFICE-PC", "192.168.1.23", "Hello from Ditto", "1", "23443", "23443")
message("info_start", "LetMeIn", read("info_start.plain"))

# A description longer than the field, with a two-byte character across the cut, an automatic
# send, a computer name of the full 15 characters and a port that is not the default.
LONG_DESC = "x" * 248 + "é and the rest is cut off"
run("sendinfo-start", path("info_start_long.plain"), "DESKTOP-ABC1234", "10.0.0.7", LONG_DESC, "0", "23444", "23443")
message("info_start_long", "LetMeIn", read("info_start_long.plain"))

ENCRYPTED_TEXT_LEN = len(read("unicode_text.enc"))
run("sendinfo-format", path("info_data_start.plain"), "2", "CF_UNICODETEXT", str(ENCRYPTED_TEXT_LEN))
message("info_data_start", "LetMeIn", read("info_data_start.plain"))

run("sendinfo-plain", path("info_exit.plain"), "5")
message("info_exit", "LetMeIn", read("info_exit.plain"))

# ---- whole connections ---------------------------------------------------------------------

HTML = (
    "Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000189\r\nStartFragment:0000000139\r\nEndFragment:0000000153\r\n"
    "<html><body>\r\n<!--StartFragment--><b>Bold</b> é<!--EndFragment-->\r\n</body>\r\n</html>"
).encode("utf-8") + b"\x00"
assert HTML[139:153].decode("utf-8") == "<b>Bold</b> é", HTML[139:153]
assert HTML[105:189].startswith(b"<html>") and HTML[105:189].endswith(b"</html>"), HTML[105:189]
RTF = b"{\\rtf1\\ansi{\\b Bold} \\'e9}\x00"
ANSI_TEXT = b"Bold \xe9\x00"
BOLD_TEXT = utf16("Bold é")


def dib_2x2():
    """A 2 x 2, 24-bit, bottom-up DIB: red and white on top, blue and green below."""
    header = (40).to_bytes(4, "little") + (2).to_bytes(4, "little") + (2).to_bytes(4, "little")
    header += (1).to_bytes(2, "little") + (24).to_bytes(2, "little") + bytes(24)
    bottom = bytes([255, 0, 0, 0, 255, 0, 0, 0])      # blue, green (BGR) + padding
    top = bytes([0, 0, 255, 255, 255, 255, 0, 0])     # red, white + padding
    return header + bottom + top


write("text.data", UNICODE_TEXT)
write("bold_text.data", BOLD_TEXT)
write("bold_ansi.data", ANSI_TEXT)
write("bold_html.data", HTML)
write("bold_rtf.data", RTF)
write("image_dib.data", dib_2x2())
write("empty.data", b"")

# One text clip sent by hand, as from a Ditto with default settings.
run("session-send", path("session_text.stream"), "LetMeIn", "23443", "23443", "OFFICE-PC", "192.168.1.23",
    "clip", "Hello from Ditto", "1", "fmt", "CF_UNICODETEXT", path("text.data"))

# Three clips over one connection, sent automatically ("send all copies") from a Ditto that
# listens on another port: formatted text in the four formats Ditto saves for it, an image,
# and a clip with an empty format, which Ditto leaves out.
run("session-send", path("session_three_clips.stream"), "LetMeIn", "23444", "23443", "DESKTOP-ABC1234", "10.0.0.7",
    "clip", "Bold é", "0",
    "fmt", "CF_TEXT", path("bold_ansi.data"), "fmt", "Rich Text Format", path("bold_rtf.data"),
    "fmt", "CF_UNICODETEXT", path("bold_text.data"), "fmt", "HTML Format", path("bold_html.data"),
    "clip", "CF_DIB", "0", "fmt", "CF_DIB", path("image_dib.data"),
    "clip", "Hello from Ditto", "0", "fmt", "Some Empty Format", path("empty.data"), "fmt", "CF_UNICODETEXT", path("text.data"))

# What Ditto's receiving side makes of its own streams, kept beside them.
for name in ("session_text", "session_three_clips"):
    report = run("session-recv", path(name + ".stream"), "LetMeIn")
    with open(path(name + ".txt"), "w") as f:
        f.write(report)
os.remove(path("empty.data"))

# ---- copied files ----------------------------------------------------------------------------

# What a Ditto server sends when it is asked for three files, and a folder and a file that is
# not there (both of which it leaves out). It is given their names without a folder.
with tempfile.TemporaryDirectory() as folder:
    for name, data in (("report.pdf", b"%PDF-1.7 a report"), ("empty.txt", b""), ("chunks.bin", bytes(i * 7 % 251 for i in range(70000)))):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)
        os.utime(os.path.join(folder, name), (1700000000, 1700000000))
    os.mkdir(os.path.join(folder, "folder"))
    run("files-answer", path("files_answer.stream"), "LetMeIn", "report.pdf", "folder", "empty.txt", "gone.txt", "chunks.bin", cwd=folder)

# What a Ditto client sends to ask for the files of a clip, up to where it waits for the answer.
LIST = bytes([20, 0, 0, 0]) + bytes(12) + bytes([1, 0, 0, 0]) + utf16("/Users/alex/report.pdf") + utf16("/Users/alex/Grüße ✓.txt") + bytes(2)
write("files_list.data", LIST)
run("files-question", path("files_question.stream"), "LetMeIn", path("files_list.data"))

with open(path("messages.txt"), "w", encoding="utf-8") as f:
    f.write("# Name, password and the 64 random bytes (hex) of each <name>.plain -> <name>.enc pair, tab separated.\n")
    f.write("# The .enc files were written by Ditto's own CEncryption; see tests/net_reference.rs.\n")
    f.write("\n".join(manifest) + "\n")

print(f"{len(manifest)} messages, 2 connections and the two sides of a file transfer written to {out}")
