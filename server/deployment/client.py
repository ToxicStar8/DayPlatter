"""Minimal command-line client for a single DayPlatter server (Python 3.10+)."""
import argparse
import hashlib
import http.client
import ipaddress
from pathlib import Path
import secrets
import ssl

HERE = Path(__file__).resolve().parent


def generate():
    token = secrets.token_hex(32)
    with (HERE / "access.token").open("x", encoding="ascii") as f:
        f.write(token)
    with (HERE / "access.sha256").open("x", encoding="ascii") as f:
        f.write(hashlib.sha256(token.encode()).hexdigest())
    print("Copy only access.sha256 to the server. Keep access.token private.")


def connect():
    host, fingerprint = (HERE / "server.pin").read_text(encoding="ascii").split()
    # Verify the complete certificate against the admin-provided pin before sending any HTTP data.
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE
    conn = http.client.HTTPSConnection(str(ipaddress.IPv4Address(host)), 17846,
                                       context=ctx, timeout=30)
    conn.connect()
    conn.auto_open = False
    actual = hashlib.sha256(conn.sock.getpeercert(binary_form=True)).hexdigest()
    if not secrets.compare_digest(actual, fingerprint.lower()):
        conn.close()
        raise SystemExit("Server certificate differs from server.pin. No credentials sent.")
    return conn


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("generate")
    commands.add_parser("status")
    commands.add_parser("download").add_argument("file", type=Path)
    upload = commands.add_parser("upload")
    upload.add_argument("file", type=Path, help="already encrypted binary snapshot")
    condition = upload.add_mutually_exclusive_group(required=True)
    condition.add_argument("--create", action="store_true")
    condition.add_argument("--version", help="last downloaded version, without quotes")
    args = parser.parse_args()
    if args.action == "generate":
        generate()
        return
    conn = connect()
    token = (HERE / "access.token").read_text(encoding="ascii").strip()
    headers = {"Authorization": "Bearer " + token}
    if args.action == "upload":
        headers["Content-Type"] = "application/octet-stream"
        if args.create:
            headers["If-None-Match"] = "*"
        else:
            headers["If-Match"] = '"' + args.version + '"'
        conn.request("PUT", "/api/data", args.file.read_bytes(), headers)
    else:
        conn.request("HEAD" if args.action == "status" else "GET", "/api/data", headers=headers)
    response = conn.getresponse()
    if response.status == 404 and args.action == "status":
        print("连接成功，证书和身份验证均通过。当前尚未上传数据。")
    elif response.status == 200 and args.action == "status":
        print("连接成功，云端已有数据。当前版本", response.getheader("ETag"))
    elif response.status not in (200, 201, 204):
        raise SystemExit(f"请求失败，HTTP {response.status}")
    else:
        if args.action == "download":
            payload = response.read()
            with args.file.open("xb") as out:
                out.write(payload)
        print("操作成功，当前版本", response.getheader("ETag"))
    conn.close()


if __name__ == "__main__":
    main()
