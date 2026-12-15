//! A small PDF writer for reports: wrapped text in the standard Helvetica and Courier fonts
//! (built into every PDF reader, so nothing is embedded), simple tables, and rules.
//!
//! The output is a tagged PDF, so screen readers can follow it: headings, paragraphs and
//! table cells are structure elements, decorations and page footers are artifacts, and the
//! document declares its language and title.

/// US Letter, in points.
const PAGE_W: f32 = 612.0;
const PAGE_H: f32 = 792.0;
const MARGIN: f32 = 54.0;
/// Space kept at the bottom of each page for the footer.
const FOOTER_ROOM: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Font {
    Regular,
    Bold,
    Mono,
}

impl Font {
    fn resource(self) -> &'static str {
        match self {
            Font::Regular => "F1",
            Font::Bold => "F2",
            Font::Mono => "F3",
        }
    }
}

pub type Rgb = [f32; 3];
pub const BLACK: Rgb = [0.0, 0.0, 0.0];
pub const GREY: Rgb = [0.33, 0.33, 0.33];

/// Text style: font, size in points, colour.
#[derive(Clone, Copy)]
pub struct Style {
    pub font: Font,
    pub size: f32,
    pub color: Rgb,
}

impl Style {
    pub const fn new(font: Font, size: f32, color: Rgb) -> Style {
        Style { font, size, color }
    }
}

/// One cell of a table row.
pub struct Cell<'a> {
    pub text: &'a str,
    pub style: Style,
}

enum Kid {
    Elem(usize),
    /// Marked content on a page.
    Mc { page: usize, mcid: usize },
}

struct Elem {
    role: &'static str,
    parent: Option<usize>,
    kids: Vec<Kid>,
}

struct Page {
    content: Vec<u8>,
    /// For each MCID on the page, the structure element it belongs to.
    mcids: Vec<usize>,
}

pub struct Pdf {
    title: String,
    footer: String,
    pages: Vec<Page>,
    /// Top of the next line, measured up from the bottom of the page.
    y: f32,
    elems: Vec<Elem>,
    /// Open structure elements; the first is the Document.
    open: Vec<usize>,
}

impl Pdf {
    pub fn new(title: &str, footer: &str) -> Pdf {
        let mut pdf = Pdf {
            title: title.to_string(),
            footer: footer.to_string(),
            pages: Vec::new(),
            y: 0.0,
            elems: vec![Elem { role: "Document", parent: None, kids: Vec::new() }],
            open: vec![0],
        };
        pdf.new_page();
        pdf
    }

    /// The width text can use.
    pub fn width(&self) -> f32 {
        PAGE_W - 2.0 * MARGIN
    }

    fn new_page(&mut self) {
        self.pages.push(Page { content: Vec::new(), mcids: Vec::new() });
        self.y = PAGE_H - MARGIN;
    }

    /// Starts a new page unless `height` more points fit on this one.
    pub fn keep(&mut self, height: f32) {
        if self.y - height < MARGIN + FOOTER_ROOM && self.y < PAGE_H - MARGIN {
            self.new_page();
        }
    }

    pub fn space(&mut self, height: f32) {
        self.y -= height;
    }

    /// Opens a structure element (H1, P, Table, TR, TD, L, LI, ...) inside the current one.
    pub fn begin(&mut self, role: &'static str) {
        let parent = *self.open.last().expect("document element is always open");
        let id = self.elems.len();
        self.elems.push(Elem { role, parent: Some(parent), kids: Vec::new() });
        self.elems[parent].kids.push(Kid::Elem(id));
        self.open.push(id);
    }

    pub fn end(&mut self) {
        if self.open.len() > 1 {
            self.open.pop();
        }
    }

    fn page(&mut self) -> &mut Page {
        self.pages.last_mut().expect("there is always a page")
    }

    /// Draws `ops` as content of the open structure element.
    fn marked(&mut self, ops: &[u8]) {
        let elem = *self.open.last().expect("document element is always open");
        let page = self.pages.len() - 1;
        let mcid = self.page().mcids.len();
        self.page().mcids.push(elem);
        self.elems[elem].kids.push(Kid::Mc { page, mcid });
        let role = self.elems[elem].role;
        let p = self.page();
        p.content.extend_from_slice(format!("/{role} <</MCID {mcid}>> BDC\n").as_bytes());
        p.content.extend_from_slice(ops);
        p.content.extend_from_slice(b"EMC\n");
    }

    /// Draws `ops` as decoration that screen readers skip.
    fn artifact(page: &mut Page, ops: &[u8]) {
        page.content.extend_from_slice(b"/Artifact BMC\n");
        page.content.extend_from_slice(ops);
        page.content.extend_from_slice(b"EMC\n");
    }

    fn text_ops(x: f32, baseline: f32, text: &[u8], style: Style) -> Vec<u8> {
        let [r, g, b] = style.color;
        let mut ops = format!("BT /{} {} Tf {r:.3} {g:.3} {b:.3} rg {x:.2} {baseline:.2} Td (", style.font.resource(), style.size).into_bytes();
        for &c in text {
            if matches!(c, b'(' | b')' | b'\\') {
                ops.push(b'\\');
            }
            ops.push(c);
        }
        ops.extend_from_slice(b") Tj ET\n");
        ops
    }

    fn line_height(style: Style) -> f32 {
        style.size * 1.35
    }

    /// A block of wrapped text as one structure element with the given role (P, H1, ...).
    pub fn para(&mut self, role: &'static str, text: &str, style: Style) {
        self.para_at(role, 0.0, text, style);
    }

    /// Like `para`, indented by `indent` points.
    pub fn para_at(&mut self, role: &'static str, indent: f32, text: &str, style: Style) {
        let lines = wrap(&encode(text), style, self.width() - indent);
        let lh = Self::line_height(style);
        // Headings stay with at least the start of what follows them.
        let keep = if role.starts_with('H') { lh * 4.0 } else { lh };
        self.keep(keep);
        self.begin(role);
        for line in lines {
            self.keep(lh);
            let baseline = self.y - style.size;
            let ops = Self::text_ops(MARGIN + indent, baseline, &line, style);
            self.marked(&ops);
            self.y -= lh;
        }
        self.end();
    }

    /// A paragraph made of runs in different styles (for example a bold label and plain text),
    /// wrapped together.
    pub fn runs(&mut self, indent: f32, runs: &[(&str, Style)]) {
        let Some(first) = runs.first() else { return };
        let size = runs.iter().map(|r| r.1.size).fold(first.1.size, f32::max);
        let lh = size * 1.35;
        let max = self.width() - indent;
        // Lay the words out into lines of (x, word, style).
        let mut lines: Vec<Vec<(f32, Vec<u8>, Style)>> = vec![Vec::new()];
        let mut x = 0.0;
        for (text, style) in runs {
            let bytes = encode(text);
            let space = width(b" ", *style);
            let mut first_word = true;
            for word in bytes.split(|&c| c == b' ') {
                let lead = if first_word { 0.0 } else { space };
                first_word = false;
                if word.is_empty() {
                    x += lead;
                    continue;
                }
                for piece in break_word(word, *style, max) {
                    let w = width(&piece, *style);
                    if x > 0.0 && x + lead + w > max {
                        lines.push(Vec::new());
                        x = 0.0;
                    } else {
                        x += lead;
                    }
                    lines.last_mut().expect("at least one line").push((x, piece, *style));
                    x += w;
                }
            }
        }
        self.keep(lh);
        self.begin("P");
        for line in lines {
            self.keep(lh);
            let baseline = self.y - size;
            let ops: Vec<u8> = line.iter().flat_map(|(x, word, style)| Self::text_ops(MARGIN + indent + x, baseline, word, *style)).collect();
            if !ops.is_empty() {
                self.marked(&ops);
            }
            self.y -= lh;
        }
        self.end();
    }

    /// A horizontal rule across the text width.
    pub fn rule(&mut self, color: Rgb) {
        self.keep(8.0);
        let y = self.y - 4.0;
        let [r, g, b] = color;
        let ops = format!("{r:.3} {g:.3} {b:.3} RG 0.75 w {MARGIN:.2} {y:.2} m {:.2} {y:.2} l S\n", PAGE_W - MARGIN);
        Self::artifact(self.page(), ops.as_bytes());
        self.y -= 8.0;
    }

    /// A table: `widths` are the column widths in points; the first row is the header row.
    /// Cell text is cut short with "..." to fit its column, so each row is one line.
    pub fn table(&mut self, widths: &[f32], header: &[Cell], rows: &[Vec<Cell>]) {
        let row_h = |cells: &[Cell]| cells.iter().map(|c| Self::line_height(c.style)).fold(0.0, f32::max) + 2.0;
        self.keep(row_h(header) * 2.0);
        self.begin("Table");
        self.table_row(widths, header, "TH", true);
        for row in rows {
            if self.y - row_h(row) < MARGIN + FOOTER_ROOM {
                self.new_page();
                // Repeat the header on each page, as decoration: it was read out once already.
                self.table_row(widths, header, "TH", false);
            }
            self.table_row(widths, row, "TD", true);
        }
        self.end();
    }

    fn table_row(&mut self, widths: &[f32], cells: &[Cell], role: &'static str, tagged: bool) {
        let h = cells.iter().map(|c| Self::line_height(c.style)).fold(0.0, f32::max) + 2.0;
        if tagged {
            self.begin("TR");
        }
        let mut x = MARGIN;
        for (cell, &w) in cells.iter().zip(widths) {
            let text = fit(&encode(cell.text), cell.style, w - 6.0);
            let ops = Self::text_ops(x, self.y - cell.style.size - 1.0, &text, cell.style);
            if tagged {
                self.begin(role);
                self.marked(&ops);
                self.end();
            } else {
                Self::artifact(self.page(), &ops);
            }
            x += w;
        }
        if tagged {
            self.end();
        }
        self.y -= h;
        if role == "TH" {
            self.rule(GREY);
        }
    }

    /// The finished file.
    pub fn finish(mut self) -> Vec<u8> {
        // Page footers, now that the page count is known.
        let n = self.pages.len();
        let footer_style = Style::new(Font::Regular, 8.0, GREY);
        for (i, page) in self.pages.iter_mut().enumerate() {
            let left = Self::text_ops(MARGIN, MARGIN - 4.0, &fit(&encode(&self.footer), footer_style, 380.0), footer_style);
            let label = encode(&format!("Page {} of {n}", i + 1));
            let right = Self::text_ops(PAGE_W - MARGIN - width(&label, footer_style), MARGIN - 4.0, &label, footer_style);
            Self::artifact(page, &[left, right].concat());
        }

        // Objects: 1 catalog, 2 page tree, 3-5 fonts, 6 info, 7 structure tree root,
        // 8 parent tree, then the structure elements, then each page and its content.
        let first_elem = 9;
        let first_page = first_elem + self.elems.len();
        let page_obj = |i: usize| first_page + 2 * i;
        let mut objs: Vec<Vec<u8>> = Vec::new();
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", page_obj(i))).collect();
        objs.push(
            format!(
                "<< /Type /Catalog /Pages 2 0 R /Lang (en-US) /MarkInfo << /Marked true >> /StructTreeRoot 7 0 R \
                 /ViewerPreferences << /DisplayDocTitle true >> >>"
            )
            .into_bytes(),
        );
        objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());
        for base in ["Helvetica", "Helvetica-Bold", "Courier"] {
            objs.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>").into_bytes());
        }
        let mut info = b"<< /Title ".to_vec();
        info.extend(literal(&encode(&self.title)));
        info.extend_from_slice(b" /Producer (ADA Checker) >>");
        objs.push(info);
        objs.push(format!("<< /Type /StructTreeRoot /K [{first_elem} 0 R] /ParentTree 8 0 R /ParentTreeNextKey {n} >>").into_bytes());
        let nums: Vec<String> = self
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| format!("{i} [{}]", p.mcids.iter().map(|e| format!("{} 0 R", first_elem + e)).collect::<Vec<_>>().join(" ")))
            .collect();
        objs.push(format!("<< /Nums [{}] >>", nums.join(" ")).into_bytes());
        for e in &self.elems {
            let parent = e.parent.map(|p| first_elem + p).unwrap_or(7);
            let kids: Vec<String> = e
                .kids
                .iter()
                .map(|k| match k {
                    Kid::Elem(id) => format!("{} 0 R", first_elem + id),
                    Kid::Mc { page, mcid } => format!("<< /Type /MCR /Pg {} 0 R /MCID {mcid} >>", page_obj(*page)),
                })
                .collect();
            objs.push(format!("<< /Type /StructElem /S /{} /P {parent} 0 R /K [{}] >>", e.role, kids.join(" ")).into_bytes());
        }
        for (i, page) in self.pages.iter().enumerate() {
            objs.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] \
                     /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> \
                     /Contents {} 0 R /StructParents {i} /Tabs /S >>",
                    page_obj(i) + 1
                )
                .into_bytes(),
            );
            let mut stream = format!("<< /Length {} >>\nstream\n", page.content.len()).into_bytes();
            stream.extend_from_slice(&page.content);
            stream.extend_from_slice(b"\nendstream");
            objs.push(stream);
        }

        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::with_capacity(objs.len());
        for (i, obj) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(obj);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }
}

/// A PDF literal string.
fn literal(text: &[u8]) -> Vec<u8> {
    let mut out = vec![b'('];
    for &c in text {
        if matches!(c, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(c);
    }
    out.push(b')');
    out
}

/// Converts text to the fonts' WinAnsi encoding. Characters it lacks become close ASCII
/// stand-ins, or "?".
pub fn encode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        let code = c as u32;
        match c {
            ' '..='~' => out.push(code as u8),
            '\0'..='\u{1F}' => out.push(b' '),
            '\u{A0}'..='\u{FF}' => out.push(code as u8),
            _ => match WIN_ANSI_HIGH.iter().position(|&u| u == c) {
                Some(i) => out.push(0x80 + i as u8),
                None => out.extend_from_slice(match c {
                    '→' => b"->",
                    '←' => b"<-",
                    '≤' => b"<=",
                    '≥' => b">=",
                    '✔' | '✓' => b"OK",
                    '✖' | '✗' => b"x",
                    '⚠' => b"!",
                    '\u{200B}'..='\u{200D}' | '\u{FEFF}' => b"",
                    _ => b"?",
                }),
            },
        }
    }
    out
}

/// What WinAnsi codes 0x80-0x9F stand for ('\0' where unused).
const WIN_ANSI_HIGH: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', //
    '\0', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

/// Width in points of encoded text.
pub fn width(text: &[u8], style: Style) -> f32 {
    let units: u32 = match style.font {
        Font::Mono => 600 * text.len() as u32,
        Font::Regular | Font::Bold => {
            let table = if style.font == Font::Bold { &HELVETICA_BOLD } else { &HELVETICA };
            text.iter().map(|&c| if c >= 32 { table[(c - 32) as usize] as u32 } else { 0 }).sum()
        }
    };
    units as f32 * style.size / 1000.0
}

/// Splits a word wider than `max` into pieces that fit.
fn break_word(word: &[u8], style: Style, max: f32) -> Vec<Vec<u8>> {
    if width(word, style) <= max {
        return vec![word.to_vec()];
    }
    let mut pieces = vec![Vec::new()];
    for &c in word {
        let cur = pieces.last_mut().expect("at least one piece");
        cur.push(c);
        if cur.len() > 1 && width(cur, style) > max {
            cur.pop();
            pieces.push(vec![c]);
        }
    }
    pieces
}

/// Wraps encoded text into lines no wider than `max`.
fn wrap(text: &[u8], style: Style, max: f32) -> Vec<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    let mut line: Vec<u8> = Vec::new();
    for word in text.split(|&c| c == b' ').filter(|w| !w.is_empty()) {
        for piece in break_word(word, style, max) {
            let mut candidate = line.clone();
            if !candidate.is_empty() {
                candidate.push(b' ');
            }
            candidate.extend_from_slice(&piece);
            if !line.is_empty() && width(&candidate, style) > max {
                lines.push(std::mem::take(&mut line));
                line = piece;
            } else {
                line = candidate;
            }
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// Cuts encoded text short with "..." so it fits in `max`.
fn fit(text: &[u8], style: Style, max: f32) -> Vec<u8> {
    if width(text, style) <= max {
        return text.to_vec();
    }
    let dots = width(b"...", style);
    let mut out = text.to_vec();
    while !out.is_empty() && width(&out, style) + dots > max {
        out.pop();
    }
    out.extend_from_slice(b"...");
    out
}

// Glyph widths (per 1000 em) for WinAnsi codes 32-255. Helvetica and Arial share these
// metrics; they were read from Arial's font tables.
const HELVETICA: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 750,
    556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667,
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 552,
    400, 549, 333, 333, 333, 576, 537, 333, 333, 333, 365, 556, 834, 834, 834, 611,
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 549, 611, 556, 556, 556, 556, 500, 556, 500,
];
const HELVETICA_BOLD: [u16; 224] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611,
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556,
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611,
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, 750,
    556, 0, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 0, 500, 667,
    278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556, 584, 333, 737, 552,
    400, 549, 333, 333, 333, 576, 556, 333, 333, 333, 365, 556, 834, 834, 834, 611,
    722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278, 278,
    611, 611, 611, 611, 611, 611, 611, 549, 611, 611, 611, 611, 611, 556, 611, 556,
];

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: Style = Style::new(Font::Regular, 10.0, BLACK);

    #[test]
    fn measures_and_wraps_text() {
        assert_eq!(width(b"A", BODY), 6.67);
        assert_eq!(width(b"abc", Style::new(Font::Mono, 10.0, BLACK)), 18.0);
        let lines = wrap(&encode("one two three four five six"), BODY, 60.0);
        assert!(lines.len() > 1 && lines.iter().all(|l| width(l, BODY) <= 60.0), "{lines:?}");
        assert_eq!(lines.concat().len() + lines.len() - 1, "one two three four five six".len());
        let long = wrap(&encode(&"x".repeat(200)), BODY, 100.0);
        assert!(long.len() > 1 && long.iter().all(|l| width(l, BODY) <= 100.0));
        assert_eq!(fit(b"a long piece of text", BODY, 40.0).ends_with(b"..."), true);
    }

    #[test]
    fn encodes_to_win_ansi() {
        assert_eq!(encode("Café – “quoted” …"), b"Caf\xE9 \x96 \x93quoted\x94 \x85");
        assert_eq!(encode("✖ fails → ✔"), b"x fails -> OK");
        assert_eq!(encode("日本"), b"??");
    }

    #[test]
    fn writes_a_well_formed_tagged_pdf() {
        let mut pdf = Pdf::new("Test (report)", "footer");
        pdf.para("H1", "Heading", Style::new(Font::Bold, 18.0, BLACK));
        for i in 0..120 {
            pdf.para("P", &format!("Paragraph {i} with (parentheses) and a backslash \\ in it."), BODY);
        }
        let cell = |t: &'static str| Cell { text: t, style: BODY };
        pdf.table(&[100.0, 200.0], &[cell("A"), cell("B")], &(0..80).map(|_| vec![cell("1"), cell("2")]).collect::<Vec<_>>());
        let bytes = pdf.finish();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.7") && text.ends_with("%%EOF\n"));
        assert!(text.contains("/StructTreeRoot") && text.contains("/Lang (en-US)") && text.contains("/S /H1") && text.contains("/S /TD"));
        assert!(text.contains("(Test \\(report\\))"), "title is escaped");
        // Every xref offset points at its object.
        let xref_at: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        // Offsets count bytes, so read the table from the bytes (the header has non-ASCII bytes).
        let table = String::from_utf8_lossy(&bytes[xref_at..]);
        let offsets: Vec<usize> = table.lines().skip(3).take_while(|l| l.ends_with(" n ")).map(|l| l[..10].parse().unwrap()).collect();
        assert!(offsets.len() > 10);
        for (i, off) in offsets.iter().enumerate() {
            assert!(bytes[*off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "object {}", i + 1);
        }
        let pages = text.matches("/Type /Page ").count();
        assert!(pages >= 3, "long content flows onto more pages: {pages}");
        assert!(text.contains(&format!("Page {pages} of {pages}")));
    }
}
