//! Pure-Rust barcode validation (EAN-13) and XML-escaped SVG Code39 label generator (`Wave 3`).

/// Validates a 13-digit EAN-13 barcode check digit.
#[must_use]
pub fn validate_ean13(code: &str) -> bool {
    let bytes = code.trim().as_bytes();
    if bytes.len() != 13 || !bytes.iter().all(u8::is_ascii_digit) {
        return false;
    }
    let sum: u32 = bytes
        .iter()
        .take(12)
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i % 2 == 0 { d } else { d * 3 }
        })
        .sum();
    let expected = (10 - (sum % 10)) % 10;
    u32::from(bytes[12] - b'0') == expected
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn code39_pattern(ch: char) -> &'static str {
    match ch.to_ascii_uppercase() {
        '0' => "nnnwwnwnn",
        '1' => "wnnwnnnnw",
        '2' => "nnwwnnnnw",
        '3' => "wnwwnnnnn",
        '4' => "nnnwwnnnw",
        '5' => "wnnwwnnnn",
        '6' => "nnwwwnnnn",
        '7' => "nnnwnnwnw",
        '8' => "wnnwnnwnn",
        '9' => "nnwwnnwnn",
        'A' => "wnnnnwnnw",
        'B' => "nnwnnwnnw",
        'C' => "wnwnnwnnn",
        'D' => "nnnnwwnnw",
        'E' => "wnnnwwnnn",
        'F' => "nnwnwwnnn",
        'G' => "nnnnnwwnw",
        'H' => "wnnnnwwnn",
        'I' => "nnwnnwwnn",
        'J' => "nnnnwwwnn",
        'K' => "wnnnnnnww",
        'L' => "nnwnnnnww",
        'M' => "wnwnnnnwn",
        'N' => "nnnnwnnww",
        'O' => "wnnnwnnwn",
        'P' => "nnwnwnnwn",
        'Q' => "nnnnnnwww",
        'R' => "wnnnnnwwn",
        'S' => "nnwnnnwwn",
        'T' => "nnnnwnwwn",
        'U' => "wwnnnnnnw",
        'V' => "nwwnnnnnw",
        'W' => "wwwnnnnnn",
        'X' => "nwnnwnnnw",
        'Y' => "wwnnwnnnn",
        'Z' => "nwwnwnnnn",
        '-' => "nwnnnnwnw",
        '.' => "wwnnnnwnn",
        ' ' => "nwwnnnwnn",
        '*' => "nwnnwnwnn",
        _ => "nwnnnnwnw",
    }
}

/// Renders a crisp, print-ready Code39 SVG barcode label with XML-escaped title/caption.
#[must_use]
pub fn render_barcode_label_svg(code: &str, title: &str, price_label: Option<&str>) -> String {
    let clean_code: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ' '))
        .take(32)
        .collect();
    let wrapped = format!("*{clean_code}*");
    let mut x = 10u32;
    let bar_h = 56u32;
    let mut rects = String::new();
    for ch in wrapped.chars() {
        for (idx, sym) in code39_pattern(ch).bytes().enumerate() {
            let w = if sym == b'w' { 3u32 } else { 1u32 };
            if idx % 2 == 0 {
                rects.push_str(&format!(
                    "<rect x=\"{x}\" y=\"22\" width=\"{w}\" height=\"{bar_h}\" fill=\"#0f172a\"/>"
                ));
            }
            x += w;
        }
        x += 2;
    }
    let width = x + 10;
    let price_svg = price_label.map_or_else(String::new, |p| {
        format!(
            "<text x=\"{}\" y=\"110\" font-size=\"11\" font-weight=\"bold\" text-anchor=\"middle\" fill=\"#0f766e\">{}</text>",
            width / 2,
            xml_escape(p)
        )
    });
    let height = if price_label.is_some() { 122 } else { 104 };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\
         <rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\
         <text x=\"{}\" y=\"15\" font-size=\"11\" text-anchor=\"middle\" fill=\"#0f172a\">{}</text>\
         {rects}\
         <text x=\"{}\" y=\"94\" font-size=\"10\" font-family=\"monospace\" text-anchor=\"middle\" fill=\"#334155\">{}</text>\
         {price_svg}</svg>",
        width / 2,
        xml_escape(title),
        width / 2,
        xml_escape(&clean_code),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ean13_and_barcode_svg_escape_caption() {
        assert!(validate_ean13("6260123456786"));
        assert!(!validate_ean13("6260123456787"));
        let svg = render_barcode_label_svg("SKU-1001", "<کالا>", Some("250,000 ریال"));
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("&lt;کالا&gt;"));
        assert!(svg.contains("SKU-1001"));
    }
}
