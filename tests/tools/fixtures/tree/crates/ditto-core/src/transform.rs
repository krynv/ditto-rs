//! Labels in the style of crates/ditto-core/src/transform.rs, for the tests of tools/i18n_extract.py.

impl TextTransform {
    /// Label in the Special Paste menu.
    pub fn label(self) -> &'static str {
        match self {
            TextTransform::UpperCase => "UPPER CASE",
            TextTransform::LowerCase => "lower case",
            TextTransform::Capitalize => "Capitalise Case",
        }
    }

    pub fn apply(self, input: &str) -> String {
        match self {
            TextTransform::UpperCase => input.to_uppercase(),
            _ => input.replace("\r\n", " "),
        }
    }
}

#[test]
fn labels_are_those_of_the_menu() {
    assert_eq!(TextTransform::UpperCase.label(), "UPPER CASE in a test");
}
