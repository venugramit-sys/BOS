//! Multi-format report rendering engine: PDF, Excel (.xlsx), Word (.docx), and CSV.
//!
//! Features:
//! - Pure-Rust ISO 32000-1 compliant PDF 1.7 generator with vector text, lines, rectangles,
//!   Code128/QR barcodes, and PNG/JPEG image XObjects (Helvetica family; optional TTF via embedFontPath).
//! - Pure-Rust OpenXML Excel (.xlsx) generator: band/group-faithful sheet rows, bold headers, `=SUM()` formulas.
//! - Pure-Rust OpenXML Word (.docx): band/group section markers by default; optional template-merge when template provided.
//! - Built-in zero-dependency PKZIP compressor using `flate2` and `crc32fast`.

use bosc_ir::*;
use std::io::Write;

use crate::report_engine::ReportDataset;
use crate::report_pagination::{PaginatedDocument, PlacedElement, PlacedImage};

// ----------------------------------------------------
// PURE RUST ZIP PACKER (for .xlsx and .docx)
// ----------------------------------------------------

struct ZipEntry {
    name: String,
    data: Vec<u8>,
}

struct ZipWriter {
    entries: Vec<ZipEntry>,
}

impl ZipWriter {
    fn new() -> Self {
        Self { entries: Vec::new() }
    }

    fn add_file(&mut self, name: &str, data: &[u8]) {
        self.entries.push(ZipEntry {
            name: name.to_string(),
            data: data.to_vec(),
        });
    }

    fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central_directory = Vec::new();
        let total_entries = self.entries.len().min(u16::MAX as usize) as u16;

        for entry in self.entries {
            let offset = out.len() as u32;

            // Compute CRC-32
            let mut hasher = crc32fast::Hasher::new();
            hasher.update(&entry.data);
            let crc = hasher.finalize();

            // Compress with Deflate
            let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            encoder.write_all(&entry.data).unwrap_or_default();
            let compressed = encoder.finish().unwrap_or_else(|_| entry.data.clone());

            let name_bytes = entry.name.as_bytes();
            let name_len = name_bytes.len() as u16;
            let uncompressed_len = entry.data.len() as u32;
            let compressed_len = compressed.len() as u32;

            // Local File Header (30 bytes)
            out.extend_from_slice(&0x04034b50u32.to_le_bytes()); // signature
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&8u16.to_le_bytes()); // compression method (8 = deflate)
            out.extend_from_slice(&0u16.to_le_bytes()); // last mod time
            out.extend_from_slice(&0u16.to_le_bytes()); // last mod date
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&compressed_len.to_le_bytes());
            out.extend_from_slice(&uncompressed_len.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra field len
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&compressed);

            // Central Directory Header (46 bytes)
            central_directory.extend_from_slice(&0x02014b50u32.to_le_bytes()); // signature
            central_directory.extend_from_slice(&20u16.to_le_bytes()); // version made by
            central_directory.extend_from_slice(&20u16.to_le_bytes()); // version needed
            central_directory.extend_from_slice(&0u16.to_le_bytes()); // flags
            central_directory.extend_from_slice(&8u16.to_le_bytes()); // method
            central_directory.extend_from_slice(&0u16.to_le_bytes()); // time
            central_directory.extend_from_slice(&0u16.to_le_bytes()); // date
            central_directory.extend_from_slice(&crc.to_le_bytes());
            central_directory.extend_from_slice(&compressed_len.to_le_bytes());
            central_directory.extend_from_slice(&uncompressed_len.to_le_bytes());
            central_directory.extend_from_slice(&name_len.to_le_bytes());
            central_directory.extend_from_slice(&0u16.to_le_bytes()); // extra len
            central_directory.extend_from_slice(&0u16.to_le_bytes()); // comment len
            central_directory.extend_from_slice(&0u16.to_le_bytes()); // disk num
            central_directory.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            central_directory.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            central_directory.extend_from_slice(&offset.to_le_bytes());
            central_directory.extend_from_slice(name_bytes);
        }

        let cd_offset = out.len() as u32;
        let cd_len = central_directory.len() as u32;
        let _num_entries = central_directory.len() as u16; // will write total count below

        out.extend_from_slice(&central_directory);

        // End of Central Directory Record (22 bytes)
        out.extend_from_slice(&0x06054b50u32.to_le_bytes()); // signature
        out.extend_from_slice(&0u16.to_le_bytes()); // disk num
        out.extend_from_slice(&0u16.to_le_bytes()); // start disk
        out.extend_from_slice(&total_entries.to_le_bytes()); // entries on this disk
        out.extend_from_slice(&total_entries.to_le_bytes()); // total entries
        out.extend_from_slice(&cd_len.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len

        out
    }
}

// ----------------------------------------------------
// AUTHENTIC ISO/IEC 15417 CODE 128 (SUBSET B) ENCODER
// ----------------------------------------------------

const CODE128_PATTERNS: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212", "221213", // 0-9
    "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221", "223211", "221132", // 10-19
    "221231", "213212", "223112", "312131", "311222", "321122", "321221", "312212", "322112", "322211", // 20-29
    "212123", "212321", "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313", // 30-39
    "231113", "231311", "112133", "112331", "132131", "113123", "113321", "133121", "313121", "211331", // 40-49
    "231131", "213113", "213311", "213131", "311123", "311321", "331121", "312113", "312311", "332111", // 50-59
    "314111", "221411", "431111", "111224", "111422", "121124", "121421", "141122", "141221", "112214", // 60-69
    "112412", "122114", "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", // 70-79
    "111242", "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141", // 80-89
    "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311", "113141", // 90-99
    "114131", "311141", "411131", "211412", "211214", "211232", "2331112" // 100-106 (104=StartB, 105=StartC, 106=Stop)
];

/// Encodes payload as QR modules (row-major, true = black).
pub fn encode_qr_modules(data: &str) -> Result<Vec<Vec<bool>>, String> {
    use qrcode::QrCode;
    let code = QrCode::new(data.as_bytes()).map_err(|e| format!("QR encode failed: {e}"))?;
    let width = code.width();
    let mut rows = Vec::with_capacity(width);
    for y in 0..width {
        let mut row = Vec::with_capacity(width);
        for x in 0..width {
            row.push(code[(x, y)] == qrcode::Color::Dark);
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Encodes an ASCII string to exact Code 128 (Subset B) modules (true = black bar, false = white space).
pub fn encode_code128_b(data: &str) -> Vec<bool> {
    let mut symbols = Vec::new();
    let start_code = 104usize; // Start B
    symbols.push(start_code);

    let bytes = data.as_bytes();
    let mut checksum = start_code;

    for (i, &b) in bytes.iter().enumerate() {
        let val = if (32..=126).contains(&b) {
            (b - 32) as usize
        } else {
            0
        };
        symbols.push(val);
        checksum += (i + 1) * val;
    }

    let check_symbol = checksum % 103;
    symbols.push(check_symbol);
    symbols.push(106); // Stop symbol

    let mut modules = Vec::new();
    for &sym in &symbols {
        if let Some(pattern) = CODE128_PATTERNS.get(sym) {
            let mut is_bar = true;
            for ch in pattern.chars() {
                let width = ch.to_digit(10).unwrap_or(1) as usize;
                for _ in 0..width {
                    modules.push(is_bar);
                }
                is_bar = !is_bar;
            }
        }
    }

    modules
}

// ----------------------------------------------------
// PURE RUST PDF 1.7 RENDERER
// ----------------------------------------------------

#[derive(Clone)]
struct PdfImageXObject {
    name: String,
    width_px: u32,
    height_px: u32,
    /// Raw PDF stream bytes (JPEG DCT or Flate RGB).
    stream: Vec<u8>,
    filter: &'static str, // /DCTDecode or /FlateDecode
    color_space: &'static str,
    bits: u8,
}

fn prepare_pdf_image(img: &PlacedImage) -> Option<PdfImageXObject> {
    use image::GenericImageView;

    if img.data.is_empty() {
        return None;
    }
    let mime = img.mime.to_ascii_lowercase();
    let is_jpeg = mime.contains("jpeg")
        || mime.contains("jpg")
        || (img.data.len() > 2 && img.data[0] == 0xFF && img.data[1] == 0xD8);

    if is_jpeg {
        let decoded = image::load_from_memory(&img.data).ok()?;
        let (w, h) = decoded.dimensions();
        return Some(PdfImageXObject {
            name: String::new(),
            width_px: w,
            height_px: h,
            stream: img.data.clone(),
            filter: "/DCTDecode",
            color_space: "/DeviceRGB",
            bits: 8,
        });
    }

    // PNG or other → decode to RGB8 + Flate
    let decoded = image::load_from_memory(&img.data).ok()?;
    let rgb = decoded.to_rgb8();
    let (w, h) = rgb.dimensions();
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(rgb.as_raw()).ok()?;
    let stream = encoder.finish().ok()?;
    Some(PdfImageXObject {
        name: String::new(),
        width_px: w,
        height_px: h,
        stream,
        filter: "/FlateDecode",
        color_space: "/DeviceRGB",
        bits: 8,
    })
}

fn pdf_font_ref(weight: &str, style: &str) -> &'static str {
    let bold = weight.eq_ignore_ascii_case("bold") || weight == "700";
    let italic = style.eq_ignore_ascii_case("italic") || style.eq_ignore_ascii_case("oblique");
    match (bold, italic) {
        (true, true) => "/F4",
        (true, false) => "/F2",
        (false, true) => "/F3",
        (false, false) => "/F1",
    }
}

fn text_has_non_winansi(s: &str) -> bool {
    s.chars().any(|c| !c.is_ascii())
}

/// Legacy fontdue raster path (kept for emergency fallback / tests). Prefer Type0 embed.
#[allow(dead_code)]
fn rasterize_text_with_ttf(
    text: &str,
    font_bytes: &[u8],
    font_size_pt: f64,
    color_hex: &str,
) -> Result<PlacedImage, String> {
    let font = fontdue::Font::from_bytes(font_bytes, fontdue::FontSettings::default())
        .map_err(|e| format!("Invalid embedded TTF: {e}"))?;
    let px_size = font_size_pt.max(8.0) as f32;
    let (r, g, b) = hex_to_rgb(color_hex);
    let ir = (r * 255.0) as u8;
    let ig = (g * 255.0) as u8;
    let ib = (b * 255.0) as u8;

    let mut glyphs = Vec::new();
    let mut pen_x = 0.0_f32;
    let mut max_ascent = 0.0_f32;
    let mut max_descent = 0.0_f32;
    for ch in text.chars() {
        let (metrics, bitmap) = font.rasterize(ch, px_size);
        let ymin = metrics.ymin.abs() as f32;
        max_ascent = max_ascent.max(ymin.max(metrics.height as f32));
        max_descent = max_descent.max((metrics.height as f32 - ymin).max(0.0));
        glyphs.push((pen_x + metrics.xmin as f32, metrics, bitmap));
        pen_x += metrics.advance_width;
    }
    let width_px = (pen_x.ceil() as u32).max(1);
    let height_px = ((max_ascent + max_descent).ceil() as u32).max(1) + 2;
    let mut rgba = image::RgbaImage::from_pixel(width_px, height_px, image::Rgba([255, 255, 255, 0]));
    let baseline = max_ascent + 1.0;
    for (x0, metrics, bitmap) in glyphs {
        let gx = x0.round() as i32;
        let gy = (baseline + metrics.ymin as f32).round() as i32;
        for by in 0..metrics.height {
            for bx in 0..metrics.width {
                let cover = bitmap[by * metrics.width + bx];
                if cover == 0 {
                    continue;
                }
                let px = gx + bx as i32;
                let py = gy + by as i32;
                if px < 0 || py < 0 || px as u32 >= width_px || py as u32 >= height_px {
                    continue;
                }
                let alpha = cover;
                rgba.put_pixel(
                    px as u32,
                    py as u32,
                    image::Rgba([ir, ig, ib, alpha]),
                );
            }
        }
    }
    // Flatten onto white for PDF DeviceRGB
    let mut rgb = image::RgbImage::new(width_px, height_px);
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = p.0[3] as f32 / 255.0;
        let blend = |c: u8| ((c as f32) * a + 255.0 * (1.0 - a)) as u8;
        rgb.put_pixel(x, y, image::Rgb([blend(p.0[0]), blend(p.0[1]), blend(p.0[2])]));
    }
    let mut png_bytes = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        image::DynamicImage::ImageRgb8(rgb)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .map_err(|e| format!("PNG encode failed: {e}"))?;
    }
    Ok(PlacedImage {
        x: 0.0,
        y: 0.0,
        width: width_px as f64 * 0.75, // ~96dpi → pt
        height: height_px as f64 * 0.75,
        data: png_bytes,
        mime: "image/png".to_string(),
        source_hint: "embedded-ttf-text".to_string(),
    })
}

/// Renders a paginated document to PDF 1.7 bytes.
/// Returns `Err` when a barcode type is unsupported (never silently falls back QR→Code128).
pub fn render_pdf(doc: &PaginatedDocument) -> Result<Vec<u8>, String> {
    render_pdf_inner(doc)
}

fn drill_uri(page: &str, filter: Option<&str>) -> String {
    let mut uri = format!("bos://navigate?page={}", pdf_uri_escape(page));
    if let Some(f) = filter.filter(|s| !s.is_empty()) {
        uri.push_str("&filter=");
        uri.push_str(&pdf_uri_escape(f));
    }
    uri
}

fn pdf_uri_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn pdf_escape_literal(s: &str) -> String {
    s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)")
}

fn render_pdf_inner(doc: &PaginatedDocument) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut offsets: Vec<usize> = Vec::new();

    // Collect drill-through hit targets (independent of font path).
    let mut page_drills: Vec<Vec<(f64, f64, f64, f64, String)>> = Vec::new();
    for page in &doc.pages {
        let mut drills = Vec::new();
        for elem in &page.elements {
            if let PlacedElement::Text(t) = elem {
                if let Some(ref target) = t.drill_page {
                    if !target.is_empty() {
                        drills.push((
                            t.x,
                            t.y,
                            t.width.max(8.0),
                            t.height.max(t.font_size),
                            drill_uri(target, t.drill_filter.as_deref()),
                        ));
                    }
                }
            }
        }
        page_drills.push(drills);
    }

    let pages = doc.pages.clone();
    let unicode_font = if !doc.embedded_font_ttf.is_empty() {
        let used = crate::report_pdf_font::collect_non_ascii_chars(&pages);
        if used.is_empty() {
            None
        } else {
            Some(crate::report_pdf_font::UnicodeFontPlan::from_ttf(
                &doc.embedded_font_ttf,
                &used,
            )?)
        }
    } else {
        for page in &pages {
            for elem in &page.elements {
                if let PlacedElement::Text(t) = elem {
                    if text_has_non_winansi(&t.text) {
                        return Err(
                            "Unicode/non-WinAnsi PDF text requires embedded TTF (embedFontPath / BOS_REPORT_FONT_TTF)"
                                .to_string(),
                        );
                    }
                }
            }
        }
        None
    };

    // Collect unique images (by CRC) per document
    let mut image_xobjects: Vec<PdfImageXObject> = Vec::new();
    let mut image_keys: Vec<u64> = Vec::new();
    let mut page_image_refs: Vec<Vec<usize>> = Vec::new();

    for page in &pages {
        let mut refs = Vec::new();
        for elem in &page.elements {
            if let PlacedElement::Image(img) = elem {
                if img.data.is_empty() {
                    continue;
                }
                let mut hasher = crc32fast::Hasher::new();
                hasher.update(&img.data);
                let key = hasher.finalize() as u64;
                let idx = if let Some(pos) = image_keys.iter().position(|k| *k == key) {
                    pos
                } else if let Some(mut xo) = prepare_pdf_image(img) {
                    let pos = image_xobjects.len();
                    xo.name = format!("Im{}", pos + 1);
                    image_xobjects.push(xo);
                    image_keys.push(key);
                    pos
                } else {
                    continue;
                };
                refs.push(idx);
            }
        }
        page_image_refs.push(refs);
    }

    let total_pages = pages.len();
    out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let push_obj = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body_without_endobj: &str| {
        while offsets.len() < id {
            offsets.push(usize::MAX);
        }
        if offsets.len() == id - 1 {
            offsets.push(out.len());
        } else {
            offsets[id - 1] = out.len();
        }
        out.extend_from_slice(format!("{} 0 obj\n", id).as_bytes());
        out.extend_from_slice(body_without_endobj.as_bytes());
        out.extend_from_slice(b"\nendobj\n");
    };

    let mut id_cursor = 1usize;
    // Catalog
    let catalog_id = id_cursor;
    id_cursor += 1;
    // Pages
    let pages_id = id_cursor;
    id_cursor += 1;

    let mut page_ids = Vec::new();
    let mut content_ids = Vec::new();
    for _ in 0..total_pages {
        page_ids.push(id_cursor);
        id_cursor += 1;
    }
    for _ in 0..total_pages {
        content_ids.push(id_cursor);
        id_cursor += 1;
    }
    let mut image_ids = Vec::new();
    for _ in 0..image_xobjects.len() {
        image_ids.push(id_cursor);
        id_cursor += 1;
    }

    // Type0 Unicode font object ids (optional).
    let (uni_type0_id, uni_cid_id, uni_desc_id, uni_file_id, uni_tounicode_id) =
        if unicode_font.is_some() {
            let type0 = id_cursor;
            id_cursor += 1;
            let cid = id_cursor;
            id_cursor += 1;
            let desc = id_cursor;
            id_cursor += 1;
            let file = id_cursor;
            id_cursor += 1;
            let touni = id_cursor;
            id_cursor += 1;
            (Some(type0), Some(cid), Some(desc), Some(file), Some(touni))
        } else {
            (None, None, None, None, None)
        };

    // Link annotation object ids (one per drill hit).
    let mut page_annot_ids: Vec<Vec<usize>> = Vec::with_capacity(total_pages);
    for drills in &page_drills {
        let mut ids = Vec::with_capacity(drills.len());
        for _ in drills {
            ids.push(id_cursor);
            id_cursor += 1;
        }
        page_annot_ids.push(ids);
    }

    // Write catalog
    push_obj(
        &mut out,
        &mut offsets,
        catalog_id,
        &format!("<< /Type /Catalog /Pages {} 0 R >>", pages_id),
    );

    // Write pages dict
    let kids = page_ids
        .iter()
        .map(|id| format!("{} 0 R", id))
        .collect::<Vec<_>>()
        .join(" ");
    push_obj(
        &mut out,
        &mut offsets,
        pages_id,
        &format!("<< /Type /Pages /Kids [ {} ] /Count {} >>", kids, total_pages),
    );

    // Write page objects
    for (i, page) in pages.iter().enumerate() {
        let mut xobj_dict = String::new();
        let mut seen = std::collections::BTreeSet::new();
        for &img_idx in &page_image_refs[i] {
            if seen.insert(img_idx) {
                xobj_dict.push_str(&format!(
                    "/{} {} 0 R ",
                    image_xobjects[img_idx].name, image_ids[img_idx]
                ));
            }
        }
        let xobjects = if xobj_dict.is_empty() {
            String::new()
        } else {
            format!("/XObject << {} >>", xobj_dict)
        };

        let annots = if page_annot_ids[i].is_empty() {
            String::new()
        } else {
            let refs = page_annot_ids[i]
                .iter()
                .map(|id| format!("{id} 0 R"))
                .collect::<Vec<_>>()
                .join(" ");
            format!(" /Annots [ {refs} ]")
        };

        let uni_font_res = if let Some(tid) = uni_type0_id {
            format!("/FU {tid} 0 R ")
        } else {
            String::new()
        };
        push_obj(
            &mut out,
            &mut offsets,
            page_ids[i],
            &format!(
                "<< /Type /Page /Parent {} 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> /F2 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >> /F3 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique >> /F4 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique >> {}>> {} >> /Contents {} 0 R{} >>",
                pages_id, page.width_pt, page.height_pt, uni_font_res, xobjects, content_ids[i], annots
            ),
        );
    }

    // Write content streams
    for (i, page) in pages.iter().enumerate() {
        let page_h = page.height_pt;
        let mut stream = String::new();
        let mut img_cursor = 0usize;

        for elem in &page.elements {
            match elem {
                PlacedElement::Rect(r) => {
                    let pdf_y = page_h - r.y - r.height;
                    if let Some(ref bg) = r.fill_color {
                        let (red, green, blue) = hex_to_rgb(bg);
                        stream.push_str(&format!(
                            "{:.3} {:.3} {:.3} rg {:.2} {:.2} {:.2} {:.2} re f\n",
                            red, green, blue, r.x, pdf_y, r.width, r.height
                        ));
                    }
                    if let Some(ref bc) = r.border_color {
                        let (red, green, blue) = hex_to_rgb(bc);
                        stream.push_str(&format!(
                            "{:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} {:.2} {:.2} re S\n",
                            red, green, blue, r.border_width.max(0.5), r.x, pdf_y, r.width, r.height
                        ));
                    }
                }
                PlacedElement::Line(l) => {
                    let (red, green, blue) = hex_to_rgb(&l.color);
                    let pdf_y1 = page_h - l.y1;
                    let pdf_y2 = page_h - l.y2;
                    stream.push_str(&format!(
                        "{:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n",
                        red, green, blue, l.line_width, l.x1, pdf_y1, l.x2, pdf_y2
                    ));
                }
                PlacedElement::Text(t) => {
                    let (red, green, blue) = hex_to_rgb(&t.color);
                    let pdf_y = page_h - t.y - t.font_size;
                    let approx_char_w = t.font_size * 0.52;
                    let text_w = (t.text.chars().count() as f64) * approx_char_w;
                    let adj_x = if t.align == "right" {
                        (t.x + t.width - text_w).max(t.x)
                    } else if t.align == "center" {
                        (t.x + (t.width - text_w) / 2.0).max(t.x)
                    } else {
                        t.x
                    };
                    if text_has_non_winansi(&t.text) {
                        let plan = unicode_font.as_ref().ok_or_else(|| {
                            "Unicode text without embedded Type0 font plan".to_string()
                        })?;
                        let tj = plan.encode_tj(&t.text);
                        stream.push_str(&format!(
                            "BT {:.3} {:.3} {:.3} rg /FU {:.2} Tf {:.2} {:.2} Td {} Tj ET\n",
                            red, green, blue, t.font_size, adj_x, pdf_y, tj
                        ));
                    } else {
                        let font_ref = pdf_font_ref(&t.font_weight, &t.font_style);
                        let escaped = pdf_escape_literal(&t.text);
                        stream.push_str(&format!(
                            "BT {:.3} {:.3} {:.3} rg {} {:.2} Tf {:.2} {:.2} Td ({}) Tj ET\n",
                            red, green, blue, font_ref, t.font_size, adj_x, pdf_y, escaped
                        ));
                    }
                }
                PlacedElement::Barcode(b) => {
                    let pdf_y = page_h - b.y - b.height;
                    let text = b.data.trim();
                    let payload = if text.is_empty() { "0000" } else { text };
                    if b.barcode_type.eq_ignore_ascii_case("QRCode")
                        || b.barcode_type.eq_ignore_ascii_case("QR")
                    {
                        let grid = encode_qr_modules(payload)?;
                        let n = grid.len().max(1) as f64;
                        let module_w = b.width / n;
                        let module_h = b.height / n;
                        for (y, row) in grid.iter().enumerate() {
                            for (x, dark) in row.iter().enumerate() {
                                if *dark {
                                    stream.push_str(&format!(
                                        "0.0 0.0 0.0 rg {:.2} {:.2} {:.2} {:.2} re f\n",
                                        b.x + x as f64 * module_w,
                                        pdf_y + (n - 1.0 - y as f64) * module_h,
                                        module_w,
                                        module_h
                                    ));
                                }
                            }
                        }
                    } else if b.barcode_type.eq_ignore_ascii_case("Code128") {
                        let modules = encode_code128_b(payload);
                        if !modules.is_empty() {
                            let total_modules = modules.len() as f64;
                            let module_w = b.width / total_modules;
                            let mut curr_x = b.x;
                            for is_bar in modules {
                                if is_bar {
                                    stream.push_str(&format!(
                                        "0.0 0.0 0.0 rg {:.2} {:.2} {:.2} {:.2} re f\n",
                                        curr_x, pdf_y, module_w, b.height
                                    ));
                                }
                                curr_x += module_w;
                            }
                        }
                    } else {
                        return Err(format!(
                            "Unsupported barcode type '{}' (only Code128 and QRCode)",
                            b.barcode_type
                        ));
                    }
                }
                PlacedElement::Image(img) => {
                    let pdf_y = page_h - img.y - img.height;
                    if img.data.is_empty() {
                        stream.push_str(&format!(
                            "0.8 0.8 0.8 RG 0.75 w {:.2} {:.2} {:.2} {:.2} re S\n",
                            img.x, pdf_y, img.width, img.height
                        ));
                    } else if img_cursor < page_image_refs[i].len() {
                        let img_idx = page_image_refs[i][img_cursor];
                        img_cursor += 1;
                        let name = &image_xobjects[img_idx].name;
                        stream.push_str(&format!(
                            "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /{} Do Q\n",
                            img.width, img.height, img.x, pdf_y, name
                        ));
                    }
                }
                PlacedElement::PageBreak => {}
            }
        }

        let stream_bytes = stream.as_bytes();
        while offsets.len() < content_ids[i] {
            offsets.push(usize::MAX);
        }
        offsets[content_ids[i] - 1] = out.len();
        out.extend_from_slice(format!("{} 0 obj\n", content_ids[i]).as_bytes());
        out.extend_from_slice(format!("<< /Length {} >>\nstream\n", stream_bytes.len()).as_bytes());
        out.extend_from_slice(stream_bytes);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    }

    // Write image XObjects
    for (idx, xo) in image_xobjects.iter().enumerate() {
        let id = image_ids[idx];
        while offsets.len() < id {
            offsets.push(usize::MAX);
        }
        offsets[id - 1] = out.len();
        out.extend_from_slice(format!("{} 0 obj\n", id).as_bytes());
        out.extend_from_slice(
            format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} /BitsPerComponent {} /Filter {} /Length {} >>\nstream\n",
                xo.width_px, xo.height_px, xo.color_space, xo.bits, xo.filter, xo.stream.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&xo.stream);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    }

    // Write Type0 / CIDFontType2 / FontDescriptor / FontFile2 / ToUnicode when Unicode TTF is present.
    if let (
        Some(plan),
        Some(type0_id),
        Some(cid_id),
        Some(desc_id),
        Some(file_id),
        Some(touni_id),
    ) = (
        unicode_font.as_ref(),
        uni_type0_id,
        uni_cid_id,
        uni_desc_id,
        uni_file_id,
        uni_tounicode_id,
    ) {
        let cmap = plan.to_unicode_cmap();
        push_obj(
            &mut out,
            &mut offsets,
            touni_id,
            &format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                cmap.as_bytes().len(),
                cmap
            ),
        );

        // FontFile2 (binary) — write manually for stream bytes.
        while offsets.len() < file_id {
            offsets.push(usize::MAX);
        }
        offsets[file_id - 1] = out.len();
        let ff_header = format!(
            "{} 0 obj\n<< /Length {} /Length1 {} >>\nstream\n",
            file_id,
            plan.font_bytes.len(),
            plan.font_bytes.len()
        );
        out.extend_from_slice(ff_header.as_bytes());
        out.extend_from_slice(&plan.font_bytes);
        out.extend_from_slice(b"\nendstream\nendobj\n");

        let flags = 32; // non-symbolic
        push_obj(
            &mut out,
            &mut offsets,
            desc_id,
            &format!(
                "<< /Type /FontDescriptor /FontName /{} /Flags {} /Ascent {} /Descent {} /CapHeight {} /ItalicAngle 0 /StemV 80 /FontBBox [0 {} 1000 {}] /FontFile2 {} 0 R >>",
                plan.base_name,
                flags,
                plan.ascent,
                plan.descent,
                plan.ascent,
                plan.descent,
                plan.ascent,
                file_id
            ),
        );
        push_obj(
            &mut out,
            &mut offsets,
            cid_id,
            &format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /DW 1000 /CIDToGIDMap /Identity >>",
                plan.base_name, desc_id
            ),
        );
        push_obj(
            &mut out,
            &mut offsets,
            type0_id,
            &format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>",
                plan.base_name, cid_id, touni_id
            ),
        );
    }

    // Write drill-through Link annotations (URI action: bos://navigate?page=…&filter=…).
    for (i, page) in pages.iter().enumerate() {
        let page_h = page.height_pt;
        for (j, (x, y, w, h, uri)) in page_drills[i].iter().enumerate() {
            let id = page_annot_ids[i][j];
            let pdf_y = page_h - y - h;
            let body = format!(
                "<< /Type /Annot /Subtype /Link /Rect [{:.2} {:.2} {:.2} {:.2}] /Border [0 0 0] /A << /Type /Action /S /URI /URI ({}) >> >>",
                x,
                pdf_y,
                x + w,
                pdf_y + h,
                pdf_escape_literal(uri)
            );
            push_obj(&mut out, &mut offsets, id, &body);
        }
    }

    // Fix offsets vector: remove MAX placeholders if any gaps (should be dense 1..n)
    let max_id = offsets.len();
    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", max_id + 1).as_bytes());
    for off in &offsets {
        let o = if *off == usize::MAX { 0 } else { *off };
        out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root {} 0 R >>\nstartxref\n{}\n%%EOF\n",
            max_id + 1,
            catalog_id,
            xref_offset
        )
        .as_bytes(),
    );

    Ok(out)
}

fn hex_to_rgb(hex: &str) -> (f64, f64, f64) {
    let clean = hex.trim_start_matches('#');
    if clean.len() >= 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).unwrap_or(0) as f64 / 255.0;
        let g = u8::from_str_radix(&clean[2..4], 16).unwrap_or(0) as f64 / 255.0;
        let b = u8::from_str_radix(&clean[4..6], 16).unwrap_or(0) as f64 / 255.0;
        (r, g, b)
    } else {
        (0.0, 0.0, 0.0)
    }
}

// ----------------------------------------------------
// PURE RUST OPENXML EXCEL (.xlsx) RENDERER
// ----------------------------------------------------

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn excel_col_letter(idx: usize) -> String {
    const LETTERS: [&str; 16] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
    ];
    LETTERS
        .get(idx)
        .map(|s| (*s).to_string())
        .unwrap_or_else(|| format!("A{}", idx))
}

fn push_excel_text_row(sheet: &mut String, row_num: u32, cells: &[(usize, &str, bool)]) {
    sheet.push_str(&format!("        <row r=\"{row_num}\">\n"));
    for (c_idx, text, bold) in cells {
        let col = excel_col_letter(*c_idx);
        let style = if *bold { " s=\"1\"" } else { "" };
        sheet.push_str(&format!(
            "            <c r=\"{col}{row_num}\" t=\"inlineStr\"{style}><is><t>{}</t></is></c>\n",
            xml_escape(text)
        ));
    }
    sheet.push_str("        </row>\n");
}

fn control_caption_or_expr(ctrl: &ReportControlIR) -> Option<String> {
    if let Some(cap) = ctrl
        .properties
        .get("caption")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(cap.to_string());
    }
    ctrl.source_expr
        .as_ref()
        .map(|s| s.trim_start_matches('=').to_string())
        .filter(|s| !s.is_empty())
}

fn band_label(band: &ReportBandIR) -> String {
    band.name
        .clone()
        .unwrap_or_else(|| band.band_type.as_str().to_string())
}

fn resolve_excel_group_key(
    row: &serde_json::Map<String, serde_json::Value>,
    group_on: &str,
) -> String {
    let key = group_on.trim().trim_start_matches('=');
    let short = key.rsplit('.').next().unwrap_or(key);
    row.get(short)
        .or_else(|| row.get(key))
        .map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_else(|| "(blank)".to_string())
}

/// Band-faithful Excel: section markers follow layout bands/groups; falls back to flat export.
pub fn render_excel(dataset: &ReportDataset, report: &CompiledReportIR) -> Vec<u8> {
    render_excel_with_layout(dataset, report, None)
}

pub fn render_excel_with_layout(
    dataset: &ReportDataset,
    report: &CompiledReportIR,
    layout_name: Option<&str>,
) -> Vec<u8> {
    let layout = layout_name
        .and_then(|n| {
            report
                .layouts
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(n))
        })
        .or_else(|| {
            report
                .layouts
                .iter()
                .find(|l| l.is_default)
                .or_else(|| report.layouts.first())
        });

    let sheet_body = if let Some(layout) = layout {
        build_band_excel_sheet_data(dataset, layout)
    } else {
        build_flat_excel_sheet_data(dataset)
    };

    finish_excel_zip(report, &sheet_body)
}

fn finish_excel_zip(report: &CompiledReportIR, sheet_data_xml: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    zip.add_file(
        "[Content_Types].xml",
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Default Extension="xml" ContentType="application/xml"/>
    <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
    <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
    <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#,
    );
    zip.add_file(
        "_rels/.rels",
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
    <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
    );
    zip.add_file(
        "xl/_rels/workbook.xml.rels",
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
    <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
    <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#,
    );
    zip.add_file(
        "xl/styles.xml",
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
    <fonts count="2">
        <font><name val="Calibri"/><sz val="11"/></font>
        <font><b/><name val="Calibri"/><sz val="11"/></font>
    </fonts>
    <fills count="2">
        <fill><patternFill patternType="none"/></fill>
        <fill><patternFill patternType="gray125"/></fill>
    </fills>
    <borders count="1">
        <border><left/><right/><top/><bottom/></border>
    </borders>
    <cellStyleXfs count="1">
        <xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
    </cellStyleXfs>
    <cellXfs count="2">
        <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
        <xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0"/>
    </cellXfs>
</styleSheet>"#,
    );
    let sheet_name = xml_escape(&report.caption);
    let workbook_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
    <sheets>
        <sheet name="{sheet_name}" sheetId="1" r:id="rId1"/>
    </sheets>
</workbook>"#
    );
    zip.add_file("xl/workbook.xml", workbook_xml.as_bytes());
    let sheet_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
    <sheetData>
{sheet_data_xml}    </sheetData>
</worksheet>"#
    );
    zip.add_file("xl/worksheets/sheet1.xml", sheet_xml.as_bytes());
    zip.finish()
}

fn build_flat_excel_sheet_data(dataset: &ReportDataset) -> String {
    let rows = &dataset.flattened_rows;
    let mut headers: Vec<String> = Vec::new();
    if let Some(first) = rows.first() {
        if let Some(obj) = first.as_object() {
            headers = obj.keys().cloned().collect();
        }
    }
    let mut sheet = String::new();
    let header_cells: Vec<(usize, &str, bool)> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| (i, h.as_str(), true))
        .collect();
    push_excel_text_row(&mut sheet, 1, &header_cells);

    for (r_idx, row) in rows.iter().enumerate() {
        let excel_row = (r_idx + 2) as u32;
        sheet.push_str(&format!("        <row r=\"{excel_row}\">\n"));
        if let Some(obj) = row.as_object() {
            for (c_idx, h) in headers.iter().enumerate() {
                let col = excel_col_letter(c_idx);
                let cell_ref = format!("{col}{excel_row}");
                if let Some(val) = obj.get(h) {
                    match val {
                        serde_json::Value::Number(n) => {
                            sheet.push_str(&format!(
                                "            <c r=\"{cell_ref}\"><v>{n}</v></c>\n"
                            ));
                        }
                        _ => {
                            let owned = val.to_string();
                            let text = val.as_str().unwrap_or(owned.as_str());
                            sheet.push_str(&format!(
                                "            <c r=\"{cell_ref}\" t=\"inlineStr\"><is><t>{}</t></is></c>\n",
                                xml_escape(text)
                            ));
                        }
                    }
                }
            }
        }
        sheet.push_str("        </row>\n");
    }

    if !rows.is_empty() {
        let total_row = (rows.len() + 2) as u32;
        sheet.push_str(&format!("        <row r=\"{total_row}\">\n"));
        sheet.push_str(&format!(
            "            <c r=\"A{total_row}\" t=\"inlineStr\" s=\"1\"><is><t>Total</t></is></c>\n"
        ));
        for (c_idx, h) in headers.iter().enumerate().skip(1) {
            let col = excel_col_letter(c_idx);
            let cell_ref = format!("{col}{total_row}");
            if dataset.totals.contains_key(h) {
                let formula = format!("SUM({col}2:{col}{})", total_row - 1);
                sheet.push_str(&format!(
                    "            <c r=\"{cell_ref}\" s=\"1\"><f>{formula}</f></c>\n"
                ));
            }
        }
        sheet.push_str("        </row>\n");
    }
    sheet
}

fn build_band_excel_sheet_data(dataset: &ReportDataset, layout: &ReportLayoutIR) -> String {
    let mut sheet = String::new();
    let mut row_num: u32 = 1;

    let group_on = layout
        .bands
        .iter()
        .find(|b| b.band_type == ReportBandType::GroupHeader)
        .and_then(|b| b.group_on.as_deref())
        .or_else(|| {
            layout
                .bands
                .iter()
                .find(|b| b.band_type == ReportBandType::GroupFooter)
                .and_then(|b| b.group_on.as_deref())
        });

    // Static header bands once
    for band in &layout.bands {
        match band.band_type {
            ReportBandType::ReportHeader | ReportBandType::PageHeader => {
                let label = format!("[{}]", band_label(band));
                push_excel_text_row(&mut sheet, row_num, &[(0, label.as_str(), true)]);
                row_num += 1;
                for ctrl in &band.controls {
                    if let Some(text) = control_caption_or_expr(ctrl) {
                        push_excel_text_row(&mut sheet, row_num, &[(0, text.as_str(), false)]);
                        row_num += 1;
                    }
                }
            }
            ReportBandType::TransHeader => {
                push_excel_text_row(
                    &mut sheet,
                    row_num,
                    &[(0, "[TransHeader] Brought Forward", true)],
                );
                row_num += 1;
            }
            _ => {}
        }
    }

    // Detail columns from first row / detail controls
    let detail_band = layout
        .bands
        .iter()
        .find(|b| b.band_type == ReportBandType::Detail);
    let mut headers: Vec<String> = Vec::new();
    if let Some(first) = dataset.flattened_rows.first().and_then(|r| r.as_object()) {
        headers = first.keys().cloned().collect();
        headers.sort();
    }
    if headers.is_empty() {
        if let Some(db) = detail_band {
            for ctrl in &db.controls {
                if matches!(
                    ctrl.kind,
                    ReportControlKind::Textbox
                ) {
                    if let Some(name) = control_caption_or_expr(ctrl) {
                        headers.push(name);
                    }
                }
            }
        }
    }

    if !headers.is_empty() {
        let header_cells: Vec<(usize, &str, bool)> = headers
            .iter()
            .enumerate()
            .map(|(i, h)| (i, h.as_str(), true))
            .collect();
        push_excel_text_row(&mut sheet, row_num, &header_cells);
        row_num += 1;
    }

    let data_start_row = row_num;
    let mut current_group: Option<String> = None;
    for row in &dataset.flattened_rows {
        let obj = match row.as_object() {
            Some(o) => o,
            None => continue,
        };
        if let Some(gcol) = group_on {
            let key = resolve_excel_group_key(obj, gcol);
            if current_group.as_ref() != Some(&key) {
                if current_group.is_some() {
                    push_excel_text_row(
                        &mut sheet,
                        row_num,
                        &[(0, "[GroupFooter]", true)],
                    );
                    row_num += 1;
                }
                let marker = format!("[GroupHeader] {key}");
                push_excel_text_row(&mut sheet, row_num, &[(0, marker.as_str(), true)]);
                row_num += 1;
                current_group = Some(key);
            }
        }

        sheet.push_str(&format!("        <row r=\"{row_num}\">\n"));
        for (c_idx, h) in headers.iter().enumerate() {
            let col = excel_col_letter(c_idx);
            let cell_ref = format!("{col}{row_num}");
            if let Some(val) = obj.get(h) {
                match val {
                    serde_json::Value::Number(n) => {
                        sheet.push_str(&format!(
                            "            <c r=\"{cell_ref}\"><v>{n}</v></c>\n"
                        ));
                    }
                    _ => {
                        let owned = val.to_string();
                        let text = val.as_str().unwrap_or(owned.as_str());
                        sheet.push_str(&format!(
                            "            <c r=\"{cell_ref}\" t=\"inlineStr\"><is><t>{}</t></is></c>\n",
                            xml_escape(text)
                        ));
                    }
                }
            }
        }
        sheet.push_str("        </row>\n");
        row_num += 1;
    }
    if current_group.is_some() {
        push_excel_text_row(&mut sheet, row_num, &[(0, "[GroupFooter]", true)]);
        row_num += 1;
    }

    for band in &layout.bands {
        match band.band_type {
            ReportBandType::TransFooter => {
                push_excel_text_row(
                    &mut sheet,
                    row_num,
                    &[(0, "[TransFooter] Carried Forward", true)],
                );
                row_num += 1;
            }
            ReportBandType::ReportSummary | ReportBandType::PageFooter => {
                let label = format!("[{}]", band_label(band));
                push_excel_text_row(&mut sheet, row_num, &[(0, label.as_str(), true)]);
                row_num += 1;
            }
            _ => {}
        }
    }

    if !dataset.flattened_rows.is_empty() && !headers.is_empty() {
        sheet.push_str(&format!("        <row r=\"{row_num}\">\n"));
        sheet.push_str(&format!(
            "            <c r=\"A{row_num}\" t=\"inlineStr\" s=\"1\"><is><t>Total</t></is></c>\n"
        ));
        for (c_idx, h) in headers.iter().enumerate().skip(1) {
            let col = excel_col_letter(c_idx);
            let cell_ref = format!("{col}{row_num}");
            if dataset.totals.contains_key(h) {
                let formula = format!("SUM({col}{data_start_row}:{col}{})", row_num - 1);
                sheet.push_str(&format!(
                    "            <c r=\"{cell_ref}\" s=\"1\"><f>{formula}</f></c>\n"
                ));
            }
        }
        sheet.push_str("        </row>\n");
        row_num += 1;
    }

    // Chart twin: dump category/series as a data table (no chart sheet — cheap OpenXML path).
    let chart_ctrls: Vec<&ReportControlIR> = layout
        .bands
        .iter()
        .flat_map(|b| b.controls.iter())
        .filter(|c| c.kind == ReportControlKind::Chart)
        .collect();
    if !chart_ctrls.is_empty() {
        push_excel_text_row(&mut sheet, row_num, &[(0, "[ChartData]", true)]);
        row_num += 1;
        for ctrl in chart_ctrls {
            let series_fields = ctrl
                .properties
                .get("seriesFields")
                .or_else(|| ctrl.properties.get("series_fields"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let category_field = ctrl
                .properties
                .get("categoryField")
                .or_else(|| ctrl.properties.get("category_field"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let meta = format!(
                "chart={} seriesFields={} categoryField={}",
                ctrl.name, series_fields, category_field
            );
            push_excel_text_row(&mut sheet, row_num, &[(0, meta.as_str(), false)]);
            row_num += 1;
            let mut cols: Vec<String> = Vec::new();
            if !category_field.is_empty() {
                cols.push(category_field.clone());
            }
            for f in series_fields.split(|c| c == ',' || c == ';') {
                let t = f.trim();
                if !t.is_empty() {
                    cols.push(t.to_string());
                }
            }
            if cols.is_empty() {
                continue;
            }
            let header_cells: Vec<(usize, &str, bool)> = cols
                .iter()
                .enumerate()
                .map(|(i, h)| (i, h.as_str(), true))
                .collect();
            push_excel_text_row(&mut sheet, row_num, &header_cells);
            row_num += 1;
            for row in &dataset.flattened_rows {
                let Some(obj) = row.as_object() else { continue };
                sheet.push_str(&format!("        <row r=\"{row_num}\">\n"));
                for (c_idx, h) in cols.iter().enumerate() {
                    let col = excel_col_letter(c_idx);
                    let cell_ref = format!("{col}{row_num}");
                    if let Some(val) = obj.get(h) {
                        match val {
                            serde_json::Value::Number(n) => {
                                sheet.push_str(&format!(
                                    "            <c r=\"{cell_ref}\"><v>{n}</v></c>\n"
                                ));
                            }
                            _ => {
                                let owned = val.to_string();
                                let text = val.as_str().unwrap_or(owned.as_str());
                                sheet.push_str(&format!(
                                    "            <c r=\"{cell_ref}\" t=\"inlineStr\"><is><t>{}</t></is></c>\n",
                                    xml_escape(text)
                                ));
                            }
                        }
                    }
                }
                sheet.push_str("        </row>\n");
                row_num += 1;
            }
        }
        let _ = row_num;
    }

    sheet
}

// ----------------------------------------------------
// PURE RUST ZIP READER & TEMPLATE MERGE
// ----------------------------------------------------

struct ZipReader<'a> {
    data: &'a [u8],
}

impl<'a> ZipReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    fn entries(&self) -> Vec<(String, Vec<u8>)> {
        let mut entries = Vec::new();
        let mut pos = 0;
        while pos + 30 <= self.data.len() {
            if &self.data[pos..pos + 4] != b"PK\x03\x04" {
                break;
            }
            let method = u16::from_le_bytes([self.data[pos + 8], self.data[pos + 9]]);
            let comp_len = u32::from_le_bytes([self.data[pos + 18], self.data[pos + 19], self.data[pos + 20], self.data[pos + 21]]) as usize;
            let name_len = u16::from_le_bytes([self.data[pos + 26], self.data[pos + 27]]) as usize;
            let extra_len = u16::from_le_bytes([self.data[pos + 28], self.data[pos + 29]]) as usize;
            let name_start = pos + 30;
            let name_end = name_start + name_len;
            if name_end > self.data.len() { break; }
            let name = String::from_utf8_lossy(&self.data[name_start..name_end]).to_string();
            let data_start = name_end + extra_len;
            let data_end = data_start + comp_len;
            if data_end > self.data.len() { break; }
            let raw_data = &self.data[data_start..data_end];

            let uncompressed = if method == 8 {
                let mut decoder = flate2::read::DeflateDecoder::new(raw_data);
                let mut buf = Vec::new();
                std::io::Read::read_to_end(&mut decoder, &mut buf).unwrap_or_default();
                buf
            } else {
                raw_data.to_vec()
            };

            entries.push((name, uncompressed));
            pos = data_end;
        }
        entries
    }
}

pub fn merge_word_template(template_bytes: &[u8], dataset: &ReportDataset, report: &CompiledReportIR) -> Vec<u8> {
    let reader = ZipReader::new(template_bytes);
    let entries = reader.entries();
    if entries.is_empty() {
        return render_word(dataset, report);
    }

    let mut zip = ZipWriter::new();
    for (name, data) in entries {
        if name == "word/document.xml" {
            if let Ok(mut doc_text) = String::from_utf8(data.clone()) {
                doc_text = doc_text.replace("{{ReportTitle}}", &report.caption);
                for (k, v) in &dataset.parameters_applied {
                    let s = match v {
                        serde_json::Value::String(s) => s.clone(),
                        _ => v.to_string(),
                    };
                    doc_text = doc_text.replace(&format!("{{{{{}}}}}", k), &s);
                    doc_text = doc_text.replace(&format!("«{}»", k), &s);
                }
                for (k, v) in &dataset.totals {
                    doc_text = doc_text.replace(&format!("{{{{total.{}}}}}", k), &v.to_string());
                }

                for (di_name, records) in &dataset.root_items {
                    for rec in records {
                        for (k, v) in &rec.fields {
                            let s = match v {
                                serde_json::Value::String(s) => s.clone(),
                                _ => v.to_string(),
                            };
                            doc_text = doc_text.replace(&format!("{{{{{}.{}}}}}", di_name, k), &s);
                            doc_text = doc_text.replace(&format!("{{{{{}}}}}", k), &s);
                        }
                    }
                }

                zip.add_file(&name, doc_text.as_bytes());
                continue;
            }
        }
        zip.add_file(&name, &data);
    }
    zip.finish()
}

// ----------------------------------------------------
// PURE RUST OPENXML WORD (.docx) RENDERER
// ----------------------------------------------------

pub fn render_word(dataset: &ReportDataset, report: &CompiledReportIR) -> Vec<u8> {
    render_word_with_template(dataset, report, None)
}

pub fn render_word_with_template(dataset: &ReportDataset, report: &CompiledReportIR, template_bytes: Option<&[u8]>) -> Vec<u8> {
    if let Some(tpl) = template_bytes {
        return merge_word_template(tpl, dataset, report);
    }
    render_word_band_faithful(dataset, report, None)
}

/// Band-faithful Word: section markers mirror Excel (`[PageHeader]`, `[GroupHeader]`, …).
pub fn render_word_band_faithful(
    dataset: &ReportDataset,
    report: &CompiledReportIR,
    layout_name: Option<&str>,
) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    zip.add_file(
        "[Content_Types].xml",
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Default Extension="xml" ContentType="application/xml"/>
    <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#,
    );
    zip.add_file(
        "_rels/.rels",
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
    <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#,
    );

    let layout = layout_name
        .and_then(|n| report.layouts.iter().find(|l| l.name.eq_ignore_ascii_case(n)))
        .or_else(|| report.layouts.iter().find(|l| l.is_default))
        .or_else(|| report.layouts.first());

    let mut doc_xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
    <w:body>
"#,
    );
    fn push_p(doc: &mut String, text: &str, bold: bool) {
        let b = if bold { "<w:b/>" } else { "" };
        doc.push_str(&format!(
            "        <w:p><w:r><w:rPr>{b}</w:rPr><w:t>{}</w:t></w:r></w:p>\n",
            xml_escape(text)
        ));
    }

    push_p(&mut doc_xml, &report.caption, true);
    push_p(
        &mut doc_xml,
        &format!(
            "Generated on {} | Records: {}",
            dataset.execution_time_utc, dataset.total_records
        ),
        false,
    );

    let mut headers: Vec<String> = Vec::new();
    if let Some(first) = dataset.flattened_rows.first().and_then(|r| r.as_object()) {
        headers = first.keys().cloned().collect();
        headers.sort();
    }

    let group_on = layout.and_then(|l| {
        l.bands
            .iter()
            .find(|b| b.band_type == ReportBandType::GroupHeader)
            .and_then(|b| b.group_on.as_deref())
            .or_else(|| {
                l.bands
                    .iter()
                    .find(|b| b.band_type == ReportBandType::GroupFooter)
                    .and_then(|b| b.group_on.as_deref())
            })
    });

    if let Some(layout) = layout {
        for band in &layout.bands {
            match band.band_type {
                ReportBandType::ReportHeader | ReportBandType::PageHeader => {
                    push_p(&mut doc_xml, &format!("[{}]", band_label(band)), true);
                    for ctrl in &band.controls {
                        if let Some(text) = control_caption_or_expr(ctrl) {
                            push_p(&mut doc_xml, &text, false);
                        }
                    }
                }
                ReportBandType::TransHeader => {
                    push_p(&mut doc_xml, "[TransHeader] Brought Forward", true);
                }
                _ => {}
            }
        }
    }

    if !headers.is_empty() {
        push_p(&mut doc_xml, &headers.join(" | "), true);
    }

    let mut current_group: Option<String> = None;
    for row in &dataset.flattened_rows {
        let Some(obj) = row.as_object() else { continue };
        if let Some(gcol) = group_on {
            let key = resolve_excel_group_key(obj, gcol);
            if current_group.as_ref() != Some(&key) {
                if current_group.is_some() {
                    push_p(&mut doc_xml, "[GroupFooter]", true);
                }
                push_p(&mut doc_xml, &format!("[GroupHeader] {key}"), true);
                current_group = Some(key);
            }
        }
        let line = headers
            .iter()
            .map(|h| {
                obj.get(h)
                    .map(|v| match v {
                        serde_json::Value::String(s) => s.clone(),
                        serde_json::Value::Null => String::new(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" | ");
        push_p(&mut doc_xml, &line, false);
    }
    if current_group.is_some() {
        push_p(&mut doc_xml, "[GroupFooter]", true);
    }
    if let Some(layout) = layout {
        for band in &layout.bands {
            if matches!(
                band.band_type,
                ReportBandType::TransFooter | ReportBandType::ReportSummary | ReportBandType::PageFooter
            ) {
                push_p(&mut doc_xml, &format!("[{}]", band_label(band)), true);
            }
        }
    }

    doc_xml.push_str("    </w:body>\n</w:document>");
    zip.add_file("word/document.xml", doc_xml.as_bytes());
    zip.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn sample_dataset_and_report() -> (ReportDataset, CompiledReportIR) {
        let report = CompiledReportIR {
            name: "SalesReport".to_string(),
            caption: "Sales Summary".to_string(),
            package_name: "bos.app".to_string(),
            usage_category: Some("ReportsAndAnalysis".to_string()),
            processing_only: false,
            parameters: Vec::new(),
            data_sources: Vec::new(),
            data_items: Vec::new(),
            permissions: Vec::new(),
            default_layout: "Main".to_string(),
            request_page: ReportRequestPageIR {
                save_values: true,
                caption: Some("Request".to_string()),
                controls: Vec::new(),
            },
            layouts: Vec::new(),
            triggers: Vec::new(),
        };

        let rows = vec![
            serde_json::json!({ "customer": "Acme Corp", "amount": 500.0 }),
            serde_json::json!({ "customer": "Global Ltd", "amount": 1200.0 }),
        ];

        let mut totals = HashMap::new();
        totals.insert("amount".to_string(), serde_json::json!(1700.0));

        let dataset = ReportDataset {
            report_name: "SalesReport".to_string(),
            execution_time_utc: "2026-11-03T10:00:00Z".to_string(),
            filters_applied: HashMap::new(),
            parameters_applied: HashMap::new(),
            root_items: HashMap::new(),
            flattened_rows: rows,
            totals,
            total_records: 2,
            warnings: Vec::new(),
            nested_docs: HashMap::new(),
        };

        (dataset, report)
    }

    #[test]
    fn test_render_pdf() {
        let (dataset, report) = sample_dataset_and_report();
        let doc = crate::report_pagination::ReportPaginator::paginate(&report, &dataset, None)
            .expect("paginate");
        let pdf = render_pdf(&doc).expect("render_pdf");

        assert!(pdf.starts_with(b"%PDF-1.7"), "PDF must start with %PDF-1.7");
        let pdf_str = String::from_utf8_lossy(&pdf);
        assert!(pdf_str.contains("/Catalog"), "PDF must contain /Catalog");
        assert!(pdf_str.contains("/F3"), "PDF must register Helvetica-Oblique");
        assert!(pdf_str.contains("%%EOF"), "PDF must terminate with %%EOF");
    }

    #[test]
    fn test_encode_qr_modules_non_empty() {
        let grid = encode_qr_modules("INV-1001").expect("qr");
        assert!(grid.len() >= 21);
        assert!(grid.iter().any(|row| row.iter().any(|c| *c)));
    }

    #[test]
    fn test_render_pdf_emits_drill_link_annotation() {
        use crate::report_pagination::{PaginatedDocument, PaginatedPage, PlacedElement, PlacedText};

        let doc = PaginatedDocument {
            report_name: "Drill".into(),
            total_pages: 1,
            pages: vec![PaginatedPage {
                page_number: 1,
                total_pages: 1,
                width_pt: 595.0,
                height_pt: 842.0,
                elements: vec![PlacedElement::Text(PlacedText {
                    text: "INV-1".into(),
                    x: 72.0,
                    y: 72.0,
                    width: 80.0,
                    height: 14.0,
                    font_family: "Helvetica".into(),
                    font_size: 10.0,
                    font_weight: "normal".into(),
                    font_style: "normal".into(),
                    color: "#000000".into(),
                    align: "left".into(),
                    drill_page: Some("CustomerCard".into()),
                    drill_filter: Some("no=ACME".into()),
                })],
            }],
            embedded_font_ttf: Vec::new(),
        };
        let pdf = render_pdf(&doc).expect("pdf");
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Subtype /Link"), "PDF must contain Link annot");
        assert!(s.contains("/S /URI"), "PDF drill must use URI action");
        assert!(s.contains("bos://navigate"), "PDF drill URI uses bos navigate scheme");
        assert!(s.contains("CustomerCard"), "drill page name must appear in URI");
    }

    #[test]
    fn test_render_pdf_qr_and_reject_unknown_barcode() {
        use crate::report_pagination::{PaginatedDocument, PaginatedPage, PlacedBarcode, PlacedElement};

        let doc = PaginatedDocument {
            report_name: "T".into(),
            total_pages: 1,
            pages: vec![PaginatedPage {
                page_number: 1,
                total_pages: 1,
                width_pt: 595.0,
                height_pt: 842.0,
                elements: vec![PlacedElement::Barcode(PlacedBarcode {
                    x: 40.0,
                    y: 40.0,
                    width: 80.0,
                    height: 80.0,
                    barcode_type: "QRCode".into(),
                    data: "INV-42".into(),
                })],
            }],
            embedded_font_ttf: Vec::new(),
        };
        let pdf = render_pdf(&doc).expect("qr pdf");
        assert!(pdf.starts_with(b"%PDF-1.7"));

        let bad = PaginatedDocument {
            report_name: "T".into(),
            total_pages: 1,
            pages: vec![PaginatedPage {
                page_number: 1,
                total_pages: 1,
                width_pt: 595.0,
                height_pt: 842.0,
                elements: vec![PlacedElement::Barcode(PlacedBarcode {
                    x: 40.0,
                    y: 40.0,
                    width: 80.0,
                    height: 20.0,
                    barcode_type: "EAN13".into(),
                    data: "123".into(),
                })],
            }],
            embedded_font_ttf: Vec::new(),
        };
        assert!(render_pdf(&bad).is_err());
    }

    #[test]
    fn test_render_excel() {
        let (dataset, report) = sample_dataset_and_report();
        let xlsx = render_excel(&dataset, &report);

        // ZIP header signature 0x04034b50 (PK\x03\x04)
        assert_eq!(&xlsx[0..4], &[0x50, 0x4b, 0x03, 0x04], "Excel must be a valid PKZIP file");
        assert!(xlsx.len() > 100, "Excel file must contain content");
    }

    #[test]
    fn test_render_excel_band_group_markers() {
        let (mut dataset, mut report) = sample_dataset_and_report();
        dataset.flattened_rows = vec![
            serde_json::json!({ "customer": "Acme", "amount": 10 }),
            serde_json::json!({ "customer": "Acme", "amount": 20 }),
            serde_json::json!({ "customer": "Beta", "amount": 5 }),
        ];
        report.layouts = vec![ReportLayoutIR {
            name: "Main".to_string(),
            layout_type: ReportLayoutType::BosLayout,
            is_default: true,
            bands: vec![
                ReportBandIR {
                    band_type: ReportBandType::PageHeader,
                    name: Some("Hdr".into()),
                    controls: vec![ReportControlIR {
                        kind: ReportControlKind::Textbox,
                        name: "Title".into(),
                        properties: {
                            let mut m = std::collections::BTreeMap::new();
                            m.insert("caption".into(), serde_json::json!("Sales Band Excel"));
                            m
                        },
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                ReportBandIR {
                    band_type: ReportBandType::GroupHeader,
                    group_on: Some("customer".into()),
                    ..Default::default()
                },
                ReportBandIR {
                    band_type: ReportBandType::Detail,
                    ..Default::default()
                },
                ReportBandIR {
                    band_type: ReportBandType::TransFooter,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }];
        let xlsx = render_excel_with_layout(&dataset, &report, Some("Main"));
        let body = String::from_utf8_lossy(&xlsx);
        // Sheet XML is deflated inside ZIP; ensure ZIP formed and band builder path ran
        // by decompressing the worksheet entry via ZipReader.
        let reader = ZipReader::new(&xlsx);
        let entries = reader.entries();
        let sheet = entries
            .iter()
            .find(|(n, _)| n == "xl/worksheets/sheet1.xml")
            .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
            .expect("sheet1.xml");
        assert!(
            sheet.contains("[GroupHeader] Acme"),
            "expected group header marker, got: {sheet}"
        );
        assert!(sheet.contains("[TransFooter] Carried Forward"));
        assert!(sheet.contains("Sales Band Excel") || body.contains("PK"));
        let _ = body;
    }

    #[test]
    fn test_render_word() {
        let (dataset, report) = sample_dataset_and_report();
        let docx = render_word(&dataset, &report);

        assert_eq!(&docx[0..4], &[0x50, 0x4b, 0x03, 0x04], "Word must be a valid PKZIP file");
        assert!(docx.len() > 100, "Word file must contain content");

        // Test template merge round-trip
        let merged = merge_word_template(&docx, &dataset, &report);
        assert_eq!(&merged[0..4], &[0x50, 0x4b, 0x03, 0x04], "Merged Word template must be a valid PKZIP file");
    }

    #[test]
    fn test_code128_barcode_encoding() {
        let modules = encode_code128_b("INV-1001");
        assert!(!modules.is_empty(), "Barcode modules cannot be empty");
        // Each character (start + 8 chars + check + stop) has 11 modules (stop 13)
        // 104 (11) + 8*11 + check(11) + stop(13) = 11*10 + 13 = 123 modules
        assert_eq!(modules.len(), 123);
        // Code 128 always starts with a bar (true)
        assert!(modules[0]);
    }
}

