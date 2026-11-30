//! What text recognition leaves out: Ditto-RS has no support for Russian, by its owner's decision.
//!
//! Windows and Tesseract are told which language to read and are never given this one. Apple
//! Vision reads all Cyrillic with one model, whatever languages it is allowed (tried on macOS 26),
//! so what an engine returns in Russian is taken out of the text as well. Ukrainian and the other
//! languages written in Cyrillic stay, and so do Latin words and numbers in the same line.

/// Whether a language name of one of the engines ("ru-RU", "rus") is the one that is left out.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn is_language(name: &str) -> bool {
    let primary = name.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    matches!(primary.as_str(), "ru" | "rus")
}

/// Words no other language written in Cyrillic has in this form. Lines without a letter that
/// tells the languages apart are recognised by them.
const WORDS: &[&str] = &[
    "что", "когда", "если", "только", "очень", "сейчас", "спасибо", "пожалуйста", "здравствуйте", "почему", "потому", "нет", "меня", "тебя",
    "себя", "будет", "есть", "может", "хорошо", "который", "которая", "которое", "которые", "сегодня", "россия", "россии", "российский",
    "российская", "рублей",
];

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{052f}').contains(&c)
}

/// The letters of Ukrainian and of the South Slavic languages that Russian does not have.
fn is_of_another_language(c: char) -> bool {
    matches!(c, 'і' | 'ї' | 'є' | 'ґ' | 'ј' | 'љ' | 'њ' | 'ћ' | 'ђ' | 'џ' | 'ѓ' | 'ќ' | 'ѕ' | 'ѐ' | 'ѝ')
}

/// Letters of Belarusian, Kazakh, Tatar, Mongolian and so on, which share ы, э and ё with Russian.
fn is_of_a_language_with_the_same_letters(c: char) -> bool {
    is_cyrillic(c) && !is_of_another_language(c) && !matches!(c, 'а'..='я' | 'ё')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    LeftOut,
    Another,
    /// Cyrillic that could be any of them.
    Open,
    NoCyrillic,
}

fn look_at(line: &str, letters_tell: bool) -> Line {
    let lower = line.to_lowercase();
    if lower.chars().any(|c| is_of_another_language(c) || is_of_a_language_with_the_same_letters(c)) {
        return Line::Another;
    }
    if letters_tell && lower.chars().any(|c| matches!(c, 'ы' | 'э' | 'ё')) || lower.split(|c| !is_cyrillic(c)).any(|word| WORDS.contains(&word)) {
        return Line::LeftOut;
    }
    if lower.chars().any(is_cyrillic) { Line::Open } else { Line::NoCyrillic }
}

/// The text without what is in Russian. A line that could be in several languages goes with
/// the others of its picture: it is taken out when they are Russian and none is anything else.
pub(super) fn without(text: &str) -> String {
    let letters_tell = !text.to_lowercase().chars().any(is_of_a_language_with_the_same_letters);
    let lines: Vec<(&str, Line)> = text.lines().map(|line| (line, look_at(line, letters_tell))).collect();
    let has = |kind: Line| lines.iter().any(|(_, k)| *k == kind);
    if !has(Line::LeftOut) {
        return text.to_string();
    }
    let open_too = !has(Line::Another);
    let mut kept = Vec::new();
    for (line, kind) in &lines {
        if *kind == Line::LeftOut || (*kind == Line::Open && open_too) {
            let rest: Vec<&str> = line.split_whitespace().filter(|word| !word.chars().any(is_cyrillic)).collect();
            if rest.iter().any(|word| word.chars().any(char::is_alphanumeric)) {
                kept.push(rest.join(" "));
            }
        } else {
            kept.push((*line).to_string());
        }
    }
    kept.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_known_by_the_names_the_engines_have_for_it() {
        for name in ["ru", "ru-RU", "ru_RU", "RU", "rus"] {
            assert!(is_language(name), "{name}");
        }
        for name in ["uk", "uk-UA", "ukr", "en-US", "run", "rue", "ro", "bel", "bul", "srp", ""] {
            assert!(!is_language(name), "{name}");
        }
    }

    #[test]
    fn russian_is_taken_out() {
        assert_eq!(without("Объявление: подъезд закрыт, съёмка.\nЭтот поезд едет быстро. Ещё раз!"), "");
        // Capitals, and lines that only their words give away.
        assert_eq!(without("СПАСИБО!"), "");
        assert_eq!(without("Когда будет поезд"), "");
        // A line that could be anything goes with the rest of its picture.
        assert_eq!(without("Москва\nВыход в город"), "");
    }

    #[test]
    fn ukrainian_stays_whole() {
        for text in [
            "Оголошення: під'їзд зачинено, зйомка.\nЦей потяг їде швидко. Ґава, є, їжак!",
            "Мобільний квиток\nКиїв-Пасажирський\nЛьвів\nСб 5 груд 09:42 Колія 4 Вагон 3",
            // Not one letter of its own in the whole text.
            "Дата\nЧас\nНазва\nКвартальна угода",
            "СЛАВА УКРАЇНІ! ГЕРОЯМ СЛАВА!",
        ] {
            assert_eq!(without(text), text);
        }
        // Beside Russian in one picture: what is Ukrainian or could be stays.
        assert_eq!(without("Слава Україні!\nГероям слава!\nЭто объявление"), "Слава Україні!\nГероям слава!");
    }

    #[test]
    fn other_languages_in_cyrillic_stay() {
        for text in [
            "Добър ден! България е член на Съюза.\nОбявление: входът е затворен.",
            "Привет на всички",
            "Добро јутро, љубав и џеп.\nЧовек чита књигу.",
            "Здраво, ќе одам во град. Ѓорѓи",
            "Добры дзень! Гэта мая краіна.\nЯ люблю яе ўсім сэрцам.\nГэты вечар",
            "Қазақстан Республикасы\nБұл ең жақсы күн еді.\nЖылы",
        ] {
            assert_eq!(without(text), text);
        }
    }

    #[test]
    fn latin_words_and_numbers_in_the_same_line_stay() {
        assert_eq!(without("Это Ditto-RS 0.3.2\nhttps://example.com"), "Ditto-RS 0.3.2\nhttps://example.com");
        assert_eq!(without("Поезд 42, ещё 10:30!"), "42, 10:30!");
        for text in ["", "The train to Edinburgh leaves at 09:42.", "Größe, Übung und Straße.", "日本語のテキスト", "한국어", "עברית", "Ελληνικά"] {
            assert_eq!(without(text), text);
        }
    }
}
