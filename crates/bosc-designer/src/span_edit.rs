//! Shared span-preserving text splice utilities and full BOS validation for designer modules.

use bosc_syntax::{Lexer, Parser};

pub const INDENT_UNIT: &str = "    ";

#[derive(Debug, Clone)]
pub struct LineIndex {
    line_starts: Vec<usize>,
    len: usize,
}

impl LineIndex {
    pub fn new(source: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self {
            line_starts,
            len: source.len(),
        }
    }

    pub fn line_col(&self, offset: usize) -> (u32, u32) {
        let clamped = offset.min(self.len);
        let idx = self.line_starts.partition_point(|&s| s <= clamped).saturating_sub(1);
        let line_start = self.line_starts[idx];
        ((idx + 1) as u32, (clamped - line_start + 1) as u32)
    }

    pub fn line_start_of(&self, offset: usize) -> usize {
        let clamped = offset.min(self.len);
        let idx = self.line_starts.partition_point(|&s| s <= clamped).saturating_sub(1);
        self.line_starts[idx]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpliceEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

impl SpliceEdit {
    pub fn new(start: usize, end: usize, replacement: impl Into<String>) -> Self {
        Self {
            start,
            end,
            replacement: replacement.into(),
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        if self.start == other.start && self.end == other.end {
            return true;
        }
        if self.start == self.end {
            return other.start <= self.start && self.start <= other.end;
        }
        if other.start == other.end {
            return self.start <= other.start && other.start <= self.end;
        }
        self.start < other.end && other.start < self.end
    }
}

pub fn apply_non_overlapping_splices(source: &str, mut splices: Vec<SpliceEdit>) -> Result<String, String> {
    if splices.is_empty() {
        return Ok(source.to_string());
    }
    for s in &splices {
        if s.start > s.end || s.end > source.len() {
            return Err(format!("splice out of bounds: {}..{} (len {})", s.start, s.end, source.len()));
        }
        if !source.is_char_boundary(s.start) || !source.is_char_boundary(s.end) {
            return Err(format!("splice not on UTF-8 char boundary: {}..{}", s.start, s.end));
        }
    }

    splices.sort_by(|a, b| b.start.cmp(&a.start).then_with(|| b.end.cmp(&a.end)));

    for w in splices.windows(2) {
        if w[0].overlaps(&w[1]) {
            return Err(format!(
                "overlapping splice spans: {}..{} and {}..{}",
                w[1].start, w[1].end, w[0].start, w[0].end
            ));
        }
    }

    let mut out = source.to_string();
    for s in splices {
        out.replace_range(s.start..s.end, &s.replacement);
    }
    Ok(out)
}

pub fn validate_bos_source(source: &str) -> Result<(), String> {
    let tokens = Lexer::new(source)
        .tokenize_for_parser()
        .map_err(|e| format!("edit produced invalid source: {e}"))?;
    Parser::with_source(tokens, source.to_string())
        .parse_program()
        .map_err(|e| format!("edit produced invalid source: {e}"))?;
    Ok(())
}

pub fn line_start(src: &str, pos: usize) -> usize {
    src[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

pub fn line_end(src: &str, pos: usize) -> usize {
    src[pos..].find('\n').map(|i| pos + i).unwrap_or(src.len())
}

pub fn indent_at(src: &str, pos: usize) -> String {
    let ls = line_start(src, pos);
    src[ls..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// Range of `start..end` widened to whole lines when nothing else shares those lines.
pub fn whole_lines(src: &str, start: usize, end: usize) -> (usize, usize) {
    let ls = line_start(src, start);
    let le = line_end(src, end);
    let before_blank = src[ls..start].trim().is_empty();
    let after_blank = src[end..le].trim().is_empty();
    if before_blank && after_blank {
        let le_incl = if le < src.len() { le + 1 } else { le };
        (ls, le_incl)
    } else {
        (start, end)
    }
}

pub fn reindent(text: &str, from: &str, to: &str) -> String {
    text.lines()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else if let Some(rest) = l.strip_prefix(from) {
                format!("{to}{rest}")
            } else {
                format!("{to}{}", l.trim_start())
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn remove_inline_splice(src: &str, start: usize, end: usize) -> SpliceEdit {
    let (s, e) = whole_lines(src, start, end);
    if s != start {
        return SpliceEdit::new(s, e, "");
    }
    let e = if start > 0 && src[..start].ends_with(' ') && src[end..].starts_with(' ') {
        end + 1
    } else {
        end
    };
    SpliceEdit::new(start, e, "")
}
