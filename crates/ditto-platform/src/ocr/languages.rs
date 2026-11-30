//! The languages of text recognition.

/// Whether a language is read, by the name an engine has for it ("uk-UA", "ukr").
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn is_read(name: &str) -> bool {
    let primary = name.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    !matches!(primary.as_str(), "ru" | "rus" | "be" | "bel")
}

const WORDS: &[&str] = &[
    "что", "когда", "если", "только", "очень", "сейчас", "спасибо", "пожалуйста", "здравствуйте", "почему", "потому", "нет", "меня", "тебя",
    "себя", "будет", "есть", "может", "хорошо", "который", "которая", "которое", "которые", "сегодня", "россия", "россии", "российский",
    "российская", "рублей", "толькі", "вельмі", "дзякуй", "мяне", "цябе", "сябе", "будзе", "дзень", "дзе", "беларусь", "беларусі", "беларускі",
    "беларуская",
];

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{052f}').contains(&c)
}

/// Letters of Ukrainian and of the South Slavic languages.
fn is_telling(c: char) -> bool {
    matches!(c, 'і' | 'ї' | 'є' | 'ґ' | 'ј' | 'љ' | 'њ' | 'ћ' | 'ђ' | 'џ' | 'ѓ' | 'ќ' | 'ѕ' | 'ѐ' | 'ѝ')
}

/// Letters of Kazakh, Tatar, Mongolian and so on.
fn is_further(c: char) -> bool {
    is_cyrillic(c) && !is_telling(c) && !matches!(c, 'а'..='я' | 'ё' | 'ў')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Out,
    In,
    Open,
    NoCyrillic,
}

fn look_at(line: &str, letters_tell: bool) -> Line {
    let lower = line.to_lowercase();
    if letters_tell && lower.chars().any(|c| matches!(c, 'ы' | 'э' | 'ё' | 'ў')) || lower.split(|c| !is_cyrillic(c)).any(|word| WORDS.contains(&word)) {
        Line::Out
    } else if lower.chars().any(|c| is_telling(c) || is_further(c)) {
        Line::In
    } else if lower.chars().any(is_cyrillic) {
        Line::Open
    } else {
        Line::NoCyrillic
    }
}

/// The recognised text in the languages that are read.
pub(super) fn keep(text: &str) -> String {
    let letters_tell = !text.to_lowercase().chars().any(is_further);
    let lines: Vec<(&str, Line)> = text.lines().map(|line| (line, look_at(line, letters_tell))).collect();
    let has = |kind: Line| lines.iter().any(|(_, k)| *k == kind);
    if !has(Line::Out) {
        return text.to_string();
    }
    let open_too = !has(Line::In);
    let mut kept = Vec::new();
    for (line, kind) in &lines {
        if *kind == Line::Out || (*kind == Line::Open && open_too) {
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
    fn languages_by_name() {
        for name in ["ru", "ru-RU", "RU", "rus", "be", "be_BY", "bel"] {
            assert!(!is_read(name), "{name}");
        }
        for name in ["uk", "uk-UA", "ukr", "en-US", "run", "ben", "bul", "ro", "srp", ""] {
            assert!(is_read(name), "{name}");
        }
    }

    #[test]
    fn lines_by_language() {
        for (text, kept) in [
            ("Объявление: подъезд закрыт, съёмка.\nЭтот поезд едет быстро. Ещё раз!", ""),
            ("СПАСИБО!", ""),
            ("Москва\nВыход в город", ""),
            ("Добры дзень! Гэта мая краіна.\nЯ люблю яе ўсім сэрцам.", ""),
            ("Вельмі добра", ""),
            ("Слава Україні!\nГероям слава!\nЭто объявление", "Слава Україні!\nГероям слава!"),
            ("Это Ditto-RS 0.3.3\nhttps://example.com", "Ditto-RS 0.3.3\nhttps://example.com"),
            ("Поезд 42, ещё 10:30!", "42, 10:30!"),
        ] {
            assert_eq!(keep(text), kept);
        }
    }

    #[test]
    fn whole_texts_stay_as_they_are() {
        for text in [
            "Оголошення: під'їзд зачинено, зйомка.\nЦей потяг їде швидко. Ґава, є, їжак!",
            "Мобільний квиток\nКиїв-Пасажирський\nЛьвів\nСб 5 груд 09:42 Колія 4 Вагон 3",
            "Дата\nЧас\nНазва\nКвартальна угода",
            "СЛАВА УКРАЇНІ! ГЕРОЯМ СЛАВА!",
            "Добър ден! България е член на Съюза.\nОбявление: входът е затворен.",
            "Привет на всички",
            "Добро јутро, љубав и џеп.\nЧовек чита књигу. Што је то?",
            "Здраво, ќе одам во град. Ѓорѓи",
            "Қазақстан Республикасы\nБұл ең жақсы күн еді.\nЖылы",
            "",
            "The train to Edinburgh leaves at 09:42.",
            "日本語のテキスト",
            "עברית",
        ] {
            assert_eq!(keep(text), text);
        }
    }
}
