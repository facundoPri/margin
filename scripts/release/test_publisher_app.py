"""Behaviour of the publisher app's installation guard, against a fake GitHub API.

Run: python3 -m unittest discover -s scripts/release -p 'test_*.py'
"""

import unittest
from unittest import mock

import publisher_app

OWNER = "facundoPri"
TARGET = "facundoPri/margin-releases"


def installation(installation_id, selection, login=OWNER, permissions=None):
    return {
        "id": installation_id,
        "repository_selection": selection,
        "account": {"login": login},
        "permissions": permissions or dict(publisher_app.PERMISSIONS),
    }


class FakeGitHub:
    """Records every call; answers from installations and their repositories."""

    def __init__(self, installations, repositories=None, fail_listing=False):
        self.installations = installations
        self.repositories = repositories or {}
        self.fail_listing = fail_listing
        self.calls = []
        self.tokens = {}

    def __call__(self, method, path, token=None, scheme="Bearer", body=None):
        self.calls.append((method, path, body))
        if (method, path) == ("GET", "/app/installations?per_page=100"):
            return self.installations
        if method == "POST" and path.endswith("/access_tokens"):
            installation_id = int(path.split("/")[3])
            token = f"t{installation_id}"
            self.tokens[token] = installation_id
            return {"token": token}
        if method == "GET" and path.startswith("/installation/repositories"):
            if self.fail_listing:
                raise OSError("network down")
            names = self.repositories[self.tokens[token]]
            return {"total_count": len(names), "repositories": [{"full_name": n} for n in names]}
        if method == "DELETE":
            return None
        raise AssertionError(f"unexpected call {method} {path}")

    def minted(self):
        return [call for call in self.calls if call[0] == "POST"]

    def removed(self):
        return [path for method, path, _ in self.calls if method == "DELETE" and path.startswith("/app/")]

    def revoked(self):
        return [path for method, path, _ in self.calls if (method, path) == ("DELETE", "/installation/token")]


class EnforceScope(unittest.TestCase):
    def run_guard(self, github):
        messages = []
        with mock.patch.object(publisher_app, "api", github):
            accepted = publisher_app.enforce_scope("jwt", OWNER, TARGET, messages.append)
        return accepted, messages

    def test_an_installation_on_all_repositories_is_removed_without_a_token(self):
        github = FakeGitHub([installation(7, "all")])
        accepted, messages = self.run_guard(github)
        self.assertIsNone(accepted)
        self.assertEqual(github.removed(), ["/app/installations/7"])
        self.assertEqual(github.minted(), [])
        self.assertIn("all repositories", messages[0])

    def test_the_target_alone_is_accepted_with_a_metadata_only_token_that_is_revoked(self):
        github = FakeGitHub([installation(8, "selected")], {8: [TARGET]})
        accepted, messages = self.run_guard(github)
        self.assertEqual(accepted, 8)
        self.assertEqual(github.removed(), [])
        self.assertEqual(github.minted(), [("POST", "/app/installations/8/access_tokens",
                                            {"permissions": {"metadata": "read"}})])
        self.assertEqual(len(github.revoked()), 1)
        self.assertEqual(messages, [])

    def test_extra_repositories_are_removed_and_never_named(self):
        github = FakeGitHub([installation(9, "selected")], {9: [TARGET, "facundoPri/private-notes"]})
        accepted, messages = self.run_guard(github)
        self.assertIsNone(accepted)
        self.assertEqual(github.removed(), ["/app/installations/9"])
        self.assertEqual(len(github.revoked()), 1)
        self.assertNotIn("private-notes", " ".join(messages))

    def test_other_permissions_or_accounts_are_removed_without_a_token(self):
        github = FakeGitHub([
            installation(10, "selected", permissions={"contents": "write", "metadata": "read", "actions": "write"}),
            installation(11, "selected", login="someone-else"),
        ])
        accepted, _ = self.run_guard(github)
        self.assertIsNone(accepted)
        self.assertEqual(github.removed(), ["/app/installations/10", "/app/installations/11"])
        self.assertEqual(github.minted(), [])

    def test_an_installation_whose_repositories_cannot_be_read_is_removed(self):
        github = FakeGitHub([installation(12, "selected")], {12: [TARGET]}, fail_listing=True)
        accepted, messages = self.run_guard(github)
        self.assertIsNone(accepted)
        self.assertEqual(github.removed(), ["/app/installations/12"])
        self.assertEqual(len(github.revoked()), 1)
        self.assertIn("could not be checked", messages[0])


class Poll(unittest.TestCase):
    def wizard(self):
        wizard = publisher_app.Wizard("app", "facundoPri/margin", TARGET, "SECRET")
        wizard.app.update(slug="app", client_id="id", pem="unused")
        return wizard

    def test_an_api_error_is_retried_on_the_next_poll(self):
        def down(*args, **kwargs):
            raise OSError("502 Bad Gateway")

        github = FakeGitHub([installation(13, "all")])
        wizard = self.wizard()
        with mock.patch.object(publisher_app, "app_jwt", lambda app: "jwt"), \
                mock.patch("sys.stderr"):
            with mock.patch.object(publisher_app, "api", down):
                self.assertIsNone(wizard.guard())
            with mock.patch.object(publisher_app, "api", github):
                self.assertIsNone(wizard.guard())
        self.assertEqual(github.removed(), ["/app/installations/13"])


if __name__ == "__main__":
    unittest.main()
