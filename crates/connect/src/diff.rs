//! Minimal line diff (LCS) for showing what a config change does. Config files are small.

/// Unified-style lines: `  same`, `- removed`, `+ added`. Unchanged runs longer than `2 * context` are
/// collapsed to `  …`.
pub fn line_diff(old: &str, new: &str, context: usize) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (n, m) = (a.len(), b.len());
    // lcs[i][j] = LCS length of a[i..] and b[j..]
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut ops: Vec<(char, &str)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            ops.push((' ', a[i]));
            i += 1;
            j += 1;
        } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
            ops.push(('-', a[i]));
            i += 1;
        } else {
            ops.push(('+', b[j]));
            j += 1;
        }
    }
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, (c, _))| *c != ' ')
        .map(|(i, _)| i)
        .collect();
    let near = |idx: usize| changed.iter().any(|&c| c.abs_diff(idx) <= context);
    let mut out = String::new();
    let mut skipped = false;
    for (idx, (c, line)) in ops.iter().enumerate() {
        if *c == ' ' && !near(idx) {
            if !skipped {
                out.push_str("  …\n");
                skipped = true;
            }
            continue;
        }
        skipped = false;
        out.push(*c);
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::line_diff;

    #[test]
    fn shows_added_and_removed_lines() {
        let d = line_diff("a\nb\nc\n", "a\nx\nc\n", 1);
        assert_eq!(d, "  a\n- b\n+ x\n  c\n");
    }

    #[test]
    fn collapses_long_unchanged_runs() {
        let old = "1\n2\n3\n4\n5\n6\n";
        let new = "1\n2\n3\n4\n5\n6\n7\n";
        assert_eq!(line_diff(old, new, 1), "  …\n  6\n+ 7\n");
    }
}
