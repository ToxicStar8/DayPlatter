"""Minimal command-line client for a single DayPlatter server (Python 3.10+)."""
import argparse
import getpass
import json
import subprocess
import hashlib
import http.client
import ipaddress
from pathlib import Path
import secrets
import ssl
import sys

HERE = Path(__file__).resolve().parent


SESSION = HERE / "owner.session"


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


def save_secret(path, value):
    with path.open("x", encoding="ascii") as f:
        f.write(value)


def call(method, path, payload=None, credential=None, extra=None):
    conn = connect()
    try:
        headers = dict(extra or {})
        if credential:
            headers["Authorization"] = "Bearer " + credential
        if isinstance(payload, dict):
            headers["Content-Type"] = "application/json"
            payload = json.dumps(payload).encode()
        conn.request(method, "/api/" + path, payload, headers)
        response = conn.getresponse()
        return response.status, response.read(), response.getheader("ETag")
    finally:
        conn.close()


def session():
    if not SESSION.exists():
        raise SystemExit("请先登录。")
    return SESSION.read_text(encoding="ascii").strip()


def auth(endpoint, body=None, method="POST"):
    key = None if endpoint == "login" else session()
    status, raw, _ = call(method, "auth/" + endpoint, body, key)
    if status == 401:
        raise SystemExit("账号、密码不正确或登录已过期，请重新登录。")
    if status == 429:
        raise SystemExit("尝试过于频繁，请稍后再试。")
    if status not in (200, 201, 204):
        raise SystemExit(f"操作失败，HTTP {status}")
    return json.loads(raw) if raw else {}


def new_password():
    value = getpass.getpass("新密码（至少 15 个字符）: ")
    if value != getpass.getpass("再次输入新密码: "):
        raise SystemExit("两次输入不一致。")
    return value


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="action", required=True)
    init = commands.add_parser("provision")
    init.add_argument("executable", type=Path)
    init.add_argument("username")
    commands.add_parser("login")
    commands.add_parser("logout")
    commands.add_parser("password")
    commands.add_parser("keys")
    create = commands.add_parser("create-key")
    create.add_argument("name")
    create.add_argument("--write", action="store_true")
    create.add_argument("--days", type=int, default=90)
    commands.add_parser("revoke").add_argument("id", type=int)
    for action in ("status", "download", "upload"):
        command = commands.add_parser(action)
        command.add_argument("--key-file", type=Path)
        if action != "status":
            command.add_argument("file", type=Path)
        if action == "upload":
            condition = command.add_mutually_exclusive_group(required=True)
            condition.add_argument("--create", action="store_true")
            condition.add_argument("--version", help="version without quotes")
    args = parser.parse_args()
    if args.action == "provision":
        subprocess.run([args.executable.resolve(), "--init-account", args.username],
                       input=new_password().encode(), check=True)
        print("已在程序旁初始化 data/identity.sqlite3。")
    elif args.action == "login":
        info = auth("login", {"username": input("用户名: "), "password": getpass.getpass("密码: ")})
        SESSION.unlink(missing_ok=True)
        save_secret(SESSION, info["session_token"])
        print("登录成功。", info["username"])
    elif args.action == "logout":
        auth("logout")
        SESSION.unlink(missing_ok=True)
        print("已退出登录。")
    elif args.action == "password":
        current = getpass.getpass("当前密码: ")
        auth("password", {"current_password": current, "new_password": new_password()})
        SESSION.unlink(missing_ok=True)
        print("密码已修改，所有会话和工具密钥均已失效。请重新登录。")
    elif args.action == "keys":
        items = auth("keys", method="GET")["keys"]
        for item in items:
            print(item["id"], item["name"], "读写" if item["writable"] else "只读",
                  "到期时间戳", item["expires_at"])
        if not items:
            print("没有有效的工具密钥。")
    elif args.action == "create-key":
        info = auth("keys", {"name": args.name, "writable": args.write, "expires_in_days": args.days})
        key_file = HERE / f"mcp-{info['id']}.token"
        save_secret(key_file, info["key"])
        print("已保存新密钥，请妥善保管。", key_file)
    elif args.action == "revoke":
        auth("keys/" + str(args.id), method="DELETE")
        print("已撤销。对应的本地文件已无法使用。")
    else:
        key = args.key_file.read_text(encoding="ascii").strip() if args.key_file else session()
        if args.action == "upload":
            fields = {"Content-Type": "application/octet-stream"}
            if args.create:
                fields["If-None-Match"] = "*"
            else:
                fields["If-Match"] = '"' + args.version + '"'
            status, _, tag = call("PUT", "data", args.file.read_bytes(), key, fields)
        else:
            status, raw, tag = call("GET" if args.action == "download" else "HEAD", "data", credential=key)
        if status == 404 and args.action == "status":
            print("连接成功，证书和身份验证均通过。当前尚未上传数据。")
        elif status == 401:
            raise SystemExit("登录或密钥已失效。")
        elif status not in (200, 201, 204):
            raise SystemExit(f"请求失败，HTTP {status}")
        else:
            if args.action == "download":
                with args.file.open("xb") as out:
                    out.write(raw)
            print("操作成功，当前版本", tag)


def menu():
    options = {"1": "login", "2": "status", "3": "password", "4": "keys",
               "5": "create-key", "6": "revoke", "7": "logout"}
    while True:
        print("\nDayPlatter    1 登录   2 连接检查   3 修改密码   4 查看工具密钥")
        print("              5 创建工具密钥   6 撤销工具密钥   7 退出登录   0 关闭")
        choice = input("请选择: ").strip()
        if choice == "0":
            return
        if choice not in options:
            continue
        sys.argv[1:] = [options[choice]]
        if choice == "5":
            name = input("工具名称: ").strip()
            if not name or name.startswith("-"):
                continue
            sys.argv.append(name)
            if input("默认只读，有效期 90 天。输入 WRITE 允许覆盖数据: ") == "WRITE":
                sys.argv.append("--write")
        if choice == "6":
            key_id = input("撤销密钥编号: ").strip()
            if not key_id.isdecimal():
                continue
            sys.argv.append(key_id)
        if choice == "3" and input("修改后将退出全部设备并撤销全部工具密钥。输入 YES 继续: ") != "YES":
            continue
        try:
            main()
        except (SystemExit, OSError, http.client.HTTPException) as error:
            print(error)


if __name__ == "__main__":
    if sys.argv[1:] == ["menu"]:
        menu()
    else:
        main()
