//! Myers line-diff computation and per-turn file change aggregation.

use serde::{Deserialize, Serialize};
use similar::{DiffOp, TextDiff};
use std::collections::HashMap;

const DIFF_CONTEXT_LINES: usize = 3;
const MAX_INLINED_GAP_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DiffLineKind {
    Context,
    Add,
    Del,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiffSegment {
    Hunk {
        lines: Vec<DiffLine>,
    },
    Gap {
        hidden_count: usize,
        start_old_line: usize,
        start_new_line: usize,
        lines: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileChangeEntry {
    pub path: String,
    pub action: String,
    pub added: usize,
    pub deleted: usize,
    pub segments: Vec<DiffSegment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TurnFileChanges {
    pub files: Vec<FileChangeEntry>,
    pub total_added: usize,
    pub total_deleted: usize,
}

/// Snapshot captured by a mutating file tool before/after writing to disk.
#[derive(Debug, Clone)]
pub struct FileSnapshotChange {
    pub path: String,
    pub action: String,
    pub before: Option<String>,
    pub after: String,
}

/// Tracks start-of-turn vs latest content per file so repeated edits in one turn collapse cleanly.
#[derive(Debug, Default)]
pub struct TurnDiffTracker {
    order: Vec<String>,
    files: HashMap<String, TrackedFile>,
}

#[derive(Debug, Clone)]
struct TrackedFile {
    action: String,
    original_before: Option<String>,
    latest_after: String,
}

impl TurnDiffTracker {
    pub fn record(&mut self, change: FileSnapshotChange) -> TurnFileChanges {
        if let Some(entry) = self.files.get_mut(&change.path) {
            entry.latest_after = change.after;
        } else {
            self.order.push(change.path.clone());
            self.files.insert(
                change.path,
                TrackedFile {
                    action: change.action,
                    original_before: change.before,
                    latest_after: change.after,
                },
            );
        }
        self.snapshot()
    }

    pub fn snapshot(&self) -> TurnFileChanges {
        let mut files = Vec::new();
        let mut total_added = 0usize;
        let mut total_deleted = 0usize;

        for path in &self.order {
            let Some(item) = self.files.get(path) else {
                continue;
            };
            let entry = compute_file_diff(
                path,
                &item.action,
                item.original_before.as_deref(),
                &item.latest_after,
            );
            if entry.added == 0 && entry.deleted == 0 && item.original_before.is_some() {
                continue;
            }
            total_added += entry.added;
            total_deleted += entry.deleted;
            files.push(entry);
        }

        TurnFileChanges {
            files,
            total_added,
            total_deleted,
        }
    }
}

/// Count `(added, deleted)` lines between optional `before` text and `after` text.
pub fn count_line_changes(before: Option<&str>, after: &str) -> (usize, usize) {
    let old_text = before.unwrap_or("");
    if old_text == after {
        return (0, 0);
    }
    let diff = TextDiff::from_lines(old_text, after);
    let mut added = 0usize;
    let mut deleted = 0usize;
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete { old_len, .. } => deleted += old_len,
            DiffOp::Insert { new_len, .. } => added += new_len,
            DiffOp::Replace {
                old_len, new_len, ..
            } => {
                deleted += old_len;
                added += new_len;
            }
        }
    }
    (added, deleted)
}

/// Build a full line-numbered diff with hunks and expandable unchanged gaps.
pub fn compute_file_diff(
    path: &str,
    action: &str,
    before: Option<&str>,
    after: &str,
) -> FileChangeEntry {
    let old_text = before.unwrap_or("");
    let diff = TextDiff::from_lines(old_text, after);
    let old_slices = diff.old_slices();
    let new_slices = diff.new_slices();

    let mut added = 0usize;
    let mut deleted = 0usize;
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete { old_len, .. } => deleted += old_len,
            DiffOp::Insert { new_len, .. } => added += new_len,
            DiffOp::Replace {
                old_len, new_len, ..
            } => {
                deleted += old_len;
                added += new_len;
            }
        }
    }

    let mut segments = Vec::new();
    let mut gap_budget = MAX_INLINED_GAP_BYTES;
    let mut cursor_old = 0usize;
    let mut cursor_new = 0usize;

    for group in diff.grouped_ops(DIFF_CONTEXT_LINES) {
        let Some((_group_old_start, group_new_start, group_old_end, group_new_end)) =
            group_bounds(&group)
        else {
            continue;
        };

        if group_new_start > cursor_new {
            segments.push(build_gap(
                &new_slices[cursor_new..group_new_start],
                cursor_old + 1,
                cursor_new + 1,
                &mut gap_budget,
            ));
        }

        let mut lines = Vec::new();
        for op in group {
            match op {
                DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } => {
                    for offset in 0..len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Context,
                            old_line: Some(old_index + offset + 1),
                            new_line: Some(new_index + offset + 1),
                            text: strip_line_ending(new_slices[new_index + offset]),
                        });
                    }
                }
                DiffOp::Delete {
                    old_index, old_len, ..
                } => {
                    for offset in 0..old_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Del,
                            old_line: Some(old_index + offset + 1),
                            new_line: None,
                            text: strip_line_ending(old_slices[old_index + offset]),
                        });
                    }
                }
                DiffOp::Insert {
                    new_index, new_len, ..
                } => {
                    for offset in 0..new_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Add,
                            old_line: None,
                            new_line: Some(new_index + offset + 1),
                            text: strip_line_ending(new_slices[new_index + offset]),
                        });
                    }
                }
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                } => {
                    for offset in 0..old_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Del,
                            old_line: Some(old_index + offset + 1),
                            new_line: None,
                            text: strip_line_ending(old_slices[old_index + offset]),
                        });
                    }
                    for offset in 0..new_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Add,
                            old_line: None,
                            new_line: Some(new_index + offset + 1),
                            text: strip_line_ending(new_slices[new_index + offset]),
                        });
                    }
                }
            }
        }

        segments.push(DiffSegment::Hunk { lines });
        cursor_old = group_old_end;
        cursor_new = group_new_end;
    }

    if cursor_new < new_slices.len() {
        segments.push(build_gap(
            &new_slices[cursor_new..],
            cursor_old + 1,
            cursor_new + 1,
            &mut gap_budget,
        ));
    }

    FileChangeEntry {
        path: path.to_string(),
        action: action.to_string(),
        added,
        deleted,
        segments,
    }
}

fn build_gap(
    slice: &[&str],
    start_old_line: usize,
    start_new_line: usize,
    budget: &mut usize,
) -> DiffSegment {
    let hidden_count = slice.len();
    let mut lines = Vec::new();
    let mut truncated = false;
    for raw in slice {
        let clean = strip_line_ending(raw);
        let cost = clean.len() + 1;
        if cost > *budget {
            truncated = true;
            break;
        }
        *budget -= cost;
        lines.push(clean);
    }
    DiffSegment::Gap {
        hidden_count,
        start_old_line,
        start_new_line,
        lines,
        truncated,
    }
}

fn group_bounds(ops: &[DiffOp]) -> Option<(usize, usize, usize, usize)> {
    let first = ops.first()?;
    let last = ops.last()?;
    let (old_start, new_start) = op_start(first);
    let (old_end, new_end) = op_end(last);
    Some((old_start, new_start, old_end, new_end))
}

fn op_start(op: &DiffOp) -> (usize, usize) {
    match *op {
        DiffOp::Equal {
            old_index,
            new_index,
            ..
        }
        | DiffOp::Delete {
            old_index,
            new_index,
            ..
        }
        | DiffOp::Insert {
            old_index,
            new_index,
            ..
        }
        | DiffOp::Replace {
            old_index,
            new_index,
            ..
        } => (old_index, new_index),
    }
}

fn op_end(op: &DiffOp) -> (usize, usize) {
    match *op {
        DiffOp::Equal {
            old_index,
            new_index,
            len,
        } => (old_index + len, new_index + len),
        DiffOp::Delete {
            old_index,
            old_len,
            new_index,
        } => (old_index + old_len, new_index),
        DiffOp::Insert {
            old_index,
            new_index,
            new_len,
        } => (old_index, new_index + new_len),
        DiffOp::Replace {
            old_index,
            old_len,
            new_index,
            new_len,
        } => (old_index + old_len, new_index + new_len),
    }
}

fn strip_line_ending(raw: &str) -> String {
    raw.trim_end_matches(&['\r', '\n'][..]).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_hunks_gaps_and_line_counts() {
        let before = (1..=14)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let mut after_lines: Vec<String> = (1..=14).map(|n| format!("line {n}")).collect();
        after_lines[1] = "line 2 edited".to_string();
        after_lines.insert(13, "line 13.5 added".to_string());
        let after = after_lines.join("\n") + "\n";

        let entry = compute_file_diff("src/demo.rs", "edited", Some(&before), &after);
        assert_eq!(entry.added, 2);
        assert_eq!(entry.deleted, 1);

        let gap_counts: Vec<usize> = entry
            .segments
            .iter()
            .filter_map(|s| match s {
                DiffSegment::Gap { hidden_count, .. } => Some(*hidden_count),
                _ => None,
            })
            .collect();
        assert_eq!(gap_counts, vec![5]);
    }

    #[test]
    fn tracker_combines_multiple_edits_per_file() {
        let mut tracker = TurnDiffTracker::default();
        let snap1 = tracker.record(FileSnapshotChange {
            path: "a.txt".to_string(),
            action: "edited".to_string(),
            before: Some("one\ntwo\nthree\n".to_string()),
            after: "one\nTWO\nthree\n".to_string(),
        });
        assert_eq!(snap1.total_added, 1);
        assert_eq!(snap1.total_deleted, 1);

        let snap2 = tracker.record(FileSnapshotChange {
            path: "a.txt".to_string(),
            action: "edited".to_string(),
            before: Some("one\nTWO\nthree\n".to_string()),
            after: "one\nTWO\nthree\nfour\n".to_string(),
        });
        assert_eq!(snap2.files.len(), 1);
        assert_eq!(snap2.total_added, 2);
        assert_eq!(snap2.total_deleted, 1);
    }
}
