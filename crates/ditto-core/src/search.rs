//! Ditto's quick-paste search.
//!
//! Behaviour follows `CFormatSQL::Parse`/`AddToSQL` and `CQPasteWnd` in the original:
//!
//! * **Wildcard** (default): space-separated terms are ANDed, `OR`/`AND`/`NOT`/`!` are
//!   keywords, `"double quotes"` group a phrase, each term matches anywhere in the field.
//!   Ditto turns the terms into SQL, so `AND` binds tighter than `OR`; we keep that.
//!   `*` inside a term is a wildcard (Ditto 3.25 escapes it into a literal `%`, which looks
//!   unintended; we implement the documented intent).
//! * **Contains**: the whole input is one literal substring.
//! * **Regex**: the whole input is a regular expression.
//!
//! The query is evaluated against the description (default), the full text and/or the
//! quick-paste text; a clip matches when any enabled field matches. A `/q ` (or `\q `)
//! prefix adds the quick-paste text to them and `/f ` (or `\f `) the full text.
//! Matching is case-insensitive (Unicode-aware, where SQLite's `LIKE` is ASCII-only).
//!
//! Not in Ditto: the text recognised in an image clip (OCR) is searched together with the
//! description and the full text, so a screenshot can be found by the words in it.

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    #[default]
    Wildcard,
    Contains,
    Regex,
}

/// Which fields a search looks at (Ditto: Search Description / Full Text / Quick Paste).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchScopes {
    pub description: bool,
    pub full_text: bool,
    pub quick_paste: bool,
}

impl Default for SearchScopes {
    fn default() -> Self {
        Self { description: true, full_text: false, quick_paste: false }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchSpec {
    pub query: String,
    #[serde(default)]
    pub mode: SearchMode,
    #[serde(default)]
    pub scopes: SearchScopes,
    /// A regular expression tells capitals from small letters (Ditto: "Regex case insensitive
    /// search" turned off).
    #[serde(default)]
    pub regex_case_sensitive: bool,
}

/// The fields of one clip a search is evaluated against.
#[derive(Debug, Clone, Copy, Default)]
pub struct SearchFields<'a> {
    pub description: &'a str,
    pub quick_paste: Option<&'a str>,
    pub full_text: Option<&'a str>,
    /// Text recognised in an image clip.
    pub image_text: Option<&'a str>,
}

#[derive(Debug, Clone)]
enum Pattern {
    /// Lower-cased literal.
    Substring(String),
    /// Case-insensitive wildcard expression.
    Wildcard(Regex),
}

#[derive(Debug, Clone)]
struct Term {
    negated: bool,
    pattern: Pattern,
}

#[derive(Debug, Clone)]
enum Matcher {
    /// OR of AND-groups.
    Boolean(Vec<Vec<Term>>),
    Contains(String),
    Regex(Regex),
}

/// What each field is searched for; `None` for a field that is not searched.
#[derive(Debug)]
pub struct CompiledSearch {
    description: Option<Matcher>,
    quick_paste: Option<Matcher>,
    full_text: Option<Matcher>,
}

impl CompiledSearch {
    /// Compile a search. Returns `Ok(None)` when the query filters nothing.
    ///
    /// As in Ditto (`CQPasteWnd::FillList`), `/q ` and `/f ` add their field to the ones that are
    /// ticked. The description is always searched for what was typed, prefix and all, and so is
    /// the quick-paste text with `/f `.
    pub fn compile(spec: &SearchSpec) -> Result<Option<Self>> {
        let typed = spec.query.as_str();
        let without = |prefix: char| typed.strip_prefix(['/', '\\']).and_then(|q| q.strip_prefix(prefix)).and_then(|q| q.strip_prefix(' '));
        let (q, f) = (without('q'), without('f'));
        let scopes = spec.scopes;
        // Nothing ticked: the description.
        let description = scopes.description || (!scopes.full_text && !scopes.quick_paste);
        let wanted = q.or(f).unwrap_or(typed);
        let Some(wanted) = matcher(wanted, spec.mode, spec.regex_case_sensitive)? else { return Ok(None) };
        let as_typed = || matcher(typed, spec.mode, spec.regex_case_sensitive);
        Ok(Some(match (q, f) {
            (Some(_), _) => Self {
                description: if description { as_typed()? } else { None },
                full_text: if scopes.full_text { Some(wanted.clone()) } else { None },
                quick_paste: Some(wanted),
            },
            (None, Some(_)) => Self {
                description: if description { as_typed()? } else { None },
                quick_paste: if scopes.quick_paste { as_typed()? } else { None },
                full_text: Some(wanted),
            },
            (None, None) => Self {
                description: description.then(|| wanted.clone()),
                quick_paste: scopes.quick_paste.then(|| wanted.clone()),
                full_text: scopes.full_text.then_some(wanted),
            },
        }))
    }

    /// Whether [`SearchFields::full_text`] must be supplied.
    pub fn needs_full_text(&self) -> bool {
        self.full_text.is_some()
    }

    /// Whether [`SearchFields::image_text`] must be supplied. An image's description is only
    /// "Image W × H", so its recognised text stands in for both the description and the full text.
    pub fn needs_image_text(&self) -> bool {
        self.description.is_some() || self.full_text.is_some()
    }

    pub fn matches(&self, fields: &SearchFields<'_>) -> bool {
        let hit = |matcher: &Option<Matcher>, text: Option<&str>| matcher.as_ref().zip(text).is_some_and(|(m, t)| m.matches(t));
        hit(&self.description, Some(fields.description))
            || hit(&self.quick_paste, fields.quick_paste)
            || hit(&self.full_text, fields.full_text)
            || hit(&self.description, fields.image_text)
            || hit(&self.full_text, fields.image_text)
    }

    /// Whether a group is found by this search: by its name, which Ditto keeps where the
    /// description of a clip is.
    pub fn matches_group(&self, name: &str) -> bool {
        self.matches(&SearchFields { description: name, ..Default::default() })
    }
}

/// What a query looks for, or `None` when it is empty.
fn matcher(query: &str, mode: SearchMode, regex_case_sensitive: bool) -> Result<Option<Matcher>> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(match mode {
        SearchMode::Contains => Some(Matcher::Contains(trimmed.to_lowercase())),
        SearchMode::Regex => Some(Matcher::Regex(
            RegexBuilder::new(trimmed)
                .case_insensitive(!regex_case_sensitive)
                .size_limit(1 << 22)
                .build()
                .map_err(|e| Error::Pattern(e.to_string()))?,
        )),
        SearchMode::Wildcard => parse_boolean(query)?.map(Matcher::Boolean),
    })
}

impl Matcher {
    fn matches(&self, field: &str) -> bool {
        match self {
            Matcher::Contains(needle) => field.to_lowercase().contains(needle.as_str()),
            Matcher::Regex(re) => re.is_match(field),
            Matcher::Boolean(groups) => {
                let lower = field.to_lowercase();
                groups.iter().any(|group| {
                    !group.is_empty()
                        && group.iter().all(|t| {
                            let hit = match &t.pattern {
                                Pattern::Substring(s) => lower.contains(s.as_str()),
                                Pattern::Wildcard(re) => re.is_match(field),
                            };
                            hit != t.negated
                        })
                })
            }
        }
    }
}

fn parse_boolean(query: &str) -> Result<Option<Vec<Vec<Term>>>> {
    // Ditto replaces brackets with spaces before tokenising.
    let cleaned: String = query.chars().map(|c| if c == '[' || c == ']' { ' ' } else { c }).collect();

    let mut groups: Vec<Vec<Term>> = vec![Vec::new()];
    let mut negate_next = false;
    let mut or_next = false;

    let mut handle = |word: &str, quoted: bool, groups: &mut Vec<Vec<Term>>| -> Result<()> {
        let word = word.trim();
        if word.is_empty() {
            return Ok(());
        }
        if !quoted {
            match word.to_uppercase().as_str() {
                "NOT" | "!" => {
                    negate_next = true;
                    return Ok(());
                }
                "OR" => {
                    or_next = true;
                    return Ok(());
                }
                "AND" => {
                    or_next = false;
                    return Ok(());
                }
                _ => {}
            }
        }
        let pattern = if word.contains('*') {
            let expr = word.split('*').map(regex::escape).collect::<Vec<_>>().join(".*");
            Pattern::Wildcard(
                RegexBuilder::new(&expr)
                    .case_insensitive(true)
                    .build()
                    .map_err(|e| Error::Pattern(e.to_string()))?,
            )
        } else {
            Pattern::Substring(word.to_lowercase())
        };
        if or_next && groups.last().is_some_and(|g| !g.is_empty()) {
            groups.push(Vec::new());
        }
        groups.last_mut().expect("at least one group").push(Term { negated: negate_next, pattern });
        negate_next = false;
        or_next = false;
        Ok(())
    };

    let mut current = String::new();
    let mut in_quotes = false;
    let mut quoted = false;
    for ch in cleaned.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                quoted = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                handle(&current, quoted, &mut groups)?;
                current.clear();
                quoted = false;
            }
            c => current.push(c),
        }
    }
    handle(&current, quoted, &mut groups)?;

    groups.retain(|g| !g.is_empty());
    Ok(if groups.is_empty() { None } else { Some(groups) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str, mode: SearchMode) -> CompiledSearch {
        CompiledSearch::compile(&SearchSpec { query: query.into(), mode, ..Default::default() })
            .unwrap()
            .expect("non-empty query")
    }

    fn hit(query: &str, text: &str) -> bool {
        search(query, SearchMode::Wildcard).matches_group(text)
    }

    #[test]
    fn empty_and_keyword_only_queries_do_not_filter() {
        for q in ["", "   ", "OR", "NOT AND"] {
            let s = CompiledSearch::compile(&SearchSpec { query: q.into(), ..Default::default() }).unwrap();
            assert!(s.is_none(), "{q:?}");
        }
    }

    #[test]
    fn a_regular_expression_can_tell_capitals_from_small_letters() {
        let found = |regex_case_sensitive: bool, mode: SearchMode| {
            let spec = SearchSpec { query: "Invoice".into(), mode, regex_case_sensitive, ..Default::default() };
            CompiledSearch::compile(&spec).unwrap().unwrap().matches(&SearchFields { description: "an invoice", ..Default::default() })
        };
        assert!(found(false, SearchMode::Regex) && !found(true, SearchMode::Regex));
        assert!(found(true, SearchMode::Contains) && found(true, SearchMode::Wildcard), "the others never do");
    }

    #[test]
    fn terms_are_anded_and_case_insensitive() {
        assert!(hit("hello WORLD", "Hello there, world"));
        assert!(!hit("hello mars", "Hello there, world"));
        assert!(hit("ÄPFEL", "grüne äpfel"));
    }

    #[test]
    fn or_and_not_follow_sql_precedence() {
        // foo OR bar baz  ==  foo OR (bar AND baz)
        assert!(hit("foo OR bar baz", "foo"));
        assert!(hit("foo OR bar baz", "bar baz"));
        assert!(!hit("foo OR bar baz", "bar"));
        assert!(hit("cat NOT dog", "a cat"));
        assert!(!hit("cat NOT dog", "a cat and a dog"));
        assert!(hit("cat ! dog", "cat"));
    }

    #[test]
    fn quotes_make_phrases_and_literals() {
        assert!(hit("\"hello world\"", "say hello world"));
        assert!(!hit("\"hello world\"", "hello big world"));
        // A quoted keyword is just text.
        assert!(hit("\"or\"", "more"));
    }

    #[test]
    fn wildcards() {
        assert!(hit("h*o", "say hello"));
        assert!(!hit("h*z", "say hello"));
        assert!(hit("a*c", "A.b.C"));
    }

    #[test]
    fn contains_and_regex_modes() {
        let c = search("a OR b", SearchMode::Contains);
        assert!(c.matches_group("xa or by"));
        assert!(!c.matches_group("a"));
        let r = search(r"^\d{3}-\d{4}$", SearchMode::Regex);
        assert!(r.matches_group("555-1234"));
        assert!(!r.matches_group("call 555-1234"));
        let bad = CompiledSearch::compile(&SearchSpec { query: "(".into(), mode: SearchMode::Regex, ..Default::default() });
        assert!(matches!(bad, Err(Error::Pattern(_))));
    }

    #[test]
    fn a_prefix_adds_its_field_to_the_ticked_ones() {
        let with = |query: &str, scopes: SearchScopes| CompiledSearch::compile(&SearchSpec { query: query.into(), mode: SearchMode::Contains, scopes, ..Default::default() }).unwrap().unwrap();
        let all = SearchScopes { description: true, full_text: true, quick_paste: true };
        let full = SearchFields { description: "top", quick_paste: Some("sig"), full_text: Some("top and tail"), image_text: None };
        // /q also searches the full text when that is ticked, and the description for what was typed.
        assert!(with("/q tail", all).matches(&full));
        assert!(!with("/q tail", SearchScopes::default()).matches(&full));
        assert!(with("/q sig", SearchScopes::default()).matches(&full));
        assert!(!with("/q top", SearchScopes::default()).matches(&full), "the description is searched for \"/q top\"");
        assert!(with("\\q top", SearchScopes::default()).matches(&SearchFields { description: "type \\q top", ..Default::default() }));
        // /f searches the quick-paste text for what was typed.
        assert!(with("/f tail", SearchScopes::default()).matches(&full));
        assert!(!with("/f sig", all).matches(&full));
        assert!(with("/f sig", all).matches(&SearchFields { quick_paste: Some("/f sig"), ..Default::default() }));
        // A group is found by its name, where the description of a clip is.
        assert!(with("wor", SearchScopes::default()).matches_group("Work"));
        assert!(!with("wor", SearchScopes { description: false, full_text: true, quick_paste: false }).matches_group("Work"));
        assert!(CompiledSearch::compile(&SearchSpec { query: "/q ".into(), ..Default::default() }).unwrap().is_none());
    }

    #[test]
    fn scopes_and_prefixes() {
        let fields = SearchFields {
            description: "short desc",
            quick_paste: Some("sig"),
            full_text: Some("short desc and a long tail"),
            image_text: None,
        };
        assert!(search("desc", SearchMode::Wildcard).matches(&fields));
        assert!(!search("tail", SearchMode::Wildcard).matches(&fields));
        assert!(search("/f tail", SearchMode::Wildcard).matches(&fields));
        assert!(!search("/f sig", SearchMode::Wildcard).matches(&fields));
        assert!(search("/q sig", SearchMode::Wildcard).matches(&fields));
        assert!(!search("/q desc", SearchMode::Wildcard).matches(&fields));
        assert!(search("/f tail", SearchMode::Wildcard).needs_full_text());

        let all = CompiledSearch::compile(&SearchSpec {
            query: "sig".into(),
            mode: SearchMode::Wildcard,
            scopes: SearchScopes { description: true, full_text: true, quick_paste: true },
            ..Default::default()
        })
        .unwrap()
        .unwrap();
        assert!(all.matches(&fields));
        // A missing field never matches, even for negated terms (SQL NULL semantics).
        let no_qp = SearchFields { quick_paste: None, ..fields };
        assert!(!search("/q NOT zzz", SearchMode::Wildcard).matches(&no_qp));
    }

    #[test]
    fn image_text_is_searched_with_the_description_and_the_full_text() {
        let image = SearchFields { description: "Image 640 × 480", image_text: Some("Invoice 48213\nTotal due"), ..Default::default() };
        // The default scope (description only) finds an image by the words in it.
        assert!(search("invoice", SearchMode::Wildcard).matches(&image));
        assert!(search("48213 total", SearchMode::Wildcard).matches(&image));
        assert!(search("/f total due", SearchMode::Wildcard).matches(&image));
        assert!(search("invoice.*due", SearchMode::Regex).matches(&SearchFields { image_text: Some("Invoice 48213 Total due"), ..image }));
        assert!(!search("receipt", SearchMode::Wildcard).matches(&image));
        // A search of the quick-paste text does not find it.
        let quick = search("/q invoice", SearchMode::Wildcard);
        assert!(!quick.matches(&image));
        let only = SearchScopes { description: false, full_text: false, quick_paste: true };
        let quick = CompiledSearch::compile(&SearchSpec { query: "invoice".into(), mode: SearchMode::Wildcard, scopes: only, ..Default::default() }).unwrap().unwrap();
        assert!(!quick.needs_image_text() && !quick.matches(&image));
        // An image that has not been read yet only matches on its description.
        let unread = SearchFields { image_text: None, ..image };
        assert!(!search("invoice", SearchMode::Wildcard).matches(&unread));
        assert!(search("640", SearchMode::Wildcard).matches(&unread));
    }
}
