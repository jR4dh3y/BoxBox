"""Verify BoxBox .deb release packages and their CI build provenance before APT signing."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
from pathlib import Path
from typing import Callable

EXPECTED_ARCHES = ("amd64", "arm64")
SIGNER_WORKFLOW_PATH = ".github/workflows/appimages.yml"
STABLE_TAG_RE = re.compile(r"^v([0-9]+\.[0-9]+\.[0-9]+)$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
SHA1_RE = re.compile(r"^[0-9a-f]{40}$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")

CommandRunner = Callable[[list[str]], str]


def run_command(args: list[str]) -> str:
    result = subprocess.run(args, text=True, capture_output=True)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        raise RuntimeError(f"Command failed ({result.returncode}): {' '.join(args)}\n{detail}")
    return result.stdout


def validate_stable_tag(tag: str) -> str:
    match = STABLE_TAG_RE.fullmatch(tag)
    if not match:
        raise ValueError(f"Expected a stable release tag vX.Y.Z, got {tag!r}")
    return match.group(1)


def validate_repo(repo: str) -> str:
    if not REPO_RE.fullmatch(repo):
        raise ValueError(f"Invalid GitHub repository {repo!r}")
    return repo


def expected_deb_names(tag: str) -> list[tuple[str, str]]:
    validate_stable_tag(tag)
    return [(arch, f"boxbox-desktop-{tag}-{arch}.deb") for arch in EXPECTED_ARCHES]


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def ensure_regular_file(path: Path) -> None:
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected regular non-symlink file: {path}")


def resolve_tag_commit(repo: str, tag: str, runner: CommandRunner = run_command) -> str:
    validate_repo(repo)
    validate_stable_tag(tag)
    ref_data = json.loads(runner(["gh", "api", f"repos/{repo}/git/ref/tags/{tag}"]))
    obj = ref_data.get("object")
    if not isinstance(obj, dict):
        raise ValueError(f"Malformed git ref response for tag {tag}")
    obj_type = obj.get("type")
    obj_sha = obj.get("sha")
    if not isinstance(obj_sha, str) or not SHA1_RE.fullmatch(obj_sha):
        raise ValueError(f"Invalid git object SHA for tag {tag}: {obj_sha!r}")

    if obj_type == "commit":
        return obj_sha
    if obj_type == "tag":
        tag_data = json.loads(runner(["gh", "api", f"repos/{repo}/git/tags/{obj_sha}"]))
        target = tag_data.get("object")
        if not isinstance(target, dict) or target.get("type") != "commit":
            raise ValueError(f"Annotated tag {tag} does not point to a commit")
        commit_sha = target.get("sha")
        if not isinstance(commit_sha, str) or not SHA1_RE.fullmatch(commit_sha):
            raise ValueError(f"Invalid commit SHA for annotated tag {tag}: {commit_sha!r}")
        return commit_sha
    raise ValueError(f"Unexpected git object type for tag {tag}: {obj_type!r}")


def verify_trigger_binding(
    event_name: str,
    github_ref: str,
    github_sha: str,
    tag: str,
    tag_commit: str,
) -> None:
    validate_stable_tag(tag)
    if not SHA1_RE.fullmatch(tag_commit):
        raise ValueError(f"Invalid tag commit SHA: {tag_commit!r}")
    if event_name == "push":
        expected_ref = f"refs/tags/{tag}"
        if github_ref != expected_ref:
            raise ValueError(f"Workflow ref {github_ref!r} does not match {expected_ref!r}")
        if github_sha != tag_commit:
            raise ValueError(f"Workflow SHA {github_sha!r} does not match tag commit {tag_commit!r}")
        return
    if event_name == "workflow_dispatch":
        return
    raise ValueError(f"Unsupported trigger event for APT publishing: {event_name!r}")


def verify_deb_metadata(
    deb_path: Path,
    version: str,
    arch: str,
    runner: CommandRunner = run_command,
) -> str:
    ensure_regular_file(deb_path)
    fields = runner(["dpkg-deb", "-f", str(deb_path), "Package", "Version", "Architecture"])
    parsed: dict[str, str] = {}
    for line in fields.splitlines():
        if ":" not in line:
            continue
        key, value = line.split(":", 1)
        parsed[key.strip()] = value.strip()

    if parsed.get("Package") != "boxbox":
        raise ValueError(f"{deb_path.name}: expected Package 'boxbox', got {parsed.get('Package')!r}")
    if parsed.get("Architecture") != arch:
        raise ValueError(f"{deb_path.name}: expected Architecture {arch!r}, got {parsed.get('Architecture')!r}")
    pkg_version = parsed.get("Version", "")
    if not re.fullmatch(rf"{re.escape(version)}(?:-[0-9]+)?", pkg_version):
        raise ValueError(f"{deb_path.name}: expected Version matching {version!r}, got {pkg_version!r}")
    return sha256_file(deb_path)


def verify_same_run_checksum(deb_path: Path, actual_sha256: str) -> None:
    checksum_path = Path(f"{deb_path}.sha256")
    ensure_regular_file(checksum_path)
    lines = [line for line in checksum_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    if len(lines) != 1:
        raise ValueError(f"{checksum_path.name}: expected 1 checksum line, got {len(lines)}")
    parts = lines[0].split()
    if len(parts) != 2:
        raise ValueError(f"{checksum_path.name}: malformed checksum entry")
    expected_digest, recorded_name = parts
    if not SHA256_RE.fullmatch(expected_digest):
        raise ValueError(f"{checksum_path.name}: invalid sha256 digest")
    if Path(recorded_name).name != deb_path.name:
        raise ValueError(f"{checksum_path.name}: filename {recorded_name!r} does not match {deb_path.name!r}")
    if expected_digest != actual_sha256:
        raise ValueError(f"{deb_path.name}: sha256 mismatch against same-run artifact checksum")


def build_attestation_verify_command(
    deb_path: Path,
    repo: str,
    tag: str,
    tag_commit: str,
) -> list[str]:
    validate_repo(repo)
    validate_stable_tag(tag)
    if not SHA1_RE.fullmatch(tag_commit):
        raise ValueError(f"Invalid tag commit SHA: {tag_commit!r}")
    return [
        "gh",
        "attestation",
        "verify",
        str(deb_path),
        "--repo",
        repo,
        "--signer-workflow",
        f"{repo}/{SIGNER_WORKFLOW_PATH}",
        "--signer-digest",
        tag_commit,
        "--source-ref",
        f"refs/tags/{tag}",
        "--source-digest",
        tag_commit,
        "--deny-self-hosted-runners",
    ]


def verify_attestation(
    deb_path: Path,
    repo: str,
    tag: str,
    tag_commit: str,
    runner: CommandRunner = run_command,
) -> None:
    cmd = build_attestation_verify_command(deb_path, repo, tag, tag_commit)
    runner(cmd)


def verify_and_stage(
    source_dir: Path,
    stage_dir: Path,
    repo: str,
    tag: str,
    event_name: str,
    github_ref: str,
    github_sha: str,
    runner: CommandRunner = run_command,
) -> str:
    version = validate_stable_tag(tag)
    validate_repo(repo)
    tag_commit = resolve_tag_commit(repo, tag, runner=runner)
    verify_trigger_binding(event_name, github_ref, github_sha, tag, tag_commit)

    stage_dir.mkdir(parents=True, exist_ok=True)
    manifest_lines: list[str] = []
    for arch, filename in expected_deb_names(tag):
        deb_path = source_dir / filename
        digest = verify_deb_metadata(deb_path, version, arch, runner=runner)
        if event_name == "push":
            verify_same_run_checksum(deb_path, digest)
        verify_attestation(deb_path, repo, tag, tag_commit, runner=runner)
        shutil.copyfile(deb_path, stage_dir / filename)
        manifest_lines.append(f"{digest}  {filename}")

    manifest_path = stage_dir / "SHA256SUMS"
    manifest_path.write_text("\n".join(manifest_lines) + "\n", encoding="utf-8")
    return sha256_file(manifest_path)


def verify_staged_manifest(stage_dir: Path, tag: str, expected_manifest_sha256: str) -> None:
    validate_stable_tag(tag)
    if not SHA256_RE.fullmatch(expected_manifest_sha256):
        raise ValueError("Invalid expected manifest sha256")
    manifest_path = stage_dir / "SHA256SUMS"
    ensure_regular_file(manifest_path)
    actual_manifest_sha256 = sha256_file(manifest_path)
    if actual_manifest_sha256 != expected_manifest_sha256:
        raise ValueError("Staged SHA256SUMS digest does not match verified output")

    expected_files = [filename for _, filename in expected_deb_names(tag)]
    lines = [line for line in manifest_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    if len(lines) != len(expected_files):
        raise ValueError(f"Expected {len(expected_files)} manifest entries, got {len(lines)}")

    seen_files: list[str] = []
    for line in lines:
        parts = line.split()
        if len(parts) != 2:
            raise ValueError("Malformed SHA256SUMS line")
        expected_digest, filename = parts
        if not SHA256_RE.fullmatch(expected_digest):
            raise ValueError(f"Invalid digest in SHA256SUMS for {filename!r}")
        if filename not in expected_files or filename in seen_files:
            raise ValueError(f"Unexpected file in SHA256SUMS: {filename!r}")
        deb_path = stage_dir / filename
        ensure_regular_file(deb_path)
        if sha256_file(deb_path) != expected_digest:
            raise ValueError(f"Digest mismatch for staged package {filename}")
        seen_files.append(filename)

    if seen_files != expected_files:
        raise ValueError("Staged packages do not match expected architecture set")


def main() -> None:
    parser = argparse.ArgumentParser(description="Verify BoxBox .deb provenance for APT publishing.")
    parser.add_argument("--tag", required=True)
    parser.add_argument("--check-staged", action="store_true")
    parser.add_argument("--source-dir", type=Path)
    parser.add_argument("--stage-dir", type=Path, required=True)
    parser.add_argument("--expected-manifest-sha256")
    args = parser.parse_args()

    if args.check_staged:
        if not args.expected_manifest_sha256:
            raise SystemExit("--expected-manifest-sha256 is required with --check-staged")
        verify_staged_manifest(args.stage_dir, args.tag, args.expected_manifest_sha256)
        return

    if not args.source_dir:
        raise SystemExit("--source-dir is required")
    manifest_sha256 = verify_and_stage(
        source_dir=args.source_dir,
        stage_dir=args.stage_dir,
        repo=os.environ["GITHUB_REPOSITORY"],
        tag=args.tag,
        event_name=os.environ["GITHUB_EVENT_NAME"],
        github_ref=os.environ.get("GITHUB_REF", ""),
        github_sha=os.environ.get("GITHUB_SHA", ""),
    )
    github_output = os.environ.get("GITHUB_OUTPUT")
    if github_output:
        with Path(github_output).open("a", encoding="utf-8") as handle:
            handle.write(f"manifest_sha256={manifest_sha256}\n")
    print(f"Verified APT packages for {args.tag} (manifest_sha256={manifest_sha256})")


if __name__ == "__main__":
    main()
