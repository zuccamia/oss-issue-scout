// Watched repos with a demote link each. Reads watched.yml from the repo
// itself (raw.githubusercontent, ~5 min cache) so it reflects promotes and
// demotes without waiting for the next scout run.

const watchedMount = document.getElementById("watched");
const RAW_WATCHED = "https://raw.githubusercontent.com/zuccamia/oss-issue-scout/master/watched.yml";

// watched.yml is a single `watched:` list of owner/name strings.
function parseWatched(yml) {
  return yml.split("\n")
    .map(line => line.match(/^\s*-\s*["']?([^\s"'#]+)/))
    .filter(Boolean)
    .map(m => m[1]);
}

// Same shape as notify::label_issue_link; the demote workflow reads `repo:`.
function demoteLink(repo) {
  const q = (s) => encodeURIComponent(s);
  return `${GH}/issues/new?title=${q(`[demote] ${repo}`)}&body=${q(`repo: ${repo}`)}&labels=demote`;
}

fetch(RAW_WATCHED)
  .then(r => r.ok ? r.text() : Promise.reject(r.status))
  .then(yml => {
    const repos = parseWatched(yml);
    const rows = repos.map(repo => `<li>
      <a target="_blank" rel="noopener noreferrer" href="https://github.com/${escape(repo)}">${escape(repo)}</a>
      · <a class="demote" target="_blank" rel="noopener noreferrer" href="${escape(demoteLink(repo))}">demote</a>
    </li>`).join("");
    watchedMount.innerHTML = `<details>
      <summary>Watched repos (${repos.length})</summary>
      <ul class="watched-list">${rows}</ul>
    </details>`;
  })
  .catch(err => {
    watchedMount.innerHTML = "";
    console.warn(err);
  });
