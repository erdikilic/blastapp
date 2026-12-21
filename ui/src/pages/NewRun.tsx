import { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ArrowLeft, ArrowRight, Check, FileText, FolderOpen, Play, Upload } from "lucide-react";
import { api, errorText, type BlastDbEntry, type BlastTask, type RunParams, type Sample } from "../api";
import { Field, FormBlock, NumberInput, PathInput, useToast } from "../components/ui";
import { useFormat, useI18n } from "../i18n";
import { preview } from "../preview";

interface Row extends Sample {
  selected: boolean;
}

const FASTQ_FILTER = [{ name: "FASTQ", extensions: ["fastq", "fq", "gz"] }];
const STEPS = ["Choose reads", "Quality and host", "Search", "Review"];

export function NewRun(props: { onStarted: (runId: string) => void; onOpenDatabases: () => void }) {
  const toast = useToast();
  const { t } = useI18n();
  const fmt = useFormat();
  const [step, setStep] = useState(() => preview().step ?? 0);
  const [params, setParams] = useState<RunParams | null>(null);
  const [rows, setRows] = useState<Row[]>([]);
  const [source, setSource] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [problems, setProblems] = useState<string[]>([]);
  const [starting, setStarting] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const [dbs, setDbs] = useState<BlastDbEntry[] | null>(null);

  useEffect(() => {
    api.defaultParams().then(setParams).catch((e) => toast(errorText(e), true));
    api
      .dbInventory()
      .then((inv) => setDbs(inv.blast_dbs))
      .catch(() => setDbs([]));
  }, [toast]);

  useEffect(() => {
    if (preview().step !== undefined) load(["/data/runs/2026-12-18"]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!params) return;
    const timer = setTimeout(() => api.preflight(params).then(setProblems).catch(() => {}), 250);
    return () => clearTimeout(timer);
  }, [params]);

  const load = async (paths: string[]) => {
    try {
      const found: Sample[] = [];
      for (const p of paths) found.push(...(await api.discoverSamples(p)));
      setRows(found.map((s) => ({ ...s, selected: !s.unclassified })));
      setSource(paths.length === 1 ? paths[0] : `${paths.length} files`);
      if (paths.length === 1) {
        const parts = paths[0].split("/").filter(Boolean);
        const last = parts[parts.length - 1] === "fastq_pass" ? parts[parts.length - 2] : parts[parts.length - 1];
        setName((n) => n || (last ?? "").replace(/\.(fastq|fq)(\.gz)?$/i, ""));
      }
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "enter" || e.payload.type === "over") setDragOver(true);
      else if (e.payload.type === "leave") setDragOver(false);
      else if (e.payload.type === "drop") {
        setDragOver(false);
        if (e.payload.paths.length) {
          setStep(0);
          load(e.payload.paths);
        }
      }
    });
    return () => {
      un.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const selected = useMemo(() => rows.filter((r) => r.selected), [rows]);
  const duplicateNames = useMemo(() => {
    const seen = new Set<string>();
    return selected.some((r) => (seen.has(r.name) ? true : (seen.add(r.name), false)));
  }, [selected]);

  if (!params) return null;

  const set = (f: (p: RunParams) => void) =>
    setParams((p) => {
      if (!p) return p;
      const next = structuredClone(p);
      f(next);
      return next;
    });

  const chooseFolder = async () => {
    const p = await open({ directory: true, multiple: false });
    if (typeof p === "string") load([p]);
  };
  const chooseFiles = async () => {
    const p = await open({ directory: false, multiple: true, filters: FASTQ_FILTER });
    if (Array.isArray(p) && p.length) load(p);
  };

  const start = async () => {
    setStarting(true);
    try {
      const samples = selected.map(({ selected: _s, ...s }) => s);
      props.onStarted(await api.startRun(name, samples, params));
    } catch (e) {
      toast(errorText(e), true);
    } finally {
      setStarting(false);
    }
  };

  const readsReady = selected.length > 0 && !duplicateNames;
  const canStart = readsReady && problems.length === 0 && !starting;
  const limitReads = params.qc.max_reads !== null;
  const dbName = params.blast.db ? params.blast.db.split("/").pop() : "–";

  return (
    <>
      <div className="page-head">
        <div className="title-row">
          <h1>{t("New run")}</h1>
        </div>
        <ol className="stepper">
          {STEPS.map((s, i) => (
            <li key={s}>
              <button
                className={i === step ? "current" : i < step ? "done" : undefined}
                aria-current={i === step ? "step" : undefined}
                disabled={i > 0 && !readsReady}
                onClick={() => setStep(i)}
              >
                <span className="num">{i < step ? <Check size={13} strokeWidth={3} /> : i + 1}</span>
                <span className="label">{t(s)}</span>
              </button>
            </li>
          ))}
        </ol>
      </div>

      <div className="page-body">
        {step === 0 && (
          <>
            <div className={`dropzone${dragOver ? " over" : ""}${rows.length ? " compact" : ""}`}>
              {rows.length === 0 && <Upload size={26} strokeWidth={1.6} />}
              {rows.length === 0 ? (
                <>
                  <p className="big">{t("Drop a folder or FASTQ files here")}</p>
                  <p>{t("A run folder, fastq_pass, barcode folders or single .fastq / .fastq.gz files")}</p>
                </>
              ) : (
                <span className="mono" style={{ alignSelf: "center" }}>
                  {source}
                </span>
              )}
              <div style={{ display: "flex", gap: 8 }}>
                <button className="btn" onClick={chooseFolder}>
                  <FolderOpen size={15} />
                  {t("Choose folder")}
                </button>
                <button className="btn" onClick={chooseFiles}>
                  <FileText size={15} />
                  {t("Choose files")}
                </button>
              </div>
            </div>

            {rows.length > 0 && (
              <section className="form-block" style={{ marginTop: 22 }}>
                <table className="data">
                  <thead>
                    <tr>
                      <th style={{ width: 34 }}>
                        <input
                          type="checkbox"
                          aria-label="Select all"
                          checked={selected.length === rows.length}
                          onChange={(e) => setRows(rows.map((r) => ({ ...r, selected: e.target.checked })))}
                        />
                      </th>
                      <th>{t("Sample name")}</th>
                      <th className="num">{t("Files")}</th>
                      <th>{t("Source")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((r, i) => (
                      <tr key={i} className={r.selected ? undefined : "muted"}>
                        <td>
                          <input
                            type="checkbox"
                            aria-label={r.name}
                            checked={r.selected}
                            onChange={(e) =>
                              setRows(rows.map((x, j) => (j === i ? { ...x, selected: e.target.checked } : x)))
                            }
                          />
                        </td>
                        <td>
                          <input
                            type="text"
                            value={r.name}
                            aria-label={t("Sample name")}
                            style={{ width: 220 }}
                            onChange={(e) => setRows(rows.map((x, j) => (j === i ? { ...x, name: e.target.value } : x)))}
                          />
                          {r.unclassified && <span className="muted"> {t("unclassified reads")}</span>}
                        </td>
                        <td className="num">{r.files.length}</td>
                        <td className="mono muted" title={r.files.join("\n")}>
                          {r.files[0]?.split("/").slice(-2).join("/")}
                          {r.files.length > 1 ? ` ${t("and {n} more", { n: r.files.length - 1 })}` : ""}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                <p className="muted" style={{ marginTop: 8 }}>
                  {t("{n} of {m} samples selected", { n: selected.length, m: rows.length })}
                  {duplicateNames && `. ${t("Sample names must be unique.")}`}
                </p>
              </section>
            )}

            <FormBlock title={t("Run name")}>
              <input
                type="text"
                value={name}
                aria-label={t("Run name")}
                onChange={(e) => setName(e.target.value)}
                style={{ width: 360 }}
              />
            </FormBlock>
          </>
        )}

        {step === 1 && (
          <>
            <FormBlock title={t("Read QC")}>
              <Field label={t("Minimum read length")} hint={t("Reads shorter than this are not searched.")}>
                <NumberInput value={params.qc.min_len} min={0} step={1} onChange={(v) => set((p) => (p.qc.min_len = v ?? 0))} />
                <span className="muted">bp</span>
              </Field>
              <Field label={t("Maximum read length")} hint={t("Empty means no limit.")}>
                <NumberInput value={params.qc.max_len} min={0} step={1} allowEmpty onChange={(v) => set((p) => (p.qc.max_len = v))} />
                <span className="muted">bp</span>
              </Field>
              <Field label={t("Minimum mean quality")} hint={t("0 keeps all reads. ONT fastq_pass reads are already Q8–10 or higher.")}>
                <NumberInput value={params.qc.min_mean_q} min={0} step={0.5} onChange={(v) => set((p) => (p.qc.min_mean_q = v ?? 0))} />
              </Field>
              <Field label={t("Limit reads per sample")} hint={t("Randomly picks this many non-host reads per sample. Off by default.")}>
                <input
                  type="checkbox"
                  aria-label={t("Limit reads per sample")}
                  checked={limitReads}
                  onChange={(e) => set((p) => (p.qc.max_reads = e.target.checked ? 10000 : null))}
                />
                <NumberInput
                  value={params.qc.max_reads}
                  min={1}
                  step={1}
                  disabled={!limitReads}
                  allowEmpty
                  onChange={(v) => set((p) => (p.qc.max_reads = v))}
                />
              </Field>
            </FormBlock>

            <FormBlock
              title={
                <>
                  {t("Host depletion")}
                  <label className="switch" style={{ marginLeft: "auto", fontSize: 13.5 }}>
                    <input
                      type="checkbox"
                      checked={params.host.enabled}
                      onChange={(e) => set((p) => (p.host.enabled = e.target.checked))}
                    />
                    {t("Remove host and DCS reads before BLAST")}
                  </label>
                </>
              }
            >
              <Field label={t("Host index")}>
                <PathInput
                  value={params.host.index}
                  disabled={!params.host.enabled}
                  label={t("Host index")}
                  filters={[{ name: "deacon", extensions: ["idx", "pidx"] }]}
                  onChange={(v) => set((p) => (p.host.index = v))}
                />
              </Field>
              <Field label={t("Minimum shared k-mers")} hint={t("Absolute number of minimizer hits needed to call a read host.")}>
                <NumberInput
                  value={params.host.abs_threshold}
                  min={1}
                  step={1}
                  disabled={!params.host.enabled}
                  onChange={(v) => set((p) => (p.host.abs_threshold = v ?? 2))}
                />
              </Field>
              <Field
                label={t("Minimum shared fraction")}
                hint={t("Fraction of a read's minimizers that must match the host. For long ONT reads this decides most calls.")}
              >
                <NumberInput
                  value={params.host.rel_threshold}
                  min={0}
                  max={1}
                  step={0.005}
                  disabled={!params.host.enabled}
                  onChange={(v) => set((p) => (p.host.rel_threshold = v ?? 0.01))}
                />
              </Field>
            </FormBlock>
          </>
        )}

        {step === 2 && (
          <>
            <FormBlock title={t("BLAST")}>
              <Field label={t("Database")}>
                <select
                  value={params.blast.db}
                  aria-label={t("Database")}
                  onChange={(e) => set((p) => (p.blast.db = e.target.value))}
                  style={{ minWidth: 340 }}
                >
                  {!dbs && <option value={params.blast.db}>{t("Loading databases…")}</option>}
                  {dbs && !dbs.some((d) => d.prefix === params.blast.db) && (
                    <option value={params.blast.db}>{params.blast.db || "–"}</option>
                  )}
                  {dbs?.map((d) => (
                    <option key={d.prefix} value={d.prefix}>
                      {d.name}
                      {d.version ? `, ${d.version.slice(0, 10)}` : ""}
                      {d.sequences ? `, ${fmt.count(d.sequences)} ${t("Sequences").toLowerCase()}` : ""}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label={t("Search mode")}>
                <select value={params.blast.task} onChange={(e) => set((p) => (p.blast.task = e.target.value as BlastTask))}>
                  <option value="megablast">{t("megablast: fast, highly similar sequences")}</option>
                  <option value="dc-megablast">{t("dc-megablast: more divergent sequences")}</option>
                  <option value="blastn">{t("blastn: most sensitive, slowest")}</option>
                </select>
              </Field>
              <Field label={t("E-value cutoff")}>
                <NumberInput value={params.blast.evalue} min={0} onChange={(v) => set((p) => (p.blast.evalue = v ?? 1e-5))} />
              </Field>
              <Field label={t("Hits kept per read")}>
                <NumberInput
                  value={params.blast.max_target_seqs}
                  min={1}
                  step={1}
                  onChange={(v) => set((p) => (p.blast.max_target_seqs = v ?? 10))}
                />
              </Field>
              <Field label={t("CPU threads")} hint={t("0 uses all cores.")}>
                <NumberInput value={params.threads} min={0} step={1} onChange={(v) => set((p) => (p.threads = v ?? 0))} />
              </Field>
            </FormBlock>
            <FormBlock title={t("Taxonomy")}>
              <Field label={t("Taxonomy folder")}>
                <PathInput value={params.taxdump_dir} directory label={t("Taxonomy folder")} onChange={(v) => set((p) => (p.taxdump_dir = v))} />
              </Field>
            </FormBlock>
          </>
        )}

        {step === 3 && (
          <>
            {problems.length > 0 && (
              <div className="notice">
                <strong>{t("Fix these before starting")}</strong>
                <ul>
                  {problems.map((p) => (
                    <li key={p}>{p}</li>
                  ))}
                </ul>
                <button className="btn small" onClick={props.onOpenDatabases}>
                  {t("Open databases")}
                </button>
              </div>
            )}
            <dl className="review">
              <dt>{t("Run name")}</dt>
              <dd>{name || "run"}</dd>
              <dt>{t("Samples")}</dt>
              <dd>{selected.map((s) => s.name).join(", ")}</dd>
              <dt>{t("Read QC")}</dt>
              <dd>
                {t("Reads from {min} bp", { min: params.qc.min_len })}
                {params.qc.max_len ? `, ${t("up to {max} bp", { max: params.qc.max_len })}` : ""}
                {`, ${t("minimum mean quality {q}", { q: params.qc.min_mean_q })}`}
                {params.qc.max_reads
                  ? `, ${t("at most {n} reads per sample", { n: fmt.count(params.qc.max_reads) })}`
                  : `, ${t("all reads")}`}
              </dd>
              <dt>{t("Host depletion")}</dt>
              <dd>
                {params.host.enabled
                  ? t("{index}, at least {a} shared k-mers and a shared fraction of {r}", {
                      index: params.host.index?.split("/").pop() ?? "–",
                      a: params.host.abs_threshold,
                      r: params.host.rel_threshold,
                    })
                  : t("off")}
              </dd>
              <dt>{t("BLAST")}</dt>
              <dd>
                {t("{db} with {task}, E-value up to {e}, {n} hits kept per read", {
                  db: dbName ?? "–",
                  task: params.blast.task,
                  e: params.blast.evalue,
                  n: params.blast.max_target_seqs,
                })}
              </dd>
              <dt>{t("Taxonomy folder")}</dt>
              <dd className="mono">{params.taxdump_dir ?? "–"}</dd>
            </dl>
          </>
        )}
      </div>

      <div className="step-actions">
        {step > 0 && (
          <button className="btn" onClick={() => setStep(step - 1)}>
            <ArrowLeft size={15} />
            {t("Back")}
          </button>
        )}
        <span className="spacer" />
        {step < 3 ? (
          <button className="btn primary" disabled={!readsReady} onClick={() => setStep(step + 1)}>
            {t("Next")}
            <ArrowRight size={15} />
          </button>
        ) : (
          <button className="btn primary" disabled={!canStart} onClick={start}>
            <Play size={15} />
            {starting ? t("Starting run…") : t("Start run")}
          </button>
        )}
      </div>
    </>
  );
}
