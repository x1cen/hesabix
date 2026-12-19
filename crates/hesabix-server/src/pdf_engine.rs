//! Pure-Rust Persian/RTL PDF rendering engine backed by `krilla`, `harfrust`,
//! and `unicode-bidi`, embedding the bundled `GheychiFa` TrueType fonts
//! (Vazirmatn + Plus Jakarta Sans, SIL OFL 1.1) with CIDFont subsetting,
//! `ToUnicode` CMap, `/ReversedChars`/`/ActualText` copy-paste support, and
//! white-label raster brand logo embedding.

use crate::report_export::ReportTable;
use harfrust::{
    BufferFlags, Direction, FontRef, Language, ShapeOptions, ShaperData, UnicodeBuffer,
};
use krilla::Data;
use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, Stroke};
use krilla::surface::Surface;
use krilla::text::{Font as KrillaFont, GlyphId, KrillaGlyph};
use std::str::FromStr;
use std::sync::OnceLock;
use unicode_bidi::{BidiInfo, Level};

const FONT_REGULAR_BYTES: &[u8] =
    include_bytes!("../../hesabix-app/assets/fonts/GheychiFa-Regular.ttf");
const FONT_SEMIBOLD_BYTES: &[u8] =
    include_bytes!("../../hesabix-app/assets/fonts/GheychiFa-SemiBold.ttf");

const PAGE_W: f32 = 595.0;
const PAGE_H: f32 = 842.0;
const MARGIN: f32 = 36.0;
const CONTENT_W: f32 = PAGE_W - MARGIN * 2.0;
const BANNER_H: f32 = 58.0;
const TABLE_HEADER_H: f32 = 24.0;
const ROW_H: f32 = 21.0;
const ROWS_PER_PAGE: usize = 28;
const SUMMARY_LINE_H: f32 = 16.0;
const SUMMARY_PAD_Y: f32 = 12.0;
const FOOTER_Y: f32 = PAGE_H - 22.0;
const CELL_PAD_X: f32 = 6.0;

const COLOR_TEAL: (u8, u8, u8) = (15, 118, 110);
const COLOR_MINT_TEXT: (u8, u8, u8) = (204, 251, 241);
const COLOR_WHITE: (u8, u8, u8) = (255, 255, 255);
const COLOR_SLATE_HEADER: (u8, u8, u8) = (226, 232, 240);
const COLOR_SLATE_DARK: (u8, u8, u8) = (15, 23, 42);
const COLOR_TEXT: (u8, u8, u8) = (30, 41, 59);
const COLOR_MUTED: (u8, u8, u8) = (100, 116, 139);
const COLOR_ROW_ALT: (u8, u8, u8) = (248, 250, 252);
const COLOR_RULE: (u8, u8, u8) = (226, 232, 240);
const COLOR_SUMMARY_BG: (u8, u8, u8) = (240, 253, 250);
const COLOR_SUMMARY_BORDER: (u8, u8, u8) = (153, 246, 228);

fn to_rgb(c: (u8, u8, u8)) -> rgb::Color {
    rgb::Color::new(c.0, c.1, c.2)
}

struct LoadedFont {
    krilla: KrillaFont,
    shaper_data: ShaperData,
    raw: &'static [u8],
    units_per_em: f32,
}

impl LoadedFont {
    fn load(raw: &'static [u8]) -> Option<Self> {
        let krilla = KrillaFont::new(Data::from(raw), 0)?;
        let font_ref = FontRef::new(raw).ok()?;
        let shaper_data = ShaperData::new(&font_ref);
        let units_per_em = shaper_data.shaper(&font_ref).build().units_per_em() as f32;
        if units_per_em <= 0.0 {
            return None;
        }
        Some(Self {
            krilla,
            shaper_data,
            raw,
            units_per_em,
        })
    }
}

struct PdfFonts {
    regular: LoadedFont,
    semibold: LoadedFont,
}

fn pdf_fonts() -> Option<&'static PdfFonts> {
    static PDF_FONTS: OnceLock<Option<PdfFonts>> = OnceLock::new();
    PDF_FONTS
        .get_or_init(|| {
            Some(PdfFonts {
                regular: LoadedFont::load(FONT_REGULAR_BYTES)?,
                semibold: LoadedFont::load(FONT_SEMIBOLD_BYTES)?,
            })
        })
        .as_ref()
}

/// Returns `true` if `text` contains any RTL script codepoint (Hebrew, Arabic,
/// Persian, or Arabic Presentation Forms).
pub(crate) fn contains_rtl(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\u{0590}'..='\u{08FF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
        )
    })
}

fn sanitize_single_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = false;
    for ch in text.chars() {
        let normalized = match ch {
            '\r' | '\n' | '\t' => ' ',
            c if c.is_ascii_control() => ' ',
            c => c,
        };
        if normalized == ' ' {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(normalized);
            prev_space = false;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut clamped = idx.min(s.len());
    while clamped > 0 && !s.is_char_boundary(clamped) {
        clamped -= 1;
    }
    clamped
}

/// A single directional visual run shaped by HarfRust.
pub(crate) struct ShapedRun {
    /// Logical slice of the sanitized line covered by this run.
    pub(crate) text: String,
    /// Positioned glyphs ready for `krilla::surface::Surface::draw_glyphs`.
    pub(crate) glyphs: Vec<KrillaGlyph>,
    /// Total visual width of the run in PDF points.
    pub(crate) width_pt: f32,
}

/// A single-line sequence of visual runs ordered left-to-right.
pub(crate) struct ShapedLine {
    /// Visual left-to-right shaped runs.
    pub(crate) runs: Vec<ShapedRun>,
    /// Total width across all runs in PDF points.
    pub(crate) width_pt: f32,
}

fn shape_line(
    text: &str,
    font: &LoadedFont,
    font_size: f32,
    force_rtl_base: Option<bool>,
) -> ShapedLine {
    let clean = sanitize_single_line(text);
    if clean.is_empty() || font_size <= 0.0 {
        return ShapedLine {
            runs: Vec::new(),
            width_pt: 0.0,
        };
    }

    let Ok(font_ref) = FontRef::new(font.raw) else {
        return ShapedLine {
            runs: Vec::new(),
            width_pt: 0.0,
        };
    };
    let shaper = font.shaper_data.shaper(&font_ref).build();
    let use_rtl_base = force_rtl_base.unwrap_or_else(|| contains_rtl(&clean));
    let base_level = Some(if use_rtl_base {
        Level::rtl()
    } else {
        Level::ltr()
    });
    let bidi = BidiInfo::new(&clean, base_level);

    let mut runs = Vec::new();
    let mut total_width = 0.0f32;
    let fa_lang = Language::from_str("fa").ok();

    for para in &bidi.paragraphs {
        let (levels, visual_runs) = bidi.visual_runs(para, para.range.clone());
        for run_range in visual_runs {
            let Some(run_slice) = clean.get(run_range.clone()) else {
                continue;
            };
            if run_slice.is_empty() {
                continue;
            }
            let is_rtl = levels.get(run_range.start).is_some_and(Level::is_rtl);

            let mut buf = UnicodeBuffer::new();
            buf.push_str(run_slice);
            buf.set_flags(BufferFlags::REMOVE_DEFAULT_IGNORABLES);
            buf.guess_segment_properties();
            buf.set_direction(if is_rtl {
                Direction::RightToLeft
            } else {
                Direction::LeftToRight
            });
            if is_rtl && let Some(ref lang) = fa_lang {
                buf.set_language(lang.clone());
            }

            let output = shaper.shape(buf, ShapeOptions::default());
            let infos = output.glyph_infos();
            let positions = output.glyph_positions();
            let mut glyphs = Vec::with_capacity(output.len());
            let mut run_width = 0.0f32;

            for i in 0..output.len() {
                let (Some(info), Some(pos)) = (infos.get(i), positions.get(i)) else {
                    continue;
                };
                let start = clamp_char_boundary(run_slice, info.cluster as usize);
                let end_raw = if is_rtl {
                    let mut e = i.checked_sub(1);
                    while let Some(idx) = e {
                        if infos.get(idx).is_some_and(|g| g.cluster == info.cluster) {
                            e = idx.checked_sub(1);
                        } else {
                            break;
                        }
                    }
                    e.and_then(|idx| infos.get(idx))
                        .map_or(run_slice.len(), |g| g.cluster as usize)
                } else {
                    let mut e = i.checked_add(1);
                    while let Some(idx) = e {
                        if infos.get(idx).is_some_and(|g| g.cluster == info.cluster) {
                            e = idx.checked_add(1);
                        } else {
                            break;
                        }
                    }
                    e.and_then(|idx| infos.get(idx))
                        .map_or(run_slice.len(), |g| g.cluster as usize)
                };
                let end = clamp_char_boundary(run_slice, end_raw).max(start);

                let x_adv_norm = pos.x_advance as f32 / font.units_per_em;
                let x_off_norm = pos.x_offset as f32 / font.units_per_em;
                let y_off_norm = pos.y_offset as f32 / font.units_per_em;
                let y_adv_norm = pos.y_advance as f32 / font.units_per_em;

                run_width += x_adv_norm * font_size;
                glyphs.push(KrillaGlyph::new(
                    GlyphId::new(info.glyph_id),
                    x_adv_norm,
                    x_off_norm,
                    y_off_norm,
                    y_adv_norm,
                    start..end,
                    None,
                ));
            }

            if !glyphs.is_empty() {
                total_width += run_width;
                runs.push(ShapedRun {
                    text: run_slice.to_owned(),
                    glyphs,
                    width_pt: run_width,
                });
            }
        }
    }

    ShapedLine {
        runs,
        width_pt: total_width,
    }
}

fn shape_fitted_line(
    text: &str,
    font: &LoadedFont,
    font_size: f32,
    max_width_pt: f32,
    force_rtl_base: Option<bool>,
) -> ShapedLine {
    let clean = sanitize_single_line(text);
    let full = shape_line(&clean, font, font_size, force_rtl_base);
    if max_width_pt <= 0.0 || full.width_pt <= max_width_pt {
        return full;
    }

    let boundaries: Vec<usize> = clean.char_indices().map(|(idx, _)| idx).collect();
    let mut lo = 0usize;
    let mut hi = boundaries.len();
    let mut best = String::new();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let byte_end = boundaries.get(mid).copied().unwrap_or(clean.len());
        let prefix = clean.get(..byte_end).unwrap_or("").trim_end();
        let candidate = if prefix.is_empty() {
            "…".to_owned()
        } else {
            format!("{prefix}…")
        };
        let shaped = shape_line(&candidate, font, font_size, force_rtl_base);
        if shaped.width_pt <= max_width_pt {
            best = candidate;
            lo = mid;
        } else {
            hi = mid.saturating_sub(1);
        }
    }
    if best.is_empty() {
        return shape_line("…", font, font_size, force_rtl_base);
    }
    shape_line(&best, font, font_size, force_rtl_base)
}

#[derive(Clone, Copy)]
enum HAlign {
    Left,
    Right,
}

fn solid_fill(color: (u8, u8, u8)) -> Fill {
    Fill {
        paint: to_rgb(color).into(),
        opacity: NormalizedF32::ONE,
        rule: FillRule::default(),
    }
}

fn draw_rect(
    surface: &mut Surface<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fill: Option<(u8, u8, u8)>,
    stroke: Option<((u8, u8, u8), f32)>,
) {
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.push_rect(rect);
    let Some(path) = pb.finish() else {
        return;
    };
    surface.set_fill(fill.map(solid_fill));
    surface.set_stroke(stroke.map(|(c, width)| Stroke {
        paint: to_rgb(c).into(),
        width,
        ..Default::default()
    }));
    surface.draw_path(&path);
}

#[allow(clippy::too_many_arguments)]
fn draw_rounded_rect(
    surface: &mut Surface<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    fill: Option<(u8, u8, u8)>,
    stroke: Option<((u8, u8, u8), f32)>,
) {
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.01 {
        draw_rect(surface, x, y, w, h, fill, stroke);
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };
    surface.set_fill(fill.map(solid_fill));
    surface.set_stroke(stroke.map(|(c, width)| Stroke {
        paint: to_rgb(c).into(),
        width,
        ..Default::default()
    }));
    surface.draw_path(&path);
}

fn draw_line(surface: &mut Surface<'_>, x1: f32, y1: f32, x2: f32, y2: f32, color: (u8, u8, u8)) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    let Some(path) = pb.finish() else {
        return;
    };
    surface.set_fill(None);
    surface.set_stroke(Some(Stroke {
        paint: to_rgb(color).into(),
        width: 0.5,
        ..Default::default()
    }));
    surface.draw_path(&path);
}

#[allow(clippy::too_many_arguments)]
fn draw_shaped_line(
    surface: &mut Surface<'_>,
    line: &ShapedLine,
    font: &LoadedFont,
    font_size: f32,
    x_left: f32,
    box_width: f32,
    baseline_y: f32,
    align: HAlign,
    color: (u8, u8, u8),
) {
    if line.runs.is_empty() {
        return;
    }
    let mut cur_x = match align {
        HAlign::Left => x_left,
        HAlign::Right => x_left + (box_width - line.width_pt).max(0.0),
    };
    surface.set_fill(Some(solid_fill(color)));
    surface.set_stroke(None);
    for run in &line.runs {
        surface.draw_glyphs(
            Point::from_xy(cur_x, baseline_y),
            &run.glyphs,
            font.krilla.clone(),
            &run.text,
            font_size,
            false,
        );
        cur_x += run.width_pt;
    }
}

fn decode_logo_image(mime: &str, bytes: &[u8]) -> Option<Image> {
    if bytes.is_empty() {
        return None;
    }
    let data = Data::from(bytes.to_vec());
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => Image::from_png(data, true).ok(),
        "image/jpeg" | "image/jpg" => Image::from_jpeg(data, true).ok(),
        "image/webp" => Image::from_webp(data, true).ok(),
        _ => None,
    }
}

fn compute_column_widths(table: &ReportTable) -> Vec<f32> {
    let count = table.headers.len();
    if count == 0 {
        return vec![CONTENT_W];
    }
    let weights: Vec<f32> = table
        .headers
        .iter()
        .enumerate()
        .map(|(idx, header)| {
            let is_num = table.numeric_columns.get(idx).copied().unwrap_or(false);
            if is_num {
                return 1.05;
            }
            let h = header.trim().to_ascii_lowercase();
            if matches!(
                h.as_str(),
                "code" | "unit" | "qty" | "کد" | "واحد" | "تعداد" | "ردیف"
            ) {
                0.95
            } else if matches!(
                h.as_str(),
                "account" | "name" | "product" | "line" | "section" | "metric"
            ) || header.contains("شرح")
                || header.contains("حساب")
                || header.contains("نام")
                || header.contains("کالا")
            {
                1.95
            } else {
                1.35
            }
        })
        .collect();
    let total_w: f32 = weights.iter().sum::<f32>().max(1.0);
    weights
        .into_iter()
        .map(|w| CONTENT_W * w / total_w)
        .collect()
}

fn visual_column_x(col_widths: &[f32], logical_idx: usize, rtl_columns: bool) -> (f32, f32) {
    let count = col_widths.len();
    let col_w = col_widths.get(logical_idx).copied().unwrap_or(CONTENT_W);
    let visual_idx = if rtl_columns {
        count.saturating_sub(1).saturating_sub(logical_idx)
    } else {
        logical_idx
    };
    let mut x = MARGIN;
    if rtl_columns {
        for logical in (0..count).rev() {
            if count.saturating_sub(1).saturating_sub(logical) == visual_idx {
                break;
            }
            x += col_widths.get(logical).copied().unwrap_or(0.0);
        }
    } else {
        for &w in col_widths.iter().take(visual_idx) {
            x += w;
        }
    }
    (x, col_w)
}

#[allow(clippy::too_many_arguments)]
fn draw_banner_and_footer(
    surface: &mut Surface<'_>,
    fonts: &PdfFonts,
    table: &ReportTable,
    logo_img: Option<&Image>,
    report_rtl: bool,
    page_num: usize,
    total_pages: usize,
) {
    let banner_y = MARGIN;
    draw_rounded_rect(
        surface,
        MARGIN,
        banner_y,
        CONTENT_W,
        BANNER_H,
        6.0,
        Some(COLOR_TEAL),
        None,
    );

    let mut text_x = MARGIN + 14.0;
    let mut text_w = CONTENT_W - 28.0;
    if let Some(img) = logo_img {
        let badge_size = 40.0f32;
        let badge_pad = 2.0f32;
        let badge_x = if report_rtl {
            MARGIN + CONTENT_W - 10.0 - badge_size
        } else {
            MARGIN + 10.0
        };
        let badge_y = banner_y + (BANNER_H - badge_size) * 0.5;
        draw_rounded_rect(
            surface,
            badge_x,
            badge_y,
            badge_size,
            badge_size,
            5.0,
            Some(COLOR_WHITE),
            None,
        );

        let (raw_w, raw_h) = img.size();
        let max_inner = badge_size - badge_pad * 2.0;
        let (draw_w, draw_h) = if raw_w > 0 && raw_h > 0 {
            let rw = raw_w as f32;
            let rh = raw_h as f32;
            let scale = (max_inner / rw).min(max_inner / rh);
            ((rw * scale).max(1.0), (rh * scale).max(1.0))
        } else {
            (max_inner, max_inner)
        };
        if let Some(img_size) = Size::from_wh(draw_w, draw_h) {
            let img_x = badge_x + (badge_size - draw_w) * 0.5;
            let img_y = badge_y + (badge_size - draw_h) * 0.5;
            surface.push_transform(&Transform::from_translate(img_x, img_y));
            surface.draw_image(img.clone(), img_size);
            surface.pop();
        }
        if !report_rtl {
            text_x += badge_size + 8.0;
        }
        text_w -= badge_size + 8.0;
    }

    let align = if report_rtl {
        HAlign::Right
    } else {
        HAlign::Left
    };
    let title_line = shape_fitted_line(
        &table.title,
        &fonts.semibold,
        14.0,
        text_w,
        Some(report_rtl),
    );
    draw_shaped_line(
        surface,
        &title_line,
        &fonts.semibold,
        14.0,
        text_x,
        text_w,
        banner_y + 25.0,
        align,
        COLOR_WHITE,
    );

    let subtitle_text = if report_rtl {
        format!("{}  |  صفحه {page_num} از {total_pages}", table.subtitle)
    } else {
        format!("{}  |  Page {page_num} / {total_pages}", table.subtitle)
    };
    let sub_line = shape_fitted_line(
        &subtitle_text,
        &fonts.regular,
        9.0,
        text_w,
        Some(report_rtl),
    );
    draw_shaped_line(
        surface,
        &sub_line,
        &fonts.regular,
        9.0,
        text_x,
        text_w,
        banner_y + 44.0,
        align,
        COLOR_MINT_TEXT,
    );

    // Footer separator and caption
    draw_line(
        surface,
        MARGIN,
        FOOTER_Y - 11.0,
        MARGIN + CONTENT_W,
        FOOTER_Y - 11.0,
        COLOR_RULE,
    );
    let footer_left = if report_rtl {
        "تهیه‌شده با موتور گزارش‌ساز فارسی Hesabix v2"
    } else {
        "Generated by Hesabix v2 Pure-Rust Reporting Engine"
    };
    let footer_line = shape_fitted_line(
        footer_left,
        &fonts.regular,
        7.5,
        CONTENT_W * 0.72,
        Some(report_rtl),
    );
    draw_shaped_line(
        surface,
        &footer_line,
        &fonts.regular,
        7.5,
        MARGIN,
        CONTENT_W,
        FOOTER_Y,
        if report_rtl {
            HAlign::Right
        } else {
            HAlign::Left
        },
        COLOR_MUTED,
    );

    let page_badge = format!("{page_num} / {total_pages}");
    let page_line = shape_line(&page_badge, &fonts.regular, 7.5, Some(false));
    draw_shaped_line(
        surface,
        &page_line,
        &fonts.regular,
        7.5,
        MARGIN,
        CONTENT_W,
        FOOTER_Y,
        if report_rtl {
            HAlign::Left
        } else {
            HAlign::Right
        },
        COLOR_MUTED,
    );
}

fn draw_summary_card(
    surface: &mut Surface<'_>,
    fonts: &PdfFonts,
    summary: &[(String, String)],
    top_y: f32,
    report_rtl: bool,
) {
    let box_h = summary.len() as f32 * SUMMARY_LINE_H + SUMMARY_PAD_Y * 2.0;
    draw_rounded_rect(
        surface,
        MARGIN,
        top_y,
        CONTENT_W,
        box_h,
        5.0,
        Some(COLOR_SUMMARY_BG),
        Some((COLOR_SUMMARY_BORDER, 0.75)),
    );
    let inner_x = MARGIN + 12.0;
    let inner_w = CONTENT_W - 24.0;
    let label_w = inner_w * 0.6;
    let value_w = inner_w - label_w - 8.0;
    for (idx, (k, v)) in summary.iter().enumerate() {
        let base_y = top_y + SUMMARY_PAD_Y + 11.0 + idx as f32 * SUMMARY_LINE_H;
        let k_rtl = contains_rtl(k) || report_rtl;
        let key_line = shape_fitted_line(k, &fonts.semibold, 9.0, label_w, Some(k_rtl));
        let val_line = shape_fitted_line(v, &fonts.semibold, 9.0, value_w, Some(false));
        if report_rtl {
            draw_shaped_line(
                surface,
                &key_line,
                &fonts.semibold,
                9.0,
                inner_x + value_w + 8.0,
                label_w,
                base_y,
                HAlign::Right,
                COLOR_TEAL,
            );
            draw_shaped_line(
                surface,
                &val_line,
                &fonts.semibold,
                9.0,
                inner_x,
                value_w,
                base_y,
                HAlign::Left,
                COLOR_SLATE_DARK,
            );
        } else {
            draw_shaped_line(
                surface,
                &key_line,
                &fonts.semibold,
                9.0,
                inner_x,
                label_w,
                base_y,
                HAlign::Left,
                COLOR_TEAL,
            );
            draw_shaped_line(
                surface,
                &val_line,
                &fonts.semibold,
                9.0,
                inner_x + label_w + 8.0,
                value_w,
                base_y,
                HAlign::Right,
                COLOR_SLATE_DARK,
            );
        }
    }
}

/// Renders a multi-page Unicode Persian/RTL-capable A4 PDF using `krilla`,
/// `harfrust`, `unicode-bidi`, and the bundled `GheychiFa` fonts, optionally
/// embedding a validated PNG/JPEG/WebP brand logo in the header banner.
#[must_use]
pub(crate) fn render_pdf_with_logo(table: &ReportTable, logo: Option<(&str, &[u8])>) -> Vec<u8> {
    let Some(fonts) = pdf_fonts() else {
        return Vec::new();
    };
    let logo_img = logo.and_then(|(mime, bytes)| decode_logo_image(mime, bytes));
    let headers_rtl = table.headers.iter().any(|h| contains_rtl(h));
    let report_rtl = headers_rtl || contains_rtl(&table.title);
    let col_widths = compute_column_widths(table);

    let data_pages = table.rows.len().max(1).div_ceil(ROWS_PER_PAGE);
    let table_top_y = MARGIN + BANNER_H + 14.0;
    let last_page_rows = if table.rows.is_empty() {
        0
    } else {
        table.rows.len() - (data_pages - 1) * ROWS_PER_PAGE
    };
    let summary_h = if table.summary.is_empty() {
        0.0
    } else {
        table.summary.len() as f32 * SUMMARY_LINE_H + SUMMARY_PAD_Y * 2.0
    };
    let last_rows_end_y = table_top_y + TABLE_HEADER_H + last_page_rows as f32 * ROW_H;
    let needs_extra_summary_page =
        !table.summary.is_empty() && (last_rows_end_y + 14.0 + summary_h > FOOTER_Y - 18.0);
    let total_pages = data_pages + usize::from(needs_extra_summary_page);

    let mut document = Document::new();
    document.set_metadata(
        Metadata::new()
            .title(table.title.clone())
            .producer("Hesabix v2".to_owned())
            .language(if report_rtl {
                "fa-IR".to_owned()
            } else {
                "en-US".to_owned()
            }),
    );

    for p in 0..data_pages {
        let Some(settings) = PageSettings::from_wh(PAGE_W, PAGE_H) else {
            return Vec::new();
        };
        let mut page = document.start_page_with(settings);
        let mut surface = page.surface();

        draw_banner_and_footer(
            &mut surface,
            fonts,
            table,
            logo_img.as_ref(),
            report_rtl,
            p + 1,
            total_pages,
        );

        // Table header row
        draw_rect(
            &mut surface,
            MARGIN,
            table_top_y,
            CONTENT_W,
            TABLE_HEADER_H,
            Some(COLOR_SLATE_HEADER),
            None,
        );
        for (ci, header) in table.headers.iter().enumerate() {
            let (col_x, col_w) = visual_column_x(&col_widths, ci, headers_rtl);
            let is_num = table.numeric_columns.get(ci).copied().unwrap_or(false);
            let max_text_w = (col_w - CELL_PAD_X * 2.0).max(8.0);
            let align = if is_num || headers_rtl || contains_rtl(header) {
                HAlign::Right
            } else {
                HAlign::Left
            };
            let line =
                shape_fitted_line(header, &fonts.semibold, 8.75, max_text_w, Some(headers_rtl));
            draw_shaped_line(
                &mut surface,
                &line,
                &fonts.semibold,
                8.75,
                col_x + CELL_PAD_X,
                max_text_w,
                table_top_y + 15.5,
                align,
                COLOR_SLATE_DARK,
            );
        }

        // Table rows
        let start = p * ROWS_PER_PAGE;
        let end = (start + ROWS_PER_PAGE).min(table.rows.len());
        let mut y = table_top_y + TABLE_HEADER_H;
        for (ri, row) in table.rows.get(start..end).unwrap_or(&[]).iter().enumerate() {
            if ri % 2 == 1 {
                draw_rect(
                    &mut surface,
                    MARGIN,
                    y,
                    CONTENT_W,
                    ROW_H,
                    Some(COLOR_ROW_ALT),
                    None,
                );
            }
            for (ci, cell) in row.iter().enumerate() {
                if ci >= col_widths.len() {
                    break;
                }
                let (col_x, col_w) = visual_column_x(&col_widths, ci, headers_rtl);
                let is_num = table.numeric_columns.get(ci).copied().unwrap_or(false);
                let max_text_w = (col_w - CELL_PAD_X * 2.0).max(8.0);
                let force_rtl = if is_num {
                    Some(false)
                } else {
                    Some(contains_rtl(cell) || headers_rtl)
                };
                let align = if is_num || contains_rtl(cell) || headers_rtl {
                    HAlign::Right
                } else {
                    HAlign::Left
                };
                let line = shape_fitted_line(cell, &fonts.regular, 8.25, max_text_w, force_rtl);
                draw_shaped_line(
                    &mut surface,
                    &line,
                    &fonts.regular,
                    8.25,
                    col_x + CELL_PAD_X,
                    max_text_w,
                    y + 13.75,
                    align,
                    COLOR_TEXT,
                );
            }
            y += ROW_H;
            draw_line(&mut surface, MARGIN, y, MARGIN + CONTENT_W, y, COLOR_RULE);
        }

        if p + 1 == data_pages && !needs_extra_summary_page && !table.summary.is_empty() {
            draw_summary_card(&mut surface, fonts, &table.summary, y + 14.0, report_rtl);
        }

        surface.finish();
        page.finish();
    }

    if needs_extra_summary_page {
        let Some(settings) = PageSettings::from_wh(PAGE_W, PAGE_H) else {
            return Vec::new();
        };
        let mut page = document.start_page_with(settings);
        let mut surface = page.surface();
        draw_banner_and_footer(
            &mut surface,
            fonts,
            table,
            logo_img.as_ref(),
            report_rtl,
            total_pages,
            total_pages,
        );
        draw_summary_card(&mut surface, fonts, &table.summary, table_top_y, report_rtl);
        surface.finish();
        page.finish();
    }

    document.finish().unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn debug_shape_for_test(
    text: &str,
    semibold: bool,
    force_rtl_base: Option<bool>,
) -> ShapedLine {
    let Some(fonts) = pdf_fonts() else {
        return ShapedLine {
            runs: Vec::new(),
            width_pt: 0.0,
        };
    };
    let font = if semibold {
        &fonts.semibold
    } else {
        &fonts.regular
    };
    shape_line(text, font, 12.0, force_rtl_base)
}
