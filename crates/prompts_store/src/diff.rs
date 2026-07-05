use crate::types::{DiffLine, DiffLineKind};

/// Simple line-oriented diff for version comparison.
pub fn diff_versions(old: &str, new: &str) -> Vec<DiffLine> {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let lcs = longest_common_subsequence(&old_lines, &new_lines);
    let mut result = Vec::new();
    let mut oi = 0usize;
    let mut ni = 0usize;
    let mut li = 0usize;

    while oi < old_lines.len() || ni < new_lines.len() {
        if li < lcs.len()
            && oi < old_lines.len()
            && ni < new_lines.len()
            && old_lines[oi] == lcs[li]
            && new_lines[ni] == lcs[li]
        {
            result.push(DiffLine {
                kind: DiffLineKind::Unchanged,
                text: lcs[li].to_string(),
                old_line: Some(oi + 1),
                new_line: Some(ni + 1),
            });
            oi += 1;
            ni += 1;
            li += 1;
        } else if ni < new_lines.len()
            && (li >= lcs.len() || new_lines[ni] != lcs[li])
            && (oi >= old_lines.len() || old_lines[oi] != new_lines[ni])
        {
            result.push(DiffLine {
                kind: DiffLineKind::Added,
                text: new_lines[ni].to_string(),
                old_line: None,
                new_line: Some(ni + 1),
            });
            ni += 1;
        } else if oi < old_lines.len() {
            result.push(DiffLine {
                kind: DiffLineKind::Removed,
                text: old_lines[oi].to_string(),
                old_line: Some(oi + 1),
                new_line: None,
            });
            oi += 1;
        } else {
            break;
        }
    }

    result
}

fn longest_common_subsequence(a: &[&str], b: &[&str]) -> Vec<String> {
    let n = a.len();
    let m = b.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in 1..=n {
        for j in 1..=m {
            if a[i - 1] == b[j - 1] {
                dp[i][j] = dp[i - 1][j - 1] + 1;
            } else {
                dp[i][j] = dp[i - 1][j].max(dp[i][j - 1]);
            }
        }
    }
    let mut seq = Vec::new();
    let mut i = n;
    let mut j = m;
    while i > 0 && j > 0 {
        if a[i - 1] == b[j - 1] {
            seq.push(a[i - 1].to_string());
            i -= 1;
            j -= 1;
        } else if dp[i - 1][j] >= dp[i][j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    seq.reverse();
    seq
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DiffLineKind;

    #[test]
    fn diff_matches_expected_hunks() {
        let old = "line one\nline two\nline three";
        let new = "line one\nline changed\nline three";
        let diff = diff_versions(old, new);
        assert!(diff
            .iter()
            .any(|l| l.kind == DiffLineKind::Removed && l.text == "line two"));
        assert!(diff
            .iter()
            .any(|l| l.kind == DiffLineKind::Added && l.text == "line changed"));
        assert!(diff
            .iter()
            .any(|l| l.kind == DiffLineKind::Unchanged && l.text == "line one"));
    }
}
