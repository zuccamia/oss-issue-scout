use chrono::NaiveDate;
use std::path::Path;

use crate::payload;

// True if `top_url` was not among the accepts of the most recent earlier run.
// Looks back past missed days, and counts an earlier run today, so a same-day
// rerun doesn't re-post the same top. Call it before writing today's payload.
pub fn is_new_top(today: NaiveDate, top_url: &str) -> bool {
    is_new_top_in(Path::new("docs/data"), today, top_url)
}

fn is_new_top_in(dir: &Path, today: NaiveDate, top_url: &str) -> bool {
    match payload::load_latest_in(dir, today) {
        Ok(Some(p)) => !p.accepts.iter().any(|a| a.url == top_url),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::{AcceptEntry, Payload};
    use std::fs;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn write_accepts(dir: &Path, date: &str, urls: &[&str]) {
        let accepts = urls.iter().map(|u| AcceptEntry {
            url: u.to_string(),
            repo: "o/r".into(),
            number: 1,
            title: "t".into(),
            labels: vec![],
            updated_at: "2026-12-01T00:00:00Z".into(),
            comment_count: 0,
            has_comments: false,
            note: None,
        }).collect();
        let p = Payload { date: d(date), accepts, rejects: vec![] };
        fs::write(dir.join(format!("{date}.json")), serde_json::to_string(&p).unwrap()).unwrap();
    }

    #[test]
    fn same_top_as_yesterday_is_not_new() {
        let dir = tempfile::tempdir().unwrap();
        write_accepts(dir.path(), "2026-12-07", &["a", "b"]);
        assert!(!is_new_top_in(dir.path(), d("2026-12-08"), "b"));
    }

    #[test]
    fn top_missing_from_yesterday_is_new() {
        let dir = tempfile::tempdir().unwrap();
        write_accepts(dir.path(), "2026-12-07", &["a"]);
        assert!(is_new_top_in(dir.path(), d("2026-12-08"), "z"));
    }

    #[test]
    fn looks_back_past_a_missed_day() {
        let dir = tempfile::tempdir().unwrap();
        write_accepts(dir.path(), "2026-12-06", &["a"]);
        assert!(!is_new_top_in(dir.path(), d("2026-12-08"), "a"));
        assert!(is_new_top_in(dir.path(), d("2026-12-08"), "b"));
    }

    #[test]
    fn earlier_run_today_counts_as_previous() {
        let dir = tempfile::tempdir().unwrap();
        write_accepts(dir.path(), "2026-12-07", &["a"]);
        write_accepts(dir.path(), "2026-12-08", &["b"]);
        assert!(!is_new_top_in(dir.path(), d("2026-12-08"), "b"), "rerun with same top");
        assert!(is_new_top_in(dir.path(), d("2026-12-08"), "a"), "compares with today's run, not yesterday's");
    }

    #[test]
    fn no_earlier_payload_counts_as_new() {
        let dir = tempfile::tempdir().unwrap();
        write_accepts(dir.path(), "2026-12-09", &["a"]);
        assert!(is_new_top_in(dir.path(), d("2026-12-08"), "a"), "future files are ignored");
    }
}
