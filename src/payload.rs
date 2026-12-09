use anyhow::Result;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::grade::Verdict;

const DATA_DIR: &str = "docs/data";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptEntry {
    pub url: String,
    pub repo: String,
    pub number: u32,
    pub title: String,
    pub labels: Vec<String>,
    pub updated_at: String,
    pub comment_count: u32,
    pub has_comments: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RejectRef {
    pub url: String,
    pub updated_at: String,
    #[serde(default)]
    pub failed_checks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Payload {
    pub date: NaiveDate,
    pub accepts: Vec<AcceptEntry>,
    #[serde(default)]
    pub rejects: Vec<RejectRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DateSummary {
    pub date: NaiveDate,
    pub accept_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub dates: Vec<DateSummary>,
}

// Enriched card fields per URL, gathered by scout from GitHub API responses.
#[derive(Clone)]
pub struct IssueMeta {
    pub repo: String,
    pub number: u32,
    pub title: String,
    pub labels: Vec<String>,
    pub updated_at: String,
    pub comment_count: u32,
    pub has_comments: bool,
}

fn failed_check_names(checks: &[serde_json::Value]) -> Vec<String> {
    checks.iter()
        .filter_map(|c| {
            let obj = c.as_object()?;
            let grade = obj.get("grade")?.as_str()?;
            if grade.eq_ignore_ascii_case("pass") { return None; }
            obj.get("name")?.as_str().map(String::from)
        })
        .collect()
}

pub fn build(
    date: NaiveDate,
    verdicts: &[Verdict],
    meta: &HashMap<String, IssueMeta>,
) -> Payload {
    let mut accepts: Vec<AcceptEntry> = verdicts
        .iter()
        .filter(|v| v.verdict.eq_ignore_ascii_case("accept"))
        .filter_map(|v| meta.get(&v.item).map(|m| AcceptEntry {
            url: v.item.clone(),
            repo: m.repo.clone(),
            number: m.number,
            title: m.title.clone(),
            labels: m.labels.clone(),
            updated_at: m.updated_at.clone(),
            comment_count: m.comment_count,
            has_comments: m.has_comments,
            note: v.note.clone(),
        }))
        .collect();
    accepts.sort_by_key(|a| std::cmp::Reverse(a.updated_at.clone()));

    let rejects: Vec<RejectRef> = verdicts
        .iter()
        .filter(|v| v.verdict.eq_ignore_ascii_case("reject"))
        .filter_map(|v| meta.get(&v.item).map(|m| RejectRef {
            url: v.item.clone(),
            updated_at: m.updated_at.clone(),
            failed_checks: failed_check_names(&v.checks),
        }))
        .collect();

    Payload { date, accepts, rejects }
}

pub fn write(payload: &Payload) -> Result<()> {
    write_in(Path::new(DATA_DIR), payload)
}

fn write_in(dir: &Path, payload: &Payload) -> Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(
        dir.join(format!("{}.json", payload.date)),
        serde_json::to_string_pretty(payload)?,
    )?;
    Ok(())
}

pub fn rebuild_manifest() -> Result<()> {
    rebuild_manifest_in(Path::new(DATA_DIR))
}

fn rebuild_manifest_in(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut dates: Vec<DateSummary> = Vec::new();
    if dir.exists() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".json") else { continue };
            if stem == "manifest" { continue; }
            let Ok(date) = NaiveDate::parse_from_str(stem, "%Y-%m-%d") else { continue };
            let text = fs::read_to_string(entry.path())?;
            let p: Payload = serde_json::from_str(&text)?;
            dates.push(DateSummary {
                date,
                accept_count: p.accepts.len(),
                top_url: p.accepts.first().map(|a| a.url.clone()),
            });
        }
    }
    dates.sort_by_key(|d| std::cmp::Reverse(d.date));
    let m = Manifest { dates };
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&m)?,
    )?;
    Ok(())
}

pub fn load(date: NaiveDate) -> Result<Option<Payload>> {
    load_in(Path::new(DATA_DIR), date)
}

pub(crate) fn load_in(dir: &Path, date: NaiveDate) -> Result<Option<Payload>> {
    let path = dir.join(format!("{date}.json"));
    if !path.exists() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&fs::read_to_string(path)?)?))
}

// Most recent payload dated on or before `date`, so one missed or cancelled
// run doesn't empty the cache, and a same-day rerun reuses today's partial
// results (today's file is rewritten at the end of the run anyway).
pub fn load_latest(date: NaiveDate) -> Result<Option<Payload>> {
    load_latest_in(Path::new(DATA_DIR), date)
}

pub(crate) fn load_latest_in(dir: &Path, date: NaiveDate) -> Result<Option<Payload>> {
    if !dir.exists() {
        return Ok(None);
    }
    let latest = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            NaiveDate::parse_from_str(name.strip_suffix(".json")?, "%Y-%m-%d").ok()
        })
        .filter(|d| *d <= date)
        .max();
    match latest {
        Some(d) => load_in(dir, d),
        None => Ok(None),
    }
}

// Cache lookup keyed by url. Value is (updated_at_when_last_graded, prior_Verdict).
// If today's issue's updated_at matches the cached one, reuse the verdict.
pub type Cache = HashMap<String, (String, Verdict)>;

pub fn cache_from_latest(today: NaiveDate) -> Cache {
    let Ok(Some(p)) = load_latest(today) else { return HashMap::new() };
    cache_from_payload(p)
}

fn cache_from_payload(p: Payload) -> Cache {
    let mut c = HashMap::new();
    for a in p.accepts {
        c.insert(a.url.clone(), (a.updated_at, Verdict {
            item: a.url,
            checks: vec![],
            verdict: "accept".into(),
            note: a.note,
        }));
    }
    for r in p.rejects {
        let checks = r.failed_checks.iter()
            .map(|name| serde_json::json!({ "name": name, "grade": "fail" }))
            .collect();
        c.insert(r.url.clone(), (r.updated_at, Verdict {
            item: r.url,
            checks,
            verdict: "reject".into(),
            note: None,
        }));
    }
    c
}

// Splits today's packets into verdicts reusable from `cache` (same updated_at)
// and packets that need grading. Never-graded issues (new, skipped by the
// budget, or failed) go before stale-but-graded ones, so the backlog shrinks
// every run however many graded issues changed overnight. The sort is stable,
// so GitHub's order is kept within each group.
pub fn split_for_grading(
    packets: Vec<(String, String)>,
    meta: &HashMap<String, IssueMeta>,
    cache: &Cache,
) -> (Vec<Verdict>, Vec<(String, String)>) {
    let mut cached = Vec::new();
    let mut to_grade = Vec::new();
    for (url, packet) in packets {
        let hit = meta.get(&url)
            .zip(cache.get(&url))
            .filter(|(m, (cached_updated, _))| &m.updated_at == cached_updated);
        match hit {
            Some((_, (_, v))) => cached.push(v.clone()),
            None => to_grade.push((url, packet)),
        }
    }
    to_grade.sort_by_key(|(url, _)| cache.contains_key(url));
    (cached, to_grade)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn meta(url: &str, updated_at: &str) -> (String, IssueMeta) {
        (url.to_string(), IssueMeta {
            repo: "o/r".into(),
            number: 1,
            title: format!("title {url}"),
            labels: vec!["good first issue".into()],
            updated_at: updated_at.into(),
            comment_count: 0,
            has_comments: false,
        })
    }

    fn verdict(url: &str, verdict: &str, checks: Vec<serde_json::Value>) -> Verdict {
        Verdict { item: url.into(), checks, verdict: verdict.into(), note: None }
    }

    fn empty_payload(date: &str) -> Payload {
        Payload { date: d(date), accepts: vec![], rejects: vec![] }
    }

    fn urls(packets: &[(String, String)]) -> Vec<&str> {
        packets.iter().map(|(u, _)| u.as_str()).collect()
    }

    #[test]
    fn load_latest_picks_newest_on_or_before_date() {
        let dir = tempfile::tempdir().unwrap();
        for date in ["2026-12-05", "2026-12-07", "2026-12-10"] {
            write_in(dir.path(), &empty_payload(date)).unwrap();
        }
        // Files that aren't dated payloads must be ignored.
        fs::write(dir.path().join("manifest.json"), "{}").unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        fs::write(dir.path().join("garbage.json"), "not json").unwrap();

        let latest = |date| load_latest_in(dir.path(), d(date)).unwrap().map(|p| p.date);
        assert_eq!(latest("2026-12-08"), Some(d("2026-12-07")), "skips a missed day");
        assert_eq!(latest("2026-12-07"), Some(d("2026-12-07")), "includes today");
        assert_eq!(latest("2026-12-09"), Some(d("2026-12-07")), "ignores future files");
        assert_eq!(latest("2026-12-04"), None, "nothing on or before");
    }

    #[test]
    fn load_latest_missing_dir_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope");
        assert!(load_latest_in(&missing, d("2026-12-08")).unwrap().is_none());
        assert!(load_in(&missing, d("2026-12-08")).unwrap().is_none());
    }

    #[test]
    fn write_then_load_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let meta: HashMap<_, _> = [meta("u1", "2026-12-01T00:00:00Z")].into();
        let p = build(d("2026-12-08"), &[verdict("u1", "accept", vec![])], &meta);
        write_in(dir.path(), &p).unwrap();
        let back = load_in(dir.path(), d("2026-12-08")).unwrap().unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&p).unwrap());
    }

    #[test]
    fn failed_check_names_skips_passes_and_malformed() {
        let checks = vec![
            json!({ "name": "scoped", "grade": "pass" }),
            json!({ "name": "unclaimed", "grade": "PASS" }),
            json!({ "name": "active", "grade": "fail" }),
            json!({ "name": "reproducible", "grade": "partial" }),
            json!({ "name": "no-grade" }),
            json!({ "grade": "fail" }),
            json!("not an object"),
        ];
        assert_eq!(failed_check_names(&checks), vec!["active", "reproducible"]);
    }

    #[test]
    fn build_splits_sorts_and_drops_unknowns() {
        let meta: HashMap<_, _> = [
            meta("old", "2026-11-01T00:00:00Z"),
            meta("new", "2026-12-01T00:00:00Z"),
            meta("rej", "2026-12-02T00:00:00Z"),
            meta("odd", "2026-12-03T00:00:00Z"),
        ].into();
        let verdicts = vec![
            verdict("old", "accept", vec![]),
            verdict("new", "ACCEPT", vec![]),
            verdict("rej", "Reject", vec![json!({ "name": "active", "grade": "fail" })]),
            verdict("odd", "maybe", vec![]),
            verdict("no-meta", "accept", vec![]),
        ];
        let p = build(d("2026-12-08"), &verdicts, &meta);

        let accept_urls: Vec<_> = p.accepts.iter().map(|a| a.url.as_str()).collect();
        assert_eq!(accept_urls, vec!["new", "old"], "newest updated_at first");
        assert_eq!(p.rejects.len(), 1);
        assert_eq!(p.rejects[0].url, "rej");
        assert_eq!(p.rejects[0].failed_checks, vec!["active"]);
        assert_eq!(p.rejects[0].updated_at, "2026-12-02T00:00:00Z");
    }

    #[test]
    fn cached_verdicts_rebuild_the_same_payload() {
        let meta: HashMap<_, _> = [
            meta("a", "2026-12-01T00:00:00Z"),
            meta("r", "2026-12-02T00:00:00Z"),
        ].into();
        let mut a = verdict("a", "accept", vec![]);
        a.note = Some("nice".into());
        let r = verdict("r", "reject", vec![
            json!({ "name": "scoped", "grade": "pass" }),
            json!({ "name": "active", "grade": "fail" }),
        ]);
        let first = build(d("2026-12-07"), &[a, r], &meta);

        let cache = cache_from_payload(first.clone());
        let packets = vec![("a".to_string(), String::new()), ("r".to_string(), String::new())];
        let (cached, to_grade) = split_for_grading(packets, &meta, &cache);
        assert!(to_grade.is_empty(), "unchanged issues are all cache hits");

        let second = build(d("2026-12-07"), &cached, &meta);
        assert_eq!(serde_json::to_value(&second).unwrap(), serde_json::to_value(&first).unwrap());
    }

    #[test]
    fn split_puts_never_graded_before_stale() {
        let meta: HashMap<_, _> = [
            meta("stale1", "2026-12-08T00:00:00Z"),
            meta("new1", "2026-12-08T00:00:00Z"),
            meta("hit", "2026-12-01T00:00:00Z"),
            meta("stale2", "2026-12-08T00:00:00Z"),
            meta("new2", "2026-12-08T00:00:00Z"),
        ].into();
        let old = "2026-12-01T00:00:00Z".to_string();
        let cache: Cache = ["stale1", "hit", "stale2"].iter()
            .map(|u| (u.to_string(), (old.clone(), verdict(u, "accept", vec![]))))
            .collect();
        let packets: Vec<_> = ["stale1", "new1", "hit", "stale2", "new2", "no-meta"].iter()
            .map(|u| (u.to_string(), format!("packet {u}")))
            .collect();

        let (cached, to_grade) = split_for_grading(packets, &meta, &cache);

        assert_eq!(cached.iter().map(|v| v.item.as_str()).collect::<Vec<_>>(), vec!["hit"]);
        assert_eq!(urls(&to_grade), vec!["new1", "new2", "no-meta", "stale1", "stale2"]);
        assert_eq!(to_grade[0].1, "packet new1", "packet text travels with its url");
    }

    #[test]
    fn rebuild_manifest_lists_dates_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let meta: HashMap<_, _> = [
            meta("u1", "2026-12-01T00:00:00Z"),
            meta("u2", "2026-12-02T00:00:00Z"),
        ].into();
        let accepts = [verdict("u1", "accept", vec![]), verdict("u2", "accept", vec![])];
        write_in(dir.path(), &build(d("2026-12-06"), &accepts, &meta)).unwrap();
        write_in(dir.path(), &empty_payload("2026-12-07")).unwrap();
        fs::write(dir.path().join("readme.md"), "x").unwrap();

        rebuild_manifest_in(dir.path()).unwrap();
        // Rebuilding again must skip the manifest it just wrote.
        rebuild_manifest_in(dir.path()).unwrap();

        let m: Manifest =
            serde_json::from_str(&fs::read_to_string(dir.path().join("manifest.json")).unwrap()).unwrap();
        let dates: Vec<_> = m.dates.iter().map(|s| s.date).collect();
        assert_eq!(dates, vec![d("2026-12-07"), d("2026-12-06")]);
        assert_eq!(m.dates[0].accept_count, 0);
        assert_eq!(m.dates[0].top_url, None);
        assert_eq!(m.dates[1].accept_count, 2);
        assert_eq!(m.dates[1].top_url.as_deref(), Some("u2"));
    }
}
