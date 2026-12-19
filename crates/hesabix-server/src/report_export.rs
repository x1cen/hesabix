//! Pure-Rust financial report exporter producing Unicode Persian/RTL PDF
//! (`GheychiFa` embedded via `krilla` + `harfrust` + `unicode-bidi`), OOXML
//! `.xlsx`, and formula-safe UTF-8 BOM `.csv` binaries with zero `unsafe`.

use serde::Deserialize;

/// Supported downloadable report export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    /// Unicode Persian/RTL A4 PDF vector report with embedded `GheychiFa` fonts.
    Pdf,
    /// Microsoft Excel OpenXML `.xlsx` workbook (full UTF-8 Persian/Latin).
    Xlsx,
    /// Formula-injection-safe UTF-8 BOM CSV.
    #[default]
    Csv,
}

impl ExportFormat {
    /// HTTP `Content-Type` header value.
    #[must_use]
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Pdf => "application/pdf",
            Self::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Self::Csv => "text/csv; charset=utf-8",
        }
    }

    /// File extension without leading dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Xlsx => "xlsx",
            Self::Csv => "csv",
        }
    }
}

/// Tabular financial report payload rendered identically to PDF, `.xlsx`, or `.csv`.
#[derive(Debug, Clone)]
pub struct ReportTable {
    /// Report title.
    pub title: String,
    /// Subtitle (business ID, date range, generation stamp).
    pub subtitle: String,
    /// Column headers.
    pub headers: Vec<String>,
    /// True for columns that contain pure exact decimal numbers.
    pub numeric_columns: Vec<bool>,
    /// Table data rows.
    pub rows: Vec<Vec<String>>,
    /// Footer key/value summary pairs.
    pub summary: Vec<(String, String)>,
}

/// Renders a `ReportTable` into the requested binary format without a logo.
#[must_use]
pub fn render_report(table: &ReportTable, format: ExportFormat) -> Vec<u8> {
    render_report_with_logo(table, format, None)
}

/// Renders a `ReportTable` into the requested binary format, optionally
/// embedding a validated white-label raster logo `(mime, bytes)` into PDF output.
#[must_use]
pub fn render_report_with_logo(
    table: &ReportTable,
    format: ExportFormat,
    logo: Option<(&str, &[u8])>,
) -> Vec<u8> {
    match format {
        ExportFormat::Csv => render_csv(table),
        ExportFormat::Xlsx => render_xlsx(table),
        ExportFormat::Pdf => render_pdf_with_logo(table, logo),
    }
}

fn is_pure_decimal(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let bytes = t.as_bytes();
    let start = usize::from(bytes[0] == b'-' || bytes[0] == b'+');
    if start == bytes.len() {
        return false;
    }
    let mut dots = 0usize;
    let mut digits = 0usize;
    for &b in &bytes[start..] {
        if b.is_ascii_digit() {
            digits += 1;
        } else if b == b'.' && dots == 0 {
            dots += 1;
        } else {
            return false;
        }
    }
    digits > 0
}

fn neutralize_formula(cell: &str, numeric: bool) -> String {
    if numeric && is_pure_decimal(cell) {
        return cell.trim().to_owned();
    }
    match cell.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{cell}"),
        _ => cell.to_owned(),
    }
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

/// Renders a formula-injection-safe UTF-8 BOM CSV file (Excel opens Persian cleanly).
#[must_use]
pub fn render_csv(table: &ReportTable) -> Vec<u8> {
    let mut out = String::new();
    out.push('\u{FEFF}');
    if !table.title.trim().is_empty() {
        out.push_str(&csv_escape(&neutralize_formula(table.title.trim(), false)));
        out.push_str("\r\n");
    }
    out.push_str(
        &table
            .headers
            .iter()
            .map(|h| csv_escape(&neutralize_formula(h, false)))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("\r\n");

    for row in &table.rows {
        let cols: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(idx, cell)| {
                let is_num = table.numeric_columns.get(idx).copied().unwrap_or(false);
                csv_escape(&neutralize_formula(cell, is_num))
            })
            .collect();
        out.push_str(&cols.join(","));
        out.push_str("\r\n");
    }

    if !table.summary.is_empty() {
        out.push_str("\r\n");
        for (k, v) in &table.summary {
            out.push_str(&csv_escape(&neutralize_formula(k, false)));
            out.push(',');
            out.push_str(&csv_escape(&neutralize_formula(v, is_pure_decimal(v))));
            out.push_str("\r\n");
        }
    }
    out.into_bytes()
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c < ' ' && c != '\n' && c != '\r' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn excel_col_name(mut col_idx: usize) -> String {
    let mut letters = Vec::new();
    loop {
        let rem = col_idx % 26;
        letters.push((b'A' + u8::try_from(rem).unwrap_or(0)) as char);
        if col_idx < 26 {
            break;
        }
        col_idx = col_idx / 26 - 1;
    }
    letters.into_iter().rev().collect()
}

/// Renders a valid Microsoft Excel OOXML `.xlsx` archive (`STORE` method 0 + IEEE CRC-32).
#[must_use]
pub fn render_xlsx(table: &ReportTable) -> Vec<u8> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

    let workbook = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Report" sheetId="1" r:id="rId1"/>
  </sheets>
</workbook>"#;

    let workbook_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

    // Style 0 = default, Style 1 = bold white on teal header, Style 2 = bold title/summary.
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="3">
    <font><sz val="11"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font>
    <font><b/><sz val="12"/><color rgb="FF0F172A"/><name val="Calibri"/></font>
  </fonts>
  <fills count="3">
    <fill><patternFill patternType="none"/></fill>
    <fill><patternFill patternType="gray125"/></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FF0F766E"/></patternFill></fill>
  </fills>
  <borders count="1">
    <border><left/><right/><top/><bottom/><diagonal/></border>
  </borders>
  <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
  <cellXfs count="3">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1"/>
    <xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1"/>
  </cellXfs>
</styleSheet>"#;

    let mut sheet = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>"#,
    );

    let mut row_num = 1usize;
    sheet.push_str(&format!(
        r#"<row r="{row_num}"><c r="A{row_num}" t="inlineStr" s="2"><is><t>{}</t></is></c></row>"#,
        xml_escape(&neutralize_formula(&table.title, false))
    ));
    row_num += 1;

    if !table.subtitle.is_empty() {
        sheet.push_str(&format!(
            r#"<row r="{row_num}"><c r="A{row_num}" t="inlineStr"><is><t>{}</t></is></c></row>"#,
            xml_escape(&neutralize_formula(&table.subtitle, false))
        ));
        row_num += 1;
    }

    sheet.push_str(&format!(r#"<row r="{row_num}">"#));
    for (ci, h) in table.headers.iter().enumerate() {
        let cell_ref = format!("{}{row_num}", excel_col_name(ci));
        sheet.push_str(&format!(
            r#"<c r="{cell_ref}" t="inlineStr" s="1"><is><t>{}</t></is></c>"#,
            xml_escape(&neutralize_formula(h, false))
        ));
    }
    sheet.push_str("</row>");
    row_num += 1;

    for row in &table.rows {
        sheet.push_str(&format!(r#"<row r="{row_num}">"#));
        for (ci, val) in row.iter().enumerate() {
            let cell_ref = format!("{}{row_num}", excel_col_name(ci));
            let is_num = table.numeric_columns.get(ci).copied().unwrap_or(false);
            if is_num && is_pure_decimal(val) {
                sheet.push_str(&format!(
                    r#"<c r="{cell_ref}" t="n"><v>{}</v></c>"#,
                    val.trim()
                ));
            } else {
                let safe = neutralize_formula(val, false);
                sheet.push_str(&format!(
                    r#"<c r="{cell_ref}" t="inlineStr"><is><t>{}</t></is></c>"#,
                    xml_escape(&safe)
                ));
            }
        }
        sheet.push_str("</row>");
        row_num += 1;
    }

    if !table.summary.is_empty() {
        row_num += 1;
        for (k, v) in &table.summary {
            sheet.push_str(&format!(
                r#"<row r="{row_num}"><c r="A{row_num}" t="inlineStr" s="2"><is><t>{}</t></is></c>"#,
                xml_escape(&neutralize_formula(k, false))
            ));
            if is_pure_decimal(v) {
                sheet.push_str(&format!(
                    r#"<c r="B{row_num}" t="n"><v>{}</v></c></row>"#,
                    v.trim()
                ));
            } else {
                sheet.push_str(&format!(
                    r#"<c r="B{row_num}" t="inlineStr"><is><t>{}</t></is></c></row>"#,
                    xml_escape(&neutralize_formula(v, false))
                ));
            }
            row_num += 1;
        }
    }

    sheet.push_str("</sheetData></worksheet>");

    build_zip(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ])
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut central = Vec::new();
    let dos_time = 0u16;
    let dos_date = (46u16 << 9) | (12u16 << 5) | 19u16; // 2026-12-19

    for (name, data) in entries {
        let name_b = name.as_bytes();
        let offset = u32::try_from(buf.len()).unwrap_or(0);
        let crc = crc32_ieee(data);
        let size = u32::try_from(data.len()).unwrap_or(0);
        let name_len = u16::try_from(name_b.len()).unwrap_or(0);

        // Local file header
        buf.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        buf.extend_from_slice(&0u16.to_le_bytes()); // method STORE
        buf.extend_from_slice(&dos_time.to_le_bytes());
        buf.extend_from_slice(&dos_date.to_le_bytes());
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&name_len.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        buf.extend_from_slice(name_b);
        buf.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // method STORE
        central.extend_from_slice(&dos_time.to_le_bytes());
        central.extend_from_slice(&dos_date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_b);
    }

    let cd_offset = u32::try_from(buf.len()).unwrap_or(0);
    let cd_size = u32::try_from(central.len()).unwrap_or(0);
    let count = u16::try_from(entries.len()).unwrap_or(0);
    buf.extend_from_slice(&central);

    // End of central directory
    buf.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

/// Renders a multi-page Unicode Persian/RTL A4 PDF report with embedded `GheychiFa` fonts.
#[must_use]
pub fn render_pdf(table: &ReportTable) -> Vec<u8> {
    render_pdf_with_logo(table, None)
}

/// Renders a multi-page Unicode Persian/RTL A4 PDF report with embedded `GheychiFa` fonts
/// and an optional white-label raster logo `(mime, bytes)` in the header banner.
#[must_use]
pub fn render_pdf_with_logo(table: &ReportTable, logo: Option<(&str, &[u8])>) -> Vec<u8> {
    crate::pdf_engine::render_pdf_with_logo(table, logo)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_PNG: [u8; 69] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 224, 47, 203, 3, 0,
        1, 139, 0, 244, 60, 197, 32, 42, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn sample_table() -> ReportTable {
        ReportTable {
            title: "Trial Balance - تراز آزمایشی".to_owned(),
            subtitle: "Business Test | 1405".to_owned(),
            headers: vec!["Code".to_owned(), "Account".to_owned(), "Net".to_owned()],
            numeric_columns: vec![false, false, true],
            rows: vec![
                vec![
                    "10101".to_owned(),
                    "صندوق مرکزی".to_owned(),
                    "250000".to_owned(),
                ],
                vec![
                    "=CMD|evil".to_owned(),
                    "Test".to_owned(),
                    "-250000".to_owned(),
                ],
            ],
            summary: vec![("Total Net".to_owned(), "0".to_owned())],
        }
    }

    #[test]
    fn csv_xlsx_and_pdf_exports_are_structurally_valid() {
        let t = sample_table();

        let csv = render_csv(&t);
        assert!(csv.starts_with(&[0xEF, 0xBB, 0xBF]));
        let csv_s = String::from_utf8_lossy(&csv);
        assert!(csv_s.contains("Trial Balance - تراز آزمایشی"));
        assert!(csv_s.contains("'=CMD|evil"));
        assert!(csv_s.contains("-250000"));

        let xlsx = render_xlsx(&t);
        assert!(xlsx.starts_with(&[b'P', b'K', 0x03, 0x04]));
        assert!(xlsx.windows(4).any(|w| w == [b'P', b'K', 0x05, 0x06]));
        let xlsx_s = String::from_utf8_lossy(&xlsx);
        assert!(xlsx_s.contains("&apos;=CMD|evil"));
        assert!(xlsx_s.contains("صندوق مرکزی"));

        let pdf = render_pdf(&t);
        assert!(pdf.starts_with(b"%PDF-1."));
        let pdf_s = String::from_utf8_lossy(&pdf);
        assert!(pdf_s.contains("startxref"));
        assert!(pdf_s.trim_end().ends_with("%%EOF"));
        assert!(pdf_s.contains("/CIDFontType2"));
        assert!(pdf_s.contains("/Identity-H"));
        assert!(pdf_s.contains("/ToUnicode"));
        assert!(pdf_s.contains("/FontFile2"));
    }

    #[test]
    fn persian_pdf_shapes_rtl_ligatures_zwnj_and_bidi_mixed_text() {
        let salam = crate::pdf_engine::debug_shape_for_test("سلام", false, Some(true));
        assert_eq!(salam.runs.len(), 1);
        let run = &salam.runs[0];
        assert_eq!(run.glyphs.len(), 3);
        assert!(run.glyphs.iter().all(|g| g.glyph_id.to_u32() != 0));
        assert!(
            run.glyphs
                .windows(2)
                .all(|w| w[0].text_range.start >= w[1].text_range.end)
        );
        assert!(salam.width_pt > 0.0);

        let zwnj = crate::pdf_engine::debug_shape_for_test("می‌خواهم", false, Some(true));
        assert!(!zwnj.runs.is_empty());
        assert!(
            zwnj.runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .all(|g| g.glyph_id.to_u32() != 0)
        );

        let mixed = crate::pdf_engine::debug_shape_for_test("بانک ملت 10101", false, Some(true));
        assert_eq!(mixed.runs.len(), 2);
        assert_eq!(mixed.runs[0].text, "10101");
        assert_eq!(mixed.runs[1].text, "بانک ملت ");
        assert!(mixed.runs[0].width_pt > 0.0 && mixed.runs[1].width_pt > 0.0);
    }

    #[test]
    fn persian_pdf_embeds_brand_logo_and_paginates_multipage() {
        let rows: Vec<Vec<String>> = (1..=40)
            .map(|i| {
                vec![
                    format!("101{i:02}"),
                    format!("حساب بانکی شعبه {i} - پرداخت‌ها"),
                    format!("{}", i * 125_000),
                ]
            })
            .collect();
        let table = ReportTable {
            title: "تراز آزمایشی شرکت نمونه".to_owned(),
            subtitle: "سال مالی ۱۴۰۵ | گزارش فارسی".to_owned(),
            headers: vec!["کد".to_owned(), "شرح حساب".to_owned(), "مانده".to_owned()],
            numeric_columns: vec![false, false, true],
            rows,
            summary: vec![("جمع کل".to_owned(), "102500000".to_owned())],
        };

        let pdf = render_pdf_with_logo(&table, Some(("image/png", &MINIMAL_PNG)));
        assert!(pdf.starts_with(b"%PDF-1."));
        let pdf_s = String::from_utf8_lossy(&pdf);
        assert!(pdf_s.contains("startxref"));
        assert!(pdf_s.trim_end().ends_with("%%EOF"));
        assert!(pdf_s.contains("/Subtype /Image"));
        assert!(pdf_s.contains("/CIDFontType2"));
        assert!(pdf_s.contains("/ToUnicode"));
        assert!(pdf_s.contains("/Count 2"));
    }
}
