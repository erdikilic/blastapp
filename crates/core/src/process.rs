//! Run external commands with cancellation and stderr captured to a log file.

use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};

#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            bail!(Cancelled);
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("cancelled by user")]
pub struct Cancelled;

pub fn is_cancelled_error(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Cancelled>().is_some()
}

/// Runs `cmd`, appending its stderr to `log`. Kills the process if `cancel` fires.
pub fn run(mut cmd: Command, log: &Path, cancel: &CancelToken) -> Result<()> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let log_file = File::options()
        .create(true)
        .append(true)
        .open(log)
        .with_context(|| format!("opening log {}", log.display()))?;
    {
        use std::io::Write;
        let mut l = &log_file;
        let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
        writeln!(l, "$ {} {}", program, args.join(" "))?;
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log_file))
        .spawn()
        .with_context(|| format!("starting {program}"))?;
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            let tail = log_tail(log, 15);
            bail!("{program} failed ({status}).\n{tail}");
        }
        if cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            bail!(Cancelled);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn log_tail(log: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}
