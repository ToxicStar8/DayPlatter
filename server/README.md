# DayPlatter 存储服务

Rust、Axum 和 SQLite 实现的单用户服务。[接口约定](../common/README.md#上传和下载)只有一条路径 `/api/data`。每个实例保存一份快照，服务器按字节原样读写，版本检查与替换在一条 SQL 语句中完成。没有账单解析、历史版本或模型调用。

**上传前先在设备上加密。** HTTPS 保护传输，无法替代设备端加密。随附的检查工具按原样上传文件，测试请用虚构数据。请妥善保管访问令牌和单独的解密密钥。

## 构建和测试

在 `server` 内运行。需要稳定版 Rust，Windows 使用 MSVC 工具链。SQLite 随程序编译。以下命令使用 PowerShell 和 Python 3.10 或更高版本。

```powershell
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --target x86_64-pc-windows-msvc
$exe = (Resolve-Path 'target/x86_64-pc-windows-msvc/release/dayplatter-server.exe').Path
python tests/sync.py $exe
```

测试脚本使用临时目录和虚构数据，覆盖身份验证、大小限制、读写、并发冲突、HTTPS 和重启恢复。测试期间会在随机端口短暂启动 HTTPS 监听。其他平台可用 `cargo build --locked --release` 构建控制台程序。

## 本机运行

1. 将 [client.py](deployment/client.py) 复制到本机私有目录，在该目录执行 `python client.py generate`，会生成访问令牌 `access.token` 和校验值 `access.sha256`。只向服务器复制校验值。
2. 把程序和 `access.sha256` 放在独立的运行目录，运行 `./dayplatter-server.exe --console`。默认监听 `127.0.0.1:17846`，仅限本机 HTTP。可在命令末尾指定其他端口。
3. 构造[带认证的请求](../common/README.md#请求约定)。首次 GET 返回 404。通过受信任的 HTTPS 反向代理提供网页访问时，可继续使用这个本机模式。

## Windows 公网部署

1. 用管理员账户新建一个独立的 NTFS 文件夹，只保留系统和管理员完全控制权限。不要放进网站目录。将程序、`access.sha256` 和 [install.ps1](deployment/install.ps1) 放在这里。检查部署包来源和哈希。
2. 在此目录用管理员 PowerShell 运行 `./install.ps1 -PublicIp <服务器公网IPv4>`。脚本创建自签名证书，输出证书 SHA-256 指纹，注册开机自启的 `DayPlatter` 服务。独立虚拟账户只能读取程序和密钥，写权限限于 `data` 子目录。安装脚本用于首次部署，已有服务请按下方步骤更新。
3. 公网模式使用 `--service --public`，仅提供 HTTPS，监听所有 IPv4 网卡的 TCP 17846。证书加载失败时停止启动。脚本不更改防火墙，按需限制来源地址并放行该端口。
4. 在本机 `client.py` 旁新建纯文本 `server.pin`，首行写入公网 IPv4 和从可信管理控制台获取的证书指纹，以一个空格分隔。检查工具先核对整张证书的指纹，再发出请求。浏览器默认不信任自签名证书。正式网页上线时可换用受信任证书和同源代理。

```powershell
python client.py status
python client.py upload snapshot.enc --create
python client.py download downloaded.enc
python client.py upload revised.enc --version <上次读取的版本去掉双引号>
```

发生 412 时，先下载最新快照并在本地合并。检查工具不会覆盖同名下载文件。

## 维护

| 程序旁的文件 | 用途 |
| --- | --- |
| `data/snapshot.sqlite3` | 最新一份快照和版本，首次成功写入前表为空 |
| `data/service.log` | Windows 服务启动、停止及启动错误信息，不记录请求内容 |
| `access.sha256` | 访问令牌的 SHA-256 校验值 |
| `server.pem`、`server.key` | HTTPS 证书和私钥，私钥只保存在服务端 |

- 用 `Get-Service DayPlatter` 查看状态。备份和更新前执行 `Stop-Service DayPlatter`，备份完整运行目录到受保护位置。升级只替换可执行文件，再执行 `Start-Service DayPlatter` 和客户端检查。
- 轮换令牌时，在另一私有目录重新生成，替换服务器校验值并重启服务。更换证书后，须通过可信渠道核对新指纹并更新本机配置。
- 停用后如需注销，先停止服务，再执行 `sc.exe delete DayPlatter`，同步撤销对应的端口规则。注销服务不会删除数据目录。
