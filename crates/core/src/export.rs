//! Excel (.xlsx) and TSV export of report views.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result};
use rust_xlsxwriter::{Format, FormatBorder, Workbook, Worksheet};
use serde::Serialize;

use crate::pipeline::RunSpec;
use std::ops::Deref;

use crate::report::{Cell, Report, Table};
use crate::store::Store;

/// Data rows per sheet (Excel limit 1,048,576 minus the header row).
pub const MAX_SHEET_ROWS: u64 = 1_048_575;

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub include_reads: bool,
    pub include_hits: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            include_reads: true,
            include_hits: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExportSummary {
    pub sheets: Vec<String>,
    /// Views that were split over several sheets.
    pub split: Vec<String>,
}

struct Styles {
    header: Format,
    decimal: Format,
    sci: Format,
}

impl Styles {
    fn new() -> Self {
        Self {
            header: Format::new()
                .set_bold()
                .set_background_color("#E8E8E8")
                .set_border_bottom(FormatBorder::Thin),
            decimal: Format::new().set_num_format("0.00"),
            sci: Format::new().set_num_format("0.00E+00"),
        }
    }
}

fn column_width(name: &str) -> f64 {
    match name {
        "Read" | "Best accession" | "Accession" => 38.0,
        "Subject title" | "Best subject title" => 50.0,
        "Error" => 40.0,
        _ => (name.len() as f64 + 3.0).clamp(10.0, 28.0),
    }
}

fn write_header(ws: &mut Worksheet, columns: &[String], st: &Styles) -> Result<()> {
    for (c, name) in columns.iter().enumerate() {
        ws.set_column_width(c as u16, column_width(name))?;
        ws.write_string_with_format(0, c as u16, name, &st.header)?;
    }
    ws.set_freeze_panes(1, 0)?;
    Ok(())
}

fn write_cell(
    ws: &mut Worksheet,
    row: u32,
    col: u16,
    name: &str,
    cell: &Cell,
    st: &Styles,
) -> Result<()> {
    match cell {
        Cell::Null => {}
        Cell::Int(i) => {
            ws.write_number(row, col, *i as f64)?;
        }
        Cell::Float(f) => {
            if name.contains("E-value") {
                ws.write_number_with_format(row, col, *f, &st.sci)?;
            } else {
                ws.write_number_with_format(row, col, *f, &st.decimal)?;
            }
        }
        Cell::Text(t) => {
            ws.write_string(row, col, t)?;
        }
    }
    Ok(())
}

fn finish_sheet(ws: &mut Worksheet, rows: u32, cols: usize) -> Result<()> {
    if cols > 0 {
        ws.autofilter(0, 0, rows, (cols - 1) as u16)?;
    }
    Ok(())
}

fn add_table_sheet(wb: &mut Workbook, name: &str, table: &Table, st: &Styles) -> Result<()> {
    let ws = wb.add_worksheet();
    ws.set_name(name)?;
    write_header(ws, &table.columns, st)?;
    for (r, row) in table.rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            write_cell(ws, (r + 1) as u32, c as u16, &table.columns[c], cell, st)?;
        }
    }
    finish_sheet(ws, table.rows.len() as u32, table.columns.len())
}

/// Writes a streamed view to one or more sheets (`Hits`, `Hits 2`, …).
fn add_streamed_sheets<S: Deref<Target = Store>>(
    wb: &mut Workbook,
    base: &str,
    report: &Report<S>,
    sql: &str,
    st: &Styles,
    summary: &mut ExportSummary,
) -> Result<()> {
    let columns = report.columns(sql)?;
    let mut sheet_no = 1;
    let mut ws_idx = new_stream_sheet(wb, base, sheet_no, &columns, st, summary)?;
    let mut row: u64 = 0;
    report.stream(sql, |cells| {
        if row == MAX_SHEET_ROWS {
            let ws = wb.worksheet_from_index(ws_idx)?;
            finish_sheet(ws, row as u32, columns.len())?;
            sheet_no += 1;
            ws_idx = new_stream_sheet(wb, base, sheet_no, &columns, st, summary)?;
            row = 0;
        }
        row += 1;
        let ws = wb.worksheet_from_index(ws_idx)?;
        for (c, cell) in cells.iter().enumerate() {
            write_cell(ws, row as u32, c as u16, &columns[c], cell, st)?;
        }
        Ok(())
    })?;
    let ws = wb.worksheet_from_index(ws_idx)?;
    finish_sheet(ws, row as u32, columns.len())?;
    if sheet_no > 1 {
        summary.split.push(base.to_string());
    }
    Ok(())
}

fn new_stream_sheet(
    wb: &mut Workbook,
    base: &str,
    n: usize,
    columns: &[String],
    st: &Styles,
    summary: &mut ExportSummary,
) -> Result<usize> {
    let name = if n == 1 {
        base.to_string()
    } else {
        format!("{base} {n}")
    };
    let ws = wb.add_worksheet_with_constant_memory()?;
    ws.set_name(&name)?;
    write_header(ws, columns, st)?;
    summary.sheets.push(name);
    Ok(wb.worksheets_mut().len() - 1)
}

fn parameters_table<S: Deref<Target = Store>>(
    spec: &RunSpec,
    report: &Report<S>,
    extra: &[(String, String)],
) -> Table {
    let mut rows: Vec<(String, String)> = vec![
        ("Run".into(), spec.name.clone()),
        ("Created".into(), spec.created.clone()),
        ("App version".into(), spec.app_version.clone()),
    ];
    let mut flatten = |prefix: &str, v: serde_json::Value| {
        if let serde_json::Value::Object(map) = v {
            for (k, v) in map {
                let val = match v {
                    serde_json::Value::Null => "—".to_string(),
                    serde_json::Value::String(s) => s,
                    other => other.to_string(),
                };
                rows.push((format!("{prefix}.{k}"), val));
            }
        }
    };
    flatten(
        "qc",
        serde_json::to_value(&spec.params.qc).unwrap_or_default(),
    );
    flatten(
        "host",
        serde_json::to_value(&spec.params.host).unwrap_or_default(),
    );
    flatten(
        "blast",
        serde_json::to_value(&spec.params.blast).unwrap_or_default(),
    );
    flatten(
        "report",
        serde_json::to_value(&report.filter).unwrap_or_default(),
    );
    rows.push((
        "taxonomy".into(),
        spec.params
            .taxdump_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    ));
    rows.extend(extra.iter().cloned());
    for s in &spec.samples {
        let files: Vec<String> = s.files.iter().map(|f| f.display().to_string()).collect();
        rows.push((format!("input.{}", s.name), files.join("; ")));
    }
    Table {
        columns: vec!["Parameter".into(), "Value".into()],
        rows: rows
            .into_iter()
            .map(|(k, v)| vec![Cell::Text(k), Cell::Text(v)])
            .collect(),
    }
}

/// Writes the report to an .xlsx workbook.
/// `extra` adds rows to the Parameters sheet (e.g. tool and database versions).
pub fn export_xlsx<S: Deref<Target = Store>>(
    report: &Report<S>,
    spec: &RunSpec,
    path: &Path,
    options: &ExportOptions,
    extra: &[(String, String)],
) -> Result<ExportSummary> {
    let st = Styles::new();
    let mut wb = Workbook::new();
    let mut summary = ExportSummary::default();

    let rank_label = report.filter.rank.label();
    let summary_name = format!("Summary ({rank_label})");
    add_table_sheet(&mut wb, &summary_name, &report.summary_matrix()?, &st)?;
    summary.sheets.push(summary_name);

    add_table_sheet(&mut wb, "Samples", &report.samples()?, &st)?;
    summary.sheets.push("Samples".into());

    if options.include_reads {
        add_streamed_sheets(
            &mut wb,
            "Reads",
            report,
            &report.reads_sql(None, 0),
            &st,
            &mut summary,
        )?;
    }
    if options.include_hits {
        add_streamed_sheets(
            &mut wb,
            "Hits",
            report,
            &report.hits_sql(None, 0),
            &st,
            &mut summary,
        )?;
    }

    add_table_sheet(
        &mut wb,
        "Parameters",
        &parameters_table(spec, report, extra),
        &st,
    )?;
    summary.sheets.push("Parameters".into());

    wb.save(path)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(summary)
}

fn tsv_field(cell: &Cell) -> String {
    match cell {
        Cell::Null => String::new(),
        Cell::Int(i) => i.to_string(),
        Cell::Float(f) => f.to_string(),
        Cell::Text(t) => t.replace(['\t', '\n', '\r'], " "),
    }
}

/// Streams a report view (`sql`) to a TSV file. Returns the number of data rows.
pub fn export_tsv<S: Deref<Target = Store>>(
    report: &Report<S>,
    sql: &str,
    path: &Path,
) -> Result<u64> {
    let mut w =
        BufWriter::new(File::create(path).with_context(|| format!("creating {}", path.display()))?);
    let columns = report.columns(sql)?;
    writeln!(w, "{}", columns.join("\t"))?;
    let mut n = 0;
    report.stream(sql, |cells| {
        let line: Vec<String> = cells.iter().map(tsv_field).collect();
        writeln!(w, "{}", line.join("\t"))?;
        n += 1;
        Ok(())
    })?;
    w.flush()?;
    Ok(n)
}

pub fn write_table_tsv(table: &Table, path: &Path) -> Result<()> {
    let mut w = BufWriter::new(File::create(path)?);
    writeln!(w, "{}", table.columns.join("\t"))?;
    for row in &table.rows {
        let line: Vec<String> = row.iter().map(tsv_field).collect();
        writeln!(w, "{}", line.join("\t"))?;
    }
    w.flush()?;
    Ok(())
}
