//! PDF Type0 / CIDFontType2 Identity-H embedding for Unicode TTF.
//! Embeds the TTF as FontFile2 with a subset tag and ToUnicode CMap for used codepoints
//! so text is selectable. WinAnsi/Helvetica remains the default for ASCII-only runs.

use std::collections::{BTreeMap, BTreeSet};
use ttf_parser::Face;

#[derive(Debug, Clone)]
pub struct UnicodeFontPlan {
    pub font_bytes: Vec<u8>,
    pub base_name: String,
    /// codepoint → glyph id
    pub cmap: BTreeMap<u32, u16>,
    pub units_per_em: u16,
    pub ascent: i16,
    pub descent: i16,
}

impl UnicodeFontPlan {
    pub fn from_ttf(font_bytes: &[u8], used_chars: &BTreeSet<char>) -> Result<Self, String> {
        let face = Face::parse(font_bytes, 0).map_err(|e| format!("TTF parse failed: {e:?}"))?;
        let mut cmap = BTreeMap::new();
        for ch in used_chars {
            let cp = *ch as u32;
            if let Some(gid) = face.glyph_index(*ch) {
                cmap.insert(cp, gid.0);
            }
        }
        if cmap.is_empty() && !used_chars.is_empty() {
            return Err(
                "Embedded TTF has no glyphs for the Unicode characters used in this report"
                    .to_string(),
            );
        }
        let name = face
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME && n.is_unicode())
            .and_then(|n| n.to_string())
            .unwrap_or_else(|| "BOSEmbedded".to_string());
        let safe: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        Ok(Self {
            font_bytes: font_bytes.to_vec(),
            base_name: format!("BOSUNI+{safe}"),
            cmap,
            units_per_em: face.units_per_em(),
            ascent: face.ascender(),
            descent: face.descender(),
        })
    }

    /// Encode text as Identity-H hex string of glyph IDs (2 bytes each).
    pub fn encode_tj(&self, text: &str) -> String {
        let mut hex = String::from("<");
        for ch in text.chars() {
            let gid = self.cmap.get(&(ch as u32)).copied().unwrap_or(0);
            hex.push_str(&format!("{gid:04X}"));
        }
        hex.push('>');
        hex
    }

    pub fn to_unicode_cmap(&self) -> String {
        let mut s = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let entries: Vec<_> = self.cmap.iter().collect();
        s.push_str(&format!("{} beginbfchar\n", entries.len().max(0)));
        for (cp, gid) in &entries {
            s.push_str(&format!("<{gid:04X}> <{cp:04X}>\n"));
        }
        s.push_str("endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        s
    }
}

pub fn collect_non_ascii_chars(pages: &[crate::report_pagination::PaginatedPage]) -> BTreeSet<char> {
    use crate::report_pagination::PlacedElement;
    let mut set = BTreeSet::new();
    for page in pages {
        for elem in &page.elements {
            if let PlacedElement::Text(t) = elem {
                for c in t.text.chars() {
                    if !c.is_ascii() {
                        set.insert(c);
                    }
                }
            }
        }
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_tj_uses_four_hex_digits_per_glyph() {
        let mut plan = UnicodeFontPlan {
            font_bytes: Vec::new(),
            base_name: "BOSUNI+Test".into(),
            cmap: BTreeMap::new(),
            units_per_em: 1000,
            ascent: 800,
            descent: -200,
        };
        plan.cmap.insert('A' as u32, 0x0041);
        assert_eq!(plan.encode_tj("A"), "<0041>");
    }
}
