// SPDX-License-Identifier: AGPL-3.0-or-later
//! What regular expressions like `\p{L}` ask, and the escaping of addresses, exactly as the Kotlin app does it: names
//! are compared and stored in this form.

use icu_properties::CodePointMapData;
use icu_properties::props::GeneralCategory as Category;

fn category(c: char) -> Category {
    CodePointMapData::<Category>::new().get(c)
}

/// `\p{L}`
pub fn is_letter(c: char) -> bool {
    use Category::{LowercaseLetter, ModifierLetter, OtherLetter, TitlecaseLetter, UppercaseLetter};
    c.is_ascii_alphabetic() || !c.is_ascii() && matches!(category(c), UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter)
}

/// `\p{M}`
pub fn is_mark(c: char) -> bool {
    !c.is_ascii() && matches!(category(c), Category::NonspacingMark | Category::SpacingMark | Category::EnclosingMark)
}

/// `\p{N}`
pub fn is_number(c: char) -> bool {
    c.is_ascii_digit() || !c.is_ascii() && matches!(category(c), Category::DecimalNumber | Category::LetterNumber | Category::OtherNumber)
}

/// `[\p{So}\p{Sk}]`
pub fn is_symbol(c: char) -> bool {
    matches!(category(c), Category::OtherSymbol | Category::ModifierSymbol)
}

/// The text with every run of characters `keep` refuses as one space, and none at the ends.
pub fn words(text: &str, keep: impl Fn(char) -> bool) -> String {
    text.split(|c| !keep(c)).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

fn escape(text: &str, also: &[u8]) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || also.contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `encodeURLPathPart`
pub fn path_part(text: &str) -> String {
    escape(text, b":@!$&'()*+,;=")
}

/// `encodeURLParameter`
pub fn parameter(text: &str) -> String {
    escape(text, b"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_marks_numbers_and_symbols() {
        assert!(is_letter('é') && is_letter('आ') && !is_letter('ी') && !is_letter('1'));
        assert!(is_mark('ी') && is_mark('\u{301}') && !is_mark('a'));
        assert!(is_number('٣') && is_number('½') && !is_number('x'));
        assert!(is_symbol('✨') && is_symbol('🤖') && is_symbol('^') && !is_symbol('['));
        assert_eq!(words("  A.B -- c ", is_letter), "A B c");
    }

    #[test]
    fn addresses_are_escaped_like_ktor_does() {
        assert_eq!(path_part("01 Söng (x)/é.mp3"), "01%20S%C3%B6ng%20(x)%2F%C3%A9.mp3");
        assert_eq!(parameter("a:(\"b\") AND c"), "a%3A%28%22b%22%29%20AND%20c");
    }
}
