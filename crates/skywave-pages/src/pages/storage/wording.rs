//! What the page asks before sessions are lost for good.

use skywave_present::format::bytes;
use skywave_present::text::clean_line;

use super::selection::Listed;

/// Before the `picked` sessions are removed from this device; `left` of those
/// ticked can't be.
pub(super) fn remove_question(picked: &[&Listed], left: usize) -> String {
    let what = format!(
        "Remove {} from this device for good? They stay on the server and other devices.",
        count(picked.len())
    );
    let sessions = picked.iter().map(|(row, facts)| {
        let size = facts.device_bytes.map_or_else(|| row.size.clone(), bytes);
        format!("{} · {size}", clean_line(&row.label))
    });
    let rest = (left > 0)
        .then(|| format!("{left} selected can't be removed yet (not archived, or still busy)."));
    lines(what, sessions, rest)
}

/// Before the `picked` sessions are deleted on the server and every device;
/// `left` of those ticked can't be.
pub(super) fn delete_question(picked: &[&Listed], left: usize) -> String {
    let what = format!(
        "Delete {} on the server and every device? This can't be undone.",
        count(picked.len())
    );
    let sessions = picked
        .iter()
        .map(|(row, _)| format!("{} · {}", clean_line(&row.label), row.size));
    let rest = (left > 0).then(|| {
        format!(
            "{left} selected can't be deleted everywhere yet (not archived, busy, or a worktree \
             still on disk)."
        )
    });
    lines(what, sessions, rest)
}

fn lines(what: String, sessions: impl Iterator<Item = String>, rest: Option<String>) -> String {
    let all: Vec<String> = std::iter::once(what).chain(sessions).chain(rest).collect();
    all.join("\n")
}

fn count(n: usize) -> String {
    if n == 1 {
        "1 session".to_owned()
    } else {
        format!("{n} sessions")
    }
}
