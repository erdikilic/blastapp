---
version: 1
slug: "ui-src-app-tsx"
primary_target: "ui/src/App.tsx"
related_targets: []
---

# Surface: BlastApp desktop app (all screens)

Mode: operate. Audience: research-lab bioinformaticians (PRODUCT.md). Job: start ONT runs, watch them, read and filter taxon tables, export to Excel, manage databases.
Constraints: no charts or plots (user); light and dark theme switch; English/Turkish switch; Glide data grid for large tables; offline (self-hosted fonts).
User steer on the chosen sketch: "colors and left side look so AI ... need enhancement".

## Direction contract

THESIS: Results read like a table in a published paper: black ink on white, one strong top rule, italic binomials, tabular figures, counts tinted in a single colour-blind-safe blue. Refuses the navy-sidebar-plus-bright-CTA dashboard default.
OWN-WORLD: Paper white #ffffff and ink #1c1d1f; hairlines #e3e5e8; one data hue Okabe-Ito blue #0072b2 used only for heat tints, selection and focus; status as words (amber text for running, red for failed), never dots. Dark: graphite #16181b with ink #e8e9eb and sky #56b4e9. Archivo throughout, Source Code Pro only for read IDs and accessions.
STORY: The researcher opens the app on the latest run's Summary table, adjusts identity and coverage in the filter strip, sees counts change, and exports to Excel. New runs are a four-step flow with folder drag-and-drop.
FIRST VIEWPORT: Left column on the page colour with a hairline edge: wordmark, black New run button, runs as two-line text entries with status words; Databases and Settings with icons at the bottom plus theme and language switches. Main: run title 24px, a one-line definition list of key numbers, tabs with ink underline, editable filter chips, then the summary table filling the rest.
FORM: assigned direction "Journal table", seed:5bbdcfee8ede31f3; steered to drop the navy rail, amber button and coloured dots.
FINISH: "unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance"
