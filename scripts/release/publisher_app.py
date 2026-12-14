"""Creates and installs the GitHub App that publishes Margin releases.

Run by scripts/release/setup-publisher.sh. Serves a page on 127.0.0.1 that
posts the app manifest to GitHub, converts GitHub's one-time code into the
app and pipes its private key straight into `gh secret set` (never shown,
passed as an argument or written to disk). Then it opens the install page and
watches the app's installations with the app's own JWT: an installation that
reaches more than the target repository is removed within seconds, before any
installation token exists for it. Prints "slug client_id" once the app is
installed on the target repository alone.

Usage: python3 publisher_app.py <app name> <source repo> <target repo> <secret name>
"""

import base64
import html
import http.server
import json
import os
import secrets
import subprocess
import sys
import time
import urllib.parse
import urllib.request
import webbrowser

PERMISSIONS = {"contents": "write", "metadata": "read"}
POLL_SECONDS = 2
DEADLINE_SECONDS = 1800


def api(method, path, token=None, scheme="Bearer", body=None):
    headers = {"Accept": "application/vnd.github+json"}
    if token:
        headers["Authorization"] = f"{scheme} {token}"
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    request = urllib.request.Request(
        f"https://api.github.com{path}", data=data, method=method, headers=headers
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        payload = response.read()
    return json.loads(payload) if payload else None


def app_jwt(app):
    """A 5-minute JWT for the app, signed by openssl reading the key from a pipe."""

    def b64(data):
        return base64.urlsafe_b64encode(data).rstrip(b"=")

    now = int(time.time())
    claims = {"iat": now - 60, "exp": now + 300, "iss": app["client_id"]}
    signing_input = b64(b'{"alg":"RS256","typ":"JWT"}') + b"." + b64(json.dumps(claims).encode())
    read, write = os.pipe()
    os.write(write, app["pem"].encode())
    os.close(write)
    try:
        signed = subprocess.run(
            ["openssl", "dgst", "-sha256", "-sign", f"/dev/fd/{read}"],
            input=signing_input,
            pass_fds=(read,),
            capture_output=True,
            check=True,
        )
    finally:
        os.close(read)
    return (signing_input + b"." + b64(signed.stdout)).decode()


def installed_repositories(installation_id, jwt):
    """Full names of the repositories an installation reaches, read with a
    token limited to Metadata read, revoked before returning."""
    token = api(
        "POST",
        f"/app/installations/{installation_id}/access_tokens",
        jwt,
        body={"permissions": {"metadata": "read"}},
    )["token"]
    try:
        names, page = [], 1
        while True:
            listed = api("GET", f"/installation/repositories?per_page=100&page={page}", token, "token")
            names += [repo["full_name"] for repo in listed["repositories"]]
            if len(names) >= listed["total_count"] or not listed["repositories"]:
                return names
            page += 1
    finally:
        api("DELETE", "/installation/token", token, "token")


def enforce_scope(jwt, owner, target_repo, log=lambda message: print(message, file=sys.stderr)):
    """Removes every installation of the app that reaches anything but
    `target_repo` and returns the id of the one that reaches exactly it, or
    None. An installation on all repositories, on another account or with
    other permissions is removed without ever creating a token for it."""
    accepted = None
    for installation in api("GET", "/app/installations?per_page=100", jwt):
        installation_id = installation["id"]
        reason = None
        if installation["repository_selection"] != "selected":
            reason = "it was installed on all repositories"
        elif installation["account"]["login"] != owner:
            reason = "it was installed on another account"
        elif installation["permissions"] != PERMISSIONS:
            reason = "it has other permissions"
        else:
            try:
                names = installed_repositories(installation_id, jwt)
            except Exception:
                names = None
            if names is None:
                reason = "its repositories could not be checked"
            elif names != [target_repo]:
                reason = f"it reaches {len(names)} repositories, not only {target_repo}"
        if reason or accepted is not None:
            api("DELETE", f"/app/installations/{installation_id}", jwt)
            log(f"Removed an installation because {reason or 'another one is already correct'}.")
            continue
        accepted = installation_id
    return accepted


class Wizard:
    def __init__(self, app_name, source_repo, target_repo, secret_name):
        self.app_name = app_name
        self.source_repo = source_repo
        self.target_repo = target_repo
        self.secret_name = secret_name
        self.owner = source_repo.split("/")[0]
        self.state = secrets.token_urlsafe(24)
        self.app = {}
        self.error = None
        self.poll_failed = False

    def install_url(self):
        return f"https://github.com/apps/{self.app['slug']}/installations/new"

    def handler(self):
        wizard = self

        class Handler(http.server.BaseHTTPRequestHandler):
            # A connection that sends nothing must not hold up the guard.
            timeout = POLL_SECONDS

            def log_message(self, *args):
                pass

            def reply(self, body):
                data = body.encode()
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                port = self.server.server_address[1]
                # Only this machine's own browser tab, not a page that rebinds DNS.
                if self.headers.get("Host") != f"127.0.0.1:{port}":
                    self.send_error(403)
                    return
                url = urllib.parse.urlparse(self.path)
                query = urllib.parse.parse_qs(url.query)
                if url.path == "/" and not wizard.app:
                    self.reply(wizard.manifest_page(f"http://127.0.0.1:{port}"))
                elif (url.path == "/created" and not wizard.app
                      and query.get("state") == [wizard.state] and query.get("code")):
                    if wizard.create(query["code"][0]):
                        self.send_response(302)
                        self.send_header("Location", wizard.install_url())
                        self.end_headers()
                    else:
                        self.reply("<p>Storing the app key failed. Go back to the terminal.</p>")
                elif url.path == "/installed" and wizard.app:
                    self.reply("<p>Checking the installation. Go back to the terminal.</p>")
                else:
                    self.send_error(404)

        return Handler

    def manifest_page(self, base):
        manifest = {
            "name": self.app_name,
            "url": f"https://github.com/{self.target_repo}",
            "description": f"Publishes signed Margin releases from {self.source_repo} to {self.target_repo}.",
            "public": False,
            "redirect_url": f"{base}/created",
            "setup_url": f"{base}/installed",
            "hook_attributes": {"url": f"https://github.com/{self.target_repo}", "active": False},
            "default_events": [],
            "default_permissions": PERMISSIONS,
        }
        return (
            "<!doctype html><title>Create the Margin publisher app</title>"
            f"<form method=post action='https://github.com/settings/apps/new?state={self.state}'>"
            f"<input type=hidden name=manifest value='{html.escape(json.dumps(manifest), quote=True)}'>"
            "<p>Continue to GitHub to review the app before creating it.</p>"
            "<button>Continue to GitHub</button></form>"
            "<script>document.forms[0].submit()</script>"
        )

    def create(self, code):
        created = api("POST", f"/app-manifests/{urllib.parse.quote(code)}/conversions")
        self.app.update(slug=created["slug"], client_id=created["client_id"], pem=created["pem"])
        stored = subprocess.run(
            ["gh", "secret", "set", self.secret_name, "--env", "release", "--repo", self.source_repo],
            input=self.app["pem"].encode(),
            stdout=subprocess.DEVNULL,
        )
        if stored.returncode != 0:
            self.error = f"app {self.app['slug']} was created but storing its key failed"
            return False
        print(f"Created {self.app['slug']}; its key is in {self.secret_name}.", file=sys.stderr)
        return True

    def guard(self):
        """One poll of the installations: the accepted installation id or
        None. API errors are logged and retried on the next poll."""
        removed = []
        self.poll_failed = False
        try:
            accepted = enforce_scope(app_jwt(self.app), self.owner, self.target_repo, removed.append)
        except Exception as err:
            print(f"Checking the installations failed ({type(err).__name__}: {err}); retrying.",
                  file=sys.stderr)
            self.poll_failed = True
            accepted = None
        for message in removed:
            print(f"{message} Install it again with \"Only select repositories\" → "
                  f"{self.target_repo.split('/')[1]}: {self.install_url()}", file=sys.stderr)
        return accepted

    def run(self):
        server = http.server.HTTPServer(("127.0.0.1", 0), self.handler())
        server.timeout = POLL_SECONDS
        start = f"http://127.0.0.1:{server.server_address[1]}/"
        print(f"If no browser opened, visit {start}", file=sys.stderr)
        webbrowser.open(start)
        deadline = time.time() + DEADLINE_SECONDS
        installation = None
        while installation is None and self.error is None and time.time() < deadline:
            server.handle_request()
            if self.app:
                installation = self.guard()
        if self.error:
            sys.exit(self.error)
        if not self.app:
            sys.exit("timed out before the app was created")
        # A last sweep: removes a broad installation made after the final
        # poll, or accepts a correct one.
        for _ in range(3):
            if installation is not None:
                break
            installation = self.guard()
            if not self.poll_failed:
                break
            time.sleep(POLL_SECONDS)
        if installation is None and self.poll_failed:
            sys.exit(f"timed out and could not check {self.app['slug']}'s installations: one may still "
                     f"reach more than {self.target_repo}. Remove it at https://github.com/settings/installations "
                     f"(the key is stored in {self.secret_name})")
        if installation is None:
            sys.exit(f"timed out before {self.app['slug']} was installed on {self.target_repo} alone; "
                     f"its key is stored in {self.secret_name}")
        print(f"Installed on {self.target_repo} only.", file=sys.stderr)
        print(f"{self.app['slug']} {self.app['client_id']}")


if __name__ == "__main__":
    Wizard(*sys.argv[1:5]).run()
