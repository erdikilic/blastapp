//! Locate bundled external tools (blastn, blastdbcmd, makeblastdb, deacon).
//!
//! Search order: `$BLASTAPP_TOOLS_DIR`, `<exe>/../lib/blastapp/bin` (installed .deb),
//! `<exe dir>`, `packaging/vendor/bin` (development checkout), then `$PATH`.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Blastn,
    Blastdbcmd,
    Makeblastdb,
    Deacon,
}

impl Tool {
    pub fn bin_name(self) -> &'static str {
        match self {
            Tool::Blastn => "blastn",
            Tool::Blastdbcmd => "blastdbcmd",
            Tool::Makeblastdb => "makeblastdb",
            Tool::Deacon => "deacon",
        }
    }
}

fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(d) = std::env::var("BLASTAPP_TOOLS_DIR") {
        dirs.push(PathBuf::from(d));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        dirs.push(exe_dir.join("../lib/blastapp/bin"));
        dirs.push(exe_dir.to_path_buf());
        // Development checkout: nearest ancestor containing packaging/tools.toml.
        if let Some(root) = exe_dir
            .ancestors()
            .find(|d| d.join("packaging/tools.toml").is_file())
        {
            dirs.push(root.join("packaging/vendor/bin"));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs
}

pub fn find(tool: Tool) -> Result<PathBuf> {
    for dir in candidate_dirs() {
        let p = dir.join(tool.bin_name());
        if is_executable(&p) {
            return Ok(p.canonicalize().unwrap_or(p));
        }
    }
    bail!(
        "`{}` not found. Reinstall the app, or set BLASTAPP_TOOLS_DIR to the folder containing it.",
        tool.bin_name()
    )
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

pub fn version(tool: Tool) -> Result<String> {
    let bin = find(tool)?;
    let flag = if tool == Tool::Deacon {
        "--version"
    } else {
        "-version"
    };
    let out = Command::new(&bin)
        .arg(flag)
        .output()
        .with_context(|| format!("running {}", bin.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.lines().next().unwrap_or_default().trim().to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolStatus {
    pub name: &'static str,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub error: Option<String>,
}

pub fn status_all() -> Vec<ToolStatus> {
    [
        Tool::Blastn,
        Tool::Blastdbcmd,
        Tool::Makeblastdb,
        Tool::Deacon,
    ]
    .into_iter()
    .map(|t| match find(t) {
        Ok(path) => ToolStatus {
            name: t.bin_name(),
            version: version(t).ok(),
            path: Some(path),
            error: None,
        },
        Err(e) => ToolStatus {
            name: t.bin_name(),
            path: None,
            version: None,
            error: Some(e.to_string()),
        },
    })
    .collect()
}
