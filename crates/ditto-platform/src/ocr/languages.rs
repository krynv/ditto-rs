//! The languages of text recognition.

/// Whether a language is read, by the name an engine has for it ("uk-UA", "ukr").
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn is_read(name: &str) -> bool {
    let primary = name.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    !matches!(primary.as_str(), "ru" | "rus" | "be" | "bel")
}

/// Whole words, parts of words and their endings that tell the language of a line. Not one of them is
/// in a word of the languages that are read, nor in what an engine makes of such a word by taking
/// і for и, ї for й, є for е, ъ for ь or the letters of Serbian and Macedonian for similar ones.
const WORDS: &[&str] = &[
    "если", "только", "столько", "очень", "сейчас", "спасибо", "пожалуйста", "здравствуйте", "почему", "зачем", "тебя", "себя", "будет", "есть",
    "хорошо", "могут", "чего", "ничего", "которая", "которое", "котором", "которую", "сегодня", "всегда", "еще", "также", "тоже", "здесь", "теперь",
    "нельзя", "вместе", "человек", "время", "времени", "наконец", "влево", "другие", "многие", "ответ", "ответить", "поиск", "далее", "подробнее",
    "отмена", "отменить", "войти", "введите", "создать", "итого", "остановка", "рублей", "россия", "россии", "россию", "россией", "месяц", "месяцев",
    "дней", "восемь", "понедельник", "четверг", "пятница", "суббота", "воскресенье", "января", "февраля", "апреля", "июня", "июля", "сентября",
    "октября", "ноября", "декабря",
];
const PARTS: &[&str] = &[
    "польз", "сколько", "компьют", "подклю", "загрузк", "сохран", "сообщ", "ошибк", "просмот", "осмотр", "поддер", "воспроизв", "восст", "расст",
    "расш", "лучш", "меньш", "раньш", "большо", "больши", "сделат", "удалить", "изменить", "отправить", "продолжить", "российск", "ический",
    "ического", "ических", "ировани", "ствует", "ствуют", "заметк", "счет", "умолчан", "обнаруж", "подтвер", "сброс", "заполн", "приостан",
    "приглаш", "контролле", "коллек", "коллег", "процесс", "программ", "групп", "коммент", "рабоч", "отображ", "аксессуар", "нажм", "нажат", "семь",
    "друзь", "праздн", "ожидан", "ающ", "ующ", "яющ",
];
const ENDINGS: &[&str] = &[
    "тся", "лся", "ость", "ает", "яет", "еет", "ожет", "огда", "больше", "вьте", "ировать", "ская", "ское", "ские", "скую", "няя", "щая", "щие",
    "пись", "жь", "чь", "шь", "щь", "вь",
];
/// The same for lines that may have an і.
const WORDS_WITH_I: &[&str] = &[
    "толькі", "вельмі", "дзякуй", "мяне", "цябе", "сябе", "дзе", "будзе", "будуць", "маюць", "могуць", "людзі", "таксама", "цяпер", "прабачце",
    "беларусь", "беларусі", "беларускі", "беларуская", "беларускай",
];
const ENDINGS_WITH_I: &[&str] = &["аецца", "уецца", "юцца", "ваць"];

/// Words of Bulgarian and its neighbours.
const WORDS_SOUTH: &[&str] = &["се", "ще", "със", "във", "към", "това", "тази", "този", "тези", "няма", "още", "като", "който", "която", "което", "които"];

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{052f}').contains(&c)
}

/// Letters of Ukrainian and of the South Slavic languages, without і.
fn is_telling(c: char) -> bool {
    matches!(c, 'ї' | 'є' | 'ґ' | 'ј' | 'љ' | 'њ' | 'ћ' | 'ђ' | 'џ' | 'ѓ' | 'ќ' | 'ѕ' | 'ѐ' | 'ѝ')
}

/// Letters of Kazakh, Tatar, Mongolian and so on.
fn is_further(c: char) -> bool {
    is_cyrillic(c) && !is_telling(c) && !matches!(c, 'а'..='я' | 'і' | 'ё' | 'ў')
}

/// Whether a word has a hard sign before a soft vowel (`true`: except in the prefix "съ" of
/// Bulgarian) or before anything else (`false`: where it is a vowel, as in Bulgarian).
fn has_hard_sign(word: &str, before_soft_vowel: bool) -> bool {
    let letters: Vec<char> = word.chars().collect();
    let soft = |c: Option<&char>| matches!(c, Some('е' | 'ё' | 'ю' | 'я'));
    (1..letters.len()).any(|i| letters[i] == 'ъ' && soft(letters.get(i + 1)) == before_soft_vowel && !(before_soft_vowel && letters[i - 1] == 'с'))
}

/// What a line says about its language.
struct Signs {
    /// Letters of the languages that are read.
    telling: bool,
    south: bool,
    with_i: bool,
    letters: bool,
    word: bool,
    word_with_i: bool,
    cyrillic: bool,
}

impl Signs {
    /// `parts_tell`: parts of words say something in this picture, not only whole ones.
    fn of(line: &str, parts_tell: bool) -> Self {
        let line = line.to_lowercase();
        let words: Vec<&str> = line.split(|c| !is_cyrillic(c)).collect();
        let ends = |word: &str, endings: &[&str]| endings.iter().any(|ending| word.len() > ending.len() && word.ends_with(ending));
        let any = |test: &dyn Fn(&str) -> bool| words.iter().any(|word| test(word));
        Self {
            telling: line.contains(|c| is_telling(c) || is_further(c)),
            south: any(&|word| WORDS_SOUTH.contains(&word) || has_hard_sign(word, false)),
            with_i: line.contains('і'),
            letters: line.contains(['ы', 'э', 'ё']),
            word: any(&|word| {
                WORDS.contains(&word) || parts_tell && (has_hard_sign(word, true) || ends(word, ENDINGS) || PARTS.iter().any(|part| word.contains(part)))
            }),
            word_with_i: any(&|word| WORDS_WITH_I.contains(&word) || parts_tell && (word.contains('ў') || ends(word, ENDINGS_WITH_I))),
            cyrillic: line.contains(is_cyrillic),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Out,
    /// Out, in a language that has an і as well.
    OutWithI,
    In,
    /// Has an і and nothing else that tells.
    WithI,
    /// Could be in any of them.
    Open,
    NoCyrillic,
}

/// The recognised text in the languages that are read. Lines that could be in several languages
/// go with the others of their picture.
pub(super) fn keep(text: &str) -> String {
    let parts_tell = !text.to_lowercase().contains(is_further);
    let signs: Vec<Signs> = text.lines().map(|line| Signs::of(line, parts_tell)).collect();
    // In small print Apple Vision takes the ъ of Bulgarian for ы.
    let south = signs.iter().filter(|s| s.south).count();
    let south = south > 0 && south >= signs.iter().filter(|s| s.word || s.word_with_i).count();
    let letters_tell = parts_tell && !south;
    let kinds: Vec<Line> = signs
        .iter()
        .map(|s| match s {
            s if s.telling || s.south && south => Line::In,
            s if s.word_with_i || s.with_i && s.letters && letters_tell => Line::OutWithI,
            s if s.letters && letters_tell || s.word && !s.with_i => Line::Out,
            s if s.with_i => Line::WithI,
            s if s.cyrillic => Line::Open,
            _ => Line::NoCyrillic,
        })
        .collect();
    let has = |kind: Line| kinds.contains(&kind);
    if !has(Line::Out) && !has(Line::OutWithI) {
        return text.to_string();
    }
    let i_tells = !has(Line::OutWithI);
    let is_out = |kind: Line| match kind {
        Line::Out | Line::OutWithI => true,
        Line::WithI => !i_tells && !has(Line::In),
        Line::Open => !has(Line::In) && !(i_tells && has(Line::WithI)),
        Line::In | Line::NoCyrillic => false,
    };
    let mut kept = Vec::new();
    for (line, kind) in text.lines().zip(&kinds) {
        if is_out(*kind) {
            let rest: Vec<&str> = line.split_whitespace().filter(|word| !word.contains(is_cyrillic)).collect();
            if rest.iter().any(|word| word.contains(char::is_alphanumeric)) {
                kept.push(rest.join(" "));
            }
        } else {
            kept.push(line.to_string());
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
            ("Возможность прохода через двор", ""),
            ("Как это работает\nНажмите на значок\nСохранить", ""),
            ("Имя и фамилия\nДата рождения\nПодпись", ""),
            ("Добры дзень! Гэта мая краіна.\nЯ люблю яе ўсім сэрцам.", ""),
            ("Паважаныя жыхары дома!\nЗайтра з дзесяці да шаснаццаці\nне будзе вады.\nДзякуй за разуменне.", ""),
            ("Вельмі добра", ""),
            // Two languages in one picture.
            ("Слава Україні!\nГероям слава!\nЭто объявление", "Слава Україні!\nГероям слава!"),
            ("Мобільний квиток\nМобильный билет", "Мобільний квиток"),
            ("Това е билет\nЭто билет", "Това е билет\nЭто билет"),
            // Other words and numbers in the same line.
            ("Это Ditto-RS 0.3.3\nhttps://example.com", "Ditto-RS 0.3.3\nhttps://example.com"),
            ("Поезд 42, ещё 10:30!", "42, 10:30!"),
        ] {
            assert_eq!(keep(text), kept, "{text}");
        }
    }

    #[test]
    fn whole_texts_stay_as_they_are() {
        for text in [
            "Оголошення: під'їзд зачинено, зйомка.\nЦей потяг їде швидко. Ґава, є, їжак!",
            "Мобільний квиток\nКиїв-Пасажирський\nЛьвів\nСб 5 груд 09:42 Колія 4 Вагон 3",
            "Дата\nЧас\nНазва\nКвартальна угода",
            "СЛАВА УКРАЇНІ! ГЕРОЯМ СЛАВА!",
            "Ніч яка місячна, зоряна, ясная!",
            "Потому все стихло.\nДзень-дзелень\nКобзарь\nПіцца",
            "Він добавить солі та загрузить пральну машину.",
            "Добър ден! България е член на Съюза.\nОбявление: входът е затворен.",
            "Привет на всички",
            "Аз меня пари в банката.\nСъединението прави силата.\nЗная, че съм командирован.",
            // In small print an ъ is taken for an ы, а ь or an о.
            "Само дешифриране\nВмыкване\nURL адрес на данните\nПо-късно",
            "Сьдържание\nПрисьединяване\nСвьрзва се",
            "Добро јутро, љубав и џеп.\nЧовек чита књигу. Што је то?",
            "Здраво, ќе одам во град. Ѓорѓи",
            "Колку што е можно побрзо\nНет кафе\nБесплатно\nВозможно е",
            "Қазақстан Республикасы\nБұл ең жақсы күн еді.\nЖылы",
            "",
            "The train to Edinburgh leaves at 09:42.",
            "日本語のテキスト",
            "עברית",
        ] {
            assert_eq!(keep(text), text);
        }
    }

    #[test]
    fn every_text_of_the_interface_stays_as_it_is() {
        for catalogue in [include_str!("../../../../ui/lang/uk.json"), include_str!("../../../../ui/lang/bg.json")] {
            let texts: Vec<&str> = catalogue.split('"').filter(|text| text.contains(is_cyrillic)).collect();
            assert!(texts.len() > 600, "{}", texts.len());
            for text in &texts {
                assert_eq!(keep(text), *text);
            }
            for picture in texts.chunks(8) {
                let picture = picture.join("\n");
                assert_eq!(keep(&picture), picture);
            }
        }
    }
}
