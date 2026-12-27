"""Offline publication policy tests. No account, registry or release operations."""
import hashlib
import json
import unittest
from unittest.mock import patch, Mock

import release as r


def env(mode="initial", version="0.1.0"):
    confirm = f"{r.NAME}@{version}"
    return dict(MODE=mode, CONFIRM=confirm, GITHUB_REPOSITORY=r.REPO,
                GITHUB_REF="refs/heads/main", GITHUB_EVENT_NAME="workflow_dispatch",
                GITHUB_RUN_ATTEMPT="1", GITHUB_SHA="a"*40, GITHUB_RUN_NUMBER="12",
                APPROVAL=f"{'a'*40}:12:{mode}:{confirm}")


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        # Never emit mock publication messages into live CI logs.
        output = patch("builtins.print")
        output.start()
        self.addCleanup(output.stop)

    def test_allowed_modes(self):
        for mode, version in (("initial", "0.1.0"), ("github", "0.1.0"),
                              ("trusted", "0.1.1"), ("github", "0.2.0")):
            r.authorize(env(mode, version), version)

    def test_no_writes_from_unapproved_events(self):
        for key, value in dict(GITHUB_REPOSITORY="other/repo", GITHUB_REF="refs/heads/dev",
                               GITHUB_EVENT_NAME="push", GITHUB_RUN_ATTEMPT="2",
                               GITHUB_SHA="b"*40, GITHUB_RUN_NUMBER="13",
                               CONFIRM="other", APPROVAL="", MODE="verify").items():
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                r.authorize({**env(), key:value}, r.FIRST)

    def test_no_authentication_fallback(self):
        for mode, version in (("initial", "0.1.1"), ("trusted", "0.1.0"), ("check", "0.1.0")):
            with self.assertRaises(RuntimeError):
                r.authorize(env(mode, version), version)

    @patch.object(r, "get")
    def test_initial_must_be_unused(self, get):
        get.return_value=(404,b"")
        r.unused(r.FIRST)
        self.assertEqual(get.call_count,4)
        for pos in range(4):
            for status in (200, 302, 401, 403, 429, 503):
                get.side_effect=[(404,b"")]*pos+[(status,b"")]
                with self.assertRaises(RuntimeError):
                    r.unused(r.FIRST)

    @patch.object(r, "get")
    def test_follow_up_must_have_history(self,get):
        old=json.dumps(dict(name=r.NAME,vers=r.FIRST)).encode()
        get.side_effect=[(404,b""),(200,old)]
        r.unused("0.1.1")
        for history in [(404,b""),(200,b""),(200,old.replace(b"0.1.0",b"0.1.1"))]:
            get.side_effect=[(404,b""),history]
            with self.assertRaises(RuntimeError):
                r.unused("0.1.1")

    @patch.object(r, "get")
    def test_missing_guide(self, get):
        html=(r.NAME+" "+r.REPO).encode()
        for bad in [(404,b""),(200,b""),(302,html),(200,r.NAME.encode())]:
            get.side_effect=[(200,html), bad]
            with self.assertRaises(RuntimeError):
                r.validate_site()

    @patch.object(r, "archive")
    @patch.object(r, "gh")
    def test_release_and_tag(self,gh,archive):
        digest=hashlib.sha256(b"example").hexdigest()
        archive.return_value=Mock()
        archive.return_value.name="artifact.crate"
        archive.return_value.read_bytes.return_value=b"example"
        release=dict(draft=False,prerelease=False,assets=[dict(name="artifact.crate",digest="sha256:"+digest)])
        tag={"object":{"sha":"abc"}}
        gh.side_effect=[tag,release]
        self.assertEqual(r.check_release(r.FIRST,"abc"),digest)
        for change in (dict(assets=[]),dict(draft=True),dict(prerelease=True),
                       dict(assets=[dict(name="artifact.crate",digest="sha256:wrong")])):
            gh.side_effect=[tag,{**release,**change}]
            with self.assertRaises(RuntimeError):
                r.check_release(r.FIRST,"abc")
        gh.side_effect=[tag]
        with self.assertRaises(RuntimeError):
            r.check_release(r.FIRST,"other")

    @patch.object(r.time, "sleep")
    @patch.object(r, "get")
    def test_registry_checksum_and_delayed_index(self,get,sleep):
        payload=b"public crate"
        digest=hashlib.sha256(payload).hexdigest()
        row=dict(name=r.NAME,vers=r.FIRST,cksum=digest,yanked=False)
        get.side_effect=[(404,b""),(200,json.dumps(row).encode()),(200,payload)]
        r.check_registry(r.FIRST,digest)
        sleep.assert_called_once()
        for change,download in [({},b"wrong"),({"yanked":True},payload),({"cksum":"no"},payload)]:
            get.side_effect=[(200,json.dumps({**row,**change}).encode()),(200,download)]
            with self.assertRaises(RuntimeError):
                r.check_registry(r.FIRST,digest)

    @patch.object(r.time, "sleep")
    @patch.object(r, "get")
    def test_docs_wait_and_timeout(self,get,sleep):
        get.side_effect=[(404,b""),(200,b"dasta_excel_inspector pub fn inspect")]
        r.check_docs(r.FIRST)
        sleep.assert_called_once()
        get.side_effect=None
        get.return_value=(404,b"")
        with self.assertRaisesRegex(RuntimeError, "Documentation not yet confirmed"):
            r.check_docs(r.FIRST)
