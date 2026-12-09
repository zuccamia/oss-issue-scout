use anyhow::Result;
use serde_json::json;

pub const SITE_URL: &str = "https://zuccamia.github.io/oss-issue-scout/";

pub fn slack(new_top: &str) -> Result<()> {
    let Ok(webhook) = std::env::var("SLACK_WEBHOOK_URL") else {
        return Ok(());
    };
    let body = json!({
        "text": format!("scout: new top candidate\n<{new_top}|{new_top}>\n<{SITE_URL}|Full report>"),
    });
    let _ = ureq::post(&webhook).send_json(body);
    Ok(())
}

// Prefilled new-issue link on the scout repo; the promote workflow fires on
// the label and reads the `repo:` line from the body. docs/js/watched.js
// builds the same shape for demote links.
pub fn label_issue_link(scout_repo: &str, label: &str, repo: &str) -> String {
    let title = urlencode(&format!("[{label}] {repo}"));
    let body = urlencode(&format!("repo: {repo}"));
    format!("https://github.com/{scout_repo}/issues/new?title={title}&body={body}&labels={label}")
}

// Minimal percent-encoder for the parts we use; the full url crate is overkill here.
pub fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' | '~' => out.push(c),
            _ => {
                let mut buf = [0u8; 4];
                for &b in c.encode_utf8(&mut buf).as_bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_keeps_unreserved_and_escapes_the_rest() {
        assert_eq!(urlencode("aZ09-_.~"), "aZ09-_.~");
        assert_eq!(urlencode("a b/c:d"), "a%20b%2Fc%3Ad");
        assert_eq!(urlencode("é"), "%C3%A9");
    }

    #[test]
    fn label_issue_link_encodes_title_and_body() {
        assert_eq!(
            label_issue_link("me/scout", "promote", "o/r"),
            "https://github.com/me/scout/issues/new?title=%5Bpromote%5D%20o%2Fr&body=repo%3A%20o%2Fr&labels=promote"
        );
        assert!(label_issue_link("me/scout", "demote", "o/r").ends_with("&labels=demote"));
    }
}
