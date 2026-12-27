"""Release checks run without registry credentials. All network probes are GETs."""
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import tomllib

REPO = "DASTA-GmbH/excel-inspector-rust"
NAME = "dasta-excel-inspector"
HOME = "https://www.dasta-gmbh.de/en/insights/excel-inspector-rust/"
FIRST = "0.1.0"
PREFIX = "/da/st/" + NAME
USER_AGENT = f"DASTA Excel Inspector release check (+https://github.com/{REPO})"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def version():
    pkg = tomllib.loads(Path("Cargo.toml").read_text())["package"]
    require(pkg["name"] == NAME and pkg["homepage"] == HOME and
            pkg["repository"] == f"https://github.com/{REPO}", "Package identity changed")
    v = pkg["version"]
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", v), "Expected a stable version")
    return v


def authorize(env, v):
    mode = env["MODE"]
    require(mode in ("github", "initial", "trusted"), "Unknown release mode")
    require(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_REF"] == "refs/heads/main"
            and env["GITHUB_EVENT_NAME"] == "workflow_dispatch"
            and env["GITHUB_RUN_ATTEMPT"] == "1", "Unexpected release context")
    require(env["CONFIRM"] == f"{NAME}@{v}", "Confirmation mismatch")
    expected = ":".join([env["GITHUB_SHA"], env["GITHUB_RUN_NUMBER"], mode, env["CONFIRM"]])
    require(env.get("APPROVAL") == expected, "No matching one-run approval")
    if mode != "github":
        require((mode == "initial") == (v == FIRST), "Wrong authentication mode")


def run(*args):
    return subprocess.check_output(args, text=True, timeout=90).strip()


def gh(path):
    return json.loads(run("gh", "api", f"repos/{REPO}/{path}"))


def get(host, path):
    conn = http.client.HTTPSConnection(host, timeout=20)
    try:
        conn.request("GET", path, headers={"User-Agent": USER_AGENT, "Cache-Control": "no-cache"})
        response = conn.getresponse()
        data = response.read(4 * 1024 * 1024 + 1)
        require(len(data) <= 4 * 1024 * 1024, "Unexpected response size")
        return response.status, data
    finally:
        conn.close()


def validate_site():
    for path in ("/en/insights/excel-inspector-rust/", "/wissen/excel-inspector-rust/"):
        code, html = get("www.dasta-gmbh.de", path)
        require(code == 200 and NAME.encode() in html and REPO.encode() in html,
                f"Missing package guide at {path}")


def unused(v):
    status, _ = get("crates.io", f"/api/v1/crates/{NAME}/{v}")
    require(status == 404, "Version is present or registry response is unclear")
    status, data = get("index.crates.io", PREFIX)
    if v == FIRST:
        require(status == 404, "Package name already present or registry unavailable")
        # crates.io treats hyphens and underscores as equivalent in names.
        for name in (NAME, NAME.replace("-", "_")):
            code, _ = get("crates.io", f"/api/v1/crates/{name}")
            require(code == 404, "Existing package or unexpected registry response")
    else:
        require(status == 200, "Missing package history")
        entries = [json.loads(line) for line in data.splitlines()]
        require(any(row["vers"] == FIRST and row["name"] == NAME for row in entries)
                and all(row["vers"] != v for row in entries), "History mismatch")


def archive(v):
    return Path("target/package") / f"{NAME}-{v}.crate"


def check_release(v, sha):
    tag = "v" + v
    require(gh(f"git/ref/tags/{tag}")["object"]["sha"] == sha, "Tag mismatch")
    release = gh(f"releases/tags/{tag}")
    require(not release["draft"] and not release["prerelease"], "Release is not final")
    local = archive(v)
    digest = hashlib.sha256(local.read_bytes()).hexdigest()
    assets = [a for a in release["assets"] if a["name"] == local.name]
    require(len(assets) == 1 and assets[0]["digest"] == "sha256:" + digest,
            "The local crate differs from the GitHub release")
    return digest


def guard(v):
    authorize(os.environ, v)
    sha = os.environ["GITHUB_SHA"]
    require(run("git", "rev-parse", "HEAD") == sha and
            gh("git/ref/heads/main")["object"]["sha"] == sha, "Commit changed")
    require(not run("git", "status", "--porcelain"), "Modified checkout")
    if os.environ["MODE"] == "github":
        refs = gh(f"git/matching-refs/tags/v{v}")
        require(not any(r["ref"] == f"refs/tags/v{v}" for r in refs), "Tag exists")
        releases = run("gh", "api", f"repos/{REPO}/releases?per_page=100",
                       "--paginate", "--jq", ".[].tag_name")
        require("v" + v not in releases.splitlines(), "Release already exists")
    else:
        check_release(v, sha)
        validate_site()
    unused(v)
    print("Approved", os.environ["MODE"], NAME, v, sha)


def check_registry(v, digest):
    for _ in range(20):
        status, data = get("index.crates.io", PREFIX)
        if status == 200:
            for row in map(json.loads, data.splitlines()):
                if row["vers"] == v:
                    require(row["name"] == NAME and not row["yanked"]
                            and row["cksum"] == digest, "Registry entry mismatch")
                    code, package = get("static.crates.io", f"/crates/{NAME}/{NAME}-{v}.crate")
                    require(code == 200 and hashlib.sha256(package).hexdigest() == digest,
                            "Public download mismatch")
                    print("Verified public crate", NAME, v, digest)
                    return
        elif status != 404:
            raise RuntimeError(f"Registry returned {status}. Use verify only.")
        time.sleep(15)
    raise RuntimeError("Index not ready. Use verify only.")


def check_docs(v):
    for _ in range(30):
        code, data = get("docs.rs", f"/{NAME}/{v}/dasta_excel_inspector/fn.inspect.html")
        if code == 200 and b"fn inspect" in data and b"dasta_excel_inspector" in data:
            print("docs.rs rendered inspect for", v)
            return
        require(code in (200, 404), f"docs.rs returned {code}. Use verify only.")
        time.sleep(20)
    raise RuntimeError("Documentation not yet confirmed. Inspect docs.rs builds and use verify only.")


if __name__ == "__main__":
    task, = sys.argv[1:]
    v = version()
    if task == "version":
        print(v)
    elif task == "guard":
        guard(v)
    elif task == "registry":
        check_registry(v, check_release(v, os.environ["GITHUB_SHA"]))
    elif task == "docs":
        check_docs(v)
    else:
        raise SystemExit("Unknown task")
