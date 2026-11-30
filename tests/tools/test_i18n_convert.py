"""Tests of tools/i18n_convert.py, which turns Ditto's language files into our catalogues.

The files in fixtures/language are small language files made of lines of Ditto's own
(GPL-3.0), with what makes them hard to read: unescaped & marks, tabs, text between the items,
a byte order mark, one file in Windows-1252 and one converted wrongly.

Run: python3 -I -B -m unittest discover -s tests/tools -t tests/tools
(`node --test tests/ui/` runs them too, through tests/ui/tools.test.mjs.)
"""
import io
import json
import os
import random
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "tools"))
sys.dont_write_bytecode = True  # no __pycache__ beside the tools

import i18n_convert as convert  # noqa: E402

LANGUAGE = os.path.join(HERE, "fixtures", "language")
STRINGS = os.path.join(HERE, "fixtures", "strings.json")
REVIEW = os.path.join(HERE, "fixtures", "review.json")
MACHINE = os.path.join(HERE, "fixtures", "machine")

# Characters that cannot be seen have names here, so that none hides in a string below: the zero
# width non-joiner of Persian, the right-to-left mark and embedding, and the replacement character.
ZWNJ, RLM, RLE, REPLACEMENT = chr(0x200C), chr(0x200F), chr(0x202B), chr(0xFFFD)


def run(arguments):
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        status = convert.main(arguments)
    return status, out.getvalue(), err.getvalue()


def language_file(body, root='<Ditto_Language_File Version = "1" Author = "A" Notes = "N" LanguageCode = "xx">'):
    return convert.read_language_file(f'<?xml version="1.0" encoding="UTF-8"?>\n{root}\n{body}\n</Ditto_Language_File>\n'.encode("utf-8"))


def items(body):
    return [(i.section, i.english, i.id, i.text) for i in language_file(body).items]


def one_file(english, translation, section="Ditto_Right_Click_Menu", item_id="1"):
    return language_file(f'<{section}><Item English_Text = "{english}" ID = "{item_id}">{translation}</Item></{section}>')


def translated(source, english, translation, **options):
    """What our `source` string becomes when Ditto has `english` translated as `translation`."""
    return convert.match_strings(one_file(english, translation), [source], **options)[source].value


class ReadingLanguageFiles(unittest.TestCase):
    def test_items_are_read_with_their_section(self):
        got = items('<Ditto_Right_Click_Menu>\n\t<Item English_Text = "Groups" ID = "-1">Gruppen</Item>\n\t<Item English_Text="Help" ID="32842">Hilfe</Item>\n</Ditto_Right_Click_Menu>\n'
                    "<Ditto_Tray_Icon_Menu><Item English_Text = 'Exit' ID = '32772'>Beenden</Item></Ditto_Tray_Icon_Menu>")
        self.assertEqual(got, [("Ditto_Right_Click_Menu", "Groups", "-1", "Gruppen"), ("Ditto_Right_Click_Menu", "Help", "32842", "Hilfe"), ("Ditto_Tray_Icon_Menu", "Exit", "32772", "Beenden")])

    def test_the_root_names_the_translators(self):
        got = language_file("", root='<Ditto_Language_File Version = "3.24" Author = " Dick Schiferli " Notes = "based on &apos;German.xml&apos;" LanguageCode="ger">')
        self.assertEqual(got.attributes, {"Version": "3.24", "Author": "Dick Schiferli", "Notes": "based on 'German.xml'", "LanguageCode": "ger"})
        self.assertEqual(got.problems, [])

    def test_an_ampersand_is_text_unless_it_starts_an_entity(self):
        got = items('<S><Item English_Text = "&Add" ID = "1">&Přidat</Item><Item English_Text = "Fish &amp; chips" ID = "2">A &lt;b&gt; &#233; &#xE9; &quot;q&quot; &bogus; &#xZZ; &</Item></S>')
        self.assertEqual(got, [("S", "&Add", "1", "&Přidat"), ("S", "Fish & chips", "2", 'A <b> é é "q" &bogus; &#xZZ; &')])

    def test_text_between_items_and_comments_are_not_items(self):
        got = items('<S>\n//New strings added in 3.6 6-9-06\n<Item English_Text = "A" ID = "1">a</Item>\n<!-- <Item English_Text = "B" ID = "2">b</Item> -->\n stray <Item English_Text = "C" ID = "3">c</Item></S>\n//Added in 9-11-09')
        self.assertEqual([(english, text) for _s, english, _i, text in got], [("A", "a"), ("C", "c")])

    def test_white_space_is_condensed_but_a_tab_in_the_english_is_kept(self):
        got = language_file('<S><Item English_Text = "New Group\tCtrl-F7" ID = "1">\n\t  Nova   skupina\tCtrl-F7 \n</Item></S>').items[0]
        self.assertEqual(got.english, "New Group\tCtrl-F7")
        self.assertEqual(got.text, "Nova skupina Ctrl-F7")
        self.assertIn("\t", got.raw)

    def test_an_item_without_a_translation_is_empty(self):
        got = items('<S><Item English_Text = "A" ID = "1"></Item><Item English_Text = "B" ID = "2"/><Item English_Text = "C" ID = "3">   </Item><Item English_Text = "D" ID = "4"><b>bold</b></Item>'
                    '<Item English_Text = "E" ID = "5"><!-- first --> after a comment</Item><Item ID = "6">no English</Item></S>')
        self.assertEqual([text for _s, _e, _i, text in got], ["", "", "", "", "", "no English"])
        self.assertEqual(got[5][1], "")

    def test_a_file_that_is_not_utf8_is_read_as_windows_1252(self):
        raw = '<Ditto_Language_File Author = "RainrooM"><S><Item English_Text = "On copy play the sound" ID = "2045">Speel geluid af bij kopiëren</Item></S></Ditto_Language_File>'.encode("cp1252")
        got = convert.read_language_file(raw)
        self.assertEqual(got.items[0].text, "Speel geluid af bij kopiëren")
        self.assertEqual(got.not_utf8, 1)
        self.assertEqual(language_file("<S></S>").not_utf8, 0)

    def test_a_byte_order_mark_is_skipped(self):
        got = convert.read_language_file(b"\xef\xbb\xbf" + '<Ditto_Language_File Author = "Kiss Dénes"><S><Item English_Text = "A" ID = "1">Á</Item></S></Ditto_Language_File>'.encode("utf-8"))
        self.assertEqual((got.attributes["Author"], got.items[0].text, got.problems), ("Kiss Dénes", "Á", []))

    def test_text_converted_with_the_wrong_code_page_is_turned_back(self):
        got = language_file('<S><Item English_Text = "General" ID = "1">Opæenito</Item><Item English_Text = "Hot Key" ID = "2">Tipkovnièke kratice</Item>'
                            '<Item English_Text = "Delete" ID = "3">Briši</Item><Item English_Text = "Real" ID = "4">Općenito æ</Item></S>')
        self.assertEqual(convert.undo_misreading(got, "cp1252", "cp1250"), 2)
        # A value that already holds a real ć cannot have been misread, and stays.
        self.assertEqual([i.text for i in got.items], ["Općenito", "Tipkovničke kratice", "Briši", "Općenito æ"])

    def test_what_is_not_a_language_file_is_reported_and_never_raises(self):
        for raw in [b"", b"plain text", b"<html><body>hello</body></html>", b"<Ditto_Language_File", b"<Ditto_Language_File><S><Item English_Text = \"A", b"\xff\xfe\x00<", b"<<<<>>>>", b"</S></S>",
                    b"<Ditto_Language_File><S><Item English_Text = 'A' ID = 1>x</Item></S>", b"<a><b><c><d><Item English_Text='deep' ID='1'>x</Item></d></c></b></a>"]:
            got = convert.read_language_file(raw)
            self.assertIsInstance(got.items, list, raw)
        self.assertTrue(convert.read_language_file(b"plain text").problems)
        self.assertTrue(convert.read_language_file(b"<html></html>").problems)
        self.assertEqual(convert.read_language_file(b"<a><b><c><d><Item English_Text='deep' ID='1'>x</Item></d></c></b></a>").items, [])
        huge = convert.read_language_file(b"<Ditto_Language_File>" + b"x" * (convert.MAX_FILE_BYTES + 1))
        self.assertEqual((huge.items, len(huge.problems)), ([], 1))

    def test_random_bytes_never_raise_or_hang(self):
        rng = random.Random(20261130)
        pieces = [b"<", b">", b"</", b"/>", b"<!--", b"-->", b"<?", b"?>", b"Item", b" English_Text = \"", b"\"", b"'", b" ID=", b"&", b"&amp;", b"&#x", b";", b"\t", b"\n", b"x", b"\xeb", b"\xc3\xa9", b"Ditto_Language_File", b"\\n", b"="]
        for _ in range(500):
            raw = b"".join(rng.choice(pieces) for _ in range(rng.randrange(0, 60)))
            got = convert.read_language_file(raw)
            convert.match_strings(got, ["Groups", "Options…"])


class ComparingEnglish(unittest.TestCase):
    def test_british_spelling_is_matched_with_american(self):
        self.assertEqual(convert.americanise("Capitalise Case, Centre of Screen, Typoglycaemia, COLOUR, grey"), "Capitalize Case, Center of Screen, Typoglycemia, COLOR, gray")
        # Whole words only, and only the words in the list.
        self.assertEqual(convert.americanise("Advise, Otherwise, Precise, Exercise, Centred, centrepiece"), "Advise, Otherwise, Precise, Exercise, Centered, centrepiece")

    def test_accelerator_marks_are_removed(self):
        cases = {"&Add": "Add", "Save &As...": "Save As...", "追加(&A)": "追加", "ヘルプ (ウェブ)(&H)...": "ヘルプ (ウェブ)...",
                 "&O 选项...": "选项...", "MD&5:": "MD5:", "Fish & chips": "Fish & chips", "A && B": "A & B", "Älä koskaa&n poista": "Älä koskaan poista",
                 "&הוסף": "הוסף", "&Ta bort": "Ta bort", "R&D &": "RD &", "": ""}
        for text, plain in cases.items():
            self.assertEqual(convert.strip_accelerators(text), plain, text)

    def test_a_trailing_ellipsis_or_colon_is_split_off(self):
        cases = {"Options...": ("Options", "...", ""), "Options…": ("Options", "...", ""), "Options ...": ("Options", "...", ""), "Search in:": ("Search in", ":", ""),
                 "Titre :": ("Titre", " :", ""), "标题：": ("标题", "：", ""), "Plain": ("Plain", "", ""), "a: b": ("a: b", "", ""), ":": (":", "", ""),
                 "گزینه..." + RLM: ("گزینه", "...", RLM), "End.": ("End.", "", ""), "": ("", "", "")}
        for text, parts in cases.items():
            self.assertEqual(convert.split_tail(text), parts, text)

    def test_how_well_two_english_texts_fit(self):
        def fit(ours, theirs):
            return convert.rank(convert.Forms(ours, False), convert.Forms(theirs, True))

        self.assertEqual(fit("Groups", "Groups"), 0)
        self.assertEqual(fit("Groups", " Groups "), 0)
        self.assertEqual(fit("Options…", "Options..."), 1)
        self.assertEqual(fit("Capitalise Case", "Capitalize Case"), 1)
        self.assertEqual(fit("Line one\nline two", "Line one\\nline two"), 0)
        self.assertEqual(fit("View Full Description", "View Full Description\tF3"), 2)
        self.assertEqual(fit("Never Auto Delete", "&Never Auto Delete"), 2)
        self.assertEqual(fit("Properties", "Properties\tAlt + Enter"), 2)
        self.assertEqual(fit("New Group…", "New Group\tCtrl-F7"), 3)
        self.assertEqual(fit("Properties…", "Properties"), 3)
        self.assertEqual(fit("Options", "Options..."), 3)
        self.assertEqual(fit("Search in:", "Search in"), 3)
        self.assertEqual(fit("Never auto delete", "Never Auto Delete"), 4)
        self.assertEqual(fit("Connect To Clipboard", "Connect to Clipboard"), 4)
        self.assertEqual(fit("Centre of screen…", "&Center Of Screen"), 4)
        # A label and a word inside a sentence are not the same thing.
        self.assertIsNone(fit("Clips", "clips"))
        self.assertIsNone(fit("days", "Days"))
        # Different words are different, however close.
        for ours, theirs in [("New Group From Selection", "New Group Selection"), ("Delete", "Delete Entry"), ("Group", "Groups"), ("Exit Ditto-RS", "Exit"), ("Paste", "Pastes"),
                             ("Show thumbnails for images", "Show Thumbnails"), ("Fish & chips", "Fish chips"), ("Unable to do it.\tDAO", "Unable to do it. DAO x")]:
            self.assertIsNone(fit(ours, theirs), (ours, theirs))
        # Only Ditto's side is undecorated: an & in our own text is an ampersand.
        self.assertIsNone(fit("&Add", "Add"))
        self.assertEqual(fit("Time & language", "Time & language"), 0)
        # A tab that is not followed by a shortcut is part of the text.
        self.assertEqual(convert.Forms("Unable to initialize.\tDAO will now be installed.", True).had_shortcut, False)


class CarryingTranslations(unittest.TestCase):
    def test_the_translation_is_taken_as_it_is(self):
        self.assertEqual(translated("Groups", "Groups", "Gruppen"), "Gruppen")
        self.assertEqual(translated("Slugify", "Slugify", "Verlangsamen"), "Verlangsamen")  # as Ditto has it, right or wrong

    def test_no_translation_no_entry(self):
        self.assertEqual(translated("Groups", "Groups", ""), "")
        self.assertEqual(translated("Groups", "Groups", "   "), "")
        self.assertEqual(translated("Groups", "Group", "Gruppe"), "")
        self.assertEqual(translated("Something of ours", "Groups", "Gruppen"), "")

    def test_accelerators_are_dropped(self):
        self.assertEqual(translated("Never Auto Delete", "&Never Auto Delete", "&Nikdy automaticky nemazat"), "Nikdy automaticky nemazat")
        self.assertEqual(translated("Groups", "Groups", "グループ(&G)"), "グループ")
        self.assertEqual(translated("Help", "Help", "&H 帮助"), "帮助")

    def test_a_shortcut_after_the_translation_is_dropped(self):
        english = "Paste Plain Text Only\tShift-Enter"
        for with_shortcut, without in [("Als einfachen Text einfügen", "Als einfachen Text einfügen"), ("Prilepi samo golo besedilo Shift-Enter", "Prilepi samo golo besedilo"),
                                       ("Indsæt ren tekst: Shift-Enter", "Indsæt ren tekst"), ("Lipește ca Text Simplu [Shift-Enter]", "Lipește ca Text Simplu"),
                                       ("Incolla solo testo semplice (Maiusc-Invio)", "Incolla solo testo semplice"), ("Pegar Solo Texto Plano -- Mayus-Intro", "Pegar Solo Texto Plano"),
                                       ("Yalnız Düz Metin Yapıştır - Shift-Enter", "Yalnız Düz Metin Yapıştır"), ("Csak szöveg Shift+Enter", "Csak szöveg"),
                                       ("僅貼上純文字\tShift-Enter", "僅貼上純文字")]:
            self.assertEqual(translated("Paste Plain Text Only", english, with_shortcut), without, with_shortcut)
        self.assertEqual(translated("View Full Description", "View Full Description\tF3", "הצג תיאור מלא -- F3"), "הצג תיאור מלא")
        self.assertEqual(translated("New Group", "New Group\tCtrl-F7", "Új csoport CTRL+F7"), "Új csoport")
        self.assertEqual(translated("New Group", "New Group\tCtrl-F7", "Uusi ryhmä Ctrl-välilyönti"), "Uusi ryhmä")
        # Only where Ditto's English had a shortcut: elsewhere the same words are part of the text.
        self.assertEqual(translated("Hot key", "Hot Key", "Tecla Ctrl-F7"), "Tecla Ctrl-F7")
        self.assertEqual(translated("Function key", "Function key", "Taste F3"), "Taste F3")

    def test_our_own_ellipsis_and_colon_are_put_back(self):
        self.assertEqual(translated("Options…", "Options...", "Optionen..."), "Optionen…")
        self.assertEqual(translated("Options…", "Options...", "Optionen"), "Optionen…")
        self.assertEqual(translated("Properties…", "Properties", "Eigenschaften"), "Eigenschaften…")
        self.assertEqual(translated("New Group…", "New Group\tCtrl-F7", "グループ作成(&N)..."), "グループ作成…")
        self.assertEqual(translated("New Group", "New Group\tCtrl-F7", "グループ作成(&N)..."), "グループ作成")
        self.assertEqual(translated("Options", "Options...", "Optionen..."), "Optionen")
        self.assertEqual(translated("Selected format MD5", "Selected format MD5", "選択した形式のMD&5:"), "選択した形式のMD5")
        # A colon stays the translator's own: French puts a space before it, Chinese has a wide one.
        self.assertEqual(translated("Search in:", "Search in:", "Rechercher dans :"), "Rechercher dans :")
        self.assertEqual(translated("Search in:", "Search in:", "搜索："), "搜索：")
        self.assertEqual(translated("Search in:", "Search in", "Suchen in"), "Suchen in:")
        # Marks that steer the direction of text stay where the translator put them.
        self.assertEqual(translated("Options…", "Options...", f"گزینه{ZWNJ}ها...{RLM}"), f"گزینه{ZWNJ}ها…{RLM}")
        self.assertEqual(translated("View Full Description", "View Full Description\tF3", RLE + "نمایش کامل"), RLE + "نمایش کامل")

    def test_line_breaks_written_as_backslash_n_become_line_breaks(self):
        self.assertEqual(translated("One\n\nTwo?", "One\\n\\nTwo?", "Eins \\n\\n Zwei?"), "Eins\n\nZwei?")

    def test_a_translation_that_says_the_same_as_the_english_is_not_carried(self):
        match = convert.match_strings(one_file("CamelCase", "CamelCase"), ["CamelCase"])["CamelCase"]
        self.assertEqual((match.value, match.same_as_english), ("", True))
        self.assertEqual(translated("Options…", "Options...", "Options"), "")

    def test_text_that_cannot_be_shown_is_not_carried(self):
        self.assertEqual(translated("Groups", "Groups", "Grup" + REPLACEMENT + "pen"), "")
        self.assertEqual(translated("Groups", "Groups", "&#7;Gruppen"), "")
        self.assertEqual(translated("Groups", "Groups", RLM), "")

    def test_capitals_can_be_made_to_count(self):
        self.assertEqual(translated("Never auto delete", "Never Auto Delete", "Nie löschen"), "Nie löschen")
        self.assertEqual(translated("Never auto delete", "Never Auto Delete", "Nie löschen", loose_case=False), "")
        self.assertEqual(translated("Never Auto Delete", "Never Auto Delete", "Nie löschen", loose_case=False), "Nie löschen")

    def test_a_translation_must_keep_the_placeholders(self):
        catalogue, _matches = convert.build_catalogue("Deutsch", one_file("Delete {count} clips?", "Clips löschen?"), ["Delete {count} clips?"], "1.0")
        self.assertEqual(catalogue["strings"], {})
        catalogue, _matches = convert.build_catalogue("Deutsch", one_file("Delete {count} clips?", "{count} Clips löschen?"), ["Delete {count} clips?"], "1.0")
        self.assertEqual(catalogue["strings"], {"Delete {count} clips?": "{count} Clips löschen?"})


class ChoosingBetweenItems(unittest.TestCase):
    def file(self, *entries):
        body = "".join(f'<{section}><Item English_Text = "{english}" ID = "{item_id}">{text}</Item></{section}>' for section, english, item_id, text in entries)
        return language_file(body)

    def chosen(self, source, *entries, **options):
        match = convert.match_strings(self.file(*entries), [source], **options)[source]
        return match.value, match.others

    def test_the_same_words_beat_other_punctuation_and_other_capitals(self):
        entries = [("Ditto_Tray_Icon_Menu", "Options", "1", "Einstellungen"), ("Ditto_Right_Click_Menu", "Options...", "2", "Optionen..."), ("Ditto_String_Table", "options...", "3", "optionen")]
        self.assertEqual(self.chosen("Options…", *entries), ("Optionen…", []))
        self.assertEqual(self.chosen("Options", *entries), ("Einstellungen", []))

    def test_most_agree_then_menus_first_then_the_order_of_the_file(self):
        delete = [("Ditto_Options_Supported_Types", "Delete", "1016", "Entfernen"), ("Ditto_Clip_Properties", "Delete", "1021", "Löschen"), ("Ditto_DeleteClipData", "Delete", "2118", "Löschen")]
        self.assertEqual(self.chosen("Delete", *delete), ("Löschen", ["Entfernen"]))
        # One each: the menu's wording, though the keyboard list has the very same English text.
        view = [("Ditto_Options_Quick_Paste_Keyboard", "View Full Description", "1", "Komplette Beschreibung anzeigen"), ("Ditto_Right_Click_Menu", "View Full Description\tF3", "32793", "Vorschau anzeigen")]
        self.assertEqual(self.chosen("View Full Description", *view), ("Vorschau anzeigen", ["Komplette Beschreibung anzeigen"]))
        same_section = [("Ditto_DeleteClipData", "Title", "1042", "First"), ("Ditto_DeleteClipData", "Title", "Title", "Second")]
        self.assertEqual(self.chosen("Title", *same_section), ("First", ["Second"]))
        unknown_sections = [("Ditto_Some_New_Section", "Title", "1", "From a new section"), ("Ditto_DeleteClipData", "Title", "2", "From a known one")]
        self.assertEqual(self.chosen("Title", *unknown_sections)[0], "From a known one")

    def test_a_reader_can_bar_an_item_or_withhold_a_string(self):
        entries = [("Ditto_DeleteClipData", "Title", "1042", "Текст"), ("Ditto_DeleteClipData", "Title", "Title", "Заголовок")]
        review = convert.Review({"not_from": [{"source": "Title", "languages": ["uk"], "item": ["Ditto_DeleteClipData", 1042], "reason": "r"}],
                                 "withheld": [{"source": "Yes", "languages": "all", "reason": "no No"}, {"source": "Save", "languages": ["de"], "reason": "r"}]})
        self.assertEqual(self.chosen("Title", *entries, code="uk", review=review), ("Заголовок", []))
        self.assertEqual(self.chosen("Title", *entries, code="cs", review=review)[0], "Текст")
        yes = convert.match_strings(one_file("Yes", "Ja"), ["Yes"], code="de", review=review)["Yes"]
        self.assertEqual((yes.value, yes.withheld), ("", "no No"))
        self.assertEqual(convert.match_strings(one_file("Save", "Eintrag speichern"), ["Save"], code="de", review=review)["Save"].value, "")
        self.assertEqual(convert.match_strings(one_file("Save", "Enregistrer"), ["Save"], code="fr", review=review)["Save"].value, "Enregistrer")
        self.assertEqual(review.sources(), {"Title", "Yes", "Save"})
        self.assertEqual(convert.Review().sources(), set())

    def test_a_reader_can_say_that_a_text_of_dittos_is_the_same_as_ours(self):
        # Ditto's file misspells the label; ours does not, and is not changed for it.
        ours, dittos = "Names separated by commas", "Names seperated by commas"
        self.assertEqual(translated(ours, dittos, "Namen, durch Kommas getrennt"), "")
        review = convert.Review({"same_as": [{"source": ours, "ditto": dittos, "reason": "a misspelling"}]})
        match = convert.match_strings(one_file(dittos, "Namen, durch Kommas getrennt"), [ours], review=review)[ours]
        self.assertEqual((match.value, convert.RANKS[match.rank]), ("Namen, durch Kommas getrennt", "the same but for spelling or the ellipsis"))
        # A full stop that only ours has: the translation is carried as its translator wrote it.
        sentence = "Enter passwords separated by commas."
        review = convert.Review({"same_as": [{"source": sentence, "ditto": [sentence[:-1], "An older wording"], "reason": "no full stop"}]})
        self.assertEqual(convert.match_strings(one_file(sentence[:-1], "Passwörter eingeben"), [sentence], review=review)[sentence].value, "Passwörter eingeben")
        # Ditto's marks and shortcuts are set aside as ever, and the other decisions still hold.
        self.assertEqual(convert.match_strings(one_file("&" + sentence[:-1], "&Passwörter eingeben"), [sentence], review=review)[sentence].value, "Passwörter eingeben")
        barred = convert.Review({"same_as": [{"source": ours, "ditto": dittos, "reason": "r"}], "withheld": [{"source": ours, "languages": ["de"], "reason": "w"}]})
        self.assertEqual(convert.match_strings(one_file(dittos, "x"), [ours], code="de", review=barred)[ours].value, "")
        self.assertEqual(convert.match_strings(one_file(dittos, "x"), [ours], code="fr", review=barred)[ours].value, "x")
        # It is a decision about our string like the others: it is said when the string is gone.
        self.assertEqual(review.sources(), {sentence})
        # A text that is no text of Ditto's changes nothing.
        nothing = convert.Review({"same_as": [{"source": ours, "ditto": "Not in the file", "reason": "r"}]})
        self.assertEqual(convert.match_strings(one_file(dittos, "x"), [ours], review=nothing)[ours].value, "")


class WholeFolder(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.sources = convert.load_sources(STRINGS)
        cls.files, cls.report, cls.details = convert.convert(LANGUAGE, cls.sources, "9.9.9.0", review=convert.load_review(REVIEW))
        cls.catalogues = {name[:-5]: json.loads(text) for name, text in cls.files.items() if name != "index.json"}

    def strings(self, code):
        return self.catalogues[code]["strings"]

    def test_one_catalogue_for_each_language_file_but_english(self):
        self.assertEqual(sorted(self.catalogues), ["cs", "da", "de", "fa", "hr", "hu", "ja", "nl", "ro", "sl", "uk", "zh-Hans"])
        self.assertNotIn("en.json", self.files)

    def test_a_file_without_a_code_in_the_table_is_skipped_and_said(self):
        self.assertIn("skipped: Klingon.xml is not in the table of languages (LANGUAGES): add its code and names there", self.report)

    def test_the_language_and_its_translators_are_recorded(self):
        self.assertEqual(self.catalogues["de"]["language"], {
            "code": "de", "name": "Deutsch", "english_name": "German", "direction": "ltr", "translators": "Dick Schiferli",
            "notes": "13.12.2023, based on 28.11.2019. Initially based on 'German.xml' by Guido Schroeder (11.01.2012) and Stephan Jaeger",
            "source": {"project": "Ditto", "version": "9.9.9.0", "file": "Deutsch.xml", "file_version": "3.24", "licence": "GPL-3.0"},
        })
        self.assertEqual(self.catalogues["fa"]["language"]["direction"], "rtl")
        self.assertEqual(self.catalogues["fa"]["language"]["translators"], "[ iriman *at* chmail * ir ]")
        self.assertEqual(self.catalogues["zh-Hans"]["language"]["name"], "简体中文")
        self.assertEqual(self.catalogues["uk"]["language"]["source"]["file"], "Ukrainian.xml")  # a file that names no LanguageCode

    def test_german(self):
        self.assertEqual(self.strings("de"), {
            "Cancel": "Abbrechen",
            "Capitalise Case": "Erster Buchstabe Groß",
            "Delete": "Löschen",
            "Exit": "Beenden",
            "General": "Allgemein",
            "Global hot keys": "Globale Tastenkürzel",
            "Groups": "Gruppen",
            "Help": "Hilfe",
            "Hot key": "Tastenkürzel",
            "Maximum number of saved copies": "Maximal gespeicherte Einträge",
            "Never Auto Delete": "Nie löschen",
            "Never auto delete": "Nie löschen",
            "New Group": "Gruppe anlegen",
            "New Group…": "Gruppe anlegen…",
            "Options…": "Optionen…",
            "Paste Plain Text Only": "Als einfachen Text einfügen",
            "Properties…": "Eigenschaften…",
            "Slugify": "Verlangsamen",
            "This will remove all Copy Entries!\n\nContinue?": "Sollen wirklich alle Einträge gelöscht werden?",
            "Updates available for Ditto.\nVisit ditto-cp.sourceforge.net for details\n\nRunning Version": "Neue Version von Ditto verfügbar\nDetails unter ditto-cp.sourceforge.net\n\nAktuell installierte Version",
            "View Full Description": "Vorschau anzeigen",
        })
        # Left out: "CamelCase" (the same in German), "Clips" and "days" (Ditto has the words
        # inside sentences), "Save" and "Yes" (withheld by a reader), and what Ditto does not have.
        matches = self.details["de"][2]
        self.assertTrue(matches["CamelCase"].same_as_english)
        self.assertEqual(matches["Yes"].withheld, 'there is no "No" to go with it')
        self.assertIsNone(matches["Clips"].item)
        self.assertIsNone(matches["Delete {count} clips?"].item)

    def test_the_other_languages(self):
        self.assertEqual(self.strings("cs"), {"Add": "Přidat", "Cancel": "Storno", "Delete": "Smazat", "Never Auto Delete": "Nikdy automaticky nemazat", "Never auto delete": "Nikdy automaticky nemazat"})
        self.assertEqual(self.strings("ja"), {"Description": "説明", "Groups": "グループ", "Help": "ヘルプ (ウェブ)", "New Group": "グループ作成",
                                              "New Group…": "グループ作成…", "Options…": "オプション…", "Selected format MD5": "選択した形式のMD5"})
        self.assertEqual(self.strings("zh-Hans"), {"Groups": "组", "Help": "帮助", "Options…": "选项…"})
        self.assertEqual(self.strings("da"), {"New Group": "Ny gruppe", "New Group…": "Ny gruppe…", "Paste Plain Text Only": "Indsæt ren tekst", "View Full Description": "Vis hele indholdet"})
        self.assertEqual(self.strings("sl"), {"New Group": "Nova skupina", "New Group…": "Nova skupina…", "Paste Plain Text Only": "Prilepi samo golo besedilo"})
        self.assertEqual(self.strings("ro"), {"New Group": "Grup Nou", "New Group…": "Grup Nou…", "Paste Plain Text Only": "Lipește ca Text Simplu", "View Full Description": "Vezi Eticheta Clipului"})
        self.assertEqual(self.strings("fa"), {"Groups": f"گروه{ZWNJ}ها", "Options…": f"گزینه{ZWNJ}ها…{RLM}", "View Full Description": RLE + "نمایش کامل توضیحات"})
        self.assertEqual(self.strings("uk"), {"Pastes": "Вставок", "Title": "Заголовок"})
        self.assertEqual(self.strings("hu"), {"General": "Általános"})

    def test_a_file_in_another_encoding_is_read_and_noted(self):
        self.assertEqual(self.strings("nl"), {"General": "Algemeen", "On copy play the sound": "Speel geluid af bij kopiëren"})
        self.assertEqual(self.details["nl"][1].not_utf8, 1)
        self.assertTrue(any("Dutch.xml are not UTF-8" in line for line in convert.coverage_table(self.details, len(self.sources))))

    def test_croatian_is_turned_back_from_its_wrong_conversion(self):
        self.assertEqual(self.strings("hr"), {"Connect To Clipboard": "Spoji s međuspremnikom", "Delete": "Briši", "General": "Općenito", "Hot key": "Tipkovničke kratice"})
        self.assertTrue(any(line.startswith("note: Croatian.xml: 3 translation(s) read back as cp1250") for line in self.report))

    def test_every_catalogue_holds_only_our_strings_in_order(self):
        for code, catalogue in self.catalogues.items():
            keys = list(catalogue["strings"])
            self.assertEqual(keys, sorted(keys, key=lambda s: (s.lower(), s)), code)
            self.assertTrue(set(keys) <= set(self.sources), code)
            for source, value in catalogue["strings"].items():
                self.assertTrue(value.strip() and value != source and "&" not in value and "\t" not in value, (code, source, value))

    def test_the_list_of_languages(self):
        index = json.loads(self.files["index.json"])
        self.assertEqual(index["strings"], len(self.sources))
        self.assertEqual([entry["code"] for entry in index["languages"]], ["zh-Hans", "hr", "cs", "da", "nl", "en", "de", "hu", "ja", "fa", "ro", "sl", "uk"])
        self.assertEqual(index["languages"][5], {"code": "en", "name": "English", "english_name": "English", "direction": "ltr", "translated": len(self.sources)})
        self.assertEqual(index["languages"][6], {"code": "de", "name": "Deutsch", "english_name": "German", "direction": "ltr", "translators": "Dick Schiferli", "translated": 21, "machine": 0})
        self.assertEqual(index["languages"][9]["direction"], "rtl")

    def test_the_coverage_table_counts_each_language(self):
        table = convert.coverage_table(self.details, len(self.sources))
        german = next(line for line in table if line.startswith("de "))
        self.assertEqual(german.split()[:5], ["de", "German", "21", "35", "60%"])
        self.assertEqual(german.split()[-3:], ["1", "7", "2"])  # same as English, several candidates, withheld

    def test_running_twice_gives_the_same_files(self):
        again, _report, _details = convert.convert(LANGUAGE, self.sources, "9.9.9.0", review=convert.load_review(REVIEW))
        self.assertEqual(again, self.files)
        for text in self.files.values():
            self.assertTrue(text.endswith("}\n"))
            json.loads(text)

    def test_invisible_characters_are_spelt_out_in_the_files(self):
        persian = self.files["fa.json"]
        self.assertEqual(persian.count("\\u200c"), 2)
        self.assertEqual(persian.count("\\u200f"), 1)
        self.assertEqual(persian.count("\\u202b"), 1)
        for name, text in self.files.items():
            self.assertFalse(any(ch in text for ch in (ZWNJ, RLM, RLE, chr(0xA0), chr(0x202F))), name)
        # Read back, they are the characters again.
        self.assertEqual(json.loads(persian)["strings"]["Groups"], f"گروه{ZWNJ}ها")
        self.assertEqual(convert.spell_out_invisible("a" + chr(0xA0) + "b" + chr(0xE0001) + "c"), "a\\u00a0b\\udb40\\udc01c")
        self.assertEqual(json.loads('"' + convert.spell_out_invisible("x" + chr(0xE0001)) + '"'), "x" + chr(0xE0001))
        self.assertEqual(convert.spell_out_invisible("Größe 日本語 …"), "Größe 日本語 …")

    def test_a_decision_about_a_string_that_is_gone_is_said(self):
        review = convert.Review({"withheld": [{"source": "No longer there", "languages": "all", "reason": "r"}]})
        _files, report, _details = convert.convert(LANGUAGE, self.sources, review=review)
        self.assertTrue(any('"No longer there"' in line and "no longer uses" in line for line in report))


class MachineTranslations(unittest.TestCase):
    """What nobody translated for Ditto comes from tools/i18n/machine, and is kept apart."""

    @classmethod
    def setUpClass(cls):
        cls.sources = convert.load_sources(STRINGS)
        cls.machine = convert.load_machine(MACHINE)
        cls.review = convert.load_review(REVIEW)
        cls.files, _report, _details = convert.convert(LANGUAGE, cls.sources, "9.9.9.0", review=cls.review, machine=cls.machine)
        cls.catalogues = {name[:-5]: json.loads(text) for name, text in cls.files.items() if name != "index.json"}

    def test_they_never_take_the_place_of_what_a_person_wrote(self):
        german = self.catalogues["de"]
        self.assertEqual(german["strings"]["Groups"], "Gruppen")
        self.assertNotIn("Groups", german["machine"])
        self.assertEqual(list(german), ["language", "strings", "machine"])
        # What people wrote is the same with and without a machine's help.
        without, _report, _details = convert.convert(LANGUAGE, self.sources, "9.9.9.0", review=self.review)
        for code, catalogue in self.catalogues.items():
            self.assertEqual(catalogue["strings"], json.loads(without[code + ".json"])["strings"], code)
            self.assertEqual(json.loads(without[code + ".json"])["machine"], {}, code)

    def test_only_strings_of_the_interface_are_carried_in_order(self):
        # "No longer a string" is dropped, "Clips" stays although German writes it as English does.
        self.assertEqual(list(self.catalogues["de"]["machine"].items()), [("Clips", "Clips"), ("days", "Tage"), ("Yes", "Ja")])

    def test_what_a_reader_withheld_may_be_translated_by_machine(self):
        self.assertNotIn("Yes", self.catalogues["de"]["strings"])
        self.assertEqual(self.catalogues["de"]["machine"]["Yes"], "Ja")

    def test_the_forms_of_a_counted_text_are_carried_as_they_are(self):
        self.assertEqual(self.catalogues["cs"]["machine"]["Delete {count} clips?"], {"few": "Smazat {count} klipy?", "other": "Smazat {count} klipů?"})

    def test_invisible_characters_are_spelt_out_there_too(self):
        self.assertIn("\\u200c", self.files["fa.json"].split('"machine"')[1])
        self.assertEqual(self.catalogues["fa"]["machine"]["Add"], f"افزودن{ZWNJ}ها")

    def test_a_language_without_a_file_has_none_and_a_file_without_a_language_is_not_used(self):
        self.assertEqual(self.catalogues["ja"]["machine"], {})
        self.assertIn("xx", self.machine)
        self.assertNotIn("xx", self.catalogues)
        self.assertEqual(convert.load_machine(os.path.join(HERE, "no such folder")), {})

    def test_the_list_of_languages_counts_them_apart(self):
        languages = {entry["code"]: entry for entry in json.loads(self.files["index.json"])["languages"]}
        self.assertEqual((languages["de"]["translated"], languages["de"]["machine"]), (21, 3))
        self.assertEqual((languages["cs"]["translated"], languages["cs"]["machine"]), (5, 2))
        self.assertEqual((languages["ja"]["translated"], languages["ja"]["machine"]), (7, 0))
        self.assertNotIn("machine", languages["en"])

    def test_they_can_be_put_in_without_dittos_files(self):
        with tempfile.TemporaryDirectory() as out:
            for name, text in convert.convert(LANGUAGE, self.sources, "9.9.9.0", review=self.review)[0].items():
                with open(os.path.join(out, name), "w", encoding="utf-8", newline="\n") as f:
                    f.write(text)
            files, removed = convert.prune(out, self.sources, self.machine)
        self.assertEqual(removed, {})
        self.assertEqual(files, self.files)


class LeftOut(unittest.TestCase):
    def test_russian_is_passed_over_in_silence(self):
        self.assertNotIn("Russian", convert.LANGUAGES)
        with tempfile.TemporaryDirectory() as folder:
            for name in ("Czech", "English"):
                source = os.path.join(LANGUAGE, name + ".xml")
                if os.path.exists(source):
                    shutil.copy(source, folder)
            shutil.copy(os.path.join(LANGUAGE, "Czech.xml"), os.path.join(folder, "Russian.xml"))
            files, report, _details = convert.convert(folder, convert.load_sources(STRINGS))
        self.assertEqual(sorted(files), ["cs.json", "index.json"])
        self.assertFalse([line for line in report if "Russian" in line])


class CommandLine(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.out = os.path.join(self.folder.name, "lang")
        # An empty folder instead of this repository's own machine translations.
        self.none = os.path.join(self.folder.name, "none")
        os.mkdir(self.none)
        self.arguments = [LANGUAGE, "--strings", STRINGS, "--review", REVIEW, "--machine", self.none, "--out", self.out, "--ditto-version", "9.9.9.0"]

    def tearDown(self):
        self.folder.cleanup()

    def test_the_catalogues_are_written_checked_and_cleaned(self):
        status, out, err = run(self.arguments + ["--report"])
        self.assertEqual(status, 0)
        self.assertIn("12 catalogues and index.json written", out)
        self.assertIn("de       German", out)
        self.assertIn("skipped: Klingon.xml", err)
        self.assertEqual(sorted(os.listdir(self.out)), ["cs.json", "da.json", "de.json", "fa.json", "hr.json", "hu.json", "index.json", "ja.json", "nl.json", "ro.json", "sl.json", "uk.json", "zh-Hans.json"])
        with open(os.path.join(self.out, "de.json"), encoding="utf-8") as f:
            self.assertEqual(json.load(f)["strings"]["Groups"], "Gruppen")
        self.assertEqual(run(self.arguments + ["--check"])[0], 0)
        # A catalogue changed by hand, one that is missing and one too many are all out of date.
        with open(os.path.join(self.out, "de.json"), "a", encoding="utf-8") as f:
            f.write(" ")
        os.remove(os.path.join(self.out, "cs.json"))
        with open(os.path.join(self.out, "xx.json"), "w", encoding="utf-8") as f:
            f.write("{}")
        status, _out, err = run(self.arguments + ["--check"])
        self.assertEqual(status, 1)
        self.assertIn("cs.json, de.json, xx.json", err)
        # Writing again puts everything right, and removes the catalogue no language file stands for.
        self.assertEqual(run(self.arguments)[0], 0)
        self.assertFalse(os.path.exists(os.path.join(self.out, "xx.json")))
        self.assertEqual(run(self.arguments + ["--check"])[0], 0)

    def test_what_is_no_longer_used_can_be_taken_out_without_dittos_files(self):
        def files():
            texts = {}
            for name in os.listdir(self.out):
                with open(os.path.join(self.out, name), encoding="utf-8") as f:
                    texts[name] = f.read()
            return texts

        run(self.arguments)
        before = files()
        # Nothing to take out: the files stay exactly as the converter wrote them.
        status, out, _err = run(["--prune", "--strings", STRINGS, "--machine", self.none, "--out", self.out])
        self.assertEqual(status, 0)
        self.assertIn("0 entries taken out", out)
        self.assertEqual(files(), before)
        # The interface drops two labels.
        with open(STRINGS, encoding="utf-8") as f:
            document = json.load(f)
        del document["strings"]["Groups"]
        del document["strings"]["Options…"]
        fewer = os.path.join(self.folder.name, "strings.json")
        with open(fewer, "w", encoding="utf-8") as f:
            json.dump(document, f, ensure_ascii=False)
        status, out, _err = run(["--prune", "--strings", fewer, "--machine", self.none, "--out", self.out])
        self.assertEqual(status, 0)
        self.assertIn('de.json: took out "Groups", "Options…"', out)
        # German, Persian, Japanese and Chinese had both.
        self.assertIn("8 entries taken out of 4 of 12 catalogues", out)
        with open(os.path.join(self.out, "de.json"), encoding="utf-8") as f:
            german = json.load(f)
        self.assertNotIn("Groups", german["strings"])
        self.assertEqual(german["strings"]["Cancel"], "Abbrechen")
        self.assertEqual(german["language"]["translators"], "Dick Schiferli")
        with open(os.path.join(self.out, "index.json"), encoding="utf-8") as f:
            index = json.load(f)
        self.assertEqual(index["strings"], 33)
        self.assertEqual(next(entry for entry in index["languages"] if entry["code"] == "de")["translated"], 19)
        # It is what the converter itself writes for the shorter list.
        self.assertEqual(run([LANGUAGE, "--strings", fewer, "--review", REVIEW, "--machine", self.none, "--out", self.out, "--ditto-version", "9.9.9.0", "--check"])[0], 0)
        # Neither Ditto's folder nor --prune: an error of usage.
        with self.assertRaises(SystemExit):
            run(["--strings", STRINGS, "--out", self.out])

    def test_the_folder_of_machine_translations_can_be_named(self):
        arguments = self.arguments + ["--machine", MACHINE]
        self.assertEqual(run(arguments)[0], 0)
        with open(os.path.join(self.out, "de.json"), encoding="utf-8") as f:
            self.assertEqual(json.load(f)["machine"], {"Clips": "Clips", "days": "Tage", "Yes": "Ja"})
        self.assertEqual(run(arguments + ["--check"])[0], 0)
        # A machine translation that changed makes the catalogue out of date, and --prune brings it in.
        self.assertEqual(run(self.arguments + ["--check"])[0], 1)
        self.assertEqual(run(["--prune", "--strings", STRINGS, "--machine", self.none, "--out", self.out])[0], 0)
        self.assertEqual(run(self.arguments + ["--check"])[0], 0)

    def test_capitals_can_be_made_to_count_from_the_command_line(self):
        run(self.arguments + ["--loose-case", "no"])
        with open(os.path.join(self.out, "de.json"), encoding="utf-8") as f:
            strings = json.load(f)["strings"]
        self.assertNotIn("Never auto delete", strings)
        self.assertEqual(strings["Never Auto Delete"], "Nie löschen")

    def test_the_matches_of_one_language_can_be_printed(self):
        status, out, _err = run(self.arguments + ["--matches", "de"])
        self.assertEqual(status, 0)
        self.assertIn('"Options…" <- Right_Click_Menu "Options..." "Optionen..." [the same but for spelling or the ellipsis] -> "Optionen…"', out)
        self.assertIn('"Yes" <- GlobalHotKeys "Yes" "Ja" [withheld]', out)
        self.assertEqual(run(self.arguments + ["--matches", "xx"])[0], 1)

    def test_a_folder_copy_gives_the_same_catalogues(self):
        copy = os.path.join(self.folder.name, "copy")
        shutil.copytree(LANGUAGE, copy)
        run(self.arguments)
        self.assertEqual(run([copy] + self.arguments[1:] + ["--check"])[0], 0)


class ThisRepository(unittest.TestCase):
    """The real catalogues in ui/lang, as far as they can be checked without Ditto's source."""

    def test_every_catalogue_belongs_to_a_language_of_the_table(self):
        codes = {code: name for name, (code, _own, _english, _direction) in convert.LANGUAGES.items()}
        self.assertEqual(len(codes), len(convert.LANGUAGES), "two files with one code")
        folder = os.path.join(ROOT, convert.CATALOGUE_FOLDER)
        on_disk = sorted(name[:-5] for name in os.listdir(folder) if name.endswith(".json") and name != "index.json")
        self.assertEqual(on_disk, sorted(codes))
        for code in on_disk:
            with open(os.path.join(folder, code + ".json"), encoding="utf-8") as f:
                language = json.load(f)["language"]
            _code, own, english, direction = convert.LANGUAGES[codes[code]]
            self.assertEqual((language["name"], language["english_name"], language["direction"]), (own, english, direction), code)
            self.assertEqual(language["source"]["file"], codes[code] + ".xml")
            self.assertEqual(language["source"]["licence"], convert.DITTO_LICENCE)

    def test_every_machine_file_belongs_to_a_catalogue_and_is_in_order(self):
        codes = sorted(code for code, _own, _english, _direction in convert.LANGUAGES.values())
        folder = os.path.join(ROOT, convert.MACHINE_FOLDER)
        self.assertEqual(sorted(os.listdir(folder)), [code + ".json" for code in codes])
        for code in codes:
            with open(os.path.join(folder, code + ".json"), encoding="utf-8") as f:
                text = f.read()
            document = json.loads(text)
            keys = list(document["strings"])
            self.assertEqual(keys, sorted(keys, key=lambda s: (s.lower(), s)), code)
            # Invisible characters are written as escapes here as well, so a reader sees them.
            self.assertFalse([ch for ch in text if ch in (ZWNJ, RLM, RLE, chr(0xA0), chr(0x202F))], code)

    def test_pruning_the_catalogues_changes_nothing(self):
        """The machine part of ui/lang is what tools/i18n/machine holds now."""
        sources = convert.load_sources(os.path.join(ROOT, convert.STRINGS_FILE))
        out = os.path.join(ROOT, convert.CATALOGUE_FOLDER)
        files, removed = convert.prune(out, sources, convert.load_machine(os.path.join(ROOT, convert.MACHINE_FOLDER)))
        self.assertEqual(removed, {})
        for name, text in files.items():
            with open(os.path.join(out, name), encoding="utf-8") as f:
                self.assertEqual(f.read(), text, name)

    def test_the_catalogues_are_what_the_converter_writes(self):
        """Only where Ditto's source is at hand: set DITTO_LANGUAGE_DIR to its Debug/Language folder."""
        folder = os.environ.get("DITTO_LANGUAGE_DIR")
        if not folder:
            self.skipTest("DITTO_LANGUAGE_DIR is not set")
        status, _out, err = run([folder, "--check"])
        self.assertEqual(status, 0, err)


if __name__ == "__main__":
    unittest.main()
