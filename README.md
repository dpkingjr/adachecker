# ADA Checker

A Rust desktop app (egui/eframe) with three tools:

- The **WCAG Scanner** scans a web page for WCAG 2.0, 2.1 or 2.2 compliance at Level A, AA or AAA.
- The **Link Checker** checks a pasted list of links and reports which ones are broken.
- **Sortsite Eval** opens a SortSite report exported to Excel, so you can browse its worksheets.

## Run

```sh
cargo run --release
```

## Build the macOS app

```sh
scripts/bundle-macos.sh          # builds target/release/bundle/ADA Checker.app
scripts/bundle-macos.sh --dmg    # also builds ADA-Checker-<version>.dmg with an Applications shortcut
open "target/release/bundle/ADA Checker.app"
```

The script builds a release binary for macOS 11 and later. It also:

- puts the binary in a `.app` bundle with an `Info.plist` and an icon (`macos/make_icon.py` generates the icon, and `iconutil` turns it into an `.icns` file)
- ad-hoc code-signs the bundle

To install the app, drag it to `/Applications`. The bundle is built for the architecture of the Mac you build it on. It is not notarized, so if you share it with other Macs you need to sign it with a Developer ID and notarize it.

## Build for Windows

The app also runs on Windows 10 and 11. The page preview uses Microsoft Edge WebView2, which comes with Windows 11. On a Windows PC with [Rust](https://rustup.rs) installed (and the Visual Studio C++ build tools it asks for):

```sh
cargo build --release            # builds target\release\adachecker.exe
```

The `.exe` is the whole app: copy it anywhere and run it.

- **Icon:** the build puts the app icon and version details into the `.exe`. The icon comes from `assets/windows/adachecker.ico`, which `scripts/make-windows-icon.sh` makes on macOS from the same artwork as the Mac icon.
- **No console window:** release builds open no console window; debug builds keep one for log output.
- **GitHub Actions:** without a Windows PC, the **Windows build** workflow (`.github/workflows/windows.yml`) builds and tests the app on Windows whenever `main` is pushed or a pull request is opened. You can also start it from the **Actions** tab with **Run workflow**. Download `adachecker.exe` from the run's **Artifacts**.
- **Data:** settings and the scan database are kept in `%APPDATA%\ADA Checker\data\`. Buttons that say **Show in Finder** on a Mac say **Show in Explorer**.
- **Not signed:** the `.exe` isn't code-signed, so Windows SmartScreen may warn the first time it runs. Choose **More info**, then **Run anyway**.

## Using the app

Enter a URL (the scheme is optional and defaults to `https://`) or an absolute local `.html` file path. Pick a WCAG version and level, then press **Go**, next to the address field, or Return. **Recent URLs:** the ▾ button after the field, or the Down arrow key in it, lists the last 15 pages you scanned successfully, newest first. Picking one fills the field, ready for **Go**. **Clear recent URLs**, at the bottom of the list, empties it; your saved scans stay in the scan database. **New Scan**, just after **List of pages**, clears the address, results and preview, and the list of pages and its results. It keeps your WCAG version, level and depth, and earlier scans stay in the scan database.

## Scanning a list of pages

Choose **Scan: List of pages** at the top of the WCAG Scanner to scan many pages in one go.

- **Entering pages:** paste the addresses into the left pane. As in the Link Checker:
  - you can paste one per line, and addresses without `https://` work too
  - addresses inside text, Markdown or HTML are picked out
  - lines starting with `#` are ignored, and duplicates are skipped
- **Scanning:** press **Scan N pages**. The pages are scanned with the WCAG version and level selected above, 4 at a time, and **Stop** cancels the run.
- **Results:** a table with one row per page:
  - **Result:** ✖ Fails, ⚠ Needs review, ✔ No failures, or ✖ Couldn't scan with the reason
  - **Failed:** the number of WCAG criteria failed
  - **Errors** and **Warnings**
  - **Page title** and **Address**

  **Only pages with problems** filters the table, and **Copy as CSV** copies one line per page for a spreadsheet.
- **Depth:** the **Depth** menu next to **Level** sets how many links deep to scan, in both modes. **1** scans only the pages given; **2** also scans the pages they link to; **3** goes one link further, and so on up to 5.
  - Only links to the same site are followed (`www.` is ignored), and each page is scanned once.
  - Links to files such as PDFs, images and documents are skipped.
  - A run stops adding pages at 500.
  - In **One page** mode with a depth above 1, **Go** switches to the list view, with the page as the starting point.
  - The table gets a **Depth** column, and hovering an address shows the page it was found on. The CSV gains `depth` and `found_on` columns.
- **Click a page** to open its full results in the normal one-page view, with the page preview, HTML source, Links tab and link checking. **← Back to list** returns to the table, and the list and its results are kept while you switch between views.

## Saved results and PDF reports

**Scan database.** Every finished scan is saved to a SQLite database, `scan-results.sqlite`, in the app's data folder: `~/Library/Application Support/ADA-Checker/` on macOS, `%APPDATA%\ADA Checker\data\` on Windows. Debug builds use `scan-results.debug.sqlite` instead, so testing stays out of your real history. This covers both a one-page scan and a list run; a stopped run saves the pages it reached. A note under the results confirms each save, and its **Show in Finder** button (**Show in Explorer** on Windows) shows the file. Any SQLite tool can open the database. Its tables are:

| Table | One row per | Contents |
|---|---|---|
| `scans` | scan | time (UTC), `page` or `list`, WCAG version, level, depth, page count |
| `pages` | page scanned | address, final address, title, HTTP status, result, counts, depth, the page it was found on, or the error |
| `criteria` | check run on a page | criterion, check title, level, outcome (`fail`, `review`, `pass`) |
| `findings` | problem found | criterion, check title, severity, message, HTML snippet, element path |

`pages` also keeps each page's HTML, compressed, in its `html` column.

**History.** The **History** tab, after **New Scan**, lists the saved scans, newest first, with each scan's date, type, WCAG version and level, result and page. **Filter** narrows the list by address, page title or date. **Click a scan to reopen it:**

- A one-page scan opens in the normal results view, with a note saying which saved scan it is. Its results are exactly as saved. Finding locations, the HTML source and the Links tab are rebuilt from the saved HTML. The page preview loads the live page.
- A list run opens in the list view. The starting pages go back in the left pane, ready to scan again.

**Deleting a scan:** the trash button at the end of a row deletes that scan. It first asks you to confirm, naming the scan, its date and page. Deleting removes the scan's pages, results and saved HTML from the database, and can't be undone.

Scans saved before the HTML was kept still reopen with all their results, but without the HTML source, highlighting or links. The WCAG settings for new scans don't change when you reopen a scan.

**PDF reports.** **Save PDF report…** saves the results as a PDF:

- **One page:** the button is next to **Copy report**. The report has the summary, every failed and needs-review criterion with its findings, and the list of passed criteria.
- **List run:** the button is next to **Copy as CSV**. The report has a summary table of all pages, then each page's failures and items to review.

The PDFs are tagged: they declare a language and title, and mark headings, paragraphs and tables, so screen readers can navigate them.

## Links on the page

After a scan, the results area has two tabs, **WCAG results** and **Links (N)**. The **Links** tab lists every link on the page in page order, showing each link's text and address. **Click a link to see where it is:** the page preview scrolls to it and outlines it, with a caption giving its text and address, and the HTML source jumps to its tag.

Type in **Filter** to find a link by its text or address. The list works whether or not **Check links** is on:

- **Check links on:** each link also shows its status (✖ Broken, ⚠ Review, ✔ OK or ↪ Redirected), the tab shows counts, and **Only problems** narrows the list. The WCAG tab shows a one-line summary with a **Show links** button.
- **Check links off:** the Status column shows "—", except for in-page `#links`, which the scan always checks.

## Checking the page's links

Tick **Check links**, next to **Preview**, to also check every link on the scanned page. The app remembers the setting between launches. The check runs in the background after the scan. Its progress and results appear in the **Links** tab, and as a summary on the WCAG tab.

What gets checked:

- Every `<a href>` and `<area href>` on the page, resolved against the page address and any `<base href>`. `mailto:`, `tel:` and `javascript:` links are skipped.
- Each address once, even if it's linked several times. Checks use the Link Checker's engine (`HEAD`, falling back to `GET`), 8 at a time.
- **In-page links** (`#section`): checked straight away against the page itself.
- **Links to other pages with a `#fragment`:** that page is loaded to confirm the anchor exists. App routes (`#!/…`, `#/…`), `#page=5` and `#:~:text=` aren't anchors and aren't checked as such.

How results are grouped:

| Result | Meaning |
|---|---|
| ✖ Broken | 4xx or 5xx, DNS or connection errors, or a missing anchor |
| ⚠ Review | the server refused an automated check (401, 403, 407, 417, 429, 999), a timeout, or an anchor that couldn't be checked |
| ✔ OK / ↪ Redirected | working |

Broken links aren't a WCAG success criterion, so they don't affect the conformance verdict.

## Page preview

The right-hand panel shows the page in an embedded browser: WKWebView on macOS, through [`wry`](https://github.com/tauri-apps/wry). It starts loading as soon as you press **Go**. Click a finding in the results list, or focus it with Tab and press Space, and the preview:

- scrolls to the element and outlines it in red (error) or amber (warning), with the criterion and message as a caption
- dims the rest of the page

Page-level findings, such as a missing `lang` attribute, are shown as a banner at the top of the preview.

The scanner records three locators for each element: its `id`, a CSS `nth-of-type` path, and a distinctive attribute such as `src` or `href`. They are tried in that order, because scripts can change the live page so it no longer matches the HTML that was scanned. If none of them finds the element, the preview says so.

To hide the panel, untick **Preview**. Drag the panel's left edge to resize it.

### HTML source view

The **HTML source** tab shows the exact HTML that was scanned, with syntax colouring and line numbers. Long lines, as in minified pages, wrap to the panel width. When you select a finding, the view scrolls to the element's start tag and highlights it in red or amber. The highlight also shows in the page preview. **Jump to selection** scrolls back to it.

html5ever doesn't record where each element came from in the source. To find it, a small lexer (`src/source.rs`) records the byte span of every start tag. Parsed elements are then matched to those tags in document order, by tag name and attributes. Elements the parser creates on its own, such as an implied `<tbody>` or a missing `<body>`, have no source tag, and the view says so. On six real sites (GitHub, W3C WAI, GOV.UK, Wikipedia, BBC News, MDN), all 9,189 elements matched their own start tags.

### Jumping between views

With **Show all issues** ticked, every flagged element is marked in both views:

- **Page preview:** a dashed outline and a badge (✖ for errors, ⚠ for warnings) showing how many issues the element has. Hover over the badge to read them.
- **HTML source:** the tag is underlined, and a ● appears in the gutter. Hover over the row to read the issues.

Click a mark in either view to jump to the element in the other one:

- **Badge in the page:** opens **HTML source**, scrolled to the element's tag.
- **Mark in the source:** opens **Page preview**, scrolled to the element and highlighted.

Either way, the results list expands the finding's rule and scrolls to the finding.

Badge clicks reach the app through wry's IPC channel as `select:<rule>:<finding>`. Scripts on the page can post to that channel too, so the app only accepts well-formed messages that refer to a real finding.

You can also pass a URL on the command line to scan it when the app opens: `adachecker https://example.com`.

## Link Checker

Select **Link Checker** in the left-hand navigation. Paste a list of links into the left pane and press **Check N links** at the top of the pane. The results table on the right fills in as each link is checked. It shows:

- the result
- the HTTP status code, for example `200 OK` or `404 Not Found`
- the redirect chain, when there is one
- the response time

What you can paste:

- One link per line. Links without `https://`, like `example.org/page`, also work.
- Links inside text, Markdown or HTML. The app picks them out.
- Lines starting with `#`, which are ignored as comments.
- Duplicate links, which are checked only once.

| Result | Meaning |
|---|---|
| ✔ OK | 2xx response |
| ↪ Redirected | Reached a 2xx response after one or more redirects. Details shows the chain, for example `301 → 200 → https://…` |
| ⚠ Restricted | 401, 403, 407 or 429. The server refused an automated request, but the link may still work in a browser. |
| ✖ Broken | Any other 4xx or 5xx response |
| ✖ Error | No HTTP response, for example a DNS failure, a refused connection, a TLS error or a timeout |

How links are checked:

- Eight links are checked at a time, and **Stop** cancels the run.
- Each link gets a `HEAD` request first, because it doesn't download the page. If that fails, the link is checked again with `GET` before it's reported as broken. Many servers mishandle `HEAD`.
- Redirects are followed by the app itself, up to 10, so the whole chain can be shown.
- **Show only problems** filters the table.
- **Copy as CSV** copies the results for a spreadsheet.

## Sortsite Eval

**Sortsite Eval** is at the bottom of the left-hand navigation. The app opens on the WCAG Scanner, which is at the top; if you start the app with a URL (`adachecker https://…`), the scanner scans that page. Sortsite Eval has two tabs, both in the main window:

- **Open file:** press **Browse for Excel spreadsheet…** and choose a SortSite report that has been exported to Excel. The app reads `.xlsx`, `.xlsm`, `.xlsb`, `.xls` and `.ods` files, using [calamine](https://github.com/tafia/calamine). Once a file is open, this tab shows a summary of it. Click a worksheet in the summary to view it.
- **Worksheets:** opens automatically when a file has loaded.
  - **Left:** a list of every worksheet, with its number of rows and columns. Click a worksheet to show it, or move between worksheets with the ↑ and ↓ keys.
  - **Right:** a grid showing all of the selected worksheet's columns, with Excel row numbers.
    - The first row is used for column names. Untick **First row contains column names** to use the letters A, B, C… instead.
    - Long text is shortened in the grid; hover over a cell to read all of it.
    - URLs open in your browser.
    - Drag a column's edge to resize it.
    - **Filter rows** shows only rows that contain your text in any column.
    - **Click a column heading to sort by it.** Each click moves through ascending (▲), descending (▼) and the original order. **Row** sorts by row number.
      - Numbers sort by value, text ignores upper and lower case, and numbers inside text sort by value, so SortSite's Line values like "933 1018" come before "1173 1308".
      - Empty cells always go last, and rows with equal values keep their original order.
      - Sorting works together with the filter, and resets when you switch worksheets.
  - **Click a row** to open a details pane that lists every column of that row in full. You can select and copy the text.
    - Use **Dock: Below | Right | Left** in the pane's header to choose where it appears, like a browser's developer tools. Drag the pane's edge to resize it.
    - The app remembers your choice and uses the same side next time, including after a restart. It's saved as soon as you change it, in `~/Library/Application Support/ADA-Checker/app.ron`. Only this setting is stored there.

### Closing the spreadsheet

**Close spreadsheet**, at the right of the tab bar, closes the open file and returns to the **Open file** tab.

- **Changes already saved automatically:** the file closes straight away. A note you were still typing is saved first.
- **Changes never saved** (you chose **Not now**): you're asked whether to save them to the `-fixed` copy first, close without saving, or cancel.
- A closed spreadsheet is forgotten, so **Reopen the last spreadsheet** won't open it at the next launch. The next spreadsheet you open becomes the one to reopen.

### Reopening the last spreadsheet

Tick **Reopen the last spreadsheet when the app starts** on the **Open file** tab, and the spreadsheet you last worked on opens by itself each time ADA Checker starts. It loads in the background and is waiting on the **Worksheets** tab.

- **Which file:** the one you last opened. Once your changes have been saved, it's the `-fixed` copy, so your statuses and notes come back with it.
- **If it's been moved or deleted,** the tab says it couldn't be reopened.
- **Where it's saved:** the setting and the file's location are kept in `~/Library/Application Support/ADA-Checker/app.ron`.

### Marking rows Fixed, On-Hold or N/A

To mark a row, select it and click one of the four **Status** buttons at the top of its details pane:

| Status | Colour in the spreadsheet |
|---|---|
| **Fixed** | Green (Excel's "Good" colour) |
| **On-Hold** | Yellow (Excel's "Neutral" colour) |
| **N/A** | Grey |
| **Broken** | Red (Excel's "Bad" colour) |

The button for the row's current status is highlighted. Click it again to clear the status. In the app, the Row column also shows the status as text, so you don't have to rely on the colour.

How saving works:

- **First change to an original file:** the app asks whether to save a copy named with a `-fixed` suffix, for example `ada.xlsx` → `ada-fixed.xlsx`. The copy goes in the same folder, and the original file is never changed. If a file with that name already exists, the prompt warns you that it will be replaced.
- **After you choose Save:** every later status change is saved to the `-fixed` file automatically. The bar above the grid shows when the save is done and has **Show in Finder**.
- **If you choose Not now:** the changes stay in the app until you click **Save as …-fixed.xlsx** in the same bar.
- **Opening a `-fixed` file:** the app reads its statuses from the row colours. It doesn't ask before saving: every status change is saved straight back into that file.

Statuses can be saved for `.xlsx` and `.xlsm` files.

### Notes

Each row's details pane has a **Notes** box, under the Status buttons, for comments about the issue. The grid has a **Notes** column too, so you can filter rows by note text and sort by notes.

- **Saving:** notes are saved to the spreadsheet like statuses, with the same first-change prompt and automatic saving.
  - A note counts as changed when you leave the box. With automatic saving on, it also saves after a short pause in typing.
  - The save prompt never appears while you're still typing.
- **In the file:** every worksheet in the saved `-fixed` file gets a **Notes** column with a "Notes" header, placed after its last column and given a readable width.
  - A sheet that already has a "Notes" column (for example a reopened `-fixed` file) reuses it. Other columns such as "TH Notes" aren't touched.
  - Notes are written as plain text cells, and a row's status colour covers its Notes cell too.
  - Clearing a note empties its cell.

### Scanning a reported page (ADA Check)

The details pane shows an **ADA Check** button beside the row's **URL** (the page SortSite reported the issue on). Clicking it:

- switches to the **WCAG Scanner**
- scans that page with the WCAG version and level currently selected there

Sortsite Eval keeps its place, so switching back returns you to the same worksheet, row and filter. If a scan is already running, the new one starts as soon as it finishes.

### Re-checking broken links

When a selected row's **Guidelines** value is "Broken Link", its details pane shows a **Check Link** button beside the URL it will check:

- docked **Below:** on the same line as the URL
- docked **Right** or **Left:** beside the field's name, with the URL underneath

The button checks the link in the background, using the Link Checker's engine. The result appears under the URL:

- **Link works** (2xx, including after redirects): the row is marked **Fixed**.
- **Still broken** (4xx, 5xx, DNS or connection errors, or a missing anchor): the row is marked **Broken**.

Either way, the result is the same as clicking that Status button yourself. It replaces any earlier status and is saved the same way.
- **Server refused the check** (401, 403 or 429), or an anchor that couldn't be checked: the row isn't changed, because the check doesn't prove the link either works or is broken. A site that blocks automated checks may still work in a browser.

Which link is checked:

- The app takes the link from the **Target URL** column. If that's empty, it uses the first URL in **Detail**.
- **Missing anchors:** for rows whose description says "The target anchor does not exist", SortSite leaves the `#fragment` off the Target URL and puts it in Detail as `id=…`. The app adds it back and checks that the anchor exists on the page, not just that the page loads.
- **Any link with a `#fragment`:** the row is only marked Fixed if an element with that `id` or `name` is on the page. If the page loads but that element is missing, the row is marked Broken.

You can check several rows at once, and each row keeps showing its result while the file is open.

How the file is edited:

- The app changes only the workbook's styles, the rows you marked or annotated, and each worksheet's Notes column. Everything else is copied unchanged: all other cell values, formulas, formatting, column widths, comments and document properties.
- In a marked row, any empty cells inside the sheet's used range get the colour too, so the whole row is filled in any spreadsheet program.
- Every save starts from the file as it was opened, so clearing a status removes its colour.
- Saves are written to a temporary file that then replaces the target, so an interrupted save can't leave you with a damaged spreadsheet.

The editing code is in `src/xlsx_edit.rs`.

## What it checks

You can scan against **WCAG 2.0, 2.1, or 2.2** at Level **A, AA, or AAA**. The app defaults to WCAG 2.1 AA, the standard the ADA Title II rule refers to. Each rule is tagged with the WCAG version that introduced its success criterion. A scan runs only the rules that exist in the version you choose. Results for criteria added after 2.0 are labelled "new in 2.1" or "new in 2.2".

There are 49 rules. Most cover WCAG 2.0 criteria. The newer ones are:

- **Added in 2.1:** 1.3.4 Orientation, 1.3.5 Identify Input Purpose, 1.3.6 Identify Purpose, 1.4.10 Reflow, 1.4.11 Non-text Contrast, 1.4.12 Text Spacing, 1.4.13 Content on Hover or Focus, 2.1.4 Character Key Shortcuts, 2.3.3 Animation from Interactions, 2.5.1 Pointer Gestures, 2.5.2 Pointer Cancellation, 2.5.3 Label in Name, 2.5.4 Motion Actuation, 2.5.5 Target Size, and 4.1.3 Status Messages.
- **Added in 2.2:** 2.4.11 Focus Not Obscured, 2.5.8 Target Size (Minimum), and 3.3.8 Accessible Authentication.
- **4.1.1 Parsing:** in 2.0 and 2.1, duplicate `id` values fail this criterion. WCAG 2.2 removed it, so in a 2.2 scan duplicates are reported as a best practice. They are errors only when a label or ARIA attribute refers to the duplicated `id`.

The app has no automated check for these 2.1 and 2.2 criteria, so they still need manual testing: 2.2.6 Timeouts, 2.5.6 Concurrent Input Mechanisms, 2.4.12 and 2.4.13, 2.5.7 Dragging Movements, 3.2.6 Consistent Help, 3.3.7 Redundant Entry, and 3.3.9.

Each result is one of:

- **FAIL**: at least one definite error
- **REVIEW**: only warnings that a person needs to confirm
- **PASS**: no issues detected

Rules are defined in the `RULES` table in `src/checks.rs`. To add a check, write a `fn(&Ctx) -> Vec<Finding>` and add it to that table.

## Limitations

- The app analyzes the HTML the server returns. It does not run JavaScript, so content rendered on the client is not checked.
- Color contrast is checked only for inline `style` colors. Colors set in external stylesheets are not resolved.
- Automated tools catch only some WCAG failures. Manual testing with a keyboard and a screen reader is still needed.

## Tests

```sh
cargo test                       # unit tests
SCAN_FILE=page.html cargo test alignment_coverage -- --ignored --nocapture   # DOM-to-source mapping on a saved page
XLSX_ORIGINAL=a.xlsx XLSX_SAVED=a-fixed.xlsx cargo test compare_saved_file -- --ignored --nocapture   # data identical, statuses saved
SCAN_URL=https://example.com cargo test -- --ignored --nocapture   # live scan, WCAG 2.1 AA
```

## Credits

Button and navigation icons come from [Phosphor Icons](https://phosphoricons.com), under the MIT license. The font file and its license are in `assets/fonts/`. The icons are visual only: each button's accessible name is its text label, without the icon.
