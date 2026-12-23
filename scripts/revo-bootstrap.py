#!/usr/bin/env python3
"""Import a pinned Argus snapshot into the independent REVO repository.
The import is pinned and runs only on the dedicated integration branch.
"""
from __future__ import annotations
import json, os, shutil, subprocess
from pathlib import Path

ROOT = Path.cwd()
UPSTREAM = "https://github.com/Ray-lea/Argus.git"
UPSTREAM_COMMIT = "6fb011937cbc627f8e6f12d5b8fb9d13cc2e3d5d"
REPO_URL = "https://github.com/rafathamed/REVO-TASK-MANAGER"
BOOTSTRAP_SCRIPT = "scripts/revo-bootstrap.py"
BOOTSTRAP_WORKFLOW = ".github/workflows/revo-bootstrap.yml"

def run(*args: str, cwd: Path | None = None) -> None:
    subprocess.run(args, cwd=cwd, check=True)

def import_source() -> None:
    script_path = ROOT / BOOTSTRAP_SCRIPT
    script_text = script_path.read_text(encoding="utf-8")
    source = Path(os.environ.get("RUNNER_TEMP", "/tmp")) / "revo-argus-source"
    if source.exists():
        shutil.rmtree(source)
    run("git", "clone", "--filter=blob:none", "--no-checkout", UPSTREAM, str(source))
    run("git", "checkout", UPSTREAM_COMMIT, cwd=source)
    for item in ROOT.iterdir():
        if item.name in {".git", ".github"}:
            continue
        if item.is_dir():
            shutil.rmtree(item)
        else:
            item.unlink()
    for item in source.iterdir():
        if item.name in {".git", ".github"}:
            continue
        dest = ROOT / item.name
        if item.is_dir():
            shutil.copytree(item, dest, dirs_exist_ok=True)
        else:
            shutil.copy2(item, dest)
    script_path = ROOT / BOOTSTRAP_SCRIPT
    script_path.parent.mkdir(parents=True, exist_ok=True)
    script_path.write_text(script_text, encoding="utf-8")
    workflow_path = ROOT / BOOTSTRAP_WORKFLOW
    workflow_path.parent.mkdir(parents=True, exist_ok=True)
    if not workflow_path.exists():
        raise RuntimeError("Bootstrap workflow was not preserved")

def replace_text_sources() -> None:
    protected = {"LICENSE", "THIRD-PARTY-NOTICES.txt"}
    for path in ROOT.rglob("*"):
        if not path.is_file():
            continue
        rel = path.relative_to(ROOT).as_posix()
        if rel in {BOOTSTRAP_SCRIPT, BOOTSTRAP_WORKFLOW}:
            continue
        if "vendor/" in rel or path.name in protected:
            continue
        upper = path.name.upper()
        if "LICENSE" in upper or "COPYING" in upper or "NOTICE" in upper:
            continue
        try:
            old = path.read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        new = old.replace("dev.argus.taskmanager", "com.rafathamed.revo.taskmanager")
        new = new.replace("https://github.com/Ray-lea/Argus", REPO_URL)
        new = new.replace("https://argustask.com", REPO_URL)
        new = new.replace("argustask.com", "github.com/rafathamed/REVO-TASK-MANAGER")
        new = new.replace("Ray-lea/Argus", "rafathamed/REVO-TASK-MANAGER")
        new = new.replace("Ray-lea", "rafathamed")
        new = new.replace("ARGUS", "REVO").replace("Argus", "REVO").replace("argus", "revo")
        if new != old:
            path.write_text(new, encoding="utf-8", newline="")

def rename_paths() -> None:
    for path in sorted(ROOT.rglob("*"), key=lambda p: len(p.parts), reverse=True):
        if ".git" in path.parts or path.as_posix().endswith(BOOTSTRAP_SCRIPT):
            continue
        name = path.name.replace("Argus", "REVO").replace("argus", "revo")
        if name != path.name:
            path.rename(path.with_name(name))

def update_metadata() -> None:
    app_path = ROOT / "resources" / "app.json"
    app = json.loads(app_path.read_text(encoding="utf-8"))
    app.update({
        "productName": "REVO TASK MANAGER",
        "version": "0.1.0",
        "identifier": "com.rafathamed.revo.taskmanager",
        "publisher": "RAFAT HAMED",
        "copyright": "© 2026 RAFAT HAMED; original Argus and third-party components retain their respective notices.",
        "homepage": REPO_URL,
        "community": {"url": "", "group": "", "discord": "", "channel": ""},
    })
    app.setdefault("updater", {})["pubkey"] = ""
    app["updater"]["pqPubkeys"] = []
    app["updater"]["pqRequired"] = False
    app_path.write_text(json.dumps(app, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    cargo = ROOT / "Cargo.toml"
    text = cargo.read_text(encoding="utf-8")
    text = text.replace('authors = ["REVO contributors"]', 'authors = ["RAFAT HAMED (REVO modifications)"]')
    text = text.replace('version = "0.9.2"', 'version = "0.1.0"')
    cargo.write_text(text, encoding="utf-8", newline="")

    package = ROOT / "package.json"
    data = json.loads(package.read_text(encoding="utf-8"))
    data["name"] = "revo-task-manager"
    data["version"] = "0.1.0"
    data["scripts"] = {k: v for k, v in data.get("scripts", {}).items() if not k.startswith("site:")}
    package.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    lock = ROOT / "Cargo.lock"
    if lock.exists():
        text = lock.read_text(encoding="utf-8").replace('version = "0.9.2"', 'version = "0.1.0"')
        lock.write_text(text, encoding="utf-8", newline="")

def patch_runtime_network() -> None:
    updater_path = ROOT / "src-gpui" / "src" / "updater.rs"
    text = updater_path.read_text(encoding="utf-8")
    start = text.find("fn sources(")
    end = text.find("\n}\n\n///", start)
    if start < 0 or end < 0:
        raise RuntimeError("Could not locate updater source routing function")
    replacement = (
        "fn sources(_route: UpdateRoute, _proxy: &str) -> Vec<ReleaseSource> {\n"
        "    // REVO contacts GitHub only; no mirrors, custom proxies or upstream hosts.\n"
        "    vec![ReleaseSource::GitHub]\n"
        "}"
    )
    text = text[:start] + replacement + text[end + 2:]
    text = text.replace(
        "state: if kept {\n            UpdatePhase::Ready\n        } else if portable {\n            UpdatePhase::Available\n        } else {\n            UpdatePhase::Downloading\n        },",
        "state: if kept { UpdatePhase::Ready } else { UpdatePhase::Available },",
    )
    text = text.replace("download: !kept && !portable,", "download: false,")
    updater_path.write_text(text, encoding="utf-8", newline="")

    transport_path = ROOT / "src-gpui" / "src" / "update_transport.rs"
    text = transport_path.read_text(encoding="utf-8")
    old = """.https_only(true)
        .timeout(timeout)"""
    new = """.https_only(true)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("GitHub redirect limit");
            }
            let host = attempt.url().host_str().unwrap_or_default();
            let github_host = host == "github.com"
                || host == "api.github.com"
                || host == "githubusercontent.com"
                || host.ends_with(".githubusercontent.com");
            if attempt.url().scheme() == "https" && github_host {
                attempt.follow()
            } else {
                attempt.error("update redirect left GitHub")
            }
        }))
        .timeout(timeout)"""
    if old not in text:
        raise RuntimeError("Could not locate updater HTTP client builder")
    transport_path.write_text(text.replace(old, new, 1), encoding="utf-8", newline="")

    package_path = ROOT / "crates" / "revo-service" / "src" / "driver" / "package.rs"
    if package_path.exists():
        text = package_path.read_text(encoding="utf-8")
        start = text.find("pub(super) fn download(")
        end = text.find("\npub(super) fn verify(", start)
        if start < 0 or end < 0:
            raise RuntimeError("Could not locate PawnIO download function")
        replacement = """pub(super) fn download(expected: &Manifest) -> Result<Vec<u8>> {
    // Driver installation is intentionally offline. The user must install a
    // compatible PawnIO package separately; REVO never downloads drivers.
    let _ = &expected.url;
    revo_core::diagnostics::warn(
        "PawnIO package",
        "external driver downloads are disabled by REVO network policy",
    );
    Err(DOWNLOAD_FAILED)
}
"""
        text = text[:start] + replacement + text[end:]
        text = text.replace("use std::time::Duration;\n", "")
        package_path.write_text(text, encoding="utf-8", newline="")

    service_cargo = ROOT / "crates" / "revo-service" / "Cargo.toml"
    if service_cargo.exists():
        text = service_cargo.read_text(encoding="utf-8")
        text = "\n".join(line for line in text.splitlines() if not line.strip().startswith("reqwest ="))
        service_cargo.write_text(text + "\n", encoding="utf-8", newline="")

def remove_old_surfaces() -> None:
    website = ROOT / "website"
    if website.exists():
        shutil.rmtree(website)
    for name in ("start-website.bat", "docs/development/website.md", "docs-en/development/website.md"):
        path = ROOT / name
        if path.exists():
            path.unlink()
    workspace = ROOT / "pnpm-workspace.yaml"
    if workspace.exists():
        lines = [line for line in workspace.read_text(encoding="utf-8").splitlines() if "website" not in line]
        workspace.write_text("\n".join(lines) + "\n", encoding="utf-8")

    workflow_dir = ROOT / ".github" / "workflows"
    workflow_dir.mkdir(parents=True, exist_ok=True)
    for path in list(workflow_dir.iterdir()):
        if path.name != "revo-bootstrap.yml":
            shutil.rmtree(path) if path.is_dir() else path.unlink()

    about = ROOT / "src-gpui" / "src" / "frontend" / "pages" / "about.rs"
    if about.exists():
        text = about.read_text(encoding="utf-8")
        text = text.replace("mod community;\n", "")
        text = text.replace("        cards.push(self.community_links(content, window, cx));\n", "")
        about.write_text(text, encoding="utf-8", newline="")

    commands = ROOT / "crates" / "revo-app" / "src" / "commands.rs"
    if commands.exists():
        text = commands.read_text(encoding="utf-8")
        text = text.replace('shell.open_url("https://pawnio.eu/")', f'shell.open_url("{REPO_URL}")')
        commands.write_text(text, encoding="utf-8", newline="")

def write_project_docs() -> None:
    (ROOT / "README.md").write_text(
        """# REVO TASK MANAGER

A modern Windows task manager for Windows 10 (22H2+) and Windows 11.

REVO is a modified derivative of the open-source Argus project. It is
distributed under AGPL-3.0-or-later. Required original copyright notices,
the full license, and third-party notices are retained.

## Network and privacy

- Process, hardware, history, and connection data are processed locally.
- No usage telemetry, advertising trackers, or automatic crash uploads.
- Update checks use this repository's GitHub Releases only.
- Update checks may run at startup and can also be started manually.
- Release installers are not downloaded or installed automatically.
- The optional PawnIO driver is never downloaded by REVO; install it separately
  if kernel sensor readings are required.
- The app does not contact the former Argus website, mirrors, proxies,
  community servers, or analytics services.

## Build

See the Windows build guide in docs/development/README.md.
Primary build command:

    node scripts/build.mjs --arch x64

## Legal notices

See LICENSE, THIRD-PARTY-NOTICES.txt, and NOTICE.md.
""",
        encoding="utf-8",
    )
    (ROOT / "NOTICE.md").write_text(
        f"""# REVO source and attribution notice

REVO TASK MANAGER is a modified derivative of the open-source Argus project.

- Upstream source: {UPSTREAM}
- Imported upstream commit: {UPSTREAM_COMMIT}
- Applicable upstream license: GNU Affero General Public License v3 or later
  (AGPL-3.0-or-later).
- Original copyright and third-party notices remain in LICENSE and
  THIRD-PARTY-NOTICES.txt.
- REVO-specific modifications are maintained by RAFAT HAMED.

This notice does not replace or reduce any copyright, license, attribution,
source-offer, or corresponding-source obligations that apply to upstream or
bundled third-party components.
""",
        encoding="utf-8",
    )
    (ROOT / "PRIVACY.md").write_text(
        f"""# REVO TASK MANAGER — Privacy and network policy

REVO processes process, hardware, performance, connection, settings, and
history information locally on the Windows computer. It does not include
usage telemetry, advertising trackers, analytics beacons, or automatic
crash-report uploads.

## Permitted network activity

The installed application is limited to GitHub update checks for this repository:
{REPO_URL}

When automatic checking is enabled, REVO checks after startup and periodically.
The user can also start a check manually. GitHub receives ordinary request
metadata such as the computer's public IP address, request time, requested
release resource, and application user-agent. REVO does not upload process
lists, hardware inventories, settings, history, file paths, or diagnostic logs.

The update check reads a release manifest and signed release notes. It does
not automatically download or install the release installer. The user must
open the GitHub release page and choose to download; installation is also
started by the user.

Release asset redirects are restricted to HTTPS GitHub-controlled hosts:
github.com and *.githubusercontent.com.

## Disabled network activity

- No Argus upstream website, update mirror, or proxy.
- No Discord, Telegram, QQ, analytics, telemetry, or crash-report endpoints.
- No automatic PawnIO driver download. Kernel sensor support requires a
  compatible PawnIO driver installed separately by the user.
- No background upload of local monitoring data.

Opening the repository or release page is a user-initiated action in the
default browser, not a background connection made by REVO.

## Local data

Settings, preferences, history, and diagnostics are stored in the current
Windows user's local application-data folders. They are not sent to REVO
servers; REVO does not operate a telemetry server.
""",
        encoding="utf-8",
    )

def write_ci_workflow() -> None:
    workflow = ROOT / ".github" / "workflows" / "revo-ci.yml"
    workflow.write_text(
        """name: REVO Windows CI

on:
  push:
    branches: [main, revo-integration]
  pull_request:
    branches: [main]

permissions:
  contents: read

jobs:
  build:
    runs-on: windows-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
      - uses: actions/setup-node@8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce
        with:
          node-version: 26.15.1
      - name: Install Rust stable
        shell: pwsh
        run: |
          rustup toolchain install stable --profile minimal
          rustup default stable
          rustup target add x86_64-pc-windows-msvc
      - name: Activate pnpm
        shell: pwsh
        run: |
          corepack enable
          corepack prepare pnpm@12.30.1 --activate
      - name: Install JavaScript dependencies
        run: pnpm install --no-frozen-lockfile
      - name: Format check
        run: cargo fmt --all --check
      - name: Build Windows x64 application
        run: node scripts/build.mjs --arch x64
      - name: Run Rust tests
        run: cargo test --workspace
""",
        encoding="utf-8",
    )

def main() -> None:
    import_source()
    replace_text_sources()
    rename_paths()
    update_metadata()
    patch_runtime_network()
    remove_old_surfaces()
    write_project_docs()
    write_ci_workflow()
    print("REVO source import and transformation completed.")

if __name__ == "__main__":
    main()
