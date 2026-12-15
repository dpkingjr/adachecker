//! PDF reports of WCAG scan results: one page's full results, or a list run's summary
//! followed by each page's results.

use crate::batch::{self, PageResult, Row};
use crate::checks::{Level, Outcome, RuleResult, Severity, Version};
use crate::pdf::{BLACK, Cell, Font, GREY, Pdf, Rgb, Style};
use crate::scanner::Report;

const FAIL: Rgb = [0.69, 0.0, 0.125];
const REVIEW: Rgb = [0.54, 0.30, 0.0];
const PASS: Rgb = [0.0, 0.43, 0.16];

const TITLE: Style = Style::new(Font::Bold, 20.0, BLACK);
const BODY: Style = Style::new(Font::Regular, 10.0, BLACK);
const LABEL: Style = Style::new(Font::Bold, 10.0, BLACK);
const SMALL: Style = Style::new(Font::Regular, 8.5, GREY);
const CODE: Style = Style::new(Font::Mono, 8.0, [0.2, 0.2, 0.2]);
const TH: Style = Style::new(Font::Bold, 9.0, BLACK);
const TD: Style = Style::new(Font::Regular, 9.0, BLACK);

/// Findings listed per criterion before the rest are summarised.
const MAX_FINDINGS: usize = 100;
/// Characters of a finding's HTML shown.
const MAX_SNIPPET: usize = 400;

/// Heading role and style for heading level `n` (1-4).
fn heading(n: u8) -> (&'static str, Style) {
    match n {
        1 => ("H1", TITLE),
        2 => ("H2", Style::new(Font::Bold, 15.0, BLACK)),
        3 => ("H3", Style::new(Font::Bold, 12.5, BLACK)),
        _ => ("H4", Style::new(Font::Bold, 11.0, BLACK)),
    }
}

fn h(pdf: &mut Pdf, n: u8, text: &str) {
    let (role, style) = heading(n);
    pdf.space(if n <= 2 { 10.0 } else { 6.0 });
    pdf.para(role, text, style);
    pdf.space(2.0);
}

fn h_colored(pdf: &mut Pdf, n: u8, text: &str, color: Rgb) {
    let (role, style) = heading(n);
    pdf.space(6.0);
    pdf.para(role, text, Style { color, ..style });
    pdf.space(2.0);
}

/// "Label: value" on one line.
fn field(pdf: &mut Pdf, label: &str, value: &str) {
    pdf.runs(0.0, &[(&format!("{label}: "), LABEL), (value, BODY)]);
}

fn about(pdf: &mut Pdf) {
    h(pdf, 2, "About this report");
    pdf.para(
        "P",
        "These results come from automated checks of each page's HTML. A failed criterion has at least one definite \
         problem. Items under \"Needs review\" are likely problems that a person needs to confirm. Automated testing finds \
         only some accessibility problems, so manual testing, including with assistive technology, is still needed to \
         confirm conformance.",
        BODY,
    );
}

fn verdict(r: &Report) -> (String, Rgb) {
    let (fails, reviews) = (r.outcomes(Outcome::Fail), r.outcomes(Outcome::Review));
    if fails > 0 {
        (format!("Does not conform to WCAG {} Level {}: {fails} criteria failed.", r.version, r.level), FAIL)
    } else if reviews > 0 {
        (format!("No automated failures for WCAG {} Level {}; {reviews} criteria need manual review.", r.version, r.level), REVIEW)
    } else {
        (format!("No automated failures for WCAG {} Level {}.", r.version, r.level), PASS)
    }
}

fn counts_table(pdf: &mut Pdf, r: &Report) {
    let numbers = [
        r.outcomes(Outcome::Fail).to_string(),
        r.outcomes(Outcome::Review).to_string(),
        r.outcomes(Outcome::Pass).to_string(),
        r.total(Severity::Error).to_string(),
        r.total(Severity::Warning).to_string(),
    ];
    let header = ["Criteria failed", "Needs review", "Passed", "Errors", "Warnings"].map(|t| Cell { text: t, style: TH });
    let row: Vec<Cell> = numbers.iter().map(|t| Cell { text: t, style: TD }).collect();
    pdf.table(&[100.0; 5], &header, &[row]);
}

fn criterion_title(rule: &RuleResult) -> String {
    format!("{} {} (Level {})", rule.criterion, rule.title, rule.level)
}

/// One snippet line: whitespace collapsed and cut to `MAX_SNIPPET` characters.
fn snippet(s: &str) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(MAX_SNIPPET) {
        Some((i, _)) => format!("{}...", &flat[..i]),
        None => flat,
    }
}

/// The failed and needs-review criteria with their findings, headed at level `level`.
fn findings(pdf: &mut Pdf, r: &Report, level: u8) {
    for (outcome, title, color) in [(Outcome::Fail, "Failed criteria", FAIL), (Outcome::Review, "Needs review", REVIEW)] {
        let rules: Vec<&RuleResult> = r.results.iter().filter(|x| x.outcome() == outcome).collect();
        h(pdf, level, &format!("{title} ({})", rules.len()));
        if rules.is_empty() {
            pdf.para("P", "None.", BODY);
            continue;
        }
        for rule in rules {
            h_colored(pdf, level + 1, &criterion_title(rule), color);
            for f in rule.findings.iter().take(MAX_FINDINGS) {
                let (label, c) = match f.severity {
                    Severity::Error => ("Error: ", FAIL),
                    Severity::Warning => ("Warning: ", REVIEW),
                };
                pdf.runs(12.0, &[(label, Style { color: c, ..LABEL }), (&f.message, BODY)]);
                if let Some(s) = f.snippet.as_deref().filter(|s| !s.trim().is_empty()) {
                    pdf.para_at("Code", 24.0, &snippet(s), CODE);
                }
                if let Some(l) = &f.locator {
                    pdf.para_at("P", 24.0, &format!("Element: {}", l.path), SMALL);
                }
                pdf.space(4.0);
            }
            if rule.findings.len() > MAX_FINDINGS {
                let more = rule.findings.len() - MAX_FINDINGS;
                pdf.para_at("P", 12.0, &format!("...and {more} more findings for this criterion, not listed here. All of them are in the app and the scan database."), SMALL);
            }
        }
    }
}

/// A PDF of one page's full results.
pub fn page_report(r: &Report, created: &str) -> Vec<u8> {
    let name = r.page_title.clone().unwrap_or_else(|| r.final_url.clone());
    let mut pdf = Pdf::new(&format!("WCAG report: {name}"), &format!("WCAG {} Level {} report · {}", r.version, r.level, r.final_url));
    pdf.para("H1", "WCAG Accessibility Report", TITLE);
    pdf.space(6.0);
    field(&mut pdf, "Page", r.page_title.as_deref().unwrap_or("(no title)"));
    field(&mut pdf, "Address", &r.final_url);
    field(&mut pdf, "Standard", &format!("WCAG {} Level {}", r.version, r.level));
    field(&mut pdf, "Report created", created);
    pdf.space(8.0);
    let (text, color) = verdict(r);
    pdf.para("P", &text, Style::new(Font::Bold, 12.0, color));

    h(&mut pdf, 2, "Summary");
    counts_table(&mut pdf, r);
    findings(&mut pdf, r, 2);

    let passed: Vec<&RuleResult> = r.results.iter().filter(|x| x.outcome() == Outcome::Pass).collect();
    h(&mut pdf, 2, &format!("Passed criteria ({})", passed.len()));
    pdf.para("P", "No problems were found for these criteria by the automated checks.", SMALL);
    for rule in passed {
        pdf.para_at("P", 12.0, &criterion_title(rule), BODY);
    }
    about(&mut pdf);
    pdf.finish()
}

/// A PDF of a list run: a summary table of all pages, then each scanned page's results.
pub fn list_report(rows: &[Row], version: Version, level: Level, depth: usize, created: &str) -> Vec<u8> {
    let results: Vec<PageResult> = rows.iter().map(|r| batch::page_result(&r.result)).collect();
    let count = |p: PageResult| results.iter().filter(|r| **r == p).count();
    let scanned = rows.len() - count(PageResult::Queued);
    let mut pdf = Pdf::new(&format!("WCAG report: {} pages", rows.len()), &format!("WCAG {version} Level {level} report · {} pages", rows.len()));
    pdf.para("H1", "WCAG Accessibility Report", TITLE);
    pdf.space(6.0);
    field(&mut pdf, "Standard", &format!("WCAG {version} Level {level}"));
    let pages = if scanned < rows.len() { format!("{scanned} scanned of {} found (the scan was stopped)", rows.len()) } else { rows.len().to_string() };
    field(&mut pdf, "Pages", &pages);
    field(&mut pdf, "Depth", batch::depth_text(depth).trim_start_matches(&format!("Depth {depth}: ")));
    let starts: Vec<&str> = rows.iter().filter(|r| r.depth == 1).map(|r| r.url.as_str()).collect();
    let start_text = match starts.len() {
        0..=5 => starts.join(", "),
        n => format!("{} and {} more", starts[..5].join(", "), n - 5),
    };
    field(&mut pdf, if starts.len() == 1 { "Starting page" } else { "Starting pages" }, &start_text);
    field(&mut pdf, "Report created", created);

    h(&mut pdf, 2, "Summary");
    let numbers = [count(PageResult::Fails), count(PageResult::Review), count(PageResult::Passes), count(PageResult::Error)].map(|n| n.to_string());
    let header = ["Pages that fail", "Need review", "No failures", "Couldn't scan"].map(|t| Cell { text: t, style: TH });
    pdf.table(&[110.0; 4], &header, &[numbers.iter().map(|t| Cell { text: t, style: TD }).collect()]);

    h(&mut pdf, 2, "Pages");
    let deep = depth > 1;
    let mut widths = vec![30.0, 84.0, 42.0, 42.0, 50.0];
    let mut titles = vec!["#", "Result", "Failed", "Errors", "Warnings"];
    if deep {
        widths.insert(1, 38.0);
        titles.insert(1, "Depth");
    }
    widths.push(pdf.width() - widths.iter().sum::<f32>());
    titles.push("Address");
    let header: Vec<Cell> = titles.iter().map(|t| Cell { text: t, style: TH }).collect();
    let texts: Vec<Vec<(String, Rgb)>> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let report = row.result.as_ref().and_then(|r| r.as_ref().ok());
            let (tag, color) = match results[i] {
                PageResult::Queued => ("Not scanned", GREY),
                PageResult::Fails => ("Fails", FAIL),
                PageResult::Review => ("Needs review", REVIEW),
                PageResult::Passes => ("No failures", PASS),
                PageResult::Error => ("Couldn't scan", FAIL),
            };
            let num = |n: Option<usize>| (n.map(|n| n.to_string()).unwrap_or_default(), BLACK);
            let mut cells = vec![
                ((i + 1).to_string(), GREY),
                (tag.to_string(), color),
                num(report.map(|r| r.outcomes(Outcome::Fail))),
                num(report.map(|r| r.total(Severity::Error))),
                num(report.map(|r| r.total(Severity::Warning))),
                (row.url.clone(), BLACK),
            ];
            if deep {
                cells.insert(1, (row.depth.to_string(), BLACK));
            }
            cells
        })
        .collect();
    let table_rows: Vec<Vec<Cell>> = texts.iter().map(|row| row.iter().map(|(t, c)| Cell { text: t, style: Style { color: *c, ..TD } }).collect()).collect();
    pdf.table(&widths, &header, &table_rows);

    for (i, row) in rows.iter().enumerate() {
        let Some(result) = &row.result else { continue };
        let name = match result {
            Ok(r) => r.page_title.clone().unwrap_or_else(|| r.final_url.clone()),
            Err(_) => row.url.clone(),
        };
        pdf.space(8.0);
        pdf.rule(GREY);
        h(&mut pdf, 2, &format!("Page {}: {name}", i + 1));
        field(&mut pdf, "Address", result.as_ref().map(|r| r.final_url.as_str()).unwrap_or(&row.url));
        if deep {
            let found = row.found_on.and_then(|j| rows.get(j)).map(|p| format!(", found on {}", p.url)).unwrap_or_default();
            field(&mut pdf, "Depth", &format!("{}{found}", row.depth));
        }
        match result {
            Err(e) => {
                pdf.para("P", &format!("Couldn't scan this page: {e}"), Style { color: FAIL, ..LABEL });
            }
            Ok(r) => {
                let (text, color) = verdict(r);
                pdf.para("P", &text, Style { color, ..LABEL });
                pdf.para("P", &format!("{} criteria passed.", r.outcomes(Outcome::Pass)), SMALL);
                findings(&mut pdf, r, 3);
            }
        }
    }
    about(&mut pdf);
    pdf.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_page_and_list_reports() {
        let dir = std::env::temp_dir().join(format!("adachecker-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.html");
        let imgs = "<img src=a.png>".repeat(130);
        std::fs::write(&page, format!("<html><head><title>Test page</title></head><body>{imgs}</body></html>")).unwrap();
        let scanned = crate::scanner::scan(page.to_str().unwrap(), Version::V2_1, Level::AA);
        std::fs::remove_dir_all(&dir).ok();
        let r = scanned.as_ref().unwrap();

        let one = page_report(r, "2026-12-15 10:00");
        let text = String::from_utf8_lossy(&one);
        assert!(text.contains("(WCAG Accessibility Report)") && text.contains("1.1.1 Non-text Content"));
        assert!(text.contains("and 30 more findings"), "long finding lists are cut short");
        std::fs::write(std::env::temp_dir().join("adachecker-test-page-report.pdf"), &one).unwrap();

        let rows = vec![
            Row { url: "https://a.example/".into(), result: Some(scanned.clone()), depth: 1, found_on: None },
            Row { url: "https://a.example/gone".into(), result: Some(Err("Server responded with HTTP 404.".into())), depth: 2, found_on: Some(0) },
            Row { url: "https://a.example/later".into(), result: None, depth: 2, found_on: Some(0) },
        ];
        let list = list_report(&rows, Version::V2_1, Level::AA, 2, "2026-12-15 10:00");
        let text = String::from_utf8_lossy(&list);
        assert!(text.contains("(Couldn't scan)") && text.contains("(Not scanned)") && text.contains("HTTP 404"));
        assert!(text.contains("(scanned)") && text.contains("(stopped\\))"), "runs are drawn word by word");
        std::fs::write(std::env::temp_dir().join("adachecker-test-list-report.pdf"), &list).unwrap();
    }
}
