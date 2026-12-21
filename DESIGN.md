---
name: BlastApp
description: Local, offline ONT read identification whose results read like a table in a published paper.
colors:
  paper: "#ffffff"
  paper-2: "#f6f7f8"
  paper-3: "#eef0f2"
  hairline: "#e3e5e8"
  line: "#cfd3d8"
  rule: "#1c1d1f"
  ink: "#1c1d1f"
  ink-2: "#4a4f56"
  muted: "#646a72"
  faint: "#8c9198"
  on-ink: "#ffffff"
  okabe-blue: "#0072b2"
  okabe-blue-deep: "#005a8c"
  okabe-blue-soft: "rgba(0, 114, 178, 0.1)"
  running-amber: "#9a5b00"
  failed-red: "#b8321b"
  graphite: "#16181b"
  graphite-2: "#1c1f23"
  graphite-3: "#23272c"
  graphite-hairline: "#2a2e34"
  graphite-line: "#3a3f46"
  pale-ink: "#e8e9eb"
  pale-ink-2: "#c3c7cc"
  pale-muted: "#9aa0a7"
  pale-faint: "#737980"
  sky: "#56b4e9"
  sky-light: "#8acdf2"
  sky-soft: "rgba(86, 180, 233, 0.14)"
  running-amber-dark: "#e6a23c"
  failed-red-dark: "#f07a62"
typography:
  title:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "24px"
    fontWeight: 700
    lineHeight: 1.45
    letterSpacing: "-0.015em"
  empty-heading:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "20px"
    fontWeight: 700
    letterSpacing: "-0.01em"
  wordmark:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "17px"
    fontWeight: 700
    letterSpacing: "-0.01em"
  dialog-heading:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "16px"
    fontWeight: 700
  section-heading:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "15px"
    fontWeight: 700
  body:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "13.5px"
    fontWeight: 400
    lineHeight: 1.45
    fontFeature: "\"tnum\" 1"
  grid-cell:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    fontFeature: "\"tnum\" 1"
  label:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "12.5px"
    fontWeight: 600
  small:
    fontFamily: "Archivo, Ubuntu, Noto Sans, sans-serif"
    fontSize: "12.5px"
    fontWeight: 400
  mono:
    fontFamily: "Source Code Pro, Ubuntu Mono, monospace"
    fontSize: "12.5px"
    fontWeight: 400
rounded:
  focus: "4px"
  input: "6px"
  r: "7px"
  panel: "8px"
  dropzone: "10px"
  dialog: "12px"
  pill: "999px"
spacing:
  gutter: "28px"
  page-top: "20px"
  body-top: "22px"
  block: "26px"
  field-row: "10px"
  cell-x: "10px"
  gap: "8px"
  sidebar: "252px"
  label-column: "230px"
  measure: "860px"
components:
  button-primary:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.on-ink}"
    typography: "{typography.body}"
    rounded: "{rounded.r}"
    padding: "7px 13px"
  button-primary-hover:
    backgroundColor: "{colors.ink-2}"
  button-secondary:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.r}"
    padding: "7px 13px"
  button-secondary-hover:
    backgroundColor: "{colors.paper-2}"
  button-quiet:
    textColor: "{colors.ink-2}"
    rounded: "{rounded.r}"
    padding: "7px 13px"
  button-small:
    typography: "{typography.label}"
    padding: "4px 9px"
  input:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.input}"
    padding: "6px 9px"
  filter-chip:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink-2}"
    rounded: "{rounded.pill}"
    padding: "1px 3px 1px 10px"
  filter-chip-changed:
    backgroundColor: "{colors.okabe-blue-soft}"
    textColor: "{colors.ink}"
  tab:
    textColor: "{colors.muted}"
    padding: "9px 12px 10px"
  tab-selected:
    textColor: "{colors.ink}"
  nav-link:
    textColor: "{colors.ink-2}"
    rounded: "{rounded.r}"
    padding: "7px 9px"
  nav-link-active:
    backgroundColor: "{colors.paper-3}"
    textColor: "{colors.ink}"
  run-item:
    textColor: "{colors.ink}"
    rounded: "{rounded.r}"
    padding: "8px 9px"
  run-item-active:
    backgroundColor: "{colors.paper-3}"
  segmented-on:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.on-ink}"
    padding: "4px 8px"
  dialog:
    backgroundColor: "{colors.paper}"
    rounded: "{rounded.dialog}"
    width: "480px"
  toast:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.on-ink}"
    rounded: "{rounded.panel}"
    padding: "10px 16px"
  toast-error:
    backgroundColor: "{colors.failed-red}"
    textColor: "{colors.on-ink}"
---

# Design System: BlastApp

## Overview

**Creative North Star: "The Journal Table"**

Every results screen reads like a table typeset for a published paper: black ink on white paper, one strong rule under the header and one closing the table, hairlines between rows, italic binomials, tabular figures right-aligned. The only colour that carries data is a single colour-blind-safe blue (Okabe-Ito #0072b2), which tints read counts by magnitude, marks what the user has selected or changed, and draws the focus ring. Everything else is ink at four strengths.

The chrome stays out of the table's way. The left column sits on the same paper as the content, separated by a hairline rather than a coloured rail; runs are two-line text entries; status is a word, not a dot. Depth is tonal (paper, paper-2, paper-3) and shadows exist only on things that float above the page (dialog, toast). The dark theme is the same document printed on graphite: pale ink on #16181b, with the blue lifted to sky (#56b4e9) so it holds contrast.

The world explicitly rejects the navy-sidebar-plus-bright-CTA dashboard, coloured status dots, a green "success" colour, and charts or plots of any kind (a user decision; tables and numbers carry the result).

**Key Characteristics:**
- Paper and ink, light and dark, both first-class.
- One data hue: Okabe-Ito blue for heat, selection, changed state and focus.
- Status as ink words: amber for running, red for failed, plain ink for everything else.
- Archivo throughout; Source Code Pro only for machine strings (read IDs, accessions, file paths).
- Tabular figures everywhere; counts right-aligned with locale thousands separators.
- Printed-table rules: a 1.5px ink rule under headers and closing the table.
- English and Turkish strings share every layout; nothing is sized to one language.

## Colors

A monochrome ink-on-paper palette with one data blue and two status inks; every token has a light and a dark value switched by `data-theme`.

### Primary
- **Okabe-Ito Blue** (#0072b2; dark: Sky #56b4e9): the single data hue. Summary heat tints, selected table rows and in-use database rows (as `okabe-blue-soft`), the changed-from-default filter chip, the drag-over dropzone, native control `accent-color`, and the 2px focus outline. Text links use `okabe-blue-deep` (#005a8c; dark #8acdf2).

### Secondary
- **Running Amber** (#9a5b00; dark #e6a23c): the word "Running", the 2px progress line under a running run, the live progress bar, and the warning notice tint (mixed 9% into paper, 45% into its border).
- **Failed Red** (#b8321b; dark #f07a62): the word "Failed", the Delete button's text, the error notice tint (8% fill, 45% border), and the error toast fill.

### Neutral
- **Paper** (#ffffff; dark Graphite #16181b): page and sidebar background, cells, inputs, dialogs.
- **Paper 2** (#f6f7f8; dark #1c1f23): hover fills and the filter strip band.
- **Paper 3** (#eef0f2; dark #23272c): active run, active nav link, pressed button, progress track.
- **Hairline** (#e3e5e8; dark #2a2e34): row dividers, sidebar edge, section borders.
- **Line** (#cfd3d8; dark #3a3f46): control borders (buttons, inputs, chips, segmented switches, dropzone dash).
- **Ink** (#1c1d1f; dark #e8e9eb): text, primary button fill, tab and stepper underline, and the table **rule**.
- **Ink 2** (#4a4f56; dark #c3c7cc): secondary text, quiet buttons, header labels, "Finished" status, completed bars.
- **Muted** (#646a72; dark #9aa0a7): labels, hints, dates, units, "Stopped" and "Not started".
- **Faint** (#8c9198; dark #737980): counts in tabs, empty states, disabled text, hover border.

### Named Rules
**The One Data Hue Rule.** Okabe-Ito blue is the only hue that carries meaning about data or the user's choices. It never fills a button, a header, the sidebar, or a status.

**The Status Is a Word Rule.** Run state is written, never dotted: amber "Running", red "Failed", ink for Finished, Stopped and Not started. There is no green state; success is the absence of alarm.

**The Heat Ramp Rule.** Summary read-count cells (Total reads and every barcode column) are tinted against their column maximum with `f = (value / max)^0.65`: the cell is the blue at alpha `0.08 + (top - 0.08) * f` with ink text, where `top` is 0.58 in light and 0.45 in dark, so ink stays above 4.5:1 on every cell. There is no solid band; the ramp is continuous. "No hit" and "Unassigned" rows and zero values are never tinted, and zeros render blank.

## Typography

**Body Font:** Archivo (fallbacks Ubuntu, Noto Sans, sans-serif), self-hosted in weights 400 to 700 with italics, latin and latin-ext subsets so Turkish renders in the same face. A grotesque with enough width to read as a journal's table face, not a UI default.
**Mono Font:** Source Code Pro (fallbacks Ubuntu Mono, monospace), for read IDs, accessions, database and file paths only.

Tabular figures (`font-variant-numeric: tabular-nums`) are set on `:root`, so every number in the app aligns in columns.

### Hierarchy
- **Title** (700, 24px, -0.015em, single line with ellipsis): the run or page name in the page head.
- **Empty heading** (700, 20px, -0.01em): the headline of an empty state.
- **Wordmark** (700, 17px, -0.01em): "BlastApp" beside the monochrome bars mark.
- **Dialog heading** (700, 16px) and **section heading** (700, 15px): dialog titles and form blocks such as "BLAST databases".
- **Body** (400, 13.5px, line-height 1.45): everything by default; weights 500 for labels and run names, 600 for buttons, tabs and fact values, 650 for the active run and nav entry.
- **Grid cell** (400, 13px; header 600, 12.5px in Ink 2): Glide grid content.
- **Label / small** (12.5px; 600 for status words and small buttons, 400 for hints, dates and footers).
- **Mono** (400, 12.5px): machine strings.

### Named Rules
**The Binomial Rule.** Genus and species names are italic wherever they appear: the Genus, Species and Scientific name columns, the Summary's first column at genus or species rank, and the `Taxon` component. Higher ranks, "No hit" and "Unassigned" stay roman.

**The Fixed Precision Rule.** A column shows one precision on every row: percentages to 2 decimals, Mean Q and bitscore to 1, e-values as exponentials with 2 decimals, counts as rounded integers with locale separators (en-US or tr-TR following the UI language).

## Layout

A fixed two-column desktop shell: a 252px left column (wordmark, New run, run list, then Databases, Settings and the theme and language switches pinned to the bottom) beside a flexible main column. There are no breakpoints; the app is a desktop window.

The main column uses a 28px horizontal gutter for the page head, tabs, filter strip, grid footer and step actions. The page head starts 20px from the top: title row (min 36px), an optional muted metadata line, and a one-line definition list of key facts (gap 4px by 26px). Tabs follow 16px below with an underline border; the filter strip is a paper-2 band (11px by 28px padding); the grid then fills the remaining height but shrinks to its rows when the table is short, closing with the end rule.

Form pages (New run, Settings, Databases) scroll in a body padded 22px 28px 40px, with content held to an 860px measure. Fields are a two-column grid (230px label, flexible control, hint under the control) separated by hairlines, 10px vertical padding. Form blocks are 26px apart. Data tables cap at 1100px.

## Elevation & Depth

Flat with tonal layering. Paper, paper-2 and paper-3 express hover, band and active states; lines and rules separate regions. Only elements that float above the page cast a shadow.

**Shadow Vocabulary**
- **Float** (`0 10px 30px rgba(28,29,31,0.14), 0 2px 6px rgba(28,29,31,0.08)`; dark `0 12px 34px rgba(0,0,0,0.5), 0 2px 6px rgba(0,0,0,0.3)`): dialog and toast only.
- The dialog backdrop dims the page with `rgba(16,17,19,0.38)`.

### Named Rules
**The Printed Rule Rule.** Tables open with a 1.5px ink rule under the header and close with a 1.5px ink rule after the last row; rows between are 1px hairlines. The grid's only vertical line separates the frozen first column.

## Shapes

Gently rounded and consistent. Buttons, nav links, run entries and segmented switches share one radius (`--r`, 7px); inputs and bars are slightly tighter (6px); notices and toasts 8px; the dropzone 10px with a 1.5px dashed line; the dialog 12px. Filter chips are full pills. The focus outline is 2px blue, offset 2px, radius 4px. Icons are Lucide line icons at 13 to 16px, set inline with text; the stepper uses 22px numbered circles with a 1.5px current-colour border, filled with Ink 2 and a check when done.

## Components

### Buttons
Ink on paper, never coloured. **Primary** is an ink fill with on-ink text (New run, Export to Excel, Start run); hover shifts to Ink 2. **Secondary** is paper with a Line border; hover fills paper-2 and darkens the border to Faint; active fills paper-3. **Quiet** has no border or fill and Ink 2 text. **Danger** is a secondary or quiet button with Failed Red text, never a red fill. **Small** drops to 4px 9px and 12.5px. Disabled is 50% opacity. Transitions are 150ms ease-out on background and border.

### Inputs
Paper fill, Line border, 6px radius, 6px 9px padding; hover darkens the border to Faint; disabled fills paper-2 with Faint text. Number inputs are right-aligned (104px default). Selects use a custom chevron in Muted. Path inputs are mono and pair with a "Choose…" secondary button.

### Filter chips (signature)
Pill-shaped editable filters in the paper-2 strip: a label in Ink 2, an inline borderless number or select at weight 650, and a muted unit. A chip whose value differs from the default switches to a blue border and blue-soft fill, so the user sees at a glance what they changed. A quiet Reset sits at the far right.

### Navigation
**Tabs** are muted 600-weight words with a faint count; the selected tab turns ink with a 2px inset ink underline. **Sidebar entries** (runs and nav links) are borderless rows on paper with a 7px radius: hover paper-2, active paper-3 with weight 650. A running run carries a 2px amber progress line. **Segmented switches** (theme, language) are bordered groups whose pressed segment is filled ink.

### Summary grid (signature)
Glide data grid themed from the CSS tokens: 36px header in Ink 2 at 600 12.5px over the ink rule, 32px rows with hairline dividers, 10px cell padding, first column frozen. Headers sort descending, ascending, then off, with an arrow appended to the title. Count columns carry the heat ramp; italic and mono columns follow the typography rules. A 12.5px muted footer states the row count and how to sort and copy.

### Stepper
Four equal steps across a hairline: faint when ahead, Ink 2 with a filled numbered circle when done, ink with a 2px underline when current. Step actions sit in a bordered footer bar.

### Notices, dialog, toast
Notices are 8px panels tinted from the status ink (amber for warnings, red for errors). The dialog is 480px on paper with a hairline border and float shadow, rising 6px in over 180ms. The toast sits bottom right in ink (red for errors), dismisses on click or after 4.5s (9s for errors).

### Dropzone
A 1.5px dashed Line box (10px radius) with a 16px 650 headline; on drag-over it turns blue-bordered with a blue-soft fill. A compact variant lays out in a single row.

## Do's and Don'ts

### Do:
- **Do** keep results on paper (#ffffff / #16181b) with ink text and close every table with the 1.5px ink rule.
- **Do** use Okabe-Ito blue (#0072b2 / #56b4e9) only for heat, selection, changed state and focus.
- **Do** write status as a word: amber (#9a5b00 / #e6a23c) for running, red (#b8321b / #f07a62) for failed, ink for the rest.
- **Do** italicise genus and species names and keep higher ranks roman.
- **Do** set every number in tabular figures, right-aligned, at a fixed precision per column, formatted for the active language.
- **Do** set machine strings (read IDs, accessions, paths) in Source Code Pro 12.5px and nothing else.
- **Do** design every screen for both themes and both languages; Turkish labels run longer and must not truncate controls.
- **Do** respect `prefers-reduced-motion`; all animation and transition is switched off under it.

### Don't:
- **Don't** add a green status or success colour; the nucleotide colours belong to the app icon only.
- **Don't** use coloured status dots, badges or pills for run state.
- **Don't** add charts, plots or sparklines; the table and its numbers are the result.
- **Don't** colour the sidebar, fill buttons with blue, or add a second accent hue.
- **Don't** put shadows on cards, rows or buttons; only the dialog and toast float.
- **Don't** tint "No hit" or "Unassigned" rows in the heat ramp.
