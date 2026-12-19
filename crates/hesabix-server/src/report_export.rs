//! Pure-Rust financial report exporter producing valid PDF 1.4, OOXML `.xlsx`,
//! and formula-safe UTF-8 BOM `.csv` binaries with zero external dependencies,
//! zero `unsafe`, and zero floating-point arithmetic.

use serde::Deserialize;

/// Supported downloadable report export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    /// Adobe PDF 1.4 vector table report.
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

/// Renders a `ReportTable` into the requested binary format.
#[must_use]
pub fn render_report(table: &ReportTable, format: ExportFormat) -> Vec<u8> {
    match format {
        ExportFormat::Csv => render_csv(table),
        ExportFormat::Xlsx => render_xlsx(table),
        ExportFormat::Pdf => render_pdf(table),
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

fn pdf_ascii(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in s.chars().take(max_chars) {
        let mapped = match ch {
            '\\' => "\\\\".to_owned(),
            '(' => "\\(".to_owned(),
            ')' => "\\)".to_owned(),
            c if c.is_ascii() && !c.is_ascii_control() => c.to_string(),
            '۰' => "0".to_owned(),
            '۱' => "1".to_owned(),
            '۲' => "2".to_owned(),
            '۳' => "3".to_owned(),
            '۴' => "4".to_owned(),
            '۵' => "5".to_owned(),
            '۶' => "6".to_owned(),
            '۷' => "7".to_owned(),
            '۸' => "8".to_owned(),
            '۹' => "9".to_owned(),
            ' ' => " ".to_owned(),
            _ => "?".to_owned(),
        };
        out.push_str(&mapped);
    }
    out
}

fn pdf_utf16be_hex(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in s.encode_utf16() {
        out.push_str(&format!("{unit:04X}"));
    }
    out.push('>');
    out
}

/// Renders a valid multi-page `%PDF-1.4` vector report document using integer points (zero floats).
#[must_use]
pub fn render_pdf(table: &ReportTable) -> Vec<u8> {
    let page_w = 595i32;
    let page_h = 842i32;
    let margin = 36i32;
    let content_w = page_w - margin * 2;
    let col_count = table.headers.len().max(1);
    let col_w = content_w / i32::try_from(col_count).unwrap_or(1);
    let rows_per_page = 30usize;
    let total_pages = table.rows.len().max(1).div_ceil(rows_per_page);

    let mut page_streams: Vec<String> = Vec::with_capacity(total_pages);
    for p in 0..total_pages {
        let mut s = String::new();
        // Teal header banner
        s.push_str(&format!(
            "0.059 0.463 0.431 rg\n{margin} {} {content_w} 54 re f\n",
            page_h - margin - 54
        ));
        s.push_str("1 1 1 rg\n");
        s.push_str(&format!(
            "BT /F2 15 Tf {} {} Td ({}) Tj ET\n",
            margin + 12,
            page_h - margin - 26,
            pdf_ascii(&table.title, 70)
        ));
        s.push_str(&format!(
            "BT /F1 9 Tf {} {} Td ({}  |  Page {}/{}) Tj ET\n",
            margin + 12,
            page_h - margin - 43,
            pdf_ascii(&table.subtitle, 80),
            p + 1,
            total_pages
        ));

        // Table header row
        let mut y = page_h - margin - 82;
        s.push_str(&format!(
            "0.886 0.910 0.941 rg\n{margin} {} {content_w} 22 re f\n",
            y
        ));
        s.push_str("0.059 0.090 0.165 rg\n");
        for (ci, h) in table.headers.iter().enumerate() {
            let x = margin + i32::try_from(ci).unwrap_or(0) * col_w + 4;
            s.push_str(&format!(
                "BT /F2 9 Tf {x} {} Td ({}) Tj ET\n",
                y + 7,
                pdf_ascii(h, 24)
            ));
        }

        let start = p * rows_per_page;
        let end = (start + rows_per_page).min(table.rows.len());
        for (ri, row) in table.rows.get(start..end).unwrap_or(&[]).iter().enumerate() {
            y -= 20;
            if ri % 2 == 1 {
                s.push_str(&format!(
                    "0.965 0.973 0.984 rg\n{margin} {y} {content_w} 20 re f\n"
                ));
            }
            s.push_str("0.886 0.910 0.941 RG 0.5 w\n");
            s.push_str(&format!("{margin} {y} m {} {y} l S\n", margin + content_w));
            s.push_str("0.118 0.161 0.231 rg\n");
            for (ci, cell) in row.iter().enumerate() {
                let x = margin + i32::try_from(ci).unwrap_or(0) * col_w + 4;
                s.push_str(&format!(
                    "BT /F1 8 Tf {x} {} Td ({}) Tj ET\n",
                    y + 6,
                    pdf_ascii(cell, 26)
                ));
            }
        }

        if p + 1 == total_pages && !table.summary.is_empty() {
            y -= 30;
            let box_h = i32::try_from(table.summary.len()).unwrap_or(1) * 16 + 14;
            if y - box_h >= margin {
                s.push_str(&format!(
                    "0.941 0.992 0.980 rg\n{margin} {} {content_w} {box_h} re f\n",
                    y - box_h + 18
                ));
                s.push_str("0.059 0.463 0.431 rg\n");
                for (k, v) in &table.summary {
                    s.push_str(&format!(
                        "BT /F2 9 Tf {} {} Td ({}: {}) Tj ET\n",
                        margin + 10,
                        y,
                        pdf_ascii(k, 36),
                        pdf_ascii(v, 36)
                    ));
                    y -= 16;
                }
            }
        }

        // Footer
        s.push_str("0.392 0.455 0.545 rg\n");
        s.push_str(&format!(
            "BT /F1 8 Tf {margin} {} Td (Generated by Hesabix v2 Pure-Rust Reporting Engine) Tj ET\n",
            margin - 10
        ));
        page_streams.push(s);
    }

    // Object numbering:
    // 1 = Catalog, 2 = Pages, 3 = F1 (Helvetica), 4 = F2 (Helvetica-Bold), 5 = Info
    // For each page p: 6 + p*2 = Page, 6 + p*2 + 1 = Content stream
    let mut pdf = Vec::<u8>::new();
    let mut offsets = Vec::<usize>::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let push_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, num: usize, body: &[u8]| {
        offs.push(buf.len());
        buf.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        buf.extend_from_slice(body);
        buf.extend_from_slice(b"\nendobj\n");
    };

    push_obj(
        &mut pdf,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );

    let kids: Vec<String> = (0..total_pages)
        .map(|p| format!("{} 0 R", 6 + p * 2))
        .collect();
    push_obj(
        &mut pdf,
        &mut offsets,
        2,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {total_pages} >>",
            kids.join(" ")
        )
        .as_bytes(),
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        3,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        4,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        5,
        format!(
            "<< /Title {} /Producer (Hesabix v2) >>",
            pdf_utf16be_hex(&table.title)
        )
        .as_bytes(),
    );

    for (p, stream) in page_streams.iter().enumerate() {
        let page_num = 6 + p * 2;
        let content_num = page_num + 1;
        push_obj(
            &mut pdf,
            &mut offsets,
            page_num,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w} {page_h}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_num} 0 R >>"
            )
            .as_bytes(),
        );
        let sb = stream.as_bytes();
        let mut content_body = format!("<< /Length {} >>\nstream\n", sb.len()).into_bytes();
        content_body.extend_from_slice(sb);
        content_body.extend_from_slice(b"\nendstream");
        push_obj(&mut pdf, &mut offsets, content_num, &content_body);
    }

    let xref_offset = pdf.len();
    let total_objs = offsets.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {total_objs}\n").as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {total_objs} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(csv_s.contains("'=CMD|evil"));
        assert!(csv_s.contains("-250000"));

        let xlsx = render_xlsx(&t);
        assert!(xlsx.starts_with(&[b'P', b'K', 0x03, 0x04]));
        assert!(xlsx.windows(4).any(|w| w == [b'P', b'K', 0x05, 0x06]));
        let xlsx_s = String::from_utf8_lossy(&xlsx);
        assert!(xlsx_s.contains("&apos;=CMD|evil"));
        assert!(xlsx_s.contains("صندوق مرکزی"));

        let pdf = render_pdf(&t);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        let pdf_s = String::from_utf8_lossy(&pdf);
        assert!(pdf_s.contains("xref\n"));
        assert!(pdf_s.trim_end().ends_with("%%EOF"));
    }
}
