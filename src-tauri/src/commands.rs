//! Tauri commands. Errors are returned as display strings for the UI.

use std::fmt::Display;
use std::path::{Path, PathBuf};

use blastapp_core::config::AppConfig;
use blastapp_core::export::{self, ExportOptions, ExportSummary};
use blastapp_core::input::{self, Sample};
use blastapp_core::params::RunParams;
use blastapp_core::pipeline::{self, Event, RunSpec, RunState, RunStatus};
use blastapp_core::process::CancelToken;
use blastapp_core::report::{Overview, Report, ReportFilter, Sort, Table, View};
use blastapp_core::store::Store;
use blastapp_core::tools::{self, ToolStatus};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::{AppState, Job, JobProgress, ReportSession};

type CmdResult<T> = Result<T, String>;

fn err(e: impl Display) -> String {
    format!("{e:#}")
}

fn anyhow_err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[derive(Serialize)]
pub struct AppInfo {
    version: &'static str,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppConfig {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
pub fn save_settings(state: State<'_, AppState>, settings: AppConfig) -> CmdResult<()> {
    settings.save().map_err(anyhow_err)?;
    *state.config.lock().unwrap() = settings;
    Ok(())
}

#[tauri::command(async)]
pub fn tools_status() -> Vec<ToolStatus> {
    tools::status_all()
}

#[tauri::command(async)]
pub fn discover_samples(path: String) -> CmdResult<Vec<Sample>> {
    input::discover(Path::new(&path)).map_err(anyhow_err)
}

#[tauri::command]
pub fn default_params(state: State<'_, AppState>) -> RunParams {
    let cfg = state.config.lock().unwrap();
    let mut p = RunParams {
        threads: cfg.threads,
        taxdump_dir: cfg.taxdump_dir.clone(),
        ..Default::default()
    };
    p.blast.db = cfg.blast_db.clone().unwrap_or_default();
    p.blast.taxdb_dir = cfg.taxdb_dir.clone();
    p.host.index = cfg.host_index.clone();
    p.host.enabled = cfg.host_index.is_some();
    p
}

#[tauri::command(async)]
pub fn preflight(params: RunParams) -> Vec<String> {
    pipeline::preflight(&params)
}

fn runs_dir(state: &AppState) -> PathBuf {
    state.config.lock().unwrap().runs_dir()
}

fn run_dir(state: &AppState, run_id: &str) -> CmdResult<PathBuf> {
    if run_id.is_empty() || run_id.contains('/') || run_id.starts_with('.') {
        return Err(format!("invalid run id {run_id:?}"));
    }
    let dir = runs_dir(state).join(run_id);
    if !dir.join(pipeline::RUN_FILE).is_file() {
        return Err(format!("run {run_id} not found"));
    }
    Ok(dir)
}

fn run_id_of(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[derive(Clone, Serialize)]
struct RunEventPayload {
    run_id: String,
    event: Event,
}

#[derive(Clone, Serialize)]
struct RunFinishedPayload {
    run_id: String,
    status: RunStatus,
    message: Option<String>,
}

fn spawn_job(app: AppHandle, run: pipeline::Run) -> CmdResult<()> {
    let run_id = run_id_of(&run.dir);
    let cancel = CancelToken::new();
    {
        let state = app.state::<AppState>();
        let mut jobs = state.jobs.lock().unwrap();
        if jobs.contains_key(&run_id) {
            return Err("this run is already running".into());
        }
        state.reports.lock().unwrap().remove(&run_id);
        jobs.insert(
            run_id.clone(),
            Job {
                cancel: cancel.clone(),
                progress: JobProgress {
                    samples_total: run.spec.samples.len(),
                    ..Default::default()
                },
            },
        );
    }
    std::thread::spawn(move || {
        let on_event = |event: Event| {
            let state = app.state::<AppState>();
            if let Some(job) = state.jobs.lock().unwrap().get_mut(&run_id) {
                let p = &mut job.progress;
                match &event {
                    Event::Stage { sample, stage } => {
                        p.sample = sample.clone();
                        p.stage = Some(stage.label().to_string());
                        p.done = 0;
                        p.total = 0;
                    }
                    Event::Progress { done, total, .. } => {
                        p.done = *done;
                        p.total = *total;
                    }
                    Event::SampleDone { .. } => p.samples_done += 1,
                    Event::Warning { .. } | Event::Finished => {}
                }
            }
            let _ = app.emit(
                "run-event",
                RunEventPayload {
                    run_id: run_id.clone(),
                    event,
                },
            );
        };
        let result = pipeline::execute(&run, &cancel, &on_event);
        app.state::<AppState>().jobs.lock().unwrap().remove(&run_id);
        let state = pipeline::read_state(&run.dir);
        let _ = app.emit(
            "run-finished",
            RunFinishedPayload {
                run_id: run_id.clone(),
                status: state.as_ref().map_or(
                    if result.is_ok() {
                        RunStatus::Finished
                    } else {
                        RunStatus::Failed
                    },
                    |s| s.status,
                ),
                message: result.err().map(|e| format!("{e:#}")),
            },
        );
    });
    Ok(())
}

#[tauri::command]
pub fn start_run(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    samples: Vec<Sample>,
    params: RunParams,
) -> CmdResult<String> {
    let problems = pipeline::preflight(&params);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let dir = runs_dir(&state);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let name = if name.trim().is_empty() {
        "run".to_string()
    } else {
        name.trim().to_string()
    };
    let run = pipeline::create(&dir, &name, samples, params).map_err(anyhow_err)?;
    let id = run_id_of(&run.dir);
    spawn_job(app, run)?;
    Ok(id)
}

#[tauri::command]
pub fn resume_run(app: AppHandle, state: State<'_, AppState>, run_id: String) -> CmdResult<()> {
    let dir = run_dir(&state, &run_id)?;
    let run = pipeline::open(&dir).map_err(anyhow_err)?;
    spawn_job(app, run)
}

#[tauri::command]
pub fn cancel_run(state: State<'_, AppState>, run_id: String) {
    if let Some(job) = state.jobs.lock().unwrap().get(&run_id) {
        job.cancel.cancel();
    }
}

#[derive(Serialize)]
pub struct RunSummary {
    id: String,
    name: String,
    created: String,
    samples: usize,
    status: RunStatus,
    message: Option<String>,
    running: bool,
}

#[tauri::command]
pub fn list_runs(state: State<'_, AppState>) -> CmdResult<Vec<RunSummary>> {
    let dir = runs_dir(&state);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let jobs = state.jobs.lock().unwrap();
    let mut runs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(run) = pipeline::open(&path) else {
            continue;
        };
        let id = run_id_of(&path);
        let running = jobs.contains_key(&id);
        let st = pipeline::read_state(&path);
        runs.push(RunSummary {
            name: run.spec.name.clone(),
            created: run.spec.created.clone(),
            samples: run.spec.samples.len(),
            status: run_status(st.as_ref(), running),
            message: st.and_then(|s| s.message),
            running,
            id,
        });
    }
    runs.sort_by(|a, b| b.created.cmp(&a.created));
    Ok(runs)
}

/// A run marked running on disk without a live job was interrupted.
fn run_status(state: Option<&RunState>, running: bool) -> RunStatus {
    match (state.map(|s| s.status), running) {
        (_, true) => RunStatus::Running,
        (Some(RunStatus::Running), false) => RunStatus::Cancelled,
        (Some(s), false) => s,
        (None, false) => RunStatus::Created,
    }
}

#[derive(Serialize)]
pub struct RunDetail {
    id: String,
    spec: RunSpec,
    status: RunStatus,
    message: Option<String>,
    progress: Option<JobProgress>,
}

#[tauri::command]
pub fn get_run(state: State<'_, AppState>, run_id: String) -> CmdResult<RunDetail> {
    let dir = run_dir(&state, &run_id)?;
    let run = pipeline::open(&dir).map_err(anyhow_err)?;
    let progress = state
        .jobs
        .lock()
        .unwrap()
        .get(&run_id)
        .map(|j| j.progress.clone());
    let st = pipeline::read_state(&dir);
    Ok(RunDetail {
        id: run_id,
        spec: run.spec,
        status: run_status(st.as_ref(), progress.is_some()),
        message: st.and_then(|s| s.message),
        progress,
    })
}

#[tauri::command]
pub fn delete_run(state: State<'_, AppState>, run_id: String) -> CmdResult<()> {
    let dir = run_dir(&state, &run_id)?;
    if state.jobs.lock().unwrap().contains_key(&run_id) {
        return Err("stop the run before deleting it".into());
    }
    state.reports.lock().unwrap().remove(&run_id);
    std::fs::remove_dir_all(&dir).map_err(err)
}

#[derive(Serialize)]
pub struct ReportInfo {
    summary: u64,
    samples: u64,
    reads: u64,
    hits: u64,
    has_taxonomy: bool,
}

#[tauri::command(async)]
pub fn report_open(
    state: State<'_, AppState>,
    run_id: String,
    filter: ReportFilter,
) -> CmdResult<ReportInfo> {
    let dir = run_dir(&state, &run_id)?;
    if state.jobs.lock().unwrap().contains_key(&run_id) {
        return Err("results are available when the run has finished".into());
    }
    let mut reports = state.reports.lock().unwrap();
    // Close the previous session first: one connection per database file.
    reports.remove(&run_id);
    let store = Store::open(&dir.join(pipeline::DB_FILE)).map_err(anyhow_err)?;
    let report = Report::build(Box::new(store), filter).map_err(anyhow_err)?;
    let info = ReportInfo {
        summary: report.total(View::Summary).map_err(anyhow_err)?,
        samples: report.total(View::Samples).map_err(anyhow_err)?,
        reads: report.total(View::Reads).map_err(anyhow_err)?,
        hits: report.total(View::Hits).map_err(anyhow_err)?,
        has_taxonomy: report.store().has_taxonomy().map_err(anyhow_err)?,
    };
    reports.insert(run_id, ReportSession { report });
    Ok(info)
}

fn with_report<T>(
    state: &AppState,
    run_id: &str,
    f: impl FnOnce(&ReportSession) -> anyhow::Result<T>,
) -> CmdResult<T> {
    let reports = state.reports.lock().unwrap();
    let session = reports
        .get(run_id)
        .ok_or_else(|| "report is not open".to_string())?;
    f(session).map_err(anyhow_err)
}

#[tauri::command(async)]
pub fn report_page(
    state: State<'_, AppState>,
    run_id: String,
    view: View,
    sort: Option<Sort>,
    offset: u64,
    limit: u64,
) -> CmdResult<Table> {
    with_report(&state, &run_id, |s| {
        s.report.page(view, sort.as_ref(), offset, limit.min(5000))
    })
}

#[tauri::command(async)]
pub fn report_overview(state: State<'_, AppState>, run_id: String) -> CmdResult<Overview> {
    with_report(&state, &run_id, |s| s.report.overview(10))
}

#[tauri::command(async)]
pub fn export_xlsx(
    state: State<'_, AppState>,
    run_id: String,
    path: String,
    options: ExportOptions,
) -> CmdResult<ExportSummary> {
    let dir = run_dir(&state, &run_id)?;
    let spec = pipeline::open(&dir).map_err(anyhow_err)?.spec;
    with_report(&state, &run_id, |s| {
        let extra = run_extra(s);
        export::export_xlsx(&s.report, &spec, Path::new(&path), &options, &extra)
    })
}

/// Database and tool details for the Parameters sheet.
fn run_extra(s: &ReportSession) -> Vec<(String, String)> {
    let store = s.report.store();
    let mut extra = Vec::new();
    if let Ok(Some(info)) = store.meta("blast_db_info") {
        let first: Vec<&str> = info
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(4)
            .collect();
        extra.push((
            "BLAST database".into(),
            first.join(" | ").trim().to_string(),
        ));
    }
    if let Ok(Some(t)) = store.meta("tools")
        && let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&t)
    {
        for tool in list {
            let name = tool["name"].as_str().unwrap_or_default();
            let ver = tool["version"].as_str().unwrap_or_default();
            extra.push((format!("tool.{name}"), ver.to_string()));
        }
    }
    extra
}

#[tauri::command(async)]
pub fn export_tsv(
    state: State<'_, AppState>,
    run_id: String,
    view: View,
    path: String,
) -> CmdResult<u64> {
    with_report(&state, &run_id, |s| {
        let r = &s.report;
        let p = Path::new(&path);
        match view {
            View::Hits => export::export_tsv(r, &r.hits_sql(None, 0), p),
            View::Reads => export::export_tsv(r, &r.reads_sql(None, 0), p),
            View::Summary => {
                let t = r.summary_matrix()?;
                export::write_table_tsv(&t, p)?;
                Ok(t.rows.len() as u64)
            }
            View::Samples => {
                let t = r.samples()?;
                export::write_table_tsv(&t, p)?;
                Ok(t.rows.len() as u64)
            }
        }
    })
}

// Databases

use blastapp_core::config::ResourceKind;
use blastapp_core::dbmanager::{self, DbEvent, Import, Inventory, Target, UpdateCheck};

fn save_config(state: &AppState, f: impl FnOnce(&mut AppConfig)) -> CmdResult<AppConfig> {
    let mut cfg = state.config.lock().unwrap();
    f(&mut cfg);
    cfg.save().map_err(anyhow_err)?;
    Ok(cfg.clone())
}

#[tauri::command]
pub async fn db_inventory(state: State<'_, AppState>) -> CmdResult<Inventory> {
    let cfg = state.config.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || dbmanager::inventory(&cfg))
        .await
        .map_err(err)
}

#[tauri::command]
pub fn db_select(
    state: State<'_, AppState>,
    kind: ResourceKind,
    path: Option<String>,
) -> CmdResult<AppConfig> {
    save_config(&state, |c| c.select(kind, path.map(PathBuf::from)))
}

#[tauri::command]
pub fn db_import(state: State<'_, AppState>, path: String) -> CmdResult<Vec<Import>> {
    let mut cfg = state.config.lock().unwrap();
    let imported = dbmanager::import(&mut cfg, Path::new(&path)).map_err(anyhow_err)?;
    cfg.save().map_err(anyhow_err)?;
    Ok(imported)
}

#[tauri::command]
pub fn db_set_root(state: State<'_, AppState>, path: String) -> CmdResult<AppConfig> {
    save_config(&state, |c| {
        c.set_db_root(PathBuf::from(path));
        crate::state::auto_select(c);
    })
}

#[tauri::command]
pub fn db_find_roots() -> Vec<PathBuf> {
    blastapp_core::config::find_db_roots()
}

#[tauri::command]
pub async fn db_check_update(state: State<'_, AppState>, target: String) -> CmdResult<UpdateCheck> {
    let cfg = state.config.lock().unwrap().clone();
    let target: Target = target.parse().map_err(anyhow_err)?;
    tauri::async_runtime::spawn_blocking(move || {
        dbmanager::check_update(&cfg, &target, &CancelToken::new())
    })
    .await
    .map_err(err)?
    .map_err(anyhow_err)
}

#[derive(Clone, Serialize)]
struct DbEventPayload {
    target: String,
    event: Option<DbEvent>,
    error: Option<String>,
    done: bool,
}

#[tauri::command]
pub fn db_download(app: AppHandle, state: State<'_, AppState>, target: String) -> CmdResult<()> {
    let parsed: Target = target.parse().map_err(anyhow_err)?;
    let cancel = CancelToken::new();
    {
        let mut dl = state.downloads.lock().unwrap();
        if dl.contains_key(&target) {
            return Err("this download is already running".into());
        }
        dl.insert(target.clone(), cancel.clone());
    }
    let cfg = state.config.lock().unwrap().clone();
    std::thread::spawn(move || {
        let emit = |event: Option<DbEvent>, error: Option<String>, done: bool| {
            let _ = app.emit(
                "db-event",
                DbEventPayload {
                    target: target.clone(),
                    event,
                    error,
                    done,
                },
            );
        };
        let on_event = |e: DbEvent| emit(Some(e), None, false);
        let result = dbmanager::download(&cfg, &parsed, &cancel, &on_event);
        let state = app.state::<AppState>();
        state.downloads.lock().unwrap().remove(&target);
        match result {
            Ok(outcome) => {
                let mut c = state.config.lock().unwrap();
                if c.adopt_outcome(&outcome) {
                    let _ = c.save();
                }
                emit(None, None, true);
            }
            Err(e) => emit(None, Some(format!("{e:#}")), true),
        }
    });
    Ok(())
}

#[tauri::command]
pub fn db_cancel(state: State<'_, AppState>, target: String) {
    if let Some(c) = state.downloads.lock().unwrap().get(&target) {
        c.cancel();
    }
}
