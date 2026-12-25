"""Run against a disposable copy of the built server. No production settings needed."""
import concurrent.futures
import contextlib
import json
import sqlite3
import http.client
import os
from pathlib import Path
import secrets
import shutil
import ssl
import subprocess
import sys
import tempfile
import threading


@contextlib.contextmanager
def start(public):
    args = [exe, "--console"] + (["--public"] if public else []) + ["0"]
    proc = subprocess.Popen(args, stdout=subprocess.PIPE, text=True)
    try:
        message = proc.stdout.readline()
        assert message.startswith("Listening on port "), message
        yield int(message.split()[-1])
    finally:
        proc.terminate()
        proc.wait(timeout=10)
        proc.stdout.close()


def request(method="GET", payload=None, headers=None, key=None, chunked=False, path="/api/data"):
    if public:
        ctx = ssl.create_default_context(cafile=str(root / "server.pem"))
        conn = http.client.HTTPSConnection("127.0.0.1", port, context=ctx, timeout=10)
    else:
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        fields = {"Content-Type": "application/octet-stream",
                  "Authorization": "Bearer " + (key if key is not None else token)}
        fields.update(headers or {})
        conn.request(method, path, payload, fields, encode_chunked=chunked)
        reply = conn.getresponse()
        assert reply.getheader("Cache-Control") == "no-store"
        return reply.status, reply.getheader("ETag"), reply.read()
    finally:
        conn.close()


def auth(name, payload=None, key=None, expected=200, method="POST"):
    status, _, raw = request(method, json.dumps(payload).encode() if payload else None,
                             {"Content-Type": "application/json"}, key, path="/api/auth/" + name)
    assert status == expected, (name, status, expected)
    return json.loads(raw) if raw else {}


def attempt(data):
    barrier.wait(timeout=5)
    return request("PUT", data, {"If-Match": tag}), data


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    exe = Path(shutil.copy(sys.argv[1], root))
    token = secrets.token_hex(32)
    assert subprocess.run([exe, "--console", "0"], timeout=5, capture_output=True).returncode
    (root / "access.sha256").write_text("a" * 64)
    password = secrets.token_hex(20)
    login = {"username": "owner", "password": password}
    def provision(pw):
        return subprocess.run([exe, "--init-account", "owner"], input=pw.encode(),
                              timeout=5, capture_output=True).returncode
    assert provision("too short")
    assert not provision(password)
    assert provision(secrets.token_hex(24))
    assert subprocess.run([exe, "--console", "--public", "0"], timeout=5, capture_output=True).returncode
    subprocess.run([exe, "--init-tls", "127.0.0.1"], check=True, capture_output=True)
    assert subprocess.run([exe, "--init-tls", "127.0.0.1"], capture_output=True).returncode
    public = False
    create = {"If-None-Match": "*"}
    with start(public) as port:
        assert request()[0] == 401  # legacy tokens do not grant access
        auth("register", login, expected=404)
        auth("login", {**login, "username": "other"}, expected=401)
        auth("login", {**login, "password": "wrong"}, expected=401)
        auth("login", {**login, "extra": "field"}, expected=400)
        token = auth("login", login)["session_token"]
        assert auth("me", method="GET")["username"] == "owner"
        another = auth("login", login)["session_token"]
        auth("logout", key=another, expected=204)
        assert request(key=another)[0] == 401
        auth("keys", {"name": "test", "expires_in_days": 0}, expected=400)
        ro = auth("keys", {"name": "reader"}, expected=201)
        rw = auth("keys", {"name": "writer", "writable": True}, expected=201)
        assert request(key=ro["key"])[0] == 404
        assert request("PUT", b"x", create, key=ro["key"])[0] == 403
        auth("keys", method="GET", key=ro["key"], expected=403)
        auth("keys", {"name": "forbidden"}, key=rw["key"], expected=403)
        auth("password", login, key=rw["key"], expected=403)
        auth("me", method="GET", key=rw["key"], expected=403)
        listing = auth("keys", method="GET")["keys"]
        assert len(listing) == 2 and all("key" not in item and "hash" not in item for item in listing)
        print("PASS offline owner, login and logout, MCP key permissions")
        assert request(key="0" * 64)[0] == 401
        assert request()[0] == 404
        assert request("PUT", b"x", create, key="")[0] == 401
        assert request("PUT", b"x")[0] == 428
        assert request("PUT", b"x", {"If-Match": "*"})[0] == 400
        assert request("PUT", b"x", {**create, "If-Match": "*"})[0] == 400
        assert request("PUT", b"", create)[0] == 400
        assert request("PUT", b"x", {**create, "Content-Type": "text/plain"})[0] == 415
        assert request("PUT", b"x", {**create, "Content-Length": "16777217"})[0] == 413
        assert request("PUT", [bytes(1024 * 1024)] * 16 + [b"x"], create, chunked=True)[0] == 413
        assert request()[0] == 404
        initial = os.urandom(10000)
        status, tag, _ = request("PUT", initial, create, key=rw["key"])
        assert status == 201 and len(tag) == 34 and tag.startswith('"')
        assert request("PUT", b"x", create)[0] == 412
        assert request() == (200, tag, initial)
        print("PASS authentication, conditions, size limit, creation and binary download")
    public = True
    with start(public) as port:
        assert request() == (200, tag, initial)
        assert request(key=ro["key"]) == (200, tag, initial)
        auth("keys/" + str(ro["id"]), method="DELETE", expected=204)
        assert request(key=ro["key"])[0] == 401
        assert request(key=rw["key"])[0] == 200
        barrier = threading.Barrier(2)
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            results = sorted(pool.map(attempt, [os.urandom(50), os.urandom(100)]))
        (status, new_tag, _), winner = results[0]
        assert status == 204 and new_tag != tag and results[1][0][0] == 412
        assert request("PUT", b"stale", {"If-Match": tag})[0] == 412
        assert request() == (200, new_tag, winner)
        print("PASS TLS, concurrent writes (204 + 412), stale update rejected")
    with start(public) as port:
        assert request() == (200, new_tag, winner)
        print("PASS persistence after restart and key revocation")
        new_password = secrets.token_hex(24)
        auth("password", {"current_password": "wrong", "new_password": new_password}, expected=401)
        auth("password", {"current_password": password, "new_password": new_password}, expected=204)
        assert request()[0] == request(key=rw["key"])[0] == 401
        auth("login", login, expected=401)
        token = auth("login", {**login, "password": new_password})["session_token"]
        assert request() == (200, new_tag, winner)
        for _ in range(6):
            auth("login", login, expected=401)
        auth("login", login, expected=429)
        print("PASS password rotation, session and key invalidation, throttling")
    identity = root / "data" / "identity.sqlite3"
    for value in (password, new_password, token, ro["key"], rw["key"]):
        assert value.encode() not in identity.read_bytes()
    with contextlib.closing(sqlite3.connect(identity)) as db:
        db.execute("UPDATE credentials SET expires=0")
        db.commit()
    with start(public) as port:
        assert request()[0] == 401
        print("PASS expiry and credential storage")
