/**
 * Browser preview with example data, for design review outside the Tauri shell.
 * Loaded only by the Vite dev server when no Tauri runtime is present.
 * URL parameters: page=run|new|databases|settings, view=summary|samples|reads|hits,
 * step=0..3, run=<id>, theme=light|dark, lang=en|tr.
 */
import { mockIPC } from "@tauri-apps/api/mocks";
import type { Cell, RunParams, Table } from "./api";

export interface PreviewState {
  page?: string;
  view?: string;
  step?: number;
  run?: string;
}

const q = new URLSearchParams(location.search);
export const preview: PreviewState = {
  page: q.get("page") ?? undefined,
  view: q.get("view") ?? undefined,
  step: q.has("step") ? Number(q.get("step")) : undefined,
  run: q.get("run") ?? undefined,
};
(window as unknown as { __BLASTAPP_PREVIEW__: PreviewState }).__BLASTAPP_PREVIEW__ = preview;
if (q.get("theme")) localStorage.setItem("blastapp.theme", q.get("theme")!);
if (q.get("lang")) localStorage.setItem("blastapp.lang", q.get("lang")!);

const SAMPLES = ["barcode01", "barcode02", "barcode03", "barcode04", "barcode05", "barcode06"];
const TAXA: [string, string, string, number[]][] = [
  ["Staphylococcus aureus", "Staphylococcus", "Staphylococcaceae", [3354, 478, 590, 0, 0, 215]],
  ["Escherichia coli", "Escherichia", "Enterobacteriaceae", [0, 2826, 0, 0, 1436, 0]],
  ["Pseudomonas aeruginosa", "Pseudomonas", "Pseudomonadaceae", [974, 0, 0, 2290, 0, 94]],
  ["Klebsiella pneumoniae", "Klebsiella", "Enterobacteriaceae", [0, 0, 1855, 0, 1435, 0]],
  ["Enterococcus faecalis", "Enterococcus", "Enterococcaceae", [0, 239, 1264, 0, 0, 0]],
  ["Proteus mirabilis", "Proteus", "Morganellaceae", [0, 0, 0, 0, 738, 0]],
  ["Cutibacterium acnes", "Cutibacterium", "Propionibacteriaceae", [487, 0, 0, 193, 0, 0]],
];

const params: RunParams = {
  qc: { min_len: 200, max_len: null, min_mean_q: 0, max_reads: null, seed: 42 },
  host: { enabled: true, index: "/media/lab/ELE033/BlastApp-DB/deacon/panhuman-1_ont-dcs.k31w15.idx", abs_threshold: 2, rel_threshold: 0.01 },
  blast: {
    db: "/media/lab/ELE033/BlastApp-DB/blastdb/nt/nt",
    taxdb_dir: "/media/lab/ELE033/BlastApp-DB/taxonomy",
    task: "megablast",
    evalue: 1e-5,
    max_target_seqs: 10,
    max_hsps: 1,
    perc_identity: null,
    qcov_hsp_perc: null,
    word_size: null,
    batch_size: 500,
  },
  taxdump_dir: "/media/lab/ELE033/BlastApp-DB/taxonomy",
  threads: 0,
};

const sample = (name: string, n = 1) => ({
  name,
  files: Array.from({ length: n }, (_, i) => `/data/runs/2026-12-18/fastq_pass/${name}/FBA12345_pass_${name}_${i}.fastq.gz`),
  unclassified: name === "unclassified",
});

const RUNS = [
  { id: "r1", name: "Wound swabs, Dec 18", created: "2026-12-18T14:20:00+03:00", samples: 6, status: "finished", message: null, running: false },
  { id: "r2", name: "Sputum panel B", created: "2026-12-20T09:05:00+03:00", samples: 8, status: "running", message: null, running: true },
  { id: "r3", name: "Mock community 16S", created: "2026-12-12T11:40:00+03:00", samples: 2, status: "finished", message: null, running: false },
  { id: "r4", name: "Urine pilot", created: "2026-12-09T16:12:00+03:00", samples: 4, status: "failed", message: "blastn failed", running: false },
].sort((a, b) => b.created.localeCompare(a.created));

function summary(): Table {
  const columns = ["Species", "Total reads", "Hits", "Mean identity %", ...SAMPLES, "Domain", "Kingdom", "Phylum", "Class", "Order", "Family", "Genus"];
  const rows: Cell[][] = TAXA.map(([sp, genus, fam, per], i) => [
    sp,
    per.reduce((a, b) => a + b, 0),
    per.reduce((a, b) => a + b, 0) * 9 + 31 * i,
    98.4 - i * 0.3,
    ...per,
    "Bacteria",
    i % 3 === 0 ? "Bacillati" : "Pseudomonadati",
    i % 3 === 0 ? "Bacillota" : "Pseudomonadota",
    null,
    null,
    fam,
    genus,
  ]);
  rows.push(["Unassigned at species level", 1247, 9874, 93.4, 201, 188, 243, 96, 302, 217, null, null, null, null, null, null, null]);
  rows.push(["No hit", 2118, 0, null, 310, 212, 180, 402, 611, 403, null, null, null, null, null, null, null]);
  return { columns, rows };
}

function samplesTable(): Table {
  return {
    columns: ["Sample", "Files", "Status", "Reads in", "Bases in", "N50 in", "Reads after QC", "N50 after QC", "Host reads", "Host %", "Reads searched", "Reads with hit", "Classified %", "Error"],
    rows: SAMPLES.map((s, i) => {
      const inn = 7000 + i * 1311;
      const qc = Math.round(inn * 0.96);
      const host = Math.round(qc * (0.3 + 0.1 * i));
      const searched = qc - host;
      const hit = Math.round(searched * 0.92);
      return [s, 4, "Done", inn, inn * 3400, 5200 + i * 90, qc, 5300, host, +((100 * host) / qc).toFixed(2), searched, hit, +((100 * hit) / searched).toFixed(2), null];
    }),
  };
}

function readsTable(offset: number, limit: number): Table {
  const columns = ["Sample", "Read", "Length", "Mean Q", "Hits", "Best identity %", "Best query cov %", "Best E-value", "Best accession", "Best subject title", "Assigned taxid", "Assigned taxon", "Assigned rank", "Domain", "Phylum", "Family", "Genus", "Species"];
  const rows: Cell[][] = [];
  for (let i = offset; i < Math.min(offset + limit, 22860); i++) {
    const [sp, genus, fam] = TAXA[i % TAXA.length];
    rows.push([SAMPLES[i % 6], `3f${(i * 7919).toString(16).padStart(6, "0")}-a1c4-4e2b-9d7f-0c1e${(i * 31).toString(16).padStart(8, "0")}`, 1200 + ((i * 37) % 6000), 14 + (i % 9) / 2, 10, 96 + (i % 40) / 10, 98 + (i % 3), 0, `CP0${(40000 + i).toString()}.1`, `${sp} strain ${i % 90} chromosome, complete genome`, 1280 + i, sp, "species", "Bacteria", "Bacillota", fam, genus, sp]);
  }
  return { columns, rows };
}

function hitsTable(offset: number, limit: number): Table {
  const columns = ["Sample", "Read", "Hit #", "Accession", "Subject title", "Identity %", "Aln length", "Mismatches", "Gap opens", "Q start", "Q end", "S start", "S end", "E-value", "Bitscore", "Read length", "Subject length", "Query cov %", "HSP cov %", "Taxid", "Scientific name", "Domain", "Genus", "Species"];
  const rows: Cell[][] = [];
  for (let i = offset; i < Math.min(offset + limit, 211430); i++) {
    const [sp, genus] = TAXA[Math.floor(i / 10) % TAXA.length];
    rows.push([SAMPLES[Math.floor(i / 10) % 6], `3f${(Math.floor(i / 10) * 7919).toString(16).padStart(6, "0")}-a1c4`, (i % 10) + 1, `CP0${40000 + i}.1`, `${sp} strain ${i % 90} chromosome, complete genome`, 97.8 - (i % 10) * 0.2, 4200, 61, 12, 1, 4210, 100233, 104440, 0, 7400 - (i % 10) * 40, 4300, 2_900_000, 98, 98, 1280, sp, "Bacteria", genus, sp]);
  }
  return { columns, rows };
}

const inventory = {
  data_root: "/media/lab/ELE033/BlastApp-DB",
  free_bytes: 2.3e12,
  blast_dbs: [
    { name: "16S_ribosomal_RNA", prefix: "/media/lab/ELE033/BlastApp-DB/blastdb/16S_ribosomal_RNA/16S_ribosomal_RNA", origin: "managed", selected: false, title: "16S ribosomal RNA (Bacteria and Archaea type strains)", version: "2026-12-15T00:00:00", date: null, sequences: 27657, letters: 40064577, size_bytes: 18.4e6, has_taxdb: true, error: null },
    { name: "core_nt", prefix: "/media/lab/ELE033/BlastApp-DB/blastdb/core_nt/core_nt", origin: "managed", selected: false, title: "Core nucleotide BLAST database", version: "2026-12-12T00:00:00", date: null, sequences: 133840724, letters: 1113745853336, size_bytes: 325.5e9, has_taxdb: true, error: null },
    { name: "nt", prefix: "/media/lab/ELE033/BlastApp-DB/blastdb/nt/nt", origin: "managed", selected: true, title: "Nucleotide collection (nt)", version: "2026-12-14T00:00:00", date: null, sequences: 134192528, letters: 5101868467711, size_bytes: 1.31e12, has_taxdb: true, error: null },
  ],
  taxdb: [{ path: "/media/lab/ELE033/BlastApp-DB/taxonomy", origin: "managed", selected: true, version: null, released: null, size_bytes: 196e6, missing: [] }],
  taxdump: [{ path: "/media/lab/ELE033/BlastApp-DB/taxonomy", origin: "managed", selected: true, version: null, released: null, size_bytes: 636e6, missing: [] }],
  host_indexes: [{ name: "panhuman-1_ont-dcs.k31w15.idx", path: "/media/lab/ELE033/BlastApp-DB/deacon/panhuman-1_ont-dcs.k31w15.idx", origin: "managed", selected: true, exists: true, size_bytes: 3.28e9, version: null }],
  pending: [],
};

const config = {
  data_root: "/home/lab/BlastApp",
  db_root: "/media/lab/ELE033/BlastApp-DB",
  threads: 0,
  blast_db: inventory.blast_dbs[2].prefix,
  taxdump_dir: inventory.taxdump[0].path,
  taxdb_dir: inventory.taxdb[0].path,
  host_index: inventory.host_indexes[0].path,
};

function runDetail(id: string) {
  const r = RUNS.find((x) => x.id === id) ?? RUNS[0];
  const n = r.samples;
  return {
    id: r.id,
    spec: {
      name: r.name,
      created: r.created,
      app_version: "0.1.0",
      samples: Array.from({ length: n }, (_, i) => sample(`barcode${String(i + 1).padStart(2, "0")}`, 4)),
      params,
    },
    status: r.status,
    message: r.message,
    progress: r.running
      ? { sample: "barcode03", stage: "BLAST", done: 3120, total: 9800, samples_done: 2, samples_total: n }
      : null,
  };
}

mockIPC((cmd, args) => {
  const a = (args ?? {}) as Record<string, unknown>;
  switch (cmd) {
    case "plugin:event|listen":
      return Math.floor(Math.random() * 1e6);
    case "plugin:event|unlisten":
      return null;
    case "app_info":
      return { version: "0.1.0" };
    case "get_settings":
      return config;
    case "tools_status":
      return [
        { name: "blastn", path: "/usr/lib/blastapp/bin/blastn", version: "blastn: 2.17.0+", error: null },
        { name: "blastdbcmd", path: "/usr/lib/blastapp/bin/blastdbcmd", version: "blastdbcmd: 2.17.0+", error: null },
        { name: "makeblastdb", path: "/usr/lib/blastapp/bin/makeblastdb", version: "makeblastdb: 2.17.0+", error: null },
        { name: "deacon", path: "/usr/lib/blastapp/bin/deacon", version: "deacon 0.20.0", error: null },
      ];
    case "list_runs":
      return RUNS;
    case "get_run":
      return runDetail(String(a.runId));
    case "default_params":
      return params;
    case "preflight":
      return [];
    case "discover_samples":
      return [...SAMPLES.map((s) => sample(s, 4)), sample("unclassified", 2)];
    case "report_open":
      return { summary: TAXA.length + 2, samples: 6, reads: 22860, hits: 211430, has_taxonomy: true };
    case "report_overview":
      return {
        rank: "species",
        samples: samplesTable().rows.map((r) => ({ sample: r[0], status: "blasted", reads_in: r[3], bases_in: r[4], n50: r[5], reads_qc: r[6], reads_host: r[8], reads_searched: r[10], reads_classified: r[11] })),
        categories: [],
        composition: [],
        identity: [],
        taxa_count: 14,
        hits: 211430,
      };
    case "report_page": {
      const view = String(a.view);
      const off = Number(a.offset);
      const lim = Number(a.limit);
      if (view === "summary") return summary();
      if (view === "samples") return samplesTable();
      if (view === "reads") return readsTable(off, lim);
      return hitsTable(off, lim);
    }
    case "db_inventory":
      return new Promise((res) => setTimeout(() => res(inventory), 300));
    default:
      return null;
  }
});

if (!("__TAURI_INTERNALS__" in window) || !(window as unknown as { __TAURI_INTERNALS__: { metadata?: unknown } }).__TAURI_INTERNALS__.metadata) {
  (window as unknown as { __TAURI_INTERNALS__: Record<string, unknown> }).__TAURI_INTERNALS__.metadata = {
    currentWindow: { label: "main" },
    currentWebview: { windowLabel: "main", label: "main" },
  };
}
