//! Running ffmpeg/ffprobe as child processes with cancellation and progress parsing.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::Command;
pub use tokio_util::sync::CancellationToken;

use crate::error::{MediaError, Result};

/// Long-running stage a progress event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Download,
    Extract,
    Analyse,
    /// First loudnorm pass (measuring loudness of the mix).
    Measure,
    Render,
}

/// One progress event. `fraction` is in `0.0..=1.0` for the whole operation (not per stage).
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub stage: Stage,
    pub fraction: f64,
    /// Processed media time in milliseconds (render/analysis) or bytes (download), if known.
    pub done: Option<u64>,
    pub total: Option<u64>,
}

/// Progress callback. Cheap to clone; called from the tokio task that drives the operation.
pub type ProgressFn = Arc<dyn Fn(Progress) + Send + Sync>;

pub(crate) fn emit(progress: Option<&ProgressFn>, p: Progress) {
    if let Some(f) = progress {
        f(p);
    }
}

pub(crate) struct Output {
    pub stdout: Vec<u8>,
    pub stderr: String,
}

fn command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: no console window flashing up from the desktop app.
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn program_name(program: &Path) -> String {
    program
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.display().to_string())
}

pub(crate) fn stderr_tail(stderr: &str, lines: usize) -> String {
    let all: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

async fn read_all<R: AsyncRead + Unpin>(mut r: R) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = r.read_to_end(&mut buf).await;
    buf
}

/// Runs a program to completion, collecting stdout and stderr. Kills it when `cancel` fires.
pub(crate) async fn run<I, S>(
    program: &Path,
    args: I,
    cancel: Option<&CancellationToken>,
) -> Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut child = command(program).args(args).spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let out_task = tokio::spawn(read_all(stdout));
    let err_task = tokio::spawn(read_all(stderr));

    let status = wait_or_cancel(&mut child, cancel).await?;
    let stdout = out_task.await.unwrap_or_default();
    let stderr = String::from_utf8_lossy(&err_task.await.unwrap_or_default()).into_owned();
    if !status.success() {
        return Err(MediaError::ProcessFailed {
            program: program_name(program),
            code: status.code(),
            stderr_tail: stderr_tail(&stderr, 12),
        });
    }
    Ok(Output { stdout, stderr })
}

/// Runs ffmpeg with `-progress pipe:1` already among `args` and reports the processed output time
/// (microseconds) through `on_time`. Returns stderr on success.
pub(crate) async fn run_ffmpeg_progress<I, S, F>(
    program: &Path,
    args: I,
    cancel: Option<&CancellationToken>,
    mut on_time: F,
) -> Result<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
    F: FnMut(u64) + Send,
{
    let mut child = command(program).args(args).spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let err_task = tokio::spawn(read_all(stderr));

    let mut lines = BufReader::new(stdout).lines();
    let reader = async {
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(us) = parse_progress_line(&line) {
                on_time(us);
            }
        }
    };
    let cancelled = async {
        match cancel {
            Some(c) => c.cancelled().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = reader => {}
        _ = cancelled => {
            let _ = child.kill().await;
            return Err(MediaError::Cancelled);
        }
    }
    let status = wait_or_cancel(&mut child, cancel).await?;
    let stderr = String::from_utf8_lossy(&err_task.await.unwrap_or_default()).into_owned();
    if !status.success() {
        return Err(MediaError::ProcessFailed {
            program: program_name(program),
            code: status.code(),
            stderr_tail: stderr_tail(&stderr, 12),
        });
    }
    Ok(stderr)
}

async fn wait_or_cancel(
    child: &mut tokio::process::Child,
    cancel: Option<&CancellationToken>,
) -> Result<std::process::ExitStatus> {
    match cancel {
        Some(c) => tokio::select! {
            s = child.wait() => Ok(s?),
            _ = c.cancelled() => {
                let _ = child.kill().await;
                Err(MediaError::Cancelled)
            }
        },
        None => Ok(child.wait().await?),
    }
}

/// Parses one line of ffmpeg's `-progress` output; returns the output time in microseconds.
/// (`out_time_ms` is, despite its name, also in microseconds.)
pub(crate) fn parse_progress_line(line: &str) -> Option<u64> {
    let (key, value) = line.trim().split_once('=')?;
    match key {
        "out_time_us" | "out_time_ms" => value.trim().parse::<i64>().ok().map(|v| v.max(0) as u64),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress_line("out_time_us=1500000"), Some(1_500_000));
        assert_eq!(parse_progress_line("out_time_ms=20"), Some(20));
        assert_eq!(parse_progress_line("out_time_us=N/A"), None);
        assert_eq!(parse_progress_line("out_time_us=-5"), Some(0));
        assert_eq!(parse_progress_line("frame=12"), None);
    }

    #[test]
    fn tail() {
        assert_eq!(stderr_tail("a\nb\n\nc\n", 2), "b\nc");
    }
}
