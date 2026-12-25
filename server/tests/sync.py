"""Run against a disposable copy of the built server. No production settings needed."""
import concurrent.futures
import contextlib
import hashlib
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


def request(method="GET", payload=None, headers=None, key=None, chunked=False):
    if public:
        ctx = ssl.create_default_context(cafile=str(root / "server.pem"))
        conn = http.client.HTTPSConnection("127.0.0.1", port, context=ctx, timeout=10)
    else:
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        fields = {"Content-Type": "application/octet-stream",
                  "Authorization": "Bearer " + (key if key is not None else token)}
        fields.update(headers or {})
        conn.request(method, "/api/data", payload, fields, encode_chunked=chunked)
        reply = conn.getresponse()
        assert reply.getheader("Cache-Control") == "no-store"
        return reply.status, reply.getheader("ETag"), reply.read()
    finally:
        conn.close()


def attempt(data):
    barrier.wait(timeout=5)
    return request("PUT", data, {"If-Match": tag}), data


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    exe = Path(shutil.copy(sys.argv[1], root))
    token = secrets.token_hex(32)
    assert subprocess.run([exe, "--console", "0"], timeout=5, capture_output=True).returncode
    (root / "access.sha256").write_text(hashlib.sha256(token.encode()).hexdigest())
    assert subprocess.run([exe, "--console", "--public", "0"], timeout=5, capture_output=True).returncode
    subprocess.run([exe, "--init-tls", "127.0.0.1"], check=True, capture_output=True)
    assert subprocess.run([exe, "--init-tls", "127.0.0.1"], capture_output=True).returncode
    public = False
    create = {"If-None-Match": "*"}
    with start(public) as port:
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
        status, tag, _ = request("PUT", initial, create)
        assert status == 201 and len(tag) == 34 and tag.startswith('"')
        assert request("PUT", b"x", create)[0] == 412
        assert request() == (200, tag, initial)
        print("PASS authentication, conditions, size limit, creation and binary download")
    public = True
    with start(public) as port:
        assert request() == (200, tag, initial)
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
        print("PASS persistence after restart")
