use anyhow::Result;
use chrono::Utc;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use oss_issue_scout::payload::IssueMeta;
use oss_issue_scout::{config, evidence, github, grade, history, notify, payload};

// Stop grading well before GHA's 6h job limit so the report still gets
// written and committed; anything left ungraded is picked up next run.
const GRADE_BUDGET: Duration = Duration::from_secs(5 * 60 * 60);

fn main() -> Result<()> {
    let deadline = Instant::now() + GRADE_BUDGET;
    let cfg = config::load("watched.yml")?;
    let today = Utc::now().date_naive();

    let mut packets: Vec<(String, String)> = Vec::new();
    let mut meta: HashMap<String, IssueMeta> = HashMap::new();
    for repo in &cfg.watched {
        eprintln!("fetching {repo}...");
        let ctx = evidence::RepoContext {
            facts: github::fetch_repo_facts(repo)?,
            last_commits: github::fetch_last_commits(repo).unwrap_or_default(),
            contribution_policy: github::fetch_contribution_policy(repo),
        };
        for issue in github::fetch_open_issues(repo)? {
            let comments = if issue.comments > 0 {
                github::fetch_comments(repo, issue.number).unwrap_or_default()
            } else {
                vec![]
            };
            let linked_prs = github::fetch_linked_prs(repo, issue.number).unwrap_or_default();
            let text = evidence::build(repo, &ctx, &issue, &comments, &linked_prs);
            let url = issue.html_url.clone();
            meta.insert(url.clone(), IssueMeta {
                repo: repo.clone(),
                number: issue.number,
                title: issue.title.clone(),
                labels: issue.labels.iter().map(|l| l.name.clone()).collect(),
                updated_at: issue.updated_at.clone(),
                comment_count: issue.comments,
                has_comments: issue.comments > 0,
            });
            packets.push((url, text));
        }
    }
    eprintln!("built {} evidence packets", packets.len());

    let cache = payload::cache_from_latest(today);
    let (mut verdicts, to_grade) = payload::split_for_grading(packets, &meta, &cache);
    eprintln!("cache: {} hits, {} to grade", verdicts.len(), to_grade.len());

    verdicts.extend(grade::grade_batch(&to_grade, deadline)?);

    let p = payload::build(today, &verdicts, &meta);
    // Decide before writing, so the comparison is with the previous run.
    let new_top = p.accepts.first()
        .filter(|top| history::is_new_top(today, &top.url))
        .map(|top| top.url.clone());
    payload::write(&p)?;
    payload::rebuild_manifest()?;

    if let Some(url) = new_top {
        notify::slack(&url)?;
    }

    Ok(())
}
