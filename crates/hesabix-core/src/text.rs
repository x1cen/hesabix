//! Persian/Arabic numeral and text normalization utilities.

/// Converts Persian (`۰-۹`) and Arabic-Indic (`٠-٩`) digits to ASCII `0-9`.
#[must_use]
pub fn normalize_digits(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            '\u{06F0}'..='\u{06F9}' => char::from_u32(u32::from('0') + (ch as u32 - 0x06F0)),
            '\u{0660}'..='\u{0669}' => char::from_u32(u32::from('0') + (ch as u32 - 0x0660)),
            _ => None,
        };
        out.push(mapped.unwrap_or(ch));
    }
    out
}

/// Normalizes Arabic letter variants (`ي`/`ك`) to Persian (`ی`/`ک`) and digits to ASCII,
/// while strictly preserving Persian ZWNJ half-spaces (`U+200C`).
#[must_use]
pub fn normalize_persian_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\u{064A}' => out.push('\u{06CC}'), // Arabic Yeh -> Persian Yeh
            '\u{0643}' => out.push('\u{06A9}'), // Arabic Kaf -> Persian Kaf
            '\u{06F0}'..='\u{06F9}' => {
                if let Some(d) = char::from_u32(u32::from('0') + (ch as u32 - 0x06F0)) {
                    out.push(d);
                }
            }
            '\u{0660}'..='\u{0669}' => {
                if let Some(d) = char::from_u32(u32::from('0') + (ch as u32 - 0x0660)) {
                    out.push(d);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Produces a folded search key for FTS5 indexing so queries match with or without
/// ZWNJ (`U+200C`), Arabic Yeh/Kaf, Persian digits, or uppercase Latin letters.
#[must_use]
pub fn search_fold(input: &str) -> String {
    let norm = normalize_persian_text(input);
    let mut out = String::with_capacity(norm.len());
    let mut prev_space = true;
    for ch in norm.chars().flat_map(char::to_lowercase) {
        if ch == '\u{200C}' || ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Cleans a user-typed decimal string (strips thousand separators, converts Persian
/// decimal separator `٫` and digits to ASCII).
#[must_use]
pub fn sanitize_numeric_input(input: &str) -> String {
    let norm = normalize_digits(input);
    let mut out = String::with_capacity(norm.len());
    for ch in norm.chars() {
        match ch {
            ',' | '\u{066C}' | '_' | ' ' | '\u{00A0}' | '\u{200C}' => {}
            '\u{066B}' => out.push('.'), // Arabic decimal separator
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_persian_digits_and_preserves_zwnj() {
        assert_eq!(normalize_digits("۱۲۳٤٥٦۷۸۹۰"), "1234567890");
        assert_eq!(
            normalize_persian_text("كسب\u{200C}وكار يكي"),
            "کسب\u{200C}وکار یکی"
        );
        assert_eq!(search_fold("كسب\u{200C}وكار ABC"), "کسب وکار abc");
        assert_eq!(search_fold("کسب وکار abc"), "کسب وکار abc");
        assert_eq!(sanitize_numeric_input("۱۲۵٬۰۰۰٫۵۰"), "125000.50");
    }
}
