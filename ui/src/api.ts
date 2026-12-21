import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Cell = null | number | string;

export interface Table {
  columns: string[];
  rows: Cell[][];
}

export interface Sample {
  name: string;
  files: string[];
  unclassified: boolean;
}

export type BlastTask = "megablast" | "dc-megablast" | "blastn";

export interface RunParams {
  qc: {
    min_len: number;
    max_len: number | null;
    min_mean_q: number;
    max_reads: number | null;
    seed: number;
  };
  host: {
    enabled: boolean;
    index: string | null;
    abs_threshold: number;
    rel_threshold: number;
  };
  blast: {
    db: string;
    taxdb_dir: string | null;
    task: BlastTask;
    evalue: number;
    max_target_seqs: number;
    max_hsps: number | null;
    perc_identity: number | null;
    qcov_hsp_perc: number | null;
    word_size: number | null;
    batch_size: number;
  };
  taxdump_dir: string | null;
  threads: number;
}

export type Rank = "domain" | "kingdom" | "phylum" | "class" | "order" | "family" | "genus" | "species";

export const RANKS: Rank[] = ["domain", "kingdom", "phylum", "class", "order", "family", "genus", "species"];

export interface ReportFilter {
  min_pident: number;
  min_qcov: number;
  min_aln_len: number;
  max_evalue: number;
  min_bitscore: number;
  top_n: number;
  lca_top_percent: number;
  min_reads: number;
  rank: Rank;
}

export const DEFAULT_FILTER: ReportFilter = {
  min_pident: 80,
  min_qcov: 0,
  min_aln_len: 100,
  max_evalue: 1e-5,
  min_bitscore: 0,
  top_n: 10,
  lca_top_percent: 0,
  min_reads: 1,
  rank: "species",
};

export interface AppConfig {
  data_root: string;
  db_root: string | null;
  threads: number;
  blast_db: string | null;
  taxdump_dir: string | null;
  taxdb_dir: string | null;
  host_index: string | null;
  [key: string]: unknown;
}

export interface ToolStatus {
  name: string;
  path: string | null;
  version: string | null;
  error: string | null;
}

export type RunStatus = "created" | "running" | "finished" | "cancelled" | "failed";

export interface RunSummary {
  id: string;
  name: string;
  created: string;
  samples: number;
  status: RunStatus;
  message: string | null;
  running: boolean;
}

export interface JobProgress {
  sample: string | null;
  stage: string | null;
  done: number;
  total: number;
  samples_done: number;
  samples_total: number;
}

export interface RunSpec {
  name: string;
  created: string;
  app_version: string;
  samples: Sample[];
  params: RunParams;
}

export interface RunDetail {
  id: string;
  spec: RunSpec;
  status: RunStatus;
  message: string | null;
  progress: JobProgress | null;
}

export type Stage = "qc" | "host_depletion" | "subsample" | "blast" | "taxonomy";

export type RunEvent =
  | { type: "stage"; sample: string | null; stage: Stage }
  | { type: "progress"; sample: string; done: number; total: number }
  | { type: "sample_done"; sample: string; error: string | null }
  | { type: "warning"; message: string }
  | { type: "finished" };

export type View = "summary" | "samples" | "reads" | "hits";

export interface Sort {
  column: string;
  descending: boolean;
}

export interface ReportInfo {
  summary: number;
  samples: number;
  reads: number;
  hits: number;
  has_taxonomy: boolean;
}

export interface SampleOverview {
  sample: string;
  status: string;
  reads_in: number;
  bases_in: number;
  n50: number;
  reads_qc: number;
  reads_host: number;
  reads_searched: number;
  reads_classified: number;
}

export interface Overview {
  rank: Rank;
  samples: SampleOverview[];
  categories: string[];
  composition: number[][];
  identity: [number, number][];
  taxa_count: number;
  hits: number;
}

export interface ExportSummary {
  sheets: string[];
  split: string[];
}

export type ResourceKind = "blast_db" | "taxdb" | "taxdump" | "host_index";

export interface BlastDbEntry {
  name: string;
  prefix: string;
  origin: string;
  selected: boolean;
  title: string | null;
  version: string | null;
  date: string | null;
  sequences: number | null;
  letters: number | null;
  size_bytes: number;
  has_taxdb: boolean;
  error: string | null;
}

export interface TaxEntry {
  path: string;
  origin: string;
  selected: boolean;
  version: string | null;
  released: string | null;
  size_bytes: number;
  missing: string[];
}

export interface HostIndexEntry {
  name: string;
  path: string;
  origin: string;
  selected: boolean;
  exists: boolean;
  size_bytes: number;
  version: string | null;
}

export interface Inventory {
  data_root: string;
  free_bytes: number | null;
  blast_dbs: BlastDbEntry[];
  taxdb: TaxEntry[];
  taxdump: TaxEntry[];
  host_indexes: HostIndexEntry[];
  pending: { target: string; path: string; bytes_on_disk: number }[];
}

export interface UpdateCheck {
  target: string;
  installed: string | null;
  available: string;
  update_available: boolean;
}

export type DbEvent =
  | { type: "phase"; target: string; phase: string }
  | { type: "progress"; target: string; bytes_done: number; bytes_total: number; files_done: number; files_total: number }
  | { type: "message"; target: string; message: string }
  | { type: "warning"; target: string; message: string }
  | { type: "finished"; target: string };

export const api = {
  appInfo: () => invoke<{ version: string }>("app_info"),
  getSettings: () => invoke<AppConfig>("get_settings"),
  saveSettings: (settings: AppConfig) => invoke<void>("save_settings", { settings }),
  toolsStatus: () => invoke<ToolStatus[]>("tools_status"),
  discoverSamples: (path: string) => invoke<Sample[]>("discover_samples", { path }),
  defaultParams: () => invoke<RunParams>("default_params"),
  preflight: (params: RunParams) => invoke<string[]>("preflight", { params }),
  startRun: (name: string, samples: Sample[], params: RunParams) =>
    invoke<string>("start_run", { name, samples, params }),
  resumeRun: (runId: string) => invoke<void>("resume_run", { runId }),
  cancelRun: (runId: string) => invoke<void>("cancel_run", { runId }),
  listRuns: () => invoke<RunSummary[]>("list_runs"),
  getRun: (runId: string) => invoke<RunDetail>("get_run", { runId }),
  deleteRun: (runId: string) => invoke<void>("delete_run", { runId }),
  reportOpen: (runId: string, filter: ReportFilter) => invoke<ReportInfo>("report_open", { runId, filter }),
  reportPage: (runId: string, view: View, sort: Sort | null, offset: number, limit: number) =>
    invoke<Table>("report_page", { runId, view, sort, offset, limit }),
  reportOverview: (runId: string) => invoke<Overview>("report_overview", { runId }),
  exportXlsx: (runId: string, path: string, options: { include_reads: boolean; include_hits: boolean }) =>
    invoke<ExportSummary>("export_xlsx", { runId, path, options }),
  exportTsv: (runId: string, view: View, path: string) => invoke<number>("export_tsv", { runId, view, path }),
  dbInventory: () => invoke<Inventory>("db_inventory"),
  dbSelect: (kind: ResourceKind, path: string | null) => invoke<AppConfig>("db_select", { kind, path }),
  dbImport: (path: string) => invoke<{ kind: ResourceKind; path: string; selected: boolean }[]>("db_import", { path }),
  dbSetRoot: (path: string) => invoke<AppConfig>("db_set_root", { path }),
  dbFindRoots: () => invoke<string[]>("db_find_roots"),
  dbCheckUpdate: (target: string) => invoke<UpdateCheck>("db_check_update", { target }),
  dbDownload: (target: string) => invoke<void>("db_download", { target }),
  dbCancel: (target: string) => invoke<void>("db_cancel", { target }),
};

export function onDbEvent(
  cb: (target: string, event: DbEvent | null, error: string | null, done: boolean) => void,
): Promise<UnlistenFn> {
  return listen<{ target: string; event: DbEvent | null; error: string | null; done: boolean }>("db-event", (e) =>
    cb(e.payload.target, e.payload.event, e.payload.error, e.payload.done),
  );
}

export function onRunEvent(cb: (runId: string, event: RunEvent) => void): Promise<UnlistenFn> {
  return listen<{ run_id: string; event: RunEvent }>("run-event", (e) => cb(e.payload.run_id, e.payload.event));
}

export function onRunFinished(
  cb: (runId: string, status: RunStatus, message: string | null) => void,
): Promise<UnlistenFn> {
  return listen<{ run_id: string; status: RunStatus; message: string | null }>("run-finished", (e) =>
    cb(e.payload.run_id, e.payload.status, e.payload.message),
  );
}

export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return String(e);
}
