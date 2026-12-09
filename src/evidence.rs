use crate::github::{Comment, CommitSummary, Issue, LinkedPr, RepoFacts};
use chrono::Utc;

pub struct RepoContext {
    pub facts: RepoFacts,
    pub last_commits: Vec<CommitSummary>,
    pub contribution_policy: String,
}

// Build an eval-style bundle: everything the skill needs to grade in EVAL MODE
// without touching the network. Mirrors the format run_eval.py bundles use.
pub fn build(
    repo: &str,
    ctx: &RepoContext,
    issue: &Issue,
    comments: &[Comment],
    linked_prs: &[LinkedPr],
) -> String {
    let today = Utc::now().date_naive();
    let mut out = String::new();

    out.push_str(&format!("# Live item: {repo}#{}\n\n", issue.number));
    out.push_str(&format!("- source: {}\n", issue.html_url));
    out.push_str(&format!("- captured: {today}\n\n"));

    out.push_str(&format!("## Repo facts (captured {today})\n\n"));
    out.push_str(&format!(
        "- repo: {} ({} stars, archived: {})\n",
        ctx.facts.full_name, ctx.facts.stargazers_count, ctx.facts.archived
    ));
    if let Some(lang) = &ctx.facts.language {
        out.push_str(&format!("- primary language: {lang}\n"));
    }
    out.push_str(&format!("- last push to any branch: {}\n", ctx.facts.pushed_at));

    if ctx.last_commits.is_empty() {
        out.push_str("- last 5 default-branch commits: (none fetched)\n");
    } else {
        out.push_str("- last 5 default-branch commits:\n");
        for c in &ctx.last_commits {
            out.push_str(&format!(
                "  - {} by {}: {}\n",
                &c.date[..10.min(c.date.len())], c.author, c.message_line
            ));
        }
    }

    let linked_str = if linked_prs.is_empty() {
        "none".to_string()
    } else {
        linked_prs.iter()
            .map(|p| format!("#{} ({})", p.number, p.state))
            .collect::<Vec<_>>()
            .join(", ")
    };
    out.push_str(&format!(
        "- this issue: assignees: {}; linked PRs: {}\n",
        if issue.assignees.is_empty() {
            "none".to_string()
        } else {
            issue.assignees.iter().map(|u| u.login.clone()).collect::<Vec<_>>().join(", ")
        },
        linked_str,
    ));

    if ctx.contribution_policy.trim().is_empty() {
        out.push_str("- contribution policy: no CONTRIBUTING.md, AI_POLICY.md, or AGENTS.md found\n\n");
    } else {
        out.push_str("- contribution policy:\n");
        for line in ctx.contribution_policy.lines() {
            out.push_str(&format!("  {line}\n"));
        }
        out.push('\n');
    }

    out.push_str("## Issue\n\n");
    let labels: Vec<String> = issue.labels.iter().map(|l| l.name.clone()).collect();
    out.push_str(&format!("### {} (#{})\n\n", issue.title, issue.number));
    out.push_str(&format!(
        "opened by {} ({}) on {}, state {}, labels: {}\n\n",
        issue.user.login,
        issue.author_association,
        &issue.created_at[..10.min(issue.created_at.len())],
        issue.state,
        if labels.is_empty() { "none".to_string() } else { labels.join(", ") }
    ));
    if let Some(body) = &issue.body {
        out.push_str(body);
        out.push_str("\n\n");
    }

    out.push_str(&format!("## Comments ({} total)\n\n", issue.comments));
    for c in comments {
        out.push_str(&format!(
            "### {} ({}) on {}\n\n",
            c.user.login,
            c.author_association,
            &c.created_at[..10.min(c.created_at.len())]
        ));
        if let Some(b) = &c.body {
            out.push_str(b);
            out.push_str("\n\n");
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{Label, User};

    fn user(login: &str) -> User {
        User { login: login.into() }
    }

    fn ctx(policy: &str, commits: Vec<CommitSummary>) -> RepoContext {
        RepoContext {
            facts: RepoFacts {
                full_name: "o/r".into(),
                archived: false,
                stargazers_count: 42,
                pushed_at: "2026-12-01T10:00:00Z".into(),
                language: Some("Rust".into()),
            },
            last_commits: commits,
            contribution_policy: policy.into(),
        }
    }

    fn issue() -> Issue {
        Issue {
            number: 7,
            title: "Crash on empty input".into(),
            html_url: "https://github.com/o/r/issues/7".into(),
            state: "open".into(),
            labels: vec![],
            assignees: vec![],
            user: user("alice"),
            author_association: "NONE".into(),
            created_at: "2026-11-20T08:00:00Z".into(),
            updated_at: "2026-12-01T00:00:00Z".into(),
            comments: 0,
            body: None,
            pull_request: None,
        }
    }

    #[test]
    fn bare_issue_uses_none_fallbacks() {
        let out = build("o/r", &ctx("  \n", vec![]), &issue(), &[], &[]);
        assert!(out.starts_with("# Live item: o/r#7\n"));
        assert!(out.contains("- source: https://github.com/o/r/issues/7\n"));
        assert!(out.contains("- repo: o/r (42 stars, archived: false)\n"));
        assert!(out.contains("- primary language: Rust\n"));
        assert!(out.contains("- last 5 default-branch commits: (none fetched)\n"));
        assert!(out.contains("- this issue: assignees: none; linked PRs: none\n"));
        assert!(out.contains("- contribution policy: no CONTRIBUTING.md"));
        assert!(out.contains("opened by alice (NONE) on 2026-11-20, state open, labels: none\n"));
        assert!(out.contains("## Comments (0 total)\n"));
    }

    #[test]
    fn full_issue_lists_everything() {
        let commits = vec![CommitSummary {
            date: "2026-12-01T10:00:00Z".into(),
            author: "bob".into(),
            message_line: "fix parser".into(),
        }];
        let mut i = issue();
        i.labels = vec![Label { name: "bug".into() }, Label { name: "good first issue".into() }];
        i.assignees = vec![user("carol"), user("dan")];
        i.body = Some("Steps to reproduce".into());
        i.comments = 1;
        let comments = vec![Comment {
            user: user("erin"),
            author_association: "MEMBER".into(),
            created_at: "2026-11-21T09:00:00Z".into(),
            body: Some("Confirmed.".into()),
        }];
        let prs = vec![
            LinkedPr { number: 12, state: "open".into() },
            LinkedPr { number: 13, state: "closed".into() },
        ];

        let out = build("o/r", &ctx("Be kind.\nSign the CLA.", commits), &i, &comments, &prs);
        assert!(out.contains("  - 2026-12-01 by bob: fix parser\n"));
        assert!(out.contains("- this issue: assignees: carol, dan; linked PRs: #12 (open), #13 (closed)\n"));
        assert!(out.contains("- contribution policy:\n  Be kind.\n  Sign the CLA.\n"));
        assert!(out.contains("labels: bug, good first issue\n\nSteps to reproduce\n\n"));
        assert!(out.contains("## Comments (1 total)\n\n### erin (MEMBER) on 2026-11-21\n\nConfirmed.\n"));
    }

    #[test]
    fn short_dates_are_not_sliced_past_their_end() {
        let mut i = issue();
        i.created_at = "2026".into();
        let out = build("o/r", &ctx("", vec![]), &i, &[], &[]);
        assert!(out.contains("on 2026, state open"));
    }
}
