use anyhow::Result;
use serde::Deserialize;
use std::fs;
use std::path::Path;

// Each watched repo adds a full issue fetch and grading pass to scout's daily
// run. promote.yml enforces the same cap (MAX_WATCHED) when promoting; the
// test below catches hand edits that bypass it.
pub const MAX_WATCHED: usize = 20;

#[derive(Debug, Deserialize)]
pub struct Watched {
    pub watched: Vec<String>,
}

pub fn load(path: impl AsRef<Path>) -> Result<Watched> {
    Ok(serde_yaml::from_str(&fs::read_to_string(path)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn committed_watched_yml_is_valid() {
        let w = load(Path::new(env!("CARGO_MANIFEST_DIR")).join("watched.yml")).unwrap();
        assert!(
            w.watched.len() <= MAX_WATCHED,
            "watched.yml has {} repos, cap is {MAX_WATCHED}",
            w.watched.len()
        );

        let mut seen = HashSet::new();
        for repo in &w.watched {
            assert!(seen.insert(repo.to_lowercase()), "duplicate repo in watched.yml: {repo}");
            let parts: Vec<_> = repo.split('/').collect();
            assert!(
                parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && !p.contains(char::is_whitespace)),
                "not an owner/name slug: {repo:?}"
            );
        }
    }

    #[test]
    fn load_rejects_a_file_without_the_watched_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.yml");
        fs::write(&path, "repos:\n- o/r\n").unwrap();
        assert!(load(&path).is_err());
    }
}
