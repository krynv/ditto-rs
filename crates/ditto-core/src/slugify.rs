//! "Slugify": a text as a part of an address (Ditto: `slugify`, Slugify.h). Letters with accents and
//! those of other alphabets become the plain ones they sound like, a few signs become words, what is
//! left over goes and white space becomes the separator of the options.

/// What becomes of the letters and signs that are not plain ones, in Ditto's words. A few letters
/// that Ditto loses (ă đ ľ ŕ ș ț and their like) are written the way their neighbours are.
const WRITTEN_AS: [(&str, &str); 85] = [
    ("a", "ÀÁÂÃÄÅĀĂĄàáâãäåāăąªΑΆαάАа"),
    ("ae", "Ææ"),
    ("b", "ΒβБб"),
    ("c", "ÇĆČçćčЦц"),
    ("d", "ÐĎĐðďđ∂ΔδДд"),
    ("e", "ÈÉÊËĒĘĚèéêëēęěΕΈεέЕе"),
    ("f", "ƒΦφФф"),
    ("g", "ĞĢğģΓγГҐгґ"),
    ("h", "ΗΉηήХх"),
    ("i", "ÌÍÎÏĪİìíîïīıΙΊΪιίϊΐИІиі"),
    ("j", "Йй"),
    ("k", "ĶķΚκКк"),
    ("l", "ŁĹĻĽłĺļľΛλЛл"),
    ("m", "ΜμМм"),
    ("n", "ÑŃŅŇñńņňΝνНн"),
    ("o", "ÒÓÔÕÖŌŐØòóôõöōőø˚ºΟΌοόОо"),
    ("p", "ΠπПп"),
    ("r", "ŔŘŕřΡρРр"),
    ("s", "ŚŞŠȘśşšșΣσςСс"),
    ("t", "ŢŤȚţťțΤτТт"),
    ("u", "ÙÚÛÜŪŮŰùúûüūůűУЪуъ"),
    ("v", "Вв"),
    ("w", "ΩΏωώ"),
    ("x", "Χχ"),
    ("y", "ÝŸýÿΥΎΫυύϋΰ"),
    ("z", "ŹŻŽźżžΖζЗз"),
    ("th", "Þþ"),
    ("ss", "ßẞ"),
    ("oe", "Œœ"),
    ("3", "Ξξ"),
    ("8", "Θθ"),
    ("ps", "Ψψ"),
    ("zh", "Жж"),
    ("ch", "Чч"),
    ("sh", "ШЩшщ"),
    ("", "Ьь"),
    ("yu", "Юю"),
    ("ya", "Яя"),
    ("ye", "Єє"),
    ("yi", "Її"),
    ("euro", "€"),
    ("cruzeiro", "₢"),
    ("french franc", "₣"),
    ("pound", "£"),
    ("lira", "₤"),
    ("mill", "₥"),
    ("naira", "₦"),
    ("peseta", "₧"),
    ("rupee", "₨"),
    ("won", "₩"),
    ("new shequel", "₪"),
    ("dong", "₫"),
    ("kip", "₭"),
    ("tugrik", "₮"),
    ("drachma", "₯"),
    ("penny", "₰"),
    ("peso", "₱"),
    ("guarani", "₲"),
    ("austral", "₳"),
    ("hryvnia", "₴"),
    ("cedi", "₵"),
    ("cent", "¢"),
    ("yen", "¥円"),
    ("yuan", "元"),
    ("rial", "﷼"),
    ("ecu", "₠"),
    ("currency", "¤"),
    ("baht", "฿"),
    ("dollar", "$"),
    ("(c)", "©"),
    ("sum", "∑"),
    ("(r)", "®"),
    ("+", "†"),
    ("\"", "“"),
    ("tm", "™"),
    ("sm", "℠"),
    ("...", "…"),
    ("*", "•"),
    ("delta", "∆"),
    ("infinity", "∞"),
    ("love", "♥"),
    ("and", "&"),
    ("or", "|"),
    ("less", "<"),
    ("greater", ">"),
];

fn written_as(c: char) -> Option<&'static str> {
    if c.is_ascii_alphanumeric() {
        return None;
    }
    WRITTEN_AS.iter().find(|(_, letters)| letters.contains(c)).map(|(plain, _)| *plain)
}

/// What Ditto's Slugify makes of a text. Like Ditto's it does not trim: white space at an end of
/// the text becomes a separator too.
pub fn slugify(input: &str, separator: &str) -> String {
    let mut plain = String::with_capacity(input.len());
    for c in input.chars() {
        match written_as(c) {
            Some(text) => plain.push_str(text),
            None => plain.push(c.to_ascii_lowercase()),
        }
    }
    plain.retain(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c.is_whitespace());
    let mut slug = String::with_capacity(plain.len());
    let mut between = false;
    for c in plain.chars() {
        // A separator that is in the text already counts as one.
        if c.is_whitespace() || separator.contains(c) {
            if !between {
                slug.push_str(separator);
            }
            between = true;
        } else {
            slug.push(c);
            between = false;
        }
    }
    slug
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_become_the_plain_ones_they_sound_like() {
        assert_eq!(slugify("Ça va? Größe & Œuvre -- 2024!", "-"), "ca-va-grosse-and-oeuvre-2024");
        assert_eq!(slugify("Żółć gęślą JAŹŃ", "-"), "zolc-gesla-jazn");
        assert_eq!(slugify("Příliš žluťoučký kůň", "-"), "prilis-zlutoucky-kun");
        assert_eq!(slugify("Ξενοδοχείο ΘΑΛΑΣΣΑ", "-"), "3enodoxeio-8alassa");
        assert_eq!(slugify("Київ, Україна", "-"), "kiyiv-ukrayina");
        assert_eq!(slugify("Щастя", "-"), "shastya");
        assert_eq!(slugify("България", "-"), "bulgariya");
        assert_eq!(slugify("İstanbul ığşç", "-"), "istanbul-igsc");
        assert_eq!(slugify("straße ẞ", "-"), "strasse-ss");
        // Ditto has no word for these and leaves them out.
        assert_eq!(slugify("Știință, Đorđe, Ľubľana, Ŕ, Ÿ", "-"), "stiinta-dorde-lublana-r-y");
    }

    #[test]
    fn signs_become_words_or_go() {
        assert_eq!(slugify("5 € + 3 £ < 10 $", "-"), "5-euro-3-pound-less-10-dollar");
        assert_eq!(slugify("₣", "-"), "french-franc");
        assert_eq!(slugify("© 2024 Acme™ “quoted” a…b", "-"), "c-2024-acmetm-quoted-ab");
        // What is not listed goes without leaving a separator.
        assert_eq!(slugify("it's a_b.c/d", "-"), "its-abcd");
        assert_eq!(slugify("日本語 text", "-"), "-text");
        assert_eq!(slugify("日本語", "-"), "");
    }

    #[test]
    fn white_space_becomes_the_separator() {
        assert_eq!(slugify("one  two\t\r\nthree\u{a0}four", "-"), "one-two-three-four");
        assert_eq!(slugify("one - two", "-"), "one-two");
        assert_eq!(slugify("one two-three", "_"), "one_two-three", "a hyphen is a hyphen");
        assert_eq!(slugify("one - two", "_"), "one_-_two");
        assert_eq!(slugify("One Two", ""), "onetwo");
        assert_eq!(slugify("One  Two", "--"), "one--two");
        // As in Ditto nothing is trimmed.
        assert_eq!(slugify(" hello \n", "-"), "-hello-");
        assert_eq!(slugify("  --  ", "-"), "-");
        assert_eq!(slugify("", "-"), "");
        // What means something in a regular expression is a separator like any other.
        for separator in ["^", "]", "\\", "$", "$1", "[", "*", "a-z", "日"] {
            assert_eq!(slugify("5 6", separator), format!("5{separator}6"));
        }
        assert_eq!(slugify("baaad cat", "a"), "badacat", "a letter can be one too");
    }

    #[test]
    fn no_letter_is_listed_twice_with_different_words() {
        let mut seen = std::collections::HashMap::new();
        for (plain, letters) in WRITTEN_AS {
            for letter in letters.chars() {
                assert_eq!(*seen.entry(letter).or_insert(plain), plain, "{letter}");
            }
        }
        assert!(seen.len() > 300, "{}", seen.len());
        // All of them come out as what a slug may hold.
        for letter in seen.keys() {
            assert!(slugify(&letter.to_string(), "-").chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{letter}");
        }
    }
}
