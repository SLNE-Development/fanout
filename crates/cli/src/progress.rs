//! Progress output on stderr. In a terminal: one line updated in place (`\r`), only when the percentage
//! changes. Piped or redirected (CI, agents, logs): a plain line every 10 % and at 100 % – before, every
//! chunk of a download wrote another `\r…` update (220 KB of "ffmpeg laden 0 %" for one install).
//! `--quiet` turns it off.

use std::collections::HashMap;
use std::io::{IsTerminal, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static QUIET: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// Percentage step between lines when stderr is not a terminal.
pub const PIPE_STEP: u64 = 10;

pub fn set_quiet(q: bool) {
    QUIET.store(q, Ordering::Relaxed);
}

/// Whether a new percentage is worth printing after `last` (`None` = nothing printed yet).
pub fn should_print(last: Option<u64>, pct: u64, tty: bool) -> bool {
    let pct = pct.min(100);
    match last {
        None => true,
        // A finished run with this label: a lower value starts a new one, more 100 % are repeats.
        Some(100) => pct < 100,
        Some(l) if pct <= l => false,
        Some(_) if tty => true,
        Some(l) => pct == 100 || pct / PIPE_STEP > l / PIPE_STEP,
    }
}

/// Reports `pct` (0..=100) for `label`; `extra` is appended (e.g. "(12,3 / 29,0 MB)").
pub fn report(label: &str, pct: u64, extra: &str) {
    if QUIET.load(Ordering::Relaxed) {
        return;
    }
    let pct = pct.min(100);
    let tty = std::io::stderr().is_terminal();
    {
        let mut guard = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        let last = map.get(label).copied();
        if !should_print(last, pct, tty) {
            return;
        }
        map.insert(label.to_owned(), pct);
    }
    let mut err = std::io::stderr();
    let extra = if extra.is_empty() {
        String::new()
    } else {
        format!(" {extra}")
    };
    if tty {
        let _ = write!(err, "\r{label} {pct:>3} %{extra}   ");
        if pct >= 100 {
            let _ = writeln!(err);
        }
    } else {
        let _ = writeln!(err, "{label} {pct} %{extra}");
    }
    let _ = err.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piped_output_is_sparse() {
        // A download reporting every 0.01 % prints 11 lines (0, 10, …, 100) instead of thousands.
        let mut last = None;
        let mut lines = 0;
        for i in 0..=10_000u64 {
            let pct = i / 100;
            if should_print(last, pct, false) {
                lines += 1;
                last = Some(pct);
            }
        }
        assert_eq!(lines, 11);
    }

    #[test]
    fn terminal_output_only_on_change() {
        assert!(should_print(None, 0, true));
        assert!(!should_print(Some(3), 3, true));
        assert!(should_print(Some(3), 4, true));
        // ffmpeg reports 100 % several times at the end of a render: printed once.
        assert!(!should_print(Some(100), 100, false));
        assert!(!should_print(Some(100), 100, true));
        assert!(should_print(Some(100), 0, false));
        assert!(should_print(Some(95), 100, false));
    }
}
