"""Turn Ditto's language files into the translation catalogues of Ditto-RS (ui/lang/<code>.json).

Ditto ships its translations as Language/<Name>.xml: sections of
<Item English_Text="..." ID="...">translation</Item>. This tool carries a translation over only
when its English text is a string the Ditto-RS interface really uses (the list written by
tools/i18n_extract.py), after setting aside what differs for technical reasons:

  - the & marks of menu accelerators, and a tab followed by a shortcut ("New Group<tab>Ctrl-F7");
  - a trailing "..." or ":" (ours is put back: Ditto-RS writes "…");
  - American against British spelling (Ditto says "Capitalize Case", Ditto-RS "Capitalise Case");
  - capital letters ("Never Auto Delete" on a menu, "Never auto delete" beside a tick box).

Nothing is translated here and nothing is guessed. What Ditto's translators did not translate comes
from tools/i18n/machine/<code>.json, where Ditto-RS keeps what was translated by machine: it goes
into the catalogue under "machine", apart from what people wrote, and never in place of it. A
string that is in neither is shown in English.

Where English text alone cannot decide, a reader does, in tools/i18n/review.json: a translation
can be withheld, one item of Ditto's files can be barred as the source of a string, and a text of
Ditto's can be called the same text as one of ours where only a misspelling in Ditto's file or a
full stop stands between them. Each decision says why.

The files are read the way Ditto reads them (TinyXML): a stray & is plain text, text between the
items is ignored, and a file that is not UTF-8 after all is read as Windows-1252.

Usage: python3 -I tools/i18n_convert.py <folder of Ditto's Language/*.xml> [--ditto-version V]
                                        [--root DIR] [--out DIR] [--strings FILE] [--review FILE]
                                        [--loose-case no] [--check] [--report] [--matches CODE]
       python3 -I tools/i18n_convert.py --prune     (no Ditto needed: drops what is no longer used)
Only the Python standard library is used.
"""
import argparse
import json
import os
import re
import sys
import unicodedata

# The Ditto release the language files were taken from (its tag is build-number-146).
DITTO_VERSION = "3.25.146.0"
# Ditto's licence, which its language files come under (the LICENSE file of its source).
DITTO_LICENCE = "GPL-3.0"

STRINGS_FILE = "tools/i18n/strings.json"
REVIEW_FILE = "tools/i18n/review.json"
MACHINE_FOLDER = "tools/i18n/machine"
CATALOGUE_FOLDER = "ui/lang"
SOURCE_LANGUAGE = {"code": "en", "name": "English", "english_name": "English", "direction": "ltr"}

# Ditto names its files in English (or, for two, in the language itself) and gives them codes of
# several kinds ("ger", "CHN", "pt_PT", none at all). So each file is listed here with its
# BCP 47 code, the language's own name, its English name and its direction. A file that is not
# listed is reported and skipped: its code is not guessed. English.xml is the source language.
LANGUAGES = {
    "Bulgarian": ("bg", "Български", "Bulgarian", "ltr"),
    "Chinese Simplified": ("zh-Hans", "简体中文", "Chinese (Simplified)", "ltr"),
    "Chinese Traditional": ("zh-Hant", "繁體中文", "Chinese (Traditional)", "ltr"),
    "Croatian": ("hr", "Hrvatski", "Croatian", "ltr"),
    "Czech": ("cs", "Čeština", "Czech", "ltr"),
    "Danish": ("da", "Dansk", "Danish", "ltr"),
    "Deutsch": ("de", "Deutsch", "German", "ltr"),
    "Dutch": ("nl", "Nederlands", "Dutch", "ltr"),
    "Finnish": ("fi", "Suomi", "Finnish", "ltr"),
    "French": ("fr", "Français", "French", "ltr"),
    "Greek": ("el", "Ελληνικά", "Greek", "ltr"),
    "Hebrew": ("he", "עברית", "Hebrew", "rtl"),
    "Hungarian": ("hu", "Magyar", "Hungarian", "ltr"),
    "Italian": ("it", "Italiano", "Italian", "ltr"),
    "Japanese": ("ja", "日本語", "Japanese", "ltr"),
    "Korean": ("ko", "한국어", "Korean", "ltr"),
    "Persian": ("fa", "فارسی", "Persian", "rtl"),
    "Polski": ("pl", "Polski", "Polish", "ltr"),
    "Portuguese (Brazil)": ("pt-BR", "Português (Brasil)", "Portuguese (Brazil)", "ltr"),
    "Portuguese": ("pt-PT", "Português (Portugal)", "Portuguese (Portugal)", "ltr"),
    "Romanian": ("ro", "Română", "Romanian", "ltr"),
    "Slovak": ("sk", "Slovenčina", "Slovak", "ltr"),
    "Slovenian": ("sl", "Slovenščina", "Slovenian", "ltr"),
    "Spanish": ("es", "Español", "Spanish", "ltr"),
    "Swedish": ("sv", "Svenska", "Swedish", "ltr"),
    "Tamil": ("ta", "தமிழ்", "Tamil", "ltr"),
    "Turkish": ("tr", "Türkçe", "Turkish", "ltr"),
    "Ukrainian": ("uk", "Українська", "Ukrainian", "ltr"),
}
SOURCE_FILE = "English"
# Files of Ditto that Ditto-RS does not offer, by its owner's choice. They are passed over in silence.
LEFT_OUT = {"Russian"}

# When two items of a file fit one of our strings equally well but are translated differently,
# the one from the section higher in this list is taken (menus first: most of our labels are
# menu items). Sections that are not listed come last, in the order of the file.
SECTION_ORDER = [
    "Ditto_Right_Click_Menu", "Ditto_Tray_Icon_Menu", "Ditto_Groups_Right_Click_Menu", "Ditto_Clip_Properties", "Ditto_Options_General",
    "Ditto_Options_Shortcuts", "Ditto_Options_Quick_Paste", "Ditto_Options_Supported_Types", "Ditto_Options_Stats", "Ditto_String_Table",
    "Ditto_Move_To_Groups", "Ditto_Options_Sheet", "Ditto_GlobalHotKeys", "Ditto_DeleteClipData", "Ditto_Options_CopyBuffers",
    "Ditto_Options_Friends", "Ditto_Options_Friends_Detail", "Ditto_Options_Supported_Types_Add", "Ditto_Options_Quick_Paste_Keyboard",
]

# British spellings of Ditto-RS against the American ones of Ditto. Whole words only, and only
# the words listed: no rule is applied ("advise" must not become "advize").
BRITISH_TO_AMERICAN = {
    "analyse": "analyze", "authorise": "authorize", "behaviour": "behavior", "cancelled": "canceled", "cancelling": "canceling",
    "capitalise": "capitalize", "capitalised": "capitalized", "catalogue": "catalog", "centre": "center", "centred": "centered",
    "colour": "color", "colours": "colors", "customise": "customize", "dialogue": "dialog", "emphasise": "emphasize",
    "favourite": "favorite", "favourites": "favorites", "finalise": "finalize", "grey": "gray", "honour": "honor", "honours": "honors",
    "initialise": "initialize", "initialised": "initialized", "labelled": "labeled", "licence": "license", "maximise": "maximize",
    "minimise": "minimize", "minimised": "minimized", "neighbour": "neighbor", "normalise": "normalize", "optimise": "optimize",
    "organise": "organize", "organised": "organized", "prioritise": "prioritize", "realise": "realize", "recognise": "recognize",
    "recognised": "recognized", "serialise": "serialize", "standardise": "standardize", "summarise": "summarize",
    "synchronise": "synchronize", "synchronised": "synchronized", "typoglycaemia": "typoglycemia", "unrecognised": "unrecognized",
    "utilise": "utilize", "visualise": "visualize",
}

# Croatian.xml was written in Windows-1250 and later turned into UTF-8 as if it had been
# Windows-1252, so its ć, č and đ arrive as æ, è and ð: letters Croatian does not have, in a file
# without a single ć, č or đ. A value that fits Windows-1252 is read back the right way; one that
# already holds a real ć does not fit, and is left as it is.
MISREAD_FILES = {"Croatian": ("cp1252", "cp1250")}

MAX_FILE_BYTES = 8 * 1024 * 1024
# Marks that only steer the direction of text. Translators put them at the ends of strings.
BIDI_MARKS = "".join(chr(code) for code in (0x200E, 0x200F, 0x202A, 0x202B, 0x202C, 0x202D, 0x202E, 0x2066, 0x2067, 0x2068, 0x2069))
# A colon as Chinese and Japanese write it, and the character that stands for bytes that could not be read.
WIDE_COLON = chr(0xFF1A)
REPLACEMENT_CHARACTER = chr(0xFFFD)


# ---- reading a language file -------------------------------------------------------------------

XML_ENTITIES = {"amp": "&", "lt": "<", "gt": ">", "quot": '"', "apos": "'"}
_ENTITY = re.compile(r"&(#[xX][0-9A-Fa-f]{1,6}|#[0-9]{1,7}|[A-Za-z]{2,4});")
_ATTRIBUTE = re.compile(rb"""([A-Za-z_][\w:.-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')""")
_TAG_NAME = re.compile(rb"<([A-Za-z_][\w:.-]*)")
_SPACE = re.compile(rb"\s*")


def unescape(text):
    """Decode the entities TinyXML knows. Anything else that starts with & stays as it is."""
    def one(m):
        name = m.group(1)
        try:
            if name[:2] in ("#x", "#X"):
                return chr(int(name[2:], 16))
            if name[0] == "#":
                return chr(int(name[1:]))
        except (ValueError, OverflowError):
            return m.group(0)
        return XML_ENTITIES.get(name, m.group(0))
    return _ENTITY.sub(one, text)


class Item:
    """One <Item> of a language file."""

    __slots__ = ("section", "english", "id", "text", "raw", "line")

    def __init__(self, section, english, item_id, line):
        self.section = section
        self.english = english
        self.id = item_id
        self.text = ""   # the translation, white space condensed as TinyXML does
        self.raw = ""    # the translation with its white space (a tab before a shortcut survives here)
        self.line = line


class LanguageFile:
    def __init__(self):
        self.attributes = {}    # of the root element: Version, Author, Notes, LanguageCode
        self.items = []
        self.not_utf8 = 0       # values that were not UTF-8 and were read as Windows-1252
        self.problems = []


def _scan(raw):
    """Yield (kind, name, attributes, bytes, line) for the tags and text of a file, in order."""
    i, n, line = 0, len(raw), 1
    while i < n:
        lt = raw.find(b"<", i)
        if lt < 0:
            yield "text", None, None, raw[i:], line
            return
        if lt > i:
            yield "text", None, None, raw[i:lt], line
            line += raw.count(b"\n", i, lt)
        if raw.startswith(b"<!--", lt):
            end = raw.find(b"-->", lt + 4)
            end = n if end < 0 else end + 3
            yield "comment", None, None, raw[lt:end], line
        elif raw.startswith(b"<?", lt) or raw.startswith(b"<!", lt):
            end = raw.find(b">", lt)
            end = n if end < 0 else end + 1
        elif raw.startswith(b"</", lt):
            end = raw.find(b">", lt)
            end = n if end < 0 else end + 1
            yield "end", raw[lt + 2:end - 1].strip().decode("ascii", "replace"), None, None, line
        else:
            m = _TAG_NAME.match(raw, lt)
            if not m:
                yield "text", None, None, b"<", line
                i = lt + 1
                continue
            name = m.group(1).decode("ascii")
            j = m.end()
            attributes = {}
            kind = "start"
            while True:
                j = _SPACE.match(raw, j).end()
                if raw.startswith(b"/>", j):
                    kind = "empty"
                    j += 2
                    break
                if raw.startswith(b">", j):
                    j += 1
                    break
                a = _ATTRIBUTE.match(raw, j)
                if not a:
                    # Not an attribute: give up on this tag at its closing bracket.
                    close = raw.find(b">", j)
                    j = n if close < 0 else close + 1
                    break
                attributes.setdefault(a.group(1).decode("ascii"), a.group(2) if a.group(2) is not None else a.group(3))
                j = a.end()
            end = j
            yield kind, name, attributes, None, line
        line += raw.count(b"\n", lt, end)
        i = end


def read_language_file(raw):
    """Read the bytes of one of Ditto's language files. Never raises on a malformed file."""
    out = LanguageFile()
    if len(raw) > MAX_FILE_BYTES:
        out.problems.append("the file is too large to be a language file")
        return out
    if raw.startswith(b"\xef\xbb\xbf"):
        raw = raw[3:]

    def decode(data):
        try:
            return data.decode("utf-8")
        except UnicodeDecodeError:
            out.not_utf8 += 1
            return data.decode("cp1252", "replace")

    stack = []       # the names of the open elements
    item = None      # the <Item> being read, until its first child
    seen_root = False
    for kind, name, attributes, data, line in _scan(raw):
        if kind in ("start", "empty"):
            depth = len(stack)
            if depth == 0 and not seen_root:
                seen_root = True
                if name != "Ditto_Language_File":
                    out.problems.append(f"the root element is <{name}>, not <Ditto_Language_File>")
                out.attributes = {k: unescape(decode(v)).strip() for k, v in attributes.items()}
            elif depth == 2 and name == "Item":
                item = Item(stack[1], unescape(decode(attributes.get("English_Text", b""))), unescape(decode(attributes.get("ID", b""))).strip(), line)
                out.items.append(item)
                if kind == "empty":
                    item = None
            elif item is not None:
                item = None  # an element inside an item: Ditto would take its name, we take nothing
            if kind == "start":
                stack.append(name)
        elif kind == "end":
            if name in stack:
                while stack and stack.pop() != name:
                    pass
            if len(stack) < 3:
                item = None
        elif kind == "comment":
            if item is not None and len(stack) == 3:
                item = None  # Ditto reads the first child only
        elif kind == "text" and item is not None and len(stack) == 3:
            text = unescape(decode(data))
            if text.strip():
                item.raw = text
                item.text = " ".join(text.split())
                item = None
    if not seen_root:
        out.problems.append("no <Ditto_Language_File> element")
    return out


def undo_misreading(language_file, read_as, written_in):
    """Turn back text that was decoded with the wrong code page. Returns how many values changed."""
    def turn_back(text):
        try:
            return text.encode(read_as).decode(written_in)
        except (UnicodeEncodeError, UnicodeDecodeError):
            return text
    changed = 0
    for item in language_file.items:
        text = turn_back(item.text)
        if text != item.text:
            changed += 1
            item.text = text
            item.raw = turn_back(item.raw)
    return changed


# ---- comparing English text ----------------------------------------------------------------------

_WORD = re.compile(r"[A-Za-z]+")
# A tab and a shortcut at the end of a menu item: "New Group<tab>Ctrl-F7", "Properties<tab>Alt + Enter".
_TAB_SHORTCUT = re.compile(r"\s*\t\s*(?:(?:Ctrl|Shift|Alt|Win)\s*[-+]\s*)*(?:F\d{1,2}|Enter|Space|Delete|Del|Esc|Tab|Ins|Home|End|[A-Z0-9])\s*$")
_ACCELERATOR_IN_BRACKETS = re.compile(r"\s*\(&\w\)")
_ACCELERATOR_BEFORE = re.compile(r"^&[A-Za-z0-9]\s+(?=[^\x00-\x7f])")
_ACCELERATOR = re.compile(r"&(?=\w)")
_MODIFIER = r"(?:Ctrl|Strg|Control|Shift|Umschalt|Alt|Win|Mayus|Mayús|Maiusc|Maj)"
_TRANSLATED_SHORTCUT = re.compile(
    r"(?:\s|[-–—:,])*[\[(]?(?:(?:" + _MODIFIER + r"\s*[-+]\s*)+[^\s\])]+|(?<![^\s\[(])F\d{1,2})[\])]?\s*$", re.I)


def americanise(text):
    """Respell the listed British words the American way, keeping their capitals."""
    def one(m):
        word = m.group(0)
        american = BRITISH_TO_AMERICAN.get(word.lower())
        if american is None:
            return word
        if word.isupper():
            return american.upper()
        if word[0].isupper():
            return american[0].upper() + american[1:]
        return american
    return _WORD.sub(one, text)


def tidy(text):
    """One form for things that are written in several ways: the ellipsis, runs of spaces."""
    text = unicodedata.normalize("NFC", text).replace("…", "...")
    return " ".join(text.split())


def strip_accelerators(text):
    """Remove the & marks of menu accelerators: "&Add", "追加(&A)", "&O 选项". "A & B" keeps its &."""
    text = _ACCELERATOR_IN_BRACKETS.sub("", text)
    text = _ACCELERATOR_BEFORE.sub("", text)
    text = text.replace("&&", "\0")
    text = _ACCELERATOR.sub("", text)
    return text.replace("\0", "&")


def split_tail(text):
    """Split off a trailing ellipsis or colon: ("Options", "...", marks). `marks` are direction marks after it."""
    end = len(text)
    while end and text[end - 1] in BIDI_MARKS:
        end -= 1
    marks = text[end:]
    body = text[:end].rstrip()
    for tail in ("...", "…"):
        if body.endswith(tail):
            return body[:-len(tail)].rstrip(" ."), "...", marks
    # White space before the colon belongs to it: French writes "Titre :", with a no-break space.
    m = re.search(r"\s*[:" + WIDE_COLON + "]$", body)
    if m and m.start() > 0:
        return body[:m.start()], body[m.start():], marks
    return body, "", marks


class Forms:
    """The forms of an English text that two strings are compared in, from exact to loose."""

    __slots__ = ("exact", "tidied", "undecorated", "stem", "folded", "had_shortcut")

    def __init__(self, text, from_ditto):
        if from_ditto:
            # Ditto's files spell a line break as the two characters \n.
            text = text.replace("\\n", "\n")
        self.exact = text.strip()
        self.tidied = tidy(americanise(text))
        self.had_shortcut = False
        undecorated = text
        if from_ditto:
            # Only Ditto's side is undecorated: an & in our own text is an ampersand.
            if _TAB_SHORTCUT.search(undecorated):
                undecorated = _TAB_SHORTCUT.sub("", undecorated)
                self.had_shortcut = True
            undecorated = strip_accelerators(undecorated)
        self.undecorated = tidy(americanise(undecorated))
        self.stem = split_tail(self.undecorated)[0]
        self.folded = self.stem.casefold()


# How an item's English text fits one of our strings.
RANKS = ["the same text", "the same but for spelling or the ellipsis", "the same without Ditto's & marks or shortcut",
         "the same but for a trailing ... or :", "the same but for capital letters"]
# Ranks 0 to 2 are the same words (what differs is how they are written down), so they count as
# equally good; a difference in the trailing punctuation is worse, one in capitals worse again.
TIERS = [0, 0, 0, 1, 2]


def first_letter_case(text):
    for ch in text:
        if ch.isalpha():
            return ch.isupper()
    return None


def rank(ours, theirs):
    if ours.exact == theirs.exact:
        return 0
    if ours.tidied == theirs.tidied:
        return 1
    if ours.tidied == theirs.undecorated:
        return 2
    if ours.stem == theirs.stem:
        return 3
    # Capitals: "Never Auto Delete" and "Never auto delete" are one label written by two
    # conventions. But a label is not the same thing as a word inside a sentence ("Clips" against
    # Ditto's "clips" in "imported 3 clips", which a translator may have inflected), so both
    # must start with a capital, or both without.
    if ours.folded == theirs.folded and first_letter_case(ours.stem) == first_letter_case(theirs.stem):
        return 4
    return None


def carry(item, their_forms, source):
    """The translation of `item` as it is written for our `source` string, or "" when there is none."""
    text = item.raw
    if their_forms.had_shortcut:
        if "\t" in text.strip():
            text = text.strip().split("\t", 1)[0]
        else:
            text = _TRANSLATED_SHORTCUT.sub("", " ".join(text.split()))
    # Ditto turns the two characters \n into a line break when it loads a file.
    text = text.replace("\\n", "\n")
    text = strip_accelerators(text)
    lines = [" ".join(line.split()) for line in text.split("\n")]
    text = unicodedata.normalize("NFC", "\n".join(lines)).strip()
    body, tail, marks = split_tail(text)
    our_tail = split_tail(tidy(source))[1]
    if our_tail == "...":
        body += "…"
    elif our_tail:
        # A colon: the translator's own (French puts a space before it, Chinese has a wide one).
        body += tail if tail and tail != "..." else our_tail
    text = (body + marks).strip()
    if not text.strip(BIDI_MARKS + " ") or any(ord(ch) < 32 and ch != "\n" for ch in text) or REPLACEMENT_CHARACTER in text:
        return ""
    return text


def section_position(section):
    return SECTION_ORDER.index(section) if section in SECTION_ORDER else len(SECTION_ORDER)


class Match:
    """What became of one of our strings in one language."""

    __slots__ = ("source", "value", "rank", "item", "others", "same_as_english", "withheld")

    def __init__(self, source):
        self.source = source
        self.value = ""
        self.rank = None
        self.item = None
        self.others = []          # other translations of equally good items, not taken
        self.same_as_english = False
        self.withheld = ""        # why a reader kept this translation out (tools/i18n/review.json)


class Review:
    """The decisions of tools/i18n/review.json: `withheld`, `not_from` and `same_as`."""

    def __init__(self, document=None):
        document = document or {}
        self.withheld = []   # (source, languages or None for all, reason)
        self.not_from = []   # (source, languages or None, section, id)
        self.same_as = {}    # source -> the English texts of Ditto's files that are the same text
        for entry in document.get("withheld", []):
            self.withheld.append((entry["source"], self._languages(entry), entry.get("reason", "")))
        for entry in document.get("not_from", []):
            section, item_id = entry["item"]
            self.not_from.append((entry["source"], self._languages(entry), section, str(item_id)))
        for entry in document.get("same_as", []):
            texts = entry["ditto"] if isinstance(entry["ditto"], list) else [entry["ditto"]]
            self.same_as.setdefault(entry["source"], []).extend(str(text) for text in texts)

    @staticmethod
    def _languages(entry):
        languages = entry.get("languages", "all")
        return None if languages == "all" else set(languages)

    def why_withheld(self, source, code):
        for entry_source, languages, reason in self.withheld:
            if entry_source == source and (languages is None or code in languages):
                return reason or "withheld"
        return ""

    def barred(self, source, code, item):
        for entry_source, languages, section, item_id in self.not_from:
            if entry_source == source and (languages is None or code in languages) and section == item.section and item_id == item.id:
                return True
        return False

    def sources(self):
        return set(entry[0] for entry in self.withheld) | set(entry[0] for entry in self.not_from) | set(self.same_as)


def load_review(path):
    if not os.path.exists(path):
        return Review()
    with open(path, encoding="utf-8") as f:
        return Review(json.load(f))


def match_strings(language_file, sources, loose_case=True, code="", review=None):
    """Find Ditto's translation for each of our source strings. Returns {source: Match}."""
    review = review or Review()
    by_folded = {}
    for position, item in enumerate(language_file.items):
        if not item.text or not item.english.strip():
            continue
        forms = Forms(item.english, True)
        by_folded.setdefault(forms.folded, []).append((position, item, forms))
    out = {}
    for source in sources:
        match = Match(source)
        out[source] = match
        ours = Forms(source, False)
        candidates = []
        for position, item, forms in by_folded.get(ours.folded, ()):
            r = rank(ours, forms)
            if r is None or (r == 4 and not loose_case) or review.barred(source, code, item):
                continue
            value = carry(item, forms, source)
            if value:
                candidates.append((r, section_position(item.section), position, value, item))
        # Texts of Ditto's files that a reader has said are this text (a misspelling in Ditto's
        # file, a full stop only one of the two has): they count as the same but for spelling.
        for text in review.same_as.get(source, ()):
            theirs = Forms(text, False)
            for position, item, forms in by_folded.get(theirs.folded, ()):
                r = rank(theirs, forms)
                if r is None or (r == 4 and not loose_case) or review.barred(source, code, item):
                    continue
                value = carry(item, forms, source)
                if value:
                    candidates.append((max(r, 1), section_position(item.section), position, value, item))
        if not candidates:
            continue
        best = min(TIERS[c[0]] for c in candidates)
        candidates = sorted(c for c in candidates if TIERS[c[0]] == best)
        # Of equally good items, take the translation most of them agree on; then the first
        # by section and place in the file.
        counts = {}
        for c in candidates:
            counts[c[3]] = counts.get(c[3], 0) + 1
        chosen = min(candidates, key=lambda c: (-counts[c[3]], c[1], c[2]))
        match.rank = chosen[0]
        match.item = chosen[4]
        match.others = sorted(set(c[3] for c in candidates if c[3] != chosen[3]))
        match.withheld = review.why_withheld(source, code)
        if match.withheld:
            continue
        if chosen[3] == source:
            match.same_as_english = True  # nothing to carry: the interface shows the English anyway
        else:
            match.value = chosen[3]
    return out


# ---- writing the catalogues ----------------------------------------------------------------------

def placeholders(text):
    return sorted(set(re.findall(r"\{([A-Za-z0-9_]+)\}", text)))


def build_catalogue(name, language_file, sources, ditto_version, loose_case=True, review=None):
    """The catalogue for one language file: (catalogue, matches)."""
    code, own_name, english_name, direction = LANGUAGES[name]
    matches = match_strings(language_file, sources, loose_case, code, review)
    strings = {}
    for source in sorted(sources, key=lambda s: (s.lower(), s)):
        value = matches[source].value
        # A translation must keep the placeholders of its source (none of Ditto's has any).
        if value and placeholders(value) == placeholders(source):
            strings[source] = value
        elif value:
            matches[source].value = ""
    attributes = language_file.attributes
    catalogue = {
        "language": {
            "code": code,
            "name": own_name,
            "english_name": english_name,
            "direction": direction,
            "translators": attributes.get("Author", ""),
            "notes": attributes.get("Notes", ""),
            "source": {
                "project": "Ditto",
                "version": ditto_version,
                "file": f"{name}.xml",
                "file_version": attributes.get("Version", ""),
                "licence": DITTO_LICENCE,
            },
        },
        "strings": strings,
    }
    return catalogue, matches


def spell_out_invisible(text):
    """JSON text with every invisible character written as an escape, so a reader of the file sees it.

    Persian needs the zero width non-joiner inside words, and some translators put marks that
    steer the direction of text at the ends of theirs: they are kept, and shown as \\u200c and so on.
    """
    out = []
    for ch in text:
        code = ord(ch)
        if unicodedata.category(ch) in ("Cf", "Zl", "Zp", "Co", "Cn") or code in (0xA0, 0x202F):
            if code > 0xFFFF:
                code -= 0x10000
                out.append("\\u%04x\\u%04x" % (0xD800 + (code >> 10), 0xDC00 + (code & 0x3FF)))
            else:
                out.append("\\u%04x" % code)
        else:
            out.append(ch)
    return "".join(out)


def catalogue_text(catalogue):
    return spell_out_invisible(json.dumps(catalogue, ensure_ascii=False, indent=2)) + "\n"


def load_machine(folder):
    """What was translated by machine, by language code: {code: {English: translation}}.

    A translation is text or, for a text that stands with a number, its forms by the plural
    categories of Unicode: {"few": "...", "other": "..."}.
    """
    found = {}
    for name in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
        if name.endswith(".json"):
            with open(os.path.join(folder, name), encoding="utf-8") as f:
                found[name[:-len(".json")]] = json.load(f)["strings"]
    return found


def machine_part(code, people, sources, machine):
    """What goes under "machine" in a catalogue: only strings the interface uses that nobody translated."""
    mine = machine.get(code, {})
    return {source: mine[source] for source in sorted(sources, key=lambda s: (s.lower(), s)) if source in mine and source not in people}


def index_text(catalogues, total):
    """ui/lang/index.json: the languages there are, for the list in the options."""
    languages = [dict(SOURCE_LANGUAGE, translated=total)]
    for catalogue in catalogues:
        info = catalogue["language"]
        languages.append({
            "code": info["code"], "name": info["name"], "english_name": info["english_name"], "direction": info["direction"],
            "translators": info["translators"], "translated": len(catalogue["strings"]), "machine": len(catalogue.get("machine", {})),
        })
    languages.sort(key=lambda entry: entry["english_name"])
    lines = ["{", '  "about": "The languages of Ditto-RS, with how many of its strings each one translates. Written by tools/i18n_convert.py: do not edit by hand.",',
             f'  "strings": {total},', '  "languages": [']
    lines += [f"    {json.dumps(entry, ensure_ascii=False)}{',' if k + 1 < len(languages) else ''}" for k, entry in enumerate(languages)]
    lines += ["  ]", "}"]
    return spell_out_invisible("\n".join(lines)) + "\n"


def load_sources(path):
    with open(path, encoding="utf-8") as f:
        document = json.load(f)
    return list(document["strings"])


def convert(folder, sources, ditto_version=DITTO_VERSION, loose_case=True, review=None, machine=None):
    """Read every language file of `folder`.

    Returns (files, report, details): the text of each file to write by name, lines about files
    that were skipped or are odd, and per language code (file name, LanguageFile, {source: Match}).
    """
    files = {}
    report = []
    catalogues = []
    details = {}
    review = review or Review()
    for source in sorted(review.sources() - set(sources)):
        report.append(f"note: {REVIEW_FILE} names {json.dumps(source, ensure_ascii=False)}, which the interface no longer uses")
    names = sorted(name[:-4] for name in os.listdir(folder) if name.lower().endswith(".xml"))
    if SOURCE_FILE not in names:
        report.append(f"note: {SOURCE_FILE}.xml is not in {folder}")
    for name in names:
        if name == SOURCE_FILE or name in LEFT_OUT:
            continue
        if name not in LANGUAGES:
            report.append(f"skipped: {name}.xml is not in the table of languages (LANGUAGES): add its code and names there")
            continue
        with open(os.path.join(folder, name + ".xml"), "rb") as f:
            language_file = read_language_file(f.read())
        for problem in language_file.problems:
            report.append(f"{name}.xml: {problem}")
        if name in MISREAD_FILES:
            read_as, written_in = MISREAD_FILES[name]
            changed = undo_misreading(language_file, read_as, written_in)
            report.append(f"note: {name}.xml: {changed} translation(s) read back as {written_in} (the file was converted as if it were {read_as})")
        if not language_file.attributes.get("Author", "").strip():
            report.append(f"{name}.xml: no Author to credit")
        catalogue, matches = build_catalogue(name, language_file, sources, ditto_version, loose_case, review)
        catalogue["machine"] = machine_part(catalogue["language"]["code"], catalogue["strings"], sources, machine or {})
        catalogues.append(catalogue)
        details[catalogue["language"]["code"]] = (name, language_file, matches)
        files[catalogue["language"]["code"] + ".json"] = catalogue_text(catalogue)
    files["index.json"] = index_text(catalogues, len(sources))
    return files, report, details


def coverage_table(details, total):
    """Per language: how many of our strings have a translation, and how the English text was matched."""
    lines = [f"{'code':8} {'language':24} {'translated':>10} {'of':>5} {'%':>5}   same text  spelling  & / shortcut  ... or :  capitals   same as English  several  withheld"]
    for code in sorted(details, key=lambda c: LANGUAGES[details[c][0]][2]):
        name, language_file, matches = details[code]
        taken = [m for m in matches.values() if m.value]
        by_rank = [sum(1 for m in taken if m.rank == r) for r in range(5)]
        same = sum(1 for m in matches.values() if m.same_as_english)
        several = sum(1 for m in taken if m.others)
        withheld = sum(1 for m in matches.values() if m.withheld)
        lines.append(f"{code:8} {LANGUAGES[name][2]:24} {len(taken):>10} {total:>5} {100 * len(taken) / max(1, total):>4.0f}%   "
                     f"{by_rank[0]:>9}  {by_rank[1]:>8}  {by_rank[2]:>12}  {by_rank[3]:>8}  {by_rank[4]:>8}   {same:>15}  {several:>7}  {withheld:>8}")
        if language_file.not_utf8:
            lines.append(f"{'':8} note: {language_file.not_utf8} value(s) of {name}.xml are not UTF-8 and were read as Windows-1252")
    return lines


def prune(out, sources, machine=None):
    """Without Ditto's files: take out of the catalogues in `out` what the interface no longer uses, and
    put in what was translated by machine since.

    Returns (files, removed): the text of each file to write by name, and what was taken out per
    catalogue. A string the interface has gained cannot be added this way: that needs Ditto's files.
    """
    files = {}
    removed = {}
    catalogues = []
    wanted = set(sources)
    for name in sorted(n for n in os.listdir(out) if n.endswith(".json") and n != "index.json"):
        with open(os.path.join(out, name), encoding="utf-8") as f:
            catalogue = json.load(f)
        gone = sorted(set(catalogue["strings"]) - wanted)
        if gone:
            removed[name] = gone
        kept = sorted(catalogue["strings"].items(), key=lambda entry: (entry[0].lower(), entry[0]))
        catalogue["strings"] = {source: value for source, value in kept if source in wanted}
        catalogue["machine"] = machine_part(catalogue["language"]["code"], catalogue["strings"], sources, machine or {})
        catalogues.append(catalogue)
        files[name] = catalogue_text(catalogue)
    files["index.json"] = index_text(catalogues, len(sources))
    return files, removed


def main(argv=None):
    here = os.path.dirname(os.path.abspath(__file__))
    parser = argparse.ArgumentParser(description="Turn Ditto's language files into the catalogues in ui/lang/.")
    parser.add_argument("folder", nargs="?", help="the folder with Ditto's language files (Debug/Language in its source)")
    parser.add_argument("--prune", action="store_true", help="without Ditto's files: only take out of the catalogues what the interface no longer uses")
    parser.add_argument("--ditto-version", default=DITTO_VERSION, help=f"the Ditto release the files are from (default: {DITTO_VERSION})")
    parser.add_argument("--root", default=os.path.join(here, ".."), help="the Ditto-RS repository (default: the one this tool is in)")
    parser.add_argument("--strings", help=f"the list of our strings (default: {STRINGS_FILE})")
    parser.add_argument("--review", help=f"a reader's decisions about single strings (default: {REVIEW_FILE})")
    parser.add_argument("--machine", help=f"what was translated by machine (default: {MACHINE_FOLDER})")
    parser.add_argument("--out", help=f"where the catalogues go (default: {CATALOGUE_FOLDER})")
    parser.add_argument("--loose-case", choices=["yes", "no"], default="yes", help="also match text that differs only in capital letters (default: yes)")
    parser.add_argument("--check", action="store_true", help="write nothing: fail when the catalogues on disk differ")
    parser.add_argument("--report", action="store_true", help="print the coverage of each language")
    parser.add_argument("--matches", metavar="CODE", help="print every string of one language with the item it came from")
    args = parser.parse_args(argv)
    root = os.path.abspath(args.root)
    sources = load_sources(args.strings or os.path.join(root, STRINGS_FILE))
    out = args.out or os.path.join(root, CATALOGUE_FOLDER)
    machine = load_machine(args.machine or os.path.join(root, MACHINE_FOLDER))
    if args.prune:
        files, removed = prune(out, sources, machine)
        for name, text in sorted(files.items()):
            with open(os.path.join(out, name), "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
        for name, gone in sorted(removed.items()):
            print(f"{name}: took out {', '.join(json.dumps(source, ensure_ascii=False) for source in gone)}")
        print(f"{sum(len(gone) for gone in removed.values())} entries taken out of {len(removed)} of {len(files) - 1} catalogues in {out}")
        return 0
    if not args.folder:
        parser.error("name the folder with Ditto's language files, or use --prune")
    review = load_review(args.review or os.path.join(root, REVIEW_FILE))
    files, report, details = convert(args.folder, sources, args.ditto_version, args.loose_case == "yes", review, machine)
    for line in report:
        print(line, file=sys.stderr)
    if args.report:
        print("\n".join(coverage_table(details, len(sources))))
    if args.matches:
        if args.matches not in details:
            print(f"no language {args.matches}", file=sys.stderr)
            return 1
        for source, match in sorted(details[args.matches][2].items(), key=lambda kv: (kv[0].lower(), kv[0])):
            if match.item is None:
                continue
            state = "withheld" if match.withheld else "same as English" if match.same_as_english else RANKS[match.rank]
            print(f"{json.dumps(source, ensure_ascii=False)} <- {match.item.section[6:]} {json.dumps(match.item.english, ensure_ascii=False)} "
                  f"{json.dumps(match.item.text, ensure_ascii=False)} [{state}] -> {json.dumps(match.value, ensure_ascii=False)}"
                  + (f" (not taken: {json.dumps(match.others, ensure_ascii=False)})" if match.others else ""))
    if args.check:
        stale = []
        for name, text in sorted(files.items()):
            path = os.path.join(out, name)
            try:
                with open(path, encoding="utf-8") as f:
                    if f.read() != text:
                        stale.append(name)
            except OSError:
                stale.append(name)
        on_disk = set(n for n in os.listdir(out) if n.endswith(".json")) if os.path.isdir(out) else set()
        stale += sorted(on_disk - set(files))
        if stale:
            print(f"out of date in {out}: {', '.join(stale)}", file=sys.stderr)
            return 1
        print(f"{len(files) - 1} catalogues in {out} are up to date")
        return 0
    os.makedirs(out, exist_ok=True)
    for name in sorted(n for n in os.listdir(out) if n.endswith(".json") and n not in files):
        os.remove(os.path.join(out, name))  # a language Ditto no longer has
    for name, text in sorted(files.items()):
        with open(os.path.join(out, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    print(f"{len(files) - 1} catalogues and index.json written to {out}")
    return 0


if __name__ == "__main__":
    # Windows gives a program its own code page for what it prints, and ends lines its own way.
    # The lists hold text in many scripts, so what is printed is UTF-8 with "\n" on every system.
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", newline="\n")
    sys.exit(main())
