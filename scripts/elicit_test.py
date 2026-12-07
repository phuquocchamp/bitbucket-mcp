#!/usr/bin/env python3
"""pr_merge confirmation round trip against a stub Bitbucket Data Center.

    scripts/elicit_test.py [path/to/bitbucket-mcp]

Checks that a declined dialog sends no merge, an accepted one sends exactly one,
and a client without elicitation gets NEEDS_CONFIRMATION unless confirm=true.
"""
import http.server, json, os, subprocess, sys, threading

BIN = sys.argv[1] if len(sys.argv) > 1 else "target/release/bitbucket-mcp"
API = "/rest/api/latest/projects/PROJ/repos/app"
posts = []
PR = {
    "id": 7, "version": 3, "title": "Add feature", "state": "OPEN",
    "fromRef": {"id": "refs/heads/feat", "displayId": "feat", "latestCommit": "head1"},
    "toRef": {"id": "refs/heads/main", "displayId": "main", "latestCommit": "base0"},
    "author": {"user": {"name": "alice"}}, "reviewers": [], "properties": {},
}


class Stub(http.server.BaseHTTPRequestHandler):
    def reply(self, body, headers=()):
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        for k, v in headers:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/rest/api/latest/application-properties":
            return self.reply({"version": "9.4.0"}, [("X-AUSERNAME", "agent")])
        if path == "/rest/api/latest/users/agent":
            return self.reply({"name": "agent", "slug": "agent", "displayName": "Agent"})
        if path == f"{API}/pull-requests/7":
            return self.reply(PR)
        if path == f"{API}/pull-requests/7/merge":
            return self.reply({"canMerge": True, "conflicted": False, "vetoes": []})
        if path == "/rest/build-status/latest/commits/head1":
            return self.reply({"values": [{"state": "SUCCESSFUL", "key": "ci", "name": "CI", "url": "u"}], "isLastPage": True})
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        posts.append(self.path)
        self.reply(dict(PR, state="MERGED", version=4))

    def log_message(self, *a):
        pass


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Stub)
threading.Thread(target=srv.serve_forever, daemon=True).start()


def merge(capabilities, answer=None, confirm=False):
    """Calls pr_merge; `answer` is the client's reply to elicitation/create."""
    env = dict(os.environ, BITBUCKET_URL=f"http://127.0.0.1:{srv.server_port}", BITBUCKET_TOKEN="t",
               BITBUCKET_ALLOWED_REPOS="PROJ/*", BITBUCKET_TIER="danger")
    env.pop("BITBUCKET_USERNAME", None)
    env.pop("BITBUCKET_PASSWORD", None)
    p = subprocess.Popen([BIN], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                         env=env, text=True)
    send = lambda m: (p.stdin.write(json.dumps(m) + "\n"), p.stdin.flush())
    asked = []

    def call(id_, method, params):
        send({"jsonrpc": "2.0", "id": id_, "method": method, "params": params})
        while True:
            m = json.loads(p.stdout.readline())
            if "method" in m:  # a server request or notification, never our response
                if m["method"] == "elicitation/create":
                    asked.append(m["params"]["message"])
                    send({"jsonrpc": "2.0", "id": m["id"], "result": answer})
                continue
            if m.get("id") == id_:
                return m["result"]

    call(1, "initialize", {"protocolVersion": "2025-11-25", "capabilities": capabilities,
                           "clientInfo": {"name": "t", "version": "0"}})
    send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    r = call(2, "tools/call", {"name": "pr_merge", "arguments": {
        "repo": "PROJ/app", "pr": 7, "expected_head": "head1", "confirm": confirm}})
    p.stdin.close()
    p.wait(timeout=10)
    text = r["content"][0]["text"]
    return r.get("isError", False), json.loads(text), asked


def check(name, cond):
    print(("ok   " if cond else "FAIL ") + name)
    return cond


ok = True
elicit = {"elicitation": {}}  # bare capability, as older clients send it
MERGE = [f"{API}/pull-requests/7/merge?version=3"]

posts.clear()
err, body, asked = merge(elicit, {"action": "decline"}, confirm=True)
ok &= check("declined dialog: POLICY_DENIED, no merge, even with confirm=true",
            err and body["code"] == "POLICY_DENIED" and not posts and len(asked) == 1)

posts.clear()
err, body, asked = merge(elicit, {"action": "accept", "content": {"confirm": False}})
ok &= check("accepted with confirm=false: refused, no merge", err and not posts)

posts.clear()
err, body, asked = merge(elicit, {"action": "accept", "content": {"confirm": True}})
ok &= check("accepted: merged with one POST", not err and body.get("done") and posts == MERGE)
print("     prompt:", asked[0].replace("\n", " | ") if asked else None)

posts.clear()
err, body, asked = merge({})
ok &= check("no elicitation, confirm=false: NEEDS_CONFIRMATION, no merge",
            err and body["code"] == "NEEDS_CONFIRMATION" and not posts and not asked)

posts.clear()
err, body, asked = merge({}, confirm=True)
ok &= check("no elicitation, confirm=true: merged", not err and posts == MERGE)

srv.shutdown()
sys.exit(0 if ok else 1)
