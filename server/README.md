# DayPlatter 存储服务

Rust、Axum 和 SQLite 实现的单账号服务。用户通过[用户名和密码登录](../common/README.md#账号与工具密钥)，工具使用独立授权的密钥。每个实例保存一份[加密快照](../common/README.md#上传和下载)，版本检查与替换在一条 SQL 语句内完成。服务端不解析账单、不保留历史版本，也不调用模型。

**上传前先在设备上加密。** HTTPS 保护传输，无法替代设备端加密。随附的检查工具按原样上传文件，测试请用虚构数据。请妥善保管每台设备的会话、工具密钥和单独的解密密钥。

## 构建和测试

在 `server` 内运行。需要稳定版 Rust，Windows 使用 MSVC 工具链。SQLite 随程序编译。以下命令使用 PowerShell 和 Python 3.10 或更高版本。

```powershell
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --target x86_64-pc-windows-msvc
$exe = (Resolve-Path 'target/x86_64-pc-windows-msvc/release/dayplatter-server.exe').Path
python tests/sync.py $exe
```

测试脚本使用临时目录和虚构数据，覆盖单账号初始化、密码修改、会话过期、工具权限与撤销、大小限制、读写、并发冲突、HTTPS 和重启恢复。测试期间会在随机端口短暂启动 HTTPS 监听。其他平台可用 `cargo build --locked --release` 构建控制台程序。

## 首次初始化

在独立的私有目录中放入程序。运行以下命令并在隐藏输入提示中设置密码。示例用户名为 `owner`，实际部署可以自定。

```powershell
python deployment/client.py provision $exe owner
```

这里的 `$exe` 应指向要运行的程序副本。程序会在自身目录下创建 `data/identity.sqlite3`。初始化只允许执行一次，账号库缺失时服务拒绝启动。密码由 Argon2id 加盐哈希保存，会话和工具密钥只保存随机凭据的 SHA-256 摘要。

- 本机可用 `./dayplatter-server.exe --console`，默认监听 `127.0.0.1:17846`，仅限本机 HTTP。登录及读写格式见[请求约定](../common/README.md#账号与工具密钥)。
- 通过 HTTPS 反向代理提供同源网页时，可继续使用本机模式。不要把明文 HTTP 直接暴露到公网。

## Windows 公网部署

1. 在服务器新建私有 NTFS 目录，只保留系统和管理员完全控制权限。放入程序、[install.ps1](deployment/install.ps1) 和初始的 `data/identity.sqlite3`。不要将目录设为网站根目录。
2. 在此目录用管理员 PowerShell 运行 `./install.ps1 -PublicIp <服务器公网IPv4>`。脚本创建自签名证书，输出 SHA-256 指纹，注册开机自启的 `DayPlatter` 服务。独立虚拟账户在运行目录中只有 `data` 子目录可写。
3. 公网模式使用 `--service --public`，仅提供 HTTPS，监听所有 IPv4 网卡的 TCP 17846。证书加载失败时停止启动。脚本不更改防火墙，按需限制来源并放行该端口。
4. 在个人电脑的私有目录中放入 [client.py](deployment/client.py) 和 [Account.cmd](deployment/Account.cmd)。同目录新建纯文本 `server.pin`，首行写入公网 IPv4 和从可信管理控制台获取的证书指纹，以一个空格分隔。工具先核对整张证书的指纹，再发请求。正式上线网页时应换用受信任证书。

## 登录与工具授权

Windows 双击 `Account.cmd` 即可登录、改密、创建和撤销工具密钥。也可以在本机客户端目录中运行以下命令。需要 Python 3.10 或更高版本。

```powershell
python client.py login
python client.py status
python client.py create-key example-reader
python client.py keys
python client.py status --key-file mcp-2.token
python client.py revoke 2
python client.py logout
```

用实际返回的编号替换示例中的 `2`。客户端把会话保存在 `owner.session`，每把工具密钥保存在对应的 `mcp-编号.token`。这些本地文件含有凭据原文，不能放入 Git 或分享。创建密钥时加 `--write` 才允许写入。普通退出只注销当前会话，改密会同时撤销所有会话和工具密钥。

```powershell
python client.py upload snapshot.enc --create
python client.py download downloaded.enc
python client.py upload revised.enc --version <上次读取的版本去掉双引号>
```

发生 412 时，先下载最新快照并在本地合并。客户端不会覆盖同名下载文件。

## 从 0.1 升级

在全新私有目录里用新版程序离线初始化账号。在原服务目录里新建暂存子目录，放入新版程序、刚生成的 `identity.sqlite3` 和 [upgrade-0.1.ps1](deployment/upgrade-0.1.ps1)。脚本仅适用于原有 Windows 公网服务。在管理员 PowerShell 执行脚本将停止服务，备份旧程序和账本到 `backup-0.1`，核对账本后安装新版并启动。原 `snapshot.sqlite3` 沿用，新版忽略 `access.sha256`，旧的通用令牌不再有效。回退到旧程序时需留意旧令牌会重新生效。

## 网页托管与 0.2 升级

按[网页构建步骤](../browser/README.md#构建和验证)生成静态文件。程序启动时加载同目录的 `web/index.html` 和 `web/assets` 内指定类型的资源，按明确的 URL 提供服务。不要把运行目录作为网站目录。没有 `web` 目录时仍可单独运行 API。

从 0.2 的 Windows 公网服务升级时，在服务目录内创建新的临时子目录，放入新程序、[升级脚本](deployment/upgrade-0.2.ps1) 和包含构建产物的 `web` 文件夹。在管理员 PowerShell 中运行脚本。脚本会核验并备份旧程序，安装网页，再重启服务，沿用现有数据库和 TLS 证书。验证上线后，仅保留当前版本的发布压缩包，回退文件单独保存。

## 维护

| 程序旁的文件 | 用途 |
| --- | --- |
| `data/snapshot.sqlite3` | 最新一份快照和版本，首次成功写入前表为空 |
| `data/service.log` | Windows 服务启动、停止及启动错误信息，不记录请求内容 |
| `data/identity.sqlite3` | 唯一账号的密码哈希、会话及工具授权记录 |
| `server.pem`、`server.key` | HTTPS 证书和私钥，私钥只保存在服务端 |

- 用 `Get-Service DayPlatter` 查看状态。备份和更新前执行 `Stop-Service DayPlatter`，备份完整运行目录到受保护位置。升级只替换可执行文件，再执行 `Start-Service DayPlatter` 和客户端检查。
- 更换证书后须通过可信渠道核对新指纹并更新本机配置。恢复旧账号库会还原当时的密码和授权记录，恢复后请改密。
- 停用后如需注销，先停止服务，再执行 `sc.exe delete DayPlatter`，同步撤销对应的端口规则。注销服务不会删除数据目录。
