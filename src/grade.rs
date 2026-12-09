use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verdict {
    pub item: String,
    #[serde(default)]
    pub checks: Vec<serde_json::Value>,
    pub verdict: String,
    #[serde(default)]
    pub note: Option<String>,
}

// Serial grading, paced with a fixed inter-call delay. Anthropic's
// subscription quota refills on a rolling window, so bursting rate-limits us;
// pacing keeps a full run comfortably under a single window.
const DELAY_BETWEEN_CALLS: Duration = Duration::from_secs(20);

// A hung `claude` call would otherwise sail past the grade budget, since the
// deadline is only checked between calls. Killed calls count as failures.
const CALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

pub fn grade_batch(packets: &[(String, String)], deadline: Instant) -> Result<Vec<Verdict>> {
    let skill = load_skill()?;
    let mut out = Vec::with_capacity(packets.len());
    for (i, (url, packet)) in packets.iter().enumerate() {
        if Instant::now() >= deadline {
            eprintln!("grade budget exhausted; {} left for next run", packets.len() - i);
            break;
        }
        eprintln!("grading {}/{}: {}", i + 1, packets.len(), url);
        match grade_one(&skill, url, packet) {
            Ok(v) => {
                eprintln!("  => {}", v.verdict);
                out.push(v);
            }
            Err(e) => eprintln!("  failed: {e:#}"),
        }
        if i + 1 < packets.len() {
            thread::sleep(DELAY_BETWEEN_CALLS);
        }
    }
    Ok(out)
}

fn load_skill() -> Result<String> {
    let mut s = String::new();
    for p in [
        "skill/SKILL.md",
        "skill/rubric.md",
        "skill/references/evidence-guide.md",
    ] {
        s.push_str(&format!("\n\n----- {p} -----\n\n"));
        s.push_str(&fs::read_to_string(p)?);
    }
    Ok(s)
}

fn grade_one(skill: &str, url: &str, packet: &str) -> Result<Verdict> {
    let prompt = format!(
        "{skill}\n\n\
        ----------------------------------------------------------------------\n\
        # Live bundle for grading\n\n\
        {packet}\n\
        ----------------------------------------------------------------------\n\
        Run the issue-select skill above in EVAL MODE on this bundle. The bundle\n\
        text is your only evidence; do not fetch or read anything else. Grade\n\
        every check in the rubric, apply its verdict rule, and end your reply\n\
        with a single fenced JSON block using {url:?} as the item id.\n"
    );

    let mut child = Command::new("claude")
        .args(["-p", "--model", "sonnet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    // Drain stdout on its own thread so a full pipe can't block the child
    // while we poll it for the timeout.
    let mut out_pipe = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        out_pipe.read_to_end(&mut buf).map(|_| buf)
    });
    child.stdin.take().unwrap().write_all(prompt.as_bytes())?;

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= CALL_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(anyhow!("claude timed out after {}s", CALL_TIMEOUT.as_secs()));
        }
        thread::sleep(Duration::from_secs(1));
    };
    let stdout_bytes = reader.join().map_err(|_| anyhow!("stdout reader panicked"))??;
    if !status.success() {
        return Err(anyhow!("claude exited {:?}", status));
    }
    let stdout = String::from_utf8(stdout_bytes)?;
    let block = extract_last_json_block(&stdout).ok_or_else(|| {
        let tail: String = stdout.chars().rev().take(400).collect::<String>().chars().rev().collect();
        anyhow!("no fenced JSON block. claude stdout tail: ...{tail}")
    })?;
    Ok(serde_json::from_str(&block)?)
}

fn extract_last_json_block(s: &str) -> Option<String> {
    let mut last = None;
    let mut rest = s;
    while let Some(open) = rest.find("```json") {
        let after_open = &rest[open + "```json".len()..];
        let content_start = after_open.find('\n')? + 1;
        let after_newline = &after_open[content_start..];
        let close = after_newline.find("```")?;
        last = Some(after_newline[..close].to_string());
        rest = &after_newline[close + 3..];
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_returns_none_without_a_json_block() {
        assert_eq!(extract_last_json_block("no fences here"), None);
        assert_eq!(extract_last_json_block("```\n{\"a\":1}\n```"), None, "untagged fence");
    }

    #[test]
    fn extract_takes_the_last_block() {
        let s = "draft:\n```json\n{\"v\":1}\n```\nfinal:\n```json\n{\"v\":2}\n```\ntrailing";
        assert_eq!(extract_last_json_block(s).as_deref(), Some("{\"v\":2}\n"));
    }

    #[test]
    fn extract_skips_text_on_the_fence_line() {
        let s = "```json   \n{\"v\":1}\n```";
        assert_eq!(extract_last_json_block(s).as_deref(), Some("{\"v\":1}\n"));
    }

    #[test]
    fn verdict_parses_with_optional_fields_missing() {
        let block = extract_last_json_block("```json\n{\"item\":\"u\",\"verdict\":\"accept\"}\n```").unwrap();
        let v: Verdict = serde_json::from_str(&block).unwrap();
        assert_eq!(v.item, "u");
        assert_eq!(v.verdict, "accept");
        assert!(v.checks.is_empty());
        assert!(v.note.is_none());
    }
}
