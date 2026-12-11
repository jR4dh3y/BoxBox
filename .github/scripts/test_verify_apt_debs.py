import json
import tempfile
import unittest
from pathlib import Path

from verify_apt_debs import (
    build_attestation_verify_command,
    resolve_tag_commit,
    sha256_file,
    validate_repo,
    validate_stable_tag,
    verify_and_stage,
    verify_deb_metadata,
    verify_same_run_checksum,
    verify_staged_manifest,
    verify_trigger_binding,
)

COMMIT_SHA = "a" * 40
TAG_OBJ_SHA = "b" * 40


class VerifyAptDebsTests(unittest.TestCase):
    def test_validate_stable_tag(self):
        self.assertEqual(validate_stable_tag("v0.5.0"), "0.5.0")
        for bad in ("v0.5.0-rc.1", "0.5.0", "master", "v0.5.0/evil", "v0.5.0;id"):
            with self.subTest(tag=bad), self.assertRaises(ValueError):
                validate_stable_tag(bad)

    def test_validate_repo(self):
        self.assertEqual(validate_repo("jR4dh3y/BoxBox"), "jR4dh3y/BoxBox")
        for bad in ("jR4dh3y", "jR4dh3y/BoxBox/extra", "https://github.com/a/b", "a/b;id"):
            with self.subTest(repo=bad), self.assertRaises(ValueError):
                validate_repo(bad)

    def test_resolve_tag_commit_lightweight_and_annotated(self):
        def lightweight_runner(args: list[str]) -> str:
            self.assertEqual(args, ["gh", "api", "repos/jR4dh3y/BoxBox/git/ref/tags/v0.5.0"])
            return json.dumps({"object": {"type": "commit", "sha": COMMIT_SHA}})

        self.assertEqual(resolve_tag_commit("jR4dh3y/BoxBox", "v0.5.0", runner=lightweight_runner), COMMIT_SHA)

        calls: list[list[str]] = []

        def annotated_runner(args: list[str]) -> str:
            calls.append(args)
            if args[-1].endswith("/git/ref/tags/v0.5.0"):
                return json.dumps({"object": {"type": "tag", "sha": TAG_OBJ_SHA}})
            if args[-1].endswith(f"/git/tags/{TAG_OBJ_SHA}"):
                return json.dumps({"object": {"type": "commit", "sha": COMMIT_SHA}})
            raise AssertionError(f"unexpected call: {args}")

        self.assertEqual(resolve_tag_commit("jR4dh3y/BoxBox", "v0.5.0", runner=annotated_runner), COMMIT_SHA)
        self.assertEqual(len(calls), 2)

        def bad_type_runner(_args: list[str]) -> str:
            return json.dumps({"object": {"type": "blob", "sha": COMMIT_SHA}})

        with self.assertRaises(ValueError):
            resolve_tag_commit("jR4dh3y/BoxBox", "v0.5.0", runner=bad_type_runner)

    def test_verify_trigger_binding(self):
        verify_trigger_binding("push", "refs/tags/v0.5.0", COMMIT_SHA, "v0.5.0", COMMIT_SHA)
        verify_trigger_binding("workflow_dispatch", "refs/heads/master", "c" * 40, "v0.5.0", COMMIT_SHA)

        with self.assertRaises(ValueError):
            verify_trigger_binding("push", "refs/heads/master", COMMIT_SHA, "v0.5.0", COMMIT_SHA)
        with self.assertRaises(ValueError):
            verify_trigger_binding("push", "refs/tags/v0.5.0", "c" * 40, "v0.5.0", COMMIT_SHA)
        with self.assertRaises(ValueError):
            verify_trigger_binding("pull_request", "refs/tags/v0.5.0", COMMIT_SHA, "v0.5.0", COMMIT_SHA)

    def test_build_attestation_verify_command(self):
        cmd = build_attestation_verify_command(
            Path("debs/boxbox-desktop-v0.5.0-amd64.deb"),
            "jR4dh3y/BoxBox",
            "v0.5.0",
            COMMIT_SHA,
        )
        self.assertEqual(
            cmd,
            [
                "gh",
                "attestation",
                "verify",
                "debs/boxbox-desktop-v0.5.0-amd64.deb",
                "--repo",
                "jR4dh3y/BoxBox",
                "--signer-workflow",
                "jR4dh3y/BoxBox/.github/workflows/appimages.yml",
                "--signer-digest",
                COMMIT_SHA,
                "--source-ref",
                "refs/tags/v0.5.0",
                "--source-digest",
                COMMIT_SHA,
                "--deny-self-hosted-runners",
            ],
        )

    def test_verify_deb_metadata_and_symlink_rejection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            deb = root / "boxbox-desktop-v0.5.0-amd64.deb"
            deb.write_bytes(b"deb-bytes")

            def ok_dpkg(_args: list[str]) -> str:
                return "Package: boxbox\nVersion: 0.5.0-1\nArchitecture: amd64\n"

            digest = verify_deb_metadata(deb, "0.5.0", "amd64", runner=ok_dpkg)
            self.assertEqual(digest, sha256_file(deb))

            link = root / "link.deb"
            link.symlink_to(deb)
            with self.assertRaises(ValueError):
                verify_deb_metadata(link, "0.5.0", "amd64", runner=ok_dpkg)

            for bad_meta in (
                "Package: evil\nVersion: 0.5.0-1\nArchitecture: amd64\n",
                "Package: boxbox\nVersion: 0.5.0~rc.1-1\nArchitecture: amd64\n",
                "Package: boxbox\nVersion: 0.4.9-1\nArchitecture: amd64\n",
                "Package: boxbox\nVersion: 0.5.0-1\nArchitecture: arm64\n",
            ):
                with self.subTest(meta=bad_meta), self.assertRaises(ValueError):
                    verify_deb_metadata(deb, "0.5.0", "amd64", runner=lambda _a, m=bad_meta: m)

    def test_verify_same_run_checksum(self):
        with tempfile.TemporaryDirectory() as tmp:
            deb = Path(tmp) / "boxbox-desktop-v0.5.0-amd64.deb"
            deb.write_bytes(b"deb-bytes")
            digest = sha256_file(deb)
            checksum = Path(f"{deb}.sha256")
            checksum.write_text(f"{digest}  {deb.name}\n", encoding="utf-8")
            verify_same_run_checksum(deb, digest)

            checksum.write_text(f"{'0' * 64}  {deb.name}\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                verify_same_run_checksum(deb, digest)

            checksum.write_text(f"{digest}  other.deb\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                verify_same_run_checksum(deb, digest)

    def test_verify_and_stage_push_and_dispatch_end_to_end(self):
        for event_name, with_checksums in (("push", True), ("workflow_dispatch", False)):
            with self.subTest(event=event_name), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                src = root / "debs"
                stage = root / "verified"
                src.mkdir()
                for arch in ("amd64", "arm64"):
                    deb = src / f"boxbox-desktop-v0.5.0-{arch}.deb"
                    deb.write_bytes(f"payload-{arch}".encode())
                    if with_checksums:
                        Path(f"{deb}.sha256").write_text(f"{sha256_file(deb)}  {deb.name}\n", encoding="utf-8")

                attestation_calls: list[list[str]] = []

                def fake_runner(args: list[str]) -> str:
                    if args[:2] == ["gh", "api"]:
                        return json.dumps({"object": {"type": "commit", "sha": COMMIT_SHA}})
                    if args[0] == "dpkg-deb":
                        arch = "amd64" if "amd64" in args[2] else "arm64"
                        return f"Package: boxbox\nVersion: 0.5.0-1\nArchitecture: {arch}\n"
                    if args[:3] == ["gh", "attestation", "verify"]:
                        attestation_calls.append(args)
                        return "Verification succeeded!"
                    raise AssertionError(f"unexpected command: {args}")

                manifest_sha = verify_and_stage(
                    source_dir=src,
                    stage_dir=stage,
                    repo="jR4dh3y/BoxBox",
                    tag="v0.5.0",
                    event_name=event_name,
                    github_ref="refs/tags/v0.5.0" if event_name == "push" else "refs/heads/master",
                    github_sha=COMMIT_SHA if event_name == "push" else "d" * 40,
                    runner=fake_runner,
                )
                self.assertEqual(len(attestation_calls), 2)
                verify_staged_manifest(stage, "v0.5.0", manifest_sha)

                # Fail closed if manifest digest does not match or a staged .deb is altered.
                with self.assertRaises(ValueError):
                    verify_staged_manifest(stage, "v0.5.0", "0" * 64)
                (stage / "boxbox-desktop-v0.5.0-amd64.deb").write_bytes(b"tampered")
                with self.assertRaises(ValueError):
                    verify_staged_manifest(stage, "v0.5.0", manifest_sha)

    def test_verify_and_stage_fails_closed_on_attestation_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / "debs"
            stage = root / "verified"
            src.mkdir()
            for arch in ("amd64", "arm64"):
                (src / f"boxbox-desktop-v0.5.0-{arch}.deb").write_bytes(f"payload-{arch}".encode())

            def failing_attest_runner(args: list[str]) -> str:
                if args[:2] == ["gh", "api"]:
                    return json.dumps({"object": {"type": "commit", "sha": COMMIT_SHA}})
                if args[0] == "dpkg-deb":
                    arch = "amd64" if "amd64" in args[2] else "arm64"
                    return f"Package: boxbox\nVersion: 0.5.0-1\nArchitecture: {arch}\n"
                if args[:3] == ["gh", "attestation", "verify"]:
                    raise RuntimeError("no attestations found")
                raise AssertionError(f"unexpected command: {args}")

            with self.assertRaises(RuntimeError):
                verify_and_stage(
                    source_dir=src,
                    stage_dir=stage,
                    repo="jR4dh3y/BoxBox",
                    tag="v0.5.0",
                    event_name="workflow_dispatch",
                    github_ref="refs/heads/master",
                    github_sha="d" * 40,
                    runner=failing_attest_runner,
                )
            self.assertFalse((stage / "SHA256SUMS").exists())
