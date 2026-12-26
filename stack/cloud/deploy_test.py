# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The example workflows that deploy (deploy-*.yml), run step by step with bash.

The container tool and the clouds' command lines are stand-ins that write down
how they were called, and GitHub's token service is a small server on this
machine, so nothing leaves it. The tests show what the steps do with the
answers that the clouds document. They do not show that a cloud accepts them.

Run: python3 -B stack/cloud/deploy_test.py (Linux or macOS, with bash, curl and jq).
"""

import http.server
import json
import os
from pathlib import Path
import re
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
import unittest
import urllib.parse

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "app"))
from release_test import steps  # noqa: E402

IDENTITY = "EXAMPLE-IDENTITY"
REQUEST = "EXAMPLE-REQUEST"
KEY = "EXAMPLE-KEY"
DIGEST = "sha256:" + "5e" * 32
OLD = "sha256:" + "01" * 32
NAMES = ["uses", "Check the settings", "Build", "Sign in", "Push", "Deploy", "Check what runs"]

# What the repository's settings hold, by the names in the workflows.
VARS = {
    "google": {
        "GOOGLE_REPOSITORY": "europe-west4-docker.pkg.dev/shop/apps/notes",
        "GOOGLE_PROVIDER": "projects/7/locations/global/workloadIdentityPools/github/providers/github",
        "GOOGLE_SERVICE_ACCOUNT": "deploy@shop.iam.gserviceaccount.com",
        "GOOGLE_PROJECT": "shop",
        "GOOGLE_REGION": "europe-west4",
        "GOOGLE_SERVICE": "notes",
    },
    "aws": {
        "AWS_REPOSITORY": "123456789012.dkr.ecr.eu-west-1.amazonaws.com/notes",
        "AWS_ROLE": "arn:aws:iam::123456789012:role/deploy",
        "AWS_REGION": "eu-west-1",
        "AWS_CLUSTER": "main",
        "AWS_SERVICE": "notes",
        "AWS_CONTAINER": "app",
    },
    "azure": {
        "AZURE_REGISTRY": "shopregistry",
        "AZURE_REPOSITORY": "shopregistry.azurecr.io/notes",
        "AZURE_TENANT": "tenant-id",
        "AZURE_SUBSCRIPTION": "subscription-id",
        "AZURE_CLIENT": "client-id",
        "AZURE_GROUP": "shop",
        "AZURE_APP": "notes",
        "AZURE_CONTAINER": "app",
    },
}
AUDIENCE = {
    "google": "https://iam.googleapis.com/" + VARS["google"]["GOOGLE_PROVIDER"],
    "aws": "sts.amazonaws.com",
    "azure": "api://AzureADTokenExchange",
}

# Every command that is not the real one. FAKE says what goes wrong.
STAND_IN = r'''
import json, os, sys
from pathlib import Path

tool, args = Path(sys.argv[1]).name, sys.argv[2:]
fake, here = os.environ["FAKE"], Path(os.environ["FAKE_DIR"])
given = sys.stdin.read() if "--password-stdin" in args else None
with open(here / "calls", "a") as out:
    out.write(json.dumps([tool, args, given]) + "\n")


def option(name):
    for at, arg in enumerate(args):
        if arg == name:
            return args[at + 1]
        if arg.startswith(name + "="):
            return arg.split("=", 1)[1]
    sys.exit(f"stand-in: {tool} got no {name}: {args}")


def key_is_there():
    if os.environ.get("AWS_SHARED_CREDENTIALS_FILE") is None or KEY not in Path(os.environ["AWS_SHARED_CREDENTIALS_FILE"]).read_text():
        sys.exit("stand-in: no credentials")


KEY, DIGEST, OLD = "EXAMPLE-KEY", "sha256:" + "5e" * 32, "sha256:" + "01" * 32
words = [arg for arg in args if not arg.startswith("-")]
command = " ".join(words[:3])
if fake and (tool + " " + " ".join(args)).startswith(fake):
    sys.exit(f"stand-in: {fake} fails")
image = json.loads((here / "image").read_text()) if (here / "image").exists() else "old@" + OLD
rolled_back = "app@" + OLD if fake == "goes back" else image

if tool == "sleep":
    pass
elif tool == "docker":
    if args[0] == "image":
        repository = args[-1].rsplit(":", 1)[0]
        print({"no digest": "", "short digest": f"{repository}@sha256:5e", "another repository": f"x/{repository}@{DIGEST}"}
              .get(fake, f"{repository}@{DIGEST}"))
elif command == "iam workload-identity-pools create-cred-config":
    identity = Path(option("--credential-source-file")).read_text()
    Path(option("--output-file")).write_text(json.dumps({"identity": identity}))
elif command.startswith("auth login"):
    if json.loads(Path(option("--cred-file")).read_text())["identity"] != "EXAMPLE-IDENTITY":
        sys.exit("stand-in: another identity")
elif command == "auth print-access-token":
    print(KEY)
elif command == "run services update":
    (here / "image").write_text(json.dumps(option("--image")))
elif command == "run services describe":
    traffic = [{"percent": 100, "revisionName": "notes-1"}] if fake == "traffic stays" else [{"percent": 100, "latestRevision": True}]
    print(json.dumps({
        "spec": {"template": {"spec": {"containers": [{"image": rolled_back}]}}},
        "status": {"latestCreatedRevisionName": "notes-2", "traffic": traffic,
                   "latestReadyRevisionName": "notes-1" if fake == "not ready" else "notes-2"}}))
elif command.startswith("sts assume-role-with-web-identity"):
    if Path(option("--web-identity-token").removeprefix("file://")).read_text() != "EXAMPLE-IDENTITY":
        sys.exit("stand-in: another identity")
    print(json.dumps({"Credentials": {"AccessKeyId": "EXAMPLE-ID", "SecretAccessKey": KEY, "SessionToken": "EXAMPLE-SESSION"}}))
elif command == "ecr get-login-password":
    key_is_there()
    print(KEY)
elif command.startswith("ecs "):
    key_is_there()
    if command.startswith("ecs describe-services"):
        (here / "asked").touch()
        print("task/notes:1" if fake == "goes back" or not (here / "task").exists() else "task/notes:2")
    elif command.startswith("ecs describe-task-definition"):
        print(json.dumps({"taskDefinition": {
            "taskDefinitionArn": "task/notes:1", "family": "notes", "revision": 1, "status": "ACTIVE", "cpu": "256",
            "requiresAttributes": [], "compatibilities": ["FARGATE"], "registeredAt": 1, "registeredBy": "someone",
            "containerDefinitions": [{"name": "proxy", "image": "proxy@" + OLD},
                                     {"name": "other" if fake == "no container" else "app", "image": "old", "environment": [{"name": "A", "value": "b"}]}]}}))
    elif command.startswith("ecs register-task-definition"):
        (here / "task").write_text(Path(option("--cli-input-json").removeprefix("file://")).read_text())
        print("task/notes:2")
elif tool == "az" and command.startswith("containerapp update"):
    (here / "image").write_text(json.dumps(option("--image")))
elif tool == "az" and command.startswith("containerapp show"):
    shown = here / "shown"
    shown.write_text(shown.read_text() + "x" if shown.exists() else "x")
    ready = "notes-1" if fake == "not ready" or (fake == "slow" and len(shown.read_text()) < 3) else "notes-2"
    ingress = {"traffic": [{"revisionName": "notes-1", "weight": 100}] if fake == "traffic stays" else [{"latestRevision": True, "weight": 100}]}
    print(json.dumps({"properties": {"latestReadyRevisionName": ready,
                                     "configuration": {"ingress": None if fake == "no ingress" else ingress}}}))
elif tool == "az" and command.startswith("containerapp revision show"):
    runs = "old@" + OLD if option("--revision") == "notes-1" else rolled_back
    print(json.dumps({"properties": {"template": {"containers": [{"name": "proxy", "image": "p"}, {"name": "app", "image": runs}]}}}))
'''


class Tokens(http.server.BaseHTTPRequestHandler):
    """GitHub's token service: the token for the audience that was asked for."""

    def do_GET(self):
        query = urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query)
        self.server.asked.append((query, self.headers["Authorization"]))
        body = json.dumps(self.server.answer).encode()
        self.send_response(self.server.status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Deploy(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir)
        # Not HTTPServer, which looks up the name of this machine first.
        self.server = socketserver.TCPServer(("127.0.0.1", 0), Tokens)
        self.server.asked, self.server.answer, self.server.status = [], {"value": IDENTITY}, 200
        threading.Thread(target=self.server.serve_forever, args=(0.02,), daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def run_job(self, cloud, fake="", unset=None):
        """Run every step as Actions does. The steps that ran, what they printed, whether all passed, and the calls."""
        text = (HERE / f"deploy-{cloud}.yml").read_text()
        root = Path(tempfile.mkdtemp(dir=self.dir))
        for name in ("bin", "temp", "work"):
            (root / name).mkdir()
        (root / "stand_in.py").write_text(STAND_IN)
        for tool in ("docker", "gcloud", "aws", "az", "sleep"):
            (root / "bin" / tool).write_text(f'#!/usr/bin/env bash\nexec "{sys.executable}" -ISB "{root}/stand_in.py" "$0" "$@"\n')
            (root / "bin" / tool).chmod(0o755)
        port = self.server.server_address[1]
        env = {"PATH": f"{root}/bin{os.pathsep}{os.environ['PATH']}", "HOME": str(root), "RUNNER_TEMP": str(root / "temp"),
               "GITHUB_ENV": str(root / "env"), "GITHUB_SHA": "c0ffee", "GITHUB_RUN_ID": "77", "GITHUB_RUN_ATTEMPT": "1",
               "ACTIONS_ID_TOKEN_REQUEST_URL": f"http://127.0.0.1:{port}/token?api-version=2.0",
               "ACTIONS_ID_TOKEN_REQUEST_TOKEN": REQUEST, "FAKE": fake, "FAKE_DIR": str(root), "NO_PROXY": "127.0.0.1"}
        job = text.split("\n    env:\n", 1)[1].split("\n    steps:\n", 1)[0]
        for name, value in re.findall(r"(?m)^      (\w+): (.+)$", job):
            var = re.fullmatch(r"\$\{\{ vars\.(\w+) \}\}", value)
            env[name] = value if var is None else "" if var[1] == unset else VARS[cloud][var[1]]
        ran, printed, passed = [], "", True
        for name, script in steps(text):
            if script is None:
                continue
            ran.append(name)
            done = subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script],
                                  cwd=root / "work", env=env, capture_output=True, text=True, timeout=120)
            printed += done.stdout + done.stderr
            if done.returncode:
                passed = False
                break
            if (root / "env").exists():
                env |= dict(line.split("=", 1) for line in (root / "env").read_text().splitlines())
        calls = [json.loads(line) for line in (root / "calls").read_text().splitlines()] if (root / "calls").exists() else []
        self.root = root
        return ran, printed, passed, calls

    def test_the_rules_that_each_file_keeps(self):
        for cloud in VARS:
            with self.subTest(cloud):
                text = (HERE / f"deploy-{cloud}.yml").read_text()
                self.assertEqual([name for name, _ in steps(text)], NAMES)
                # No right that is not needed, and no key that is stored.
                self.assertIn("\npermissions: {}\n", text)
                rights = re.search(r"(?m)^    permissions:\n((?:      .+\n)+)", text)[1]
                self.assertEqual(re.findall(r"(?m)^      ([\w-]+: \w+)$", rights), ["contents: read", "id-token: write"])
                self.assertEqual(len(re.findall(r"(?m)^ *permissions:", text)), 2)
                self.assertNotIn("secrets.", text)
                self.assertIn("persist-credentials: false", text)
                for uses in re.findall(r"uses: (.+)", text):
                    self.assertRegex(uses, r"^[\w-]+/[\w-]+@[0-9a-f]{40} # v[\d.]+$")
                # Nothing from outside the repository starts it.
                started = text.split("\non:\n", 1)[1].split("\n\n", 1)[0]
                self.assertEqual(started, "  push:\n    branches: [main]\n  workflow_dispatch:")
                self.assertIn("\n    environment: production\n", text)
                self.assertNotIn("continue-on-error", text)
                # A value goes into a script by the environment only, so that it can't become a part of it.
                for _, script in steps(text):
                    self.assertNotIn("$" + "{{", script or "")

    def test_the_common_steps_are_the_same(self):
        for name in ("Build", "Push"):
            scripts = {dict(steps((HERE / f"deploy-{cloud}.yml").read_text()))[name] for cloud in VARS}
            self.assertEqual(len(scripts), 1, name)

    def test_the_image_that_was_pushed_is_the_one_that_runs(self):
        for cloud, given in VARS.items():
            with self.subTest(cloud):
                ran, printed, passed, calls = self.run_job(cloud)
                self.assertTrue(passed, printed)
                self.assertEqual(ran, NAMES[1:])
                repository = given[f"{cloud.upper()}_REPOSITORY"]
                # Built from the base image as it is now, not from an old copy of it.
                built = [args for tool, args, _ in calls if tool == "docker" and args[0] == "build"]
                self.assertEqual(built, [["build", "--pull", "--file", "Containerfile", "--tag", "app:built", "."]])
                pushed = [args for tool, args, _ in calls if tool == "docker" and args[0] == "push"]
                self.assertEqual(pushed, [["push", "--quiet", f"{repository}:c0ffee-77-1"]])
                if cloud == "aws":
                    task = json.loads((self.root / "task").read_text())
                    self.assertEqual(task, {"family": "notes", "cpu": "256", "containerDefinitions": [
                        {"name": "proxy", "image": "proxy@" + OLD},
                        {"name": "app", "image": f"{repository}@{DIGEST}", "environment": [{"name": "A", "value": "b"}]}]})
                else:
                    self.assertEqual(json.loads((self.root / "image").read_text()), f"{repository}@{DIGEST}")

    def test_the_sign_in_uses_the_token_of_the_run_and_shows_nothing(self):
        for cloud in VARS:
            with self.subTest(cloud):
                self.server.asked.clear()
                _, printed, passed, calls = self.run_job(cloud)
                self.assertTrue(passed, printed)
                self.assertEqual(self.server.asked, [({"api-version": ["2.0"], "audience": [AUDIENCE[cloud]]}, f"Bearer {REQUEST}")])
                self.assertNotIn("EXAMPLE", printed)
                # Other programs can see arguments. Azure's own command line takes the token in no other way.
                shown = [arg for _, args, _ in calls for arg in args if "EXAMPLE" in arg]
                self.assertEqual(shown, [IDENTITY] if cloud == "azure" else [])
                tools = [(tool, args) for tool, args, _ in calls]
                build = next(i for i, (tool, args) in enumerate(tools) if tool == "docker" and args[0] == "build")
                self.assertEqual(build, 0, "the build comes before the sign-in")
                for path in (self.root / "temp").iterdir():
                    if "EXAMPLE" in path.read_text():
                        self.assertEqual(path.stat().st_mode & 0o77, 0, path)
                logins = [(args[-1], given and given.strip()) for tool, args, given in calls if tool == "docker" and args[0] == "login"]
                host = VARS[cloud][f"{cloud.upper()}_REPOSITORY"].split("/")[0]
                self.assertEqual(logins, {"google": [("https://" + host, KEY)], "aws": [(host, KEY)], "azure": []}[cloud])

    def test_a_setting_that_is_missing_stops_it_first(self):
        for cloud, given in VARS.items():
            for name in given:
                with self.subTest(name):
                    ran, printed, passed, calls = self.run_job(cloud, unset=name)
                    self.assertFalse(passed)
                    self.assertEqual((ran, calls), (["Check the settings"], []))
                    self.assertIn("is empty", printed)

    def test_no_token_means_no_sign_in(self):
        for status, answer in ((200, {}), (403, {"value": IDENTITY})):
            self.server.status, self.server.answer = status, answer
            for cloud in VARS:
                with self.subTest(cloud=cloud, status=status):
                    ran, _, passed, calls = self.run_job(cloud)
                    self.assertFalse(passed)
                    self.assertEqual((ran[-1], [tool for tool, *_ in calls]), ("Sign in", ["docker"]))

    def stops(self, cloud, fake, step, words=""):
        with self.subTest(cloud=cloud, fake=fake):
            ran, printed, passed, calls = self.run_job(cloud, fake)
            self.assertFalse(passed)
            self.assertEqual(ran[-1], step, printed)
            self.assertIn(words, printed)
            return calls

    def test_a_command_that_fails_stops_it_there(self):
        for cloud, fake, step in (
            # These steps are the same in all of them.
            ("google", "docker build", "Build"),
            ("google", "docker tag", "Push"),
            ("google", "docker push", "Push"),
            ("google", "gcloud iam", "Sign in"),
            ("google", "gcloud auth login", "Sign in"),
            ("google", "gcloud auth print-access-token", "Sign in"),
            ("google", "docker login", "Sign in"),
            ("google", "gcloud run services update", "Deploy"),
            ("google", "gcloud run services describe", "Check what runs"),
            ("aws", "aws sts", "Sign in"),
            ("aws", "aws ecr", "Sign in"),
            ("aws", "docker login", "Sign in"),
            ("aws", "aws ecs describe-services", "Deploy"),
            ("aws", "aws ecs describe-task-definition", "Deploy"),
            ("aws", "aws ecs register-task-definition", "Deploy"),
            ("aws", "aws ecs update-service", "Deploy"),
            ("aws", "aws ecs wait", "Check what runs"),
            ("azure", "az login", "Sign in"),
            ("azure", "az account", "Sign in"),
            ("azure", "az acr", "Sign in"),
            ("azure", "az containerapp update", "Deploy"),
            ("azure", "az containerapp show", "Check what runs"),
            ("azure", "az containerapp revision", "Check what runs"),
        ):
            self.stops(cloud, fake, step)

    def test_without_the_digest_of_the_registry_nothing_is_deployed(self):
        for fake in ("no digest", "short digest", "another repository"):
            self.stops("google", fake, "Push", "gave no digest")

    def test_a_container_that_is_not_there_changes_nothing(self):
        calls = self.stops("aws", "no container", "Deploy", "no container is named app")
        self.assertFalse([args for tool, args, _ in calls if "register-task-definition" in args or "update-service" in args])

    def test_it_fails_when_something_else_runs_at_the_end(self):
        for cloud, fake in (("google", "goes back"), ("google", "not ready"), ("google", "traffic stays"), ("aws", "goes back"),
                            ("azure", "goes back"), ("azure", "not ready"), ("azure", "traffic stays")):
            self.stops(cloud, fake, "Check what runs", "::error::notes ")

    def test_it_waits_for_a_revision_of_azure(self):
        for fake, waits in (("slow", 2), ("no ingress", 0)):
            _, printed, passed, calls = self.run_job("azure", fake)
            self.assertTrue(passed, printed)
            self.assertEqual([args for tool, args, _ in calls if tool == "sleep"], [["10"]] * waits)

    # This repository's own workflows are linted by tools/check.py, which does not look here.
    @unittest.skipUnless(shutil.which("actionlint"), "actionlint is not installed")
    def test_actionlint_finds_nothing(self):
        done = subprocess.run(["actionlint", *sorted(map(str, HERE.glob("deploy-*.yml")))], capture_output=True, text=True)
        self.assertEqual((done.returncode, done.stdout + done.stderr), (0, ""))


if __name__ == "__main__":
    if os.name == "nt" or not all(map(shutil.which, ("bash", "curl", "jq"))):
        print("deploy_test.py: needs Linux or macOS, with bash, curl and jq; skipped")
        sys.exit(0)
    unittest.main()
