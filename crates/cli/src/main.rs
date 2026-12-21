//! Command-line front-end for BlastApp.

use std::path::PathBuf;

use anyhow::{Result, bail};
use blastapp_core::config::{self, AppConfig};
use blastapp_core::dbmanager::{self, DbEvent, InstallStatus, Target, human_bytes};
use blastapp_core::export::{self, ExportOptions};
use blastapp_core::params::{BlastParams, BlastTask, HostParams, QcParams, RunParams};
use blastapp_core::pipeline::{self, Event};
use blastapp_core::process::CancelToken;
use blastapp_core::report::{Cell, Report, ReportFilter, Table};
use blastapp_core::taxonomy::Rank;
use blastapp_core::{input, tools};
use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    name = "blastapp-cli",
    version,
    about = "Local BLAST runner for ONT reads"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show bundled tool locations and versions.
    Tools,
    /// List samples found in a folder or file.
    Discover { path: PathBuf },
    /// Create and execute a run.
    Run(RunArgs),
    /// Resume an interrupted run.
    Resume { run_dir: PathBuf },
    /// Build a report from a finished run and export it.
    Report(ReportArgs),
    /// Manage BLAST databases, taxonomy and host indexes.
    Db(DbArgs),
}

#[derive(Args)]
struct DbArgs {
    /// Configuration file (default: ~/.config/blastapp/config.json).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: DbCommand,
}

#[derive(Subcommand)]
enum DbCommand {
    /// Show installed and imported databases.
    Status {
        /// Print the inventory as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show or change settings (data root, threads, parallel downloads).
    Config {
        #[arg(long)]
        data_root: Option<PathBuf>,
        #[arg(long)]
        threads: Option<usize>,
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Download, or update when installed: nt, core_nt (any NCBI nucleotide database),
    /// taxdb, taxdump, panhuman, panmouse.
    Download {
        name: String,
        /// Parallel downloads.
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Update an installed database when a newer release is available.
    Update {
        name: String,
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Compare the installed version with the remote one.
    CheckUpdate { name: String },
    /// Register an existing BLAST database, taxonomy folder or deacon index for use in place.
    Import { path: PathBuf },
    /// Build a deacon host index from a FASTA file.
    BuildHostIndex { fasta: PathBuf, name: String },
    /// Delete a partial download.
    Discard { name: String },
}

#[derive(Clone, Copy, ValueEnum)]
enum TaskArg {
    Megablast,
    DcMegablast,
    Blastn,
}

#[derive(Args)]
struct RunArgs {
    /// ONT output folder (fastq_pass, barcode folders) or a FASTQ file.
    #[arg(short, long)]
    input: PathBuf,
    /// Folder where run folders are created.
    #[arg(long, default_value = "runs")]
    runs_dir: PathBuf,
    #[arg(long, default_value = "run")]
    name: String,
    /// BLAST database path prefix, e.g. /data/blastdb/nt/nt
    #[arg(long)]
    db: PathBuf,
    /// Folder with taxdb.btd/.bti. Defaults to the database folder.
    #[arg(long)]
    taxdb: Option<PathBuf>,
    /// NCBI taxdump folder (nodes.dmp, names.dmp).
    #[arg(long)]
    taxdump: PathBuf,
    /// deacon host index. Omit together with --no-host to skip depletion.
    #[arg(long)]
    host_index: Option<PathBuf>,
    #[arg(long)]
    no_host: bool,
    #[arg(long, default_value_t = 2)]
    host_abs: u32,
    #[arg(long, default_value_t = 0.01)]
    host_rel: f64,
    #[arg(long, default_value_t = 200)]
    min_len: u32,
    #[arg(long)]
    max_len: Option<u32>,
    #[arg(long, default_value_t = 0.0)]
    min_q: f32,
    /// Keep at most this many non-host reads per sample.
    #[arg(long)]
    max_reads: Option<u64>,
    #[arg(long, value_enum, default_value = "megablast")]
    task: TaskArg,
    #[arg(long, default_value_t = 1e-5)]
    evalue: f64,
    #[arg(long, default_value_t = 10)]
    max_target_seqs: u32,
    #[arg(long, default_value_t = 500)]
    batch_size: usize,
    /// 0 = all cores.
    #[arg(short, long, default_value_t = 0)]
    threads: usize,
    /// Include the ONT `unclassified` bin.
    #[arg(long)]
    include_unclassified: bool,
}

#[derive(Args)]
struct ReportArgs {
    run_dir: PathBuf,
    #[arg(long, default_value_t = ReportFilter::default().min_pident)]
    min_pident: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_qcov)]
    min_qcov: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_aln_len)]
    min_aln_len: u32,
    #[arg(long, default_value_t = ReportFilter::default().max_evalue)]
    max_evalue: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_bitscore)]
    min_bitscore: f64,
    #[arg(long, default_value_t = ReportFilter::default().top_n)]
    top_n: u32,
    #[arg(long, default_value_t = ReportFilter::default().lca_top_percent)]
    lca_top_percent: f64,
    #[arg(long, default_value_t = ReportFilter::default().min_reads)]
    min_reads: u32,
    /// domain, kingdom, phylum, class, order, family, genus or species.
    #[arg(long, default_value = "species")]
    rank: String,
    #[arg(long)]
    xlsx: Option<PathBuf>,
    /// Write filtered hits to TSV (no row limit).
    #[arg(long)]
    hits_tsv: Option<PathBuf>,
    #[arg(long)]
    no_hits_sheet: bool,
    #[arg(long)]
    no_reads_sheet: bool,
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Tools => {
            for t in tools::status_all() {
                match (t.path, t.version) {
                    (Some(p), v) => println!(
                        "{:<12} {:<20} {}",
                        t.name,
                        v.unwrap_or_default(),
                        p.display()
                    ),
                    (None, _) => {
                        println!("{:<12} missing: {}", t.name, t.error.unwrap_or_default())
                    }
                }
            }
        }
        Command::Discover { path } => {
            for s in input::discover(&path)? {
                let flag = if s.unclassified {
                    " (unclassified)"
                } else {
                    ""
                };
                println!("{}{}\t{} file(s)", s.name, flag, s.files.len());
            }
        }
        Command::Run(a) => {
            let mut samples = input::discover(&a.input)?;
            if !a.include_unclassified {
                samples.retain(|s| !s.unclassified);
            }
            let params = RunParams {
                threads: a.threads,
                taxdump_dir: Some(a.taxdump),
                qc: QcParams {
                    min_len: a.min_len,
                    max_len: a.max_len,
                    min_mean_q: a.min_q,
                    max_reads: a.max_reads,
                    ..Default::default()
                },
                host: HostParams {
                    enabled: !a.no_host,
                    index: a.host_index,
                    abs_threshold: a.host_abs,
                    rel_threshold: a.host_rel,
                },
                blast: BlastParams {
                    db: a.db,
                    taxdb_dir: a.taxdb,
                    task: match a.task {
                        TaskArg::Megablast => BlastTask::Megablast,
                        TaskArg::DcMegablast => BlastTask::DcMegablast,
                        TaskArg::Blastn => BlastTask::Blastn,
                    },
                    evalue: a.evalue,
                    max_target_seqs: a.max_target_seqs,
                    batch_size: a.batch_size,
                    ..Default::default()
                },
            };

            let problems = pipeline::preflight(&params);
            if !problems.is_empty() {
                bail!("cannot start run:\n- {}", problems.join("\n- "));
            }
            std::fs::create_dir_all(&a.runs_dir)?;
            let run = pipeline::create(&a.runs_dir, &a.name, samples, params)?;
            println!("run folder: {}", run.dir.display());
            pipeline::execute(&run, &CancelToken::new(), &print_event)?;
        }
        Command::Resume { run_dir } => {
            let run = pipeline::open(&run_dir)?;
            pipeline::execute(&run, &CancelToken::new(), &print_event)?;
        }
        Command::Report(a) => report(a)?,
        Command::Db(a) => db(a)?,
    }
    Ok(())
}

fn print_event(e: Event) {
    match e {
        Event::Stage { sample, stage } => match sample {
            Some(s) => eprintln!("[{s}] {}", stage.label()),
            None => eprintln!("{}", stage.label()),
        },
        Event::Progress {
            sample,
            done,
            total,
        } => {
            eprintln!("[{sample}] BLAST {done}/{total} reads");
        }
        Event::SampleDone { sample, error } => match error {
            None => eprintln!("[{sample}] done"),
            Some(err) => eprintln!("[{sample}] FAILED: {err}"),
        },
        Event::Warning { message } => eprintln!("warning: {message}"),
        Event::Finished => eprintln!("run finished"),
    }
}

fn report(a: ReportArgs) -> Result<()> {
    let Some(rank) = Rank::parse(&a.rank) else {
        bail!("unknown rank {:?}", a.rank);
    };
    let run = pipeline::open(&a.run_dir)?;
    let store = run.open_store()?;
    let filter = ReportFilter {
        min_pident: a.min_pident,
        min_qcov: a.min_qcov,
        min_aln_len: a.min_aln_len,
        max_evalue: a.max_evalue,
        min_bitscore: a.min_bitscore,
        top_n: a.top_n,
        lca_top_percent: a.lca_top_percent,
        min_reads: a.min_reads,
        rank,
    };
    let report = Report::build(&store, filter)?;
    print_table(&report.samples()?);
    println!();
    print_table(&report.summary_matrix()?);

    if let Some(path) = &a.xlsx {
        let opts = ExportOptions {
            include_hits: !a.no_hits_sheet,
            include_reads: !a.no_reads_sheet,
        };
        let s = export::export_xlsx(&report, &run.spec, path, &opts, &[])?;
        println!("\nwrote {} ({})", path.display(), s.sheets.join(", "));
        for v in s.split {
            println!("note: {v} exceeded the Excel row limit and was split over several sheets");
        }
    }
    if let Some(path) = &a.hits_tsv {
        let n = export::export_tsv(&report, &report.hits_sql(None, 0), path)?;
        println!("wrote {} ({n} hits)", path.display());
    }
    Ok(())
}

fn print_table(t: &Table) {
    let fmt = |c: &Cell| match c {
        Cell::Null => String::new(),
        Cell::Int(i) => i.to_string(),
        Cell::Float(f) => format!("{f:.2}"),
        Cell::Text(s) => s.clone(),
    };
    println!("{}", t.columns.join("\t"));
    for r in &t.rows {
        println!("{}", r.iter().map(fmt).collect::<Vec<_>>().join("\t"));
    }
}

fn db(a: DbArgs) -> Result<()> {
    let config_path = a.config.unwrap_or_else(config::config_path);
    let mut cfg = AppConfig::load_from(&config_path)?;
    let cancel = CancelToken::new();
    let is_update = matches!(a.command, DbCommand::Update { .. });
    match a.command {
        DbCommand::Status { json } => {
            let inv = dbmanager::inventory(&cfg);
            if json {
                println!("{}", serde_json::to_string_pretty(&inv)?);
            } else {
                print_inventory(&inv);
            }
        }
        DbCommand::Config {
            data_root,
            threads,
            jobs,
        } => {
            let changed = data_root.is_some() || threads.is_some() || jobs.is_some();
            if let Some(d) = data_root {
                cfg.data_root = std::path::absolute(d)?;
            }
            if let Some(t) = threads {
                cfg.threads = t;
            }
            if let Some(j) = jobs {
                cfg.download_jobs = j.max(1);
            }
            if changed {
                cfg.save_to(&config_path)?;
            }
            println!("config: {}", config_path.display());
            println!("{}", serde_json::to_string_pretty(&cfg)?);
        }
        DbCommand::Download { name, jobs } | DbCommand::Update { name, jobs } => {
            let target: Target = name.parse()?;
            if let Some(j) = jobs {
                cfg.download_jobs = j.max(1);
            }
            let printer = ProgressPrinter::default();
            let on = |e: DbEvent| printer.event(e);
            let outcome = if is_update {
                dbmanager::update(&cfg, &target, &cancel, &on)?
            } else {
                dbmanager::download(&cfg, &target, &cancel, &on)?
            };
            printer.finish();
            match outcome.status {
                InstallStatus::UpToDate => println!("{target} is up to date ({})", outcome.version),
                InstallStatus::Installed => println!("installed {target} ({})", outcome.version),
                InstallStatus::Updated => println!(
                    "updated {target}: {} -> {}",
                    outcome.previous_version.as_deref().unwrap_or("?"),
                    outcome.version
                ),
            }
            println!("path: {}", outcome.path.display());
            // Reload so settings changed meanwhile are kept.
            let mut saved = AppConfig::load_from(&config_path)?;
            if saved.adopt_outcome(&outcome) {
                saved.save_to(&config_path)?;
                println!("selected as default {:?}", outcome.kind);
            }
        }
        DbCommand::CheckUpdate { name } => {
            let target: Target = name.parse()?;
            let c = dbmanager::check_update(&cfg, &target, &cancel)?;
            println!(
                "{}: installed {}, available {}{}",
                c.target,
                c.installed.as_deref().unwrap_or("none"),
                c.available,
                if c.update_available {
                    " (update available)"
                } else {
                    ""
                }
            );
        }
        DbCommand::Import { path } => {
            let found = dbmanager::import(&mut cfg, &path)?;
            cfg.save_to(&config_path)?;
            for i in found {
                println!(
                    "{:<10} {}{}",
                    kind_label(i.kind),
                    i.path.display(),
                    if i.selected { " (selected)" } else { "" }
                );
            }
        }
        DbCommand::BuildHostIndex { fasta, name } => {
            let printer = ProgressPrinter::default();
            let on = |e: DbEvent| printer.event(e);
            let outcome = dbmanager::build_host_index(&cfg, &fasta, &name, &cancel, &on)?;
            printer.finish();
            println!("built {}", outcome.path.display());
            let mut saved = AppConfig::load_from(&config_path)?;
            if saved.adopt_outcome(&outcome) {
                saved.save_to(&config_path)?;
            }
        }
        DbCommand::Discard { name } => {
            dbmanager::discard_partial(&cfg, &name.parse()?)?;
            println!("removed partial download of {name}");
        }
    }
    Ok(())
}

fn kind_label(k: config::ResourceKind) -> &'static str {
    match k {
        config::ResourceKind::BlastDb => "blast-db",
        config::ResourceKind::Taxdb => "taxdb",
        config::ResourceKind::Taxdump => "taxdump",
        config::ResourceKind::HostIndex => "host-index",
    }
}

fn print_inventory(inv: &dbmanager::Inventory) {
    let mark = |s: bool| if s { "*" } else { " " };
    let origin = |o: dbmanager::Origin| match o {
        dbmanager::Origin::Managed => "managed",
        dbmanager::Origin::Imported => "imported",
    };
    println!(
        "data root: {} ({} free)",
        inv.data_root.display(),
        inv.free_bytes
            .map(human_bytes)
            .unwrap_or_else(|| "?".into())
    );
    println!("\nBLAST databases:");
    if inv.blast_dbs.is_empty() {
        println!("  none");
    }
    for d in &inv.blast_dbs {
        println!(
            " {}{:<16} {:<8} {:>10} {:>14} seqs  {}  {}{}",
            mark(d.selected),
            d.name,
            origin(d.origin),
            human_bytes(d.size_bytes),
            d.sequences
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".into()),
            d.version.as_deref().or(d.date.as_deref()).unwrap_or(""),
            d.prefix.display(),
            d.error
                .as_deref()
                .map(|e| format!("\n    error: {}", e.lines().next().unwrap_or(e)))
                .unwrap_or_default()
        );
    }
    for (title, list) in [("taxdb", &inv.taxdb), ("taxdump", &inv.taxdump)] {
        println!("\n{title}:");
        if list.is_empty() {
            println!("  none");
        }
        for t in list {
            println!(
                " {}{:<8} {:>10}  {}{}",
                mark(t.selected),
                origin(t.origin),
                human_bytes(t.size_bytes),
                t.path.display(),
                if t.missing.is_empty() {
                    String::new()
                } else {
                    format!("  (missing {})", t.missing.join(", "))
                }
            );
        }
    }
    println!("\nHost indexes:");
    if inv.host_indexes.is_empty() {
        println!("  none");
    }
    for h in &inv.host_indexes {
        println!(
            " {}{:<28} {:<8} {:>10}  {}{}",
            mark(h.selected),
            h.name,
            origin(h.origin),
            human_bytes(h.size_bytes),
            h.path.display(),
            if h.exists { "" } else { "  (missing)" }
        );
    }
    if !inv.pending.is_empty() {
        println!("\nPartial downloads (resume with `db download <name>`):");
        for p in &inv.pending {
            println!(
                "  {:<16} {:>10}  {}",
                p.target,
                human_bytes(p.bytes_on_disk),
                p.path.display()
            );
        }
    }
    println!("\n* = selected for new runs");
}

/// Prints download events on one updating line (terminal) or periodically (log).
#[derive(Default)]
struct ProgressPrinter {
    state: std::sync::Mutex<PrinterState>,
}

#[derive(Default)]
struct PrinterState {
    open_line: bool,
    last: Option<std::time::Instant>,
}

impl ProgressPrinter {
    fn event(&self, e: DbEvent) {
        use std::io::{IsTerminal, Write};
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let tty = std::io::stderr().is_terminal();
        let line = |st: &mut PrinterState, text: String| {
            if st.open_line {
                eprintln!();
                st.open_line = false;
            }
            eprintln!("{text}");
        };
        match e {
            DbEvent::Phase { target, phase } => {
                line(&mut st, format!("[{target}] {}", phase.label()))
            }
            DbEvent::Message { target, message } => line(&mut st, format!("[{target}] {message}")),
            DbEvent::Warning { target, message } => {
                line(&mut st, format!("[{target}] warning: {message}"))
            }
            DbEvent::Finished { .. } => {}
            DbEvent::Progress {
                target,
                bytes_done,
                bytes_total,
                files_done,
                files_total,
            } => {
                let pct = if bytes_total > 0 {
                    bytes_done as f64 * 100.0 / bytes_total as f64
                } else {
                    0.0
                };
                let text = format!(
                    "[{target}] {} / {} ({pct:.1}%), {files_done}/{files_total} files",
                    human_bytes(bytes_done),
                    human_bytes(bytes_total)
                );
                if tty {
                    eprint!("\r{text}\x1b[K");
                    let _ = std::io::stderr().flush();
                    st.open_line = true;
                } else if st
                    .last
                    .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(10))
                    || files_done == files_total
                {
                    st.last = Some(std::time::Instant::now());
                    eprintln!("{text}");
                }
            }
        }
    }

    fn finish(&self) {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if st.open_line {
            eprintln!();
            st.open_line = false;
        }
    }
}
