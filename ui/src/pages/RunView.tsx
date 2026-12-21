import { useCallback, useEffect, useRef, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { FileDown, FileSpreadsheet, Play, RotateCcw, Square, Trash2 } from "lucide-react";
import {
  api,
  DEFAULT_FILTER,
  errorText,
  onRunEvent,
  onRunFinished,
  RANKS,
  type JobProgress,
  type Overview,
  type Rank,
  type ReportFilter,
  type ReportInfo,
  type RunDetail,
  type RunEvent,
  type Sort,
  type View,
} from "../api";
import { DataGrid } from "../components/DataGrid";
import { Dialog, NumberInput, StatusWord, useToast } from "../components/ui";
import { useFormat, useI18n } from "../i18n";
import { preview } from "../preview";

const VIEWS: View[] = ["summary", "samples", "reads", "hits"];
const VIEW_LABEL: Record<View, string> = { summary: "Summary", samples: "Samples", reads: "Reads", hits: "Hits" };
const STAGE_LABEL: Record<string, string> = {
  qc: "Read QC",
  host_depletion: "Host depletion",
  subsample: "Subsampling",
  blast: "BLAST",
  taxonomy: "Taxonomy",
};

function filterKey(runId: string) {
  return `blastapp.filter.${runId}`;
}

function loadFilter(runId: string): ReportFilter {
  try {
    const s = localStorage.getItem(filterKey(runId));
    if (s) return { ...DEFAULT_FILTER, ...JSON.parse(s) };
  } catch {
    /* defaults below */
  }
  return DEFAULT_FILTER;
}

export function RunView(props: { runId: string; onChanged: () => void; onDeleted: () => void }) {
  const { runId, onChanged } = props;
  const toast = useToast();
  const { t } = useI18n();
  const fmt = useFormat();
  const [run, setRun] = useState<RunDetail | null>(null);
  const [failures, setFailures] = useState<Record<string, string>>({});
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [exporting, setExporting] = useState(false);

  const refresh = useCallback(() => {
    api
      .getRun(runId)
      .then(setRun)
      .catch((e) => toast(errorText(e), true));
  }, [runId, toast]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  useEffect(() => {
    const un1 = onRunEvent((id, ev) => {
      if (id !== runId) return;
      if (ev.type === "sample_done" && ev.error) setFailures((f) => ({ ...f, [ev.sample]: ev.error as string }));
      setRun((r) => (r && r.progress ? { ...r, progress: applyEvent(r.progress, ev) } : r));
    });
    const un2 = onRunFinished((id, status, message) => {
      if (id !== runId) return;
      refresh();
      onChanged();
      if (status === "failed") toast(message ?? t("Failed"), true);
    });
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
    };
  }, [runId, refresh, onChanged, toast, t]);

  if (!run) return null;
  const running = run.status === "running";
  const canResume = run.status === "cancelled" || run.status === "failed" || run.status === "created";

  const act = async (f: () => Promise<unknown>) => {
    try {
      await f();
      refresh();
      onChanged();
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  return (
    <>
      <div className="page-head">
        <div className="title-row">
          <h1>{run.spec.name}</h1>
          <StatusWord status={run.status} />
          <div className="actions">
            {running && (
              <button className="btn" onClick={() => act(() => api.cancelRun(runId))}>
                <Square size={14} />
                {t("Stop")}
              </button>
            )}
            {canResume && (
              <button className="btn" onClick={() => act(() => api.resumeRun(runId))}>
                {run.status === "created" ? <Play size={15} /> : <RotateCcw size={15} />}
                {run.status === "created" ? t("Start") : t("Resume")}
              </button>
            )}
            {!running && (
              <>
                <button className="btn quiet danger" onClick={() => setConfirmDelete(true)} title={t("Delete")}>
                  <Trash2 size={15} />
                  {t("Delete")}
                </button>
                <button className="btn primary" onClick={() => setExporting(true)}>
                  <FileSpreadsheet size={15} />
                  {t("Export to Excel")}
                </button>
              </>
            )}
          </div>
        </div>
        <p className="muted" style={{ marginTop: 2 }}>
          {fmt.date(run.spec.created)}
          {run.spec.params.blast.db ? `, ${run.spec.params.blast.db.split("/").pop()}` : ""}
          {run.spec.params.host.enabled && run.spec.params.host.index
            ? `, ${t("Host index").toLowerCase()} ${run.spec.params.host.index.split("/").pop()}`
            : ""}
        </p>
      </div>

      {running ? (
        <RunProgress run={run} failures={failures} />
      ) : (
        <Results runId={runId} run={run} exporting={exporting} onExportDone={() => setExporting(false)} />
      )}

      {confirmDelete && (
        <Dialog
          title={t("Delete run")}
          onClose={() => setConfirmDelete(false)}
          footer={
            <>
              <button className="btn" onClick={() => setConfirmDelete(false)}>
                {t("Cancel")}
              </button>
              <button
                className="btn primary"
                onClick={() =>
                  api
                    .deleteRun(runId)
                    .then(() => {
                      localStorage.removeItem(filterKey(runId));
                      props.onDeleted();
                    })
                    .catch((e) => toast(errorText(e), true))
                }
              >
                {t("Delete run")}
              </button>
            </>
          }
        >
          <p>{t('Delete "{name}" and all its results? Input FASTQ files are not touched.', { name: run.spec.name })}</p>
        </Dialog>
      )}
    </>
  );
}

function applyEvent(p: JobProgress, ev: RunEvent): JobProgress {
  switch (ev.type) {
    case "stage":
      return { ...p, sample: ev.sample, stage: STAGE_LABEL[ev.stage] ?? ev.stage, done: 0, total: 0 };
    case "progress":
      return { ...p, done: ev.done, total: ev.total };
    case "sample_done":
      return { ...p, samples_done: p.samples_done + 1 };
    default:
      return p;
  }
}

function RunProgress(props: { run: RunDetail; failures: Record<string, string> }) {
  const { t } = useI18n();
  const fmt = useFormat();
  const p = props.run.progress;
  const samples = props.run.spec.samples;
  const taxonomy = p?.stage === "Taxonomy";
  return (
    <div className="page-body">
      <section className="form-block">
        <h2>
          {taxonomy
            ? t("Adding taxonomy to all hits")
            : p?.sample
              ? t("Sample {i} of {n}", { i: Math.min(p.samples_done + 1, samples.length), n: samples.length })
              : t("Starting…")}
        </h2>
        <table className="data" style={{ marginTop: 10, tableLayout: "fixed" }}>
          <thead>
            <tr>
              <th style={{ width: "25%" }}>{t("Sample")}</th>
              <th style={{ width: "35%" }}>{t("State")}</th>
              <th style={{ width: "40%" }} />
            </tr>
          </thead>
          <tbody>
            {samples.map((s, i) => {
              const done = p ? i < p.samples_done : false;
              const current = p?.sample === s.name && !done;
              const failure = props.failures[s.name];
              const blasting = current && p && p.total > 0;
              return (
                <tr key={s.name}>
                  <td>{s.name}</td>
                  <td className="wrap">
                    {failure ? (
                      <span className="status-word failed">{failure}</span>
                    ) : done ? (
                      <span className="status-word finished">{t("Done")}</span>
                    ) : current ? (
                      <span className="status-word running">
                        {t(p?.stage ?? "Running")}
                        {blasting ? `, ${t("{done} of {total} reads searched", { done: fmt.count(p.done), total: fmt.count(p.total) })}` : ""}
                      </span>
                    ) : (
                      <span className="muted">{t("Waiting")}</span>
                    )}
                  </td>
                  <td>
                    {(current || done) && (
                      <div className={`bar${current ? " live" : ""}`}>
                        <div style={{ width: done ? "100%" : blasting ? `${(p!.done / p!.total) * 100}%` : "4%" }} />
                      </div>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
        <p className="muted" style={{ marginTop: 14 }}>
          {t("You can close this window. A stopped run resumes from the last finished BLAST batch.")}
        </p>
      </section>
    </div>
  );
}

function Results(props: { runId: string; run: RunDetail; exporting: boolean; onExportDone: () => void }) {
  const { runId } = props;
  const toast = useToast();
  const { t } = useI18n();
  const fmt = useFormat();
  const [filter, setFilter] = useState<ReportFilter>(() => loadFilter(runId));
  const [info, setInfo] = useState<ReportInfo | null>(null);
  const [overview, setOverview] = useState<Overview | null>(null);
  const [version, setVersion] = useState(0);
  const [view, setView] = useState<View>(() => (preview().view as View) ?? "summary");
  const [sorts, setSorts] = useState<Partial<Record<View, Sort | null>>>({});
  const [updating, setUpdating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);

  useEffect(() => {
    const id = ++request.current;
    setUpdating(true);
    const timer = setTimeout(() => {
      api
        .reportOpen(runId, filter)
        .then(async (i) => {
          if (id !== request.current) return;
          const ov = await api.reportOverview(runId).catch(() => null);
          if (id !== request.current) return;
          setInfo(i);
          setOverview(ov);
          setError(null);
          setVersion((v) => v + 1);
          localStorage.setItem(filterKey(runId), JSON.stringify(filter));
        })
        .catch((e) => id === request.current && setError(errorText(e)))
        .finally(() => id === request.current && setUpdating(false));
    }, 300);
    return () => clearTimeout(timer);
  }, [runId, filter]);

  const set = <K extends keyof ReportFilter>(k: K, v: ReportFilter[K]) => setFilter((f) => ({ ...f, [k]: v }));
  const changed = (k: keyof ReportFilter) => filter[k] !== DEFAULT_FILTER[k];
  const total = info ? info[view] : 0;

  const totals = overview?.samples.reduce(
    (a, s) => ({
      reads: a.reads + s.reads_in,
      qc: a.qc + s.reads_qc,
      host: a.host + s.reads_host,
      classified: a.classified + s.reads_classified,
    }),
    { reads: 0, qc: 0, host: 0, classified: 0 },
  );

  const exportTsv = async () => {
    const path = await save({
      defaultPath: `${props.run.spec.name}_${view}.tsv`,
      filters: [{ name: "TSV", extensions: ["tsv"] }],
    });
    if (!path) return;
    try {
      const n = await api.exportTsv(runId, view, path);
      toast(t("Exported {n} rows to {path}", { n: fmt.count(n), path }));
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  const chip = (
    key: keyof ReportFilter,
    label: string,
    unit: string,
    opts: { min?: number; max?: number; step?: number; width?: number },
  ) => (
    <label className={`chip${changed(key) ? " changed" : ""}`}>
      {t(label)}
      <NumberInput
        value={filter[key] as number}
        min={opts.min}
        max={opts.max}
        step={opts.step}
        label={t(label)}
        width={opts.width}
        onChange={(v) => set(key, (v ?? DEFAULT_FILTER[key]) as never)}
      />
      {unit && <span className="unit">{unit}</span>}
    </label>
  );

  return (
    <div className="main" style={{ flex: 1 }}>
      {totals && (
        <dl className="facts" style={{ padding: "0 28px" }}>
          <div>
            <dt>{t("Reads in")}</dt>
            <dd>{fmt.count(totals.reads)}</dd>
          </div>
          <div>
            <dt>{t("Host removed")}</dt>
            <dd>{totals.qc ? `${fmt.decimal((100 * totals.host) / totals.qc, 1)} %` : "–"}</dd>
          </div>
          <div>
            <dt>{t("Classified")}</dt>
            <dd>{fmt.count(totals.classified)}</dd>
          </div>
          <div>
            <dt>{t("Taxa")}</dt>
            <dd>{overview ? fmt.count(overview.taxa_count) : "–"}</dd>
          </div>
        </dl>
      )}

      <div className="tabs" role="tablist">
        {VIEWS.map((v) => (
          <button key={v} role="tab" aria-selected={view === v} className="tab" onClick={() => setView(v)}>
            {t(VIEW_LABEL[v])}
            {info && <span className="count">{fmt.count(info[v])}</span>}
          </button>
        ))}
        <div className="tab-tools">
          <button className="btn quiet small" onClick={exportTsv} disabled={!info}>
            <FileDown size={14} />
            {t("Save table as TSV")}
          </button>
        </div>
      </div>

      <div className="filter-strip" hidden={view === "samples"}>
        {chip("min_pident", "Identity ≥", "%", { min: 0, max: 100 })}
        {chip("min_qcov", "Query cover ≥", "%", { min: 0, max: 100 })}
        {chip("min_aln_len", "Alignment ≥", "bp", { min: 0, step: 1 })}
        {chip("max_evalue", "E-value ≤", "", { min: 0, width: 66 })}
        {chip("min_bitscore", "Bitscore ≥", "", { min: 0 })}
        {chip("top_n", "Top hits", "", { min: 1, step: 1 })}
        {chip("lca_top_percent", "LCA range", "%", { min: 0, max: 100 })}
        {chip("min_reads", "Min reads", "", { min: 1, step: 1 })}
        <label className={`chip${changed("rank") ? " changed" : ""}`}>
          {t("Rank")}
          <select value={filter.rank} onChange={(e) => set("rank", e.target.value as Rank)}>
            {RANKS.map((r) => (
              <option key={r} value={r}>
                {t(r[0].toUpperCase() + r.slice(1))}
              </option>
            ))}
          </select>
        </label>
        <button className="btn quiet small reset" onClick={() => setFilter(DEFAULT_FILTER)}>
          {t("Reset")}
        </button>
      </div>

      <div className="grid-wrap">
        {error ? (
          <div className="notice error" style={{ margin: 20 }}>
            {error}
          </div>
        ) : info ? (
          <DataGrid
            key={view}
            runId={runId}
            view={view}
            total={total}
            version={version}
            rank={filter.rank}
            sort={sorts[view] ?? null}
            onSort={(s) => setSorts((m) => ({ ...m, [view]: s }))}
          />
        ) : (
          <div className="empty">{t("Loading results…")}</div>
        )}
      </div>
      <div className="grid-foot">
        <span>{updating ? t("Applying filters…") : t(total === 1 ? "{n} row" : "{n} rows", { n: fmt.count(total) })}</span>
        {info && !info.has_taxonomy && <span>{t("Taxonomy is missing for this run; lineage columns are empty.")}</span>}
        <span>{t("Click a column header to sort. Select cells and press Ctrl+C to copy.")}</span>
      </div>

      {props.exporting && info && (
        <ExportDialog runId={runId} name={props.run.spec.name} info={info} onClose={props.onExportDone} />
      )}
    </div>
  );
}

const EXCEL_ROWS = 1_048_575;

function ExportDialog(props: { runId: string; name: string; info: ReportInfo; onClose: () => void }) {
  const toast = useToast();
  const { t } = useI18n();
  const fmt = useFormat();
  const [reads, setReads] = useState(true);
  const [hits, setHits] = useState(true);
  const [busy, setBusy] = useState(false);

  const run = async () => {
    const path = await save({
      defaultPath: `${props.name}.xlsx`,
      filters: [{ name: "Excel", extensions: ["xlsx"] }],
    });
    if (!path) return;
    setBusy(true);
    try {
      await api.exportXlsx(props.runId, path, { include_reads: reads, include_hits: hits });
      toast(t("Saved {path}", { path }));
      props.onClose();
    } catch (e) {
      toast(errorText(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={t("Export to Excel")}
      onClose={props.onClose}
      footer={
        <>
          <button className="btn" onClick={props.onClose} disabled={busy}>
            {t("Cancel")}
          </button>
          <button className="btn primary" onClick={run} disabled={busy}>
            <FileSpreadsheet size={15} />
            {busy ? t("Exporting…") : t("Choose file and export")}
          </button>
        </>
      }
    >
      <p className="muted">{t("The workbook uses the current filters. It always contains Summary, Samples and Parameters.")}</p>
      <label className="switch">
        <input type="checkbox" checked={reads} onChange={(e) => setReads(e.target.checked)} />
        {t("Reads sheet ({n} rows)", { n: fmt.count(props.info.reads) })}
      </label>
      <label className="switch">
        <input type="checkbox" checked={hits} onChange={(e) => setHits(e.target.checked)} />
        {t("Hits sheet ({n} rows)", { n: fmt.count(props.info.hits) })}
      </label>
      {hits && props.info.hits > EXCEL_ROWS && (
        <p className="muted">
          {t("Hits exceed Excel's row limit and will be split over several sheets. Save the Hits table as TSV for a single file.")}
        </p>
      )}
    </Dialog>
  );
}
