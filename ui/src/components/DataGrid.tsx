import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import DataEditor, {
  GridCellKind,
  type GridCell,
  type GridColumn,
  type Item,
  type Rectangle,
  type Theme,
} from "@glideapps/glide-data-grid";
import "@glideapps/glide-data-grid/dist/index.css";
import { api, errorText, type Cell, type Rank, type Sort, type View } from "../api";
import { useI18n } from "../i18n";
import { cssVar, useTheme } from "../theme";

const PAGED: View[] = ["reads", "hits"];
const PAGE_SIZE = 400;
const LINEAGE = ["Domain", "Kingdom", "Phylum", "Class", "Order", "Family", "Genus", "Species"];
const ITALIC_COLUMNS = new Set(["Genus", "Species", "Scientific name"]);
const MONO_COLUMNS = new Set(["Read", "Accession", "Best accession"]);
const MONO_FONT = '"Source Code Pro", "Ubuntu Mono", monospace';
/** Integer columns shown with thousands separators. */
const COUNT_COLUMN = /reads|Reads|Bases|bases|^Hits$|Total|Files|N50/;
const HEADER_HEIGHT = 36;
const ROW_HEIGHT = 32;

function gridTheme(): Partial<Theme> {
  const v = cssVar;
  return {
    accentColor: v("--accent"),
    accentLight: v("--accent-soft"),
    accentFg: v("--on-ink"),
    textDark: v("--ink"),
    textMedium: v("--muted"),
    textLight: v("--faint"),
    textBubble: v("--ink"),
    textHeader: v("--ink-2"),
    textHeaderSelected: v("--on-ink"),
    bgCell: v("--paper"),
    bgCellMedium: v("--paper-2"),
    bgHeader: v("--paper"),
    bgHeaderHasFocus: v("--paper-3"),
    bgHeaderHovered: v("--paper-2"),
    bgBubble: v("--paper-2"),
    bgBubbleSelected: v("--paper-3"),
    bgSearchResult: v("--accent-soft"),
    borderColor: v("--hairline"),
    horizontalBorderColor: v("--hairline"),
    headerBottomBorderColor: v("--rule"),
    drilldownBorder: v("--line"),
    linkColor: v("--accent"),
    headerFontStyle: "600 12.5px",
    baseFontStyle: "13px",
    markerFontStyle: "11px",
    fontFamily: '"Archivo", "Ubuntu", "Noto Sans", sans-serif',
    editorFontSize: "13px",
    cellHorizontalPadding: 10,
    cellVerticalPadding: 4,
  };
}

function defaultWidth(name: string): number {
  if (/^(Read|Accession|Best accession)$/.test(name)) return 300;
  if (/title/i.test(name)) return 380;
  if (/^(Sample|Scientific name|Assigned taxon|Error)$/.test(name)) return 200;
  if (LINEAGE.includes(name)) return 170;
  return Math.min(170, Math.max(84, name.length * 8 + 30));
}

/** Fixed precision per column so every row of a column reads the same way. */
function display(column: string, v: number, sampleColumn: boolean, locale: string): string {
  if (/E-value/.test(column)) return v === 0 ? "0" : v.toExponential(2);
  const fixed = (d: number) => v.toLocaleString(locale, { minimumFractionDigits: d, maximumFractionDigits: d });
  if (/%/.test(column)) return fixed(2);
  if (column === "Mean Q") return fixed(1);
  if (column === "Bitscore") return fixed(1);
  if (sampleColumn || COUNT_COLUMN.test(column)) return Math.round(v).toLocaleString(locale);
  return Number.isInteger(v) ? String(v) : fixed(2);
}

interface Props {
  runId: string;
  view: View;
  total: number;
  /** Changes whenever the report is rebuilt, invalidating cached pages. */
  version: number;
  rank: Rank;
  sort: Sort | null;
  onSort: (s: Sort | null) => void;
}

export function DataGrid({ runId, view, total, version, rank, sort, onSort }: Props) {
  const { t, lang } = useI18n();
  const { resolved } = useTheme();
  const locale = lang === "tr" ? "tr-TR" : "en-US";
  const paged = PAGED.includes(view);
  const pageSize = paged ? PAGE_SIZE : 1_000_000;
  const cache = useRef(new Map<number, Cell[][]>());
  const pending = useRef(new Set<number>());
  const [columns, setColumns] = useState<string[]>([]);
  const [widths, setWidths] = useState<Record<string, number>>({});
  const [rowCount, setRowCount] = useState(paged ? total : 0);
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const generation = useRef(0);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const theme = useMemo(gridTheme, [resolved]);
  const heatRgb = useMemo(() => cssVar("--heat"), [resolved]);

  const loadPage = useCallback(
    (page: number) => {
      if (cache.current.has(page) || pending.current.has(page)) return;
      pending.current.add(page);
      const gen = generation.current;
      api
        .reportPage(runId, view, sort, page * pageSize, pageSize)
        .then((tbl) => {
          if (gen !== generation.current) return;
          cache.current.set(page, tbl.rows);
          setColumns((c) =>
            c.length === tbl.columns.length && c.every((x, i) => x === tbl.columns[i]) ? c : tbl.columns,
          );
          if (!paged) setRowCount(tbl.rows.length);
          setTick((n) => n + 1);
        })
        .catch((e) => gen === generation.current && setError(errorText(e)))
        .finally(() => pending.current.delete(page));
    },
    [runId, view, sort, pageSize, paged],
  );

  useEffect(() => {
    generation.current += 1;
    cache.current.clear();
    pending.current.clear();
    setError(null);
    setRowCount(paged ? total : 0);
    loadPage(0);
  }, [loadPage, version, total, paged]);

  // Read-count columns of the summary: Total reads plus one column per sample.
  const sampleCols = useMemo(() => {
    if (view !== "summary") return new Set<number>();
    const firstLineage = columns.findIndex((c, i) => i > 0 && LINEAGE.includes(c));
    const end = firstLineage === -1 ? columns.length : firstLineage;
    const cols = new Set<number>();
    for (let i = 4; i < end; i++) cols.add(i);
    return cols;
  }, [view, columns]);

  // Summary heat: per-column maxima for read-count columns.
  const heat = useMemo(() => {
    if (view !== "summary" || columns.length === 0) return null;
    const rows = cache.current.get(0) ?? [];
    const firstLineage = columns.findIndex((c, i) => i > 0 && LINEAGE.includes(c));
    const end = firstLineage === -1 ? columns.length : firstLineage;
    const cols = new Set<number>([1]);
    for (let i = 4; i < end; i++) cols.add(i);
    const max = new Map<number, number>();
    for (const c of cols) {
      let m = 0;
      for (const r of rows) {
        const special = typeof r[0] === "string" && (r[0] === "No hit" || r[0].startsWith("Unassigned"));
        if (!special && typeof r[c] === "number") m = Math.max(m, r[c] as number);
      }
      max.set(c, m);
    }
    return max;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, columns, tick]);

  const gridColumns: GridColumn[] = useMemo(
    () =>
      columns.map((name) => {
        const arrow = sort?.column === name ? (sort.descending ? "  ↓" : "  ↑") : "";
        return { id: name, title: t(name) + arrow, width: widths[name] ?? defaultWidth(name) };
      }),
    [columns, widths, sort, t],
  );

  const getCellContent = useCallback(
    ([col, row]: Item): GridCell => {
      const rows = cache.current.get(Math.floor(row / pageSize));
      if (!rows) return { kind: GridCellKind.Loading, allowOverlay: false };
      const r = rows[row % pageSize];
      const v = r?.[col];
      const name = columns[col];
      if (typeof v === "number") {
        const m = heat?.get(col);
        const special = typeof r[0] === "string" && (r[0] === "No hit" || r[0].startsWith("Unassigned"));
        let themeOverride: Partial<Theme> | undefined;
        if (m && v > 0 && !special) {
          // One continuous tint ramp with ink text; the cap keeps ink readable in both themes.
          const f = Math.pow(v / m, 0.65);
          const top = resolved === "dark" ? 0.45 : 0.58;
          themeOverride = { bgCell: `rgba(${heatRgb}, ${(0.08 + (top - 0.08) * f).toFixed(3)})` };
        }
        return {
          kind: GridCellKind.Number,
          data: v,
          displayData: v === 0 && view === "summary" ? "" : display(name, v, sampleCols.has(col), locale),
          copyData: String(v),
          allowOverlay: false,
          readonly: true,
          contentAlign: "right",
          themeOverride,
        };
      }
      const text = v ?? "";
      const isSpecial = text === "No hit" || text.startsWith("Unassigned at ");
      const italic =
        !isSpecial &&
        text !== "" &&
        (ITALIC_COLUMNS.has(name) ||
          (view === "summary" && col === 0 && (rank === "species" || rank === "genus")));
      return {
        kind: GridCellKind.Text,
        data: text,
        displayData: isSpecial ? t(text.startsWith("Unassigned") ? text : "No hit") : text,
        allowOverlay: true,
        readonly: true,
        themeOverride: italic
          ? { baseFontStyle: "italic 13px" }
          : MONO_COLUMNS.has(name)
            ? { fontFamily: MONO_FONT, baseFontStyle: "12.5px" }
            : isSpecial
              ? { textDark: theme.textMedium }
              : undefined,
      };
    },
    [columns, pageSize, heat, heatRgb, view, rank, locale, t, theme, sampleCols, resolved],
  );

  const onVisibleRegionChanged = useCallback(
    (r: Rectangle) => {
      if (!paged) return;
      const first = Math.floor(r.y / pageSize);
      const last = Math.floor((r.y + r.height) / pageSize);
      for (let p = first; p <= last; p++) loadPage(p);
    },
    [loadPage, pageSize, paged],
  );

  if (error)
    return (
      <div className="notice error" style={{ margin: 20 }}>
        {error}
      </div>
    );
  if (columns.length === 0) return <div className="empty">{t("Loading results…")}</div>;

  // Extra room for the horizontal scrollbar so it never covers the last row.
  const contentHeight = HEADER_HEIGHT + rowCount * ROW_HEIGHT + 18;
  return (
    <div className="grid-frame" style={{ height: `min(100%, ${contentHeight}px)` }}>
    <DataEditor
      key={resolved}
      theme={theme}
      columns={gridColumns}
      rows={rowCount}
      getCellContent={getCellContent}
      getCellsForSelection={true}
      onVisibleRegionChanged={onVisibleRegionChanged}
      onHeaderClicked={(col) => {
        const name = columns[col];
        if (sort?.column !== name) onSort({ column: name, descending: true });
        else if (sort.descending) onSort({ column: name, descending: false });
        else onSort(null);
      }}
      onColumnResize={(column, size) => setWidths((w) => ({ ...w, [column.id as string]: size }))}
      rowMarkers="none"
      freezeColumns={1}
      smoothScrollX
      smoothScrollY
      width="100%"
      height="100%"
      rowHeight={ROW_HEIGHT}
      headerHeight={HEADER_HEIGHT}
      verticalBorder={(c) => c === 0}
    />
    </div>
  );
}
