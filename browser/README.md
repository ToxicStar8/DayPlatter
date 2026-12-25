# 浏览器前端

[浏览器前端源码](source/) 使用 React 和 TypeScript。页面和业务逻辑都在浏览器运行。

## 已实现

- 使用已有账号登录，提供密码显示切换和记住账号选项。没有注册入口。
- 登录后可查看账号、会话到期时间和有效密钥，修改密码或退出。修改密码会使全部会话和密钥失效。
- 每把密钥设置独立名称、只读或读写权限、1 至 365 天有效期，默认只读 90 天。密钥原文只在创建成功的对话框展示，关闭后只能撤销或重新创建。
- 页面通过[认证接口](../common/README.md#账号与工具密钥)与同源服务通信。会话令牌保存在当前标签页的 sessionStorage，刷新时调用 `/api/auth/me` 重新验证。勾选记住账号只会把用户名保存在 localStorage 中。

## 本地调试

在 `browser` 目录使用 Node.js 24 和 npm。先按[服务端说明](../server/README.md)准备独立测试账号，在本机默认端口启动控制台程序。

```powershell
npm ci
npm run dev
```

Vite 开发服务器仅监听本机，代理 `/api` 到本地的 Rust 服务。不要在开发代理中填入生产密码或密钥。

## 构建和验证

运行 `npm run build` 后，将 `dist` 的内容完整复制到程序旁的 `web` 目录。重启 Rust 服务，访问其根路径即可登录。静态资源和接口使用相对地址，如需部署到子路径，请让代理同时转发其下的静态文件和 API，并保留入口末尾的斜杠。

以下测试需要本机 Chrome、已构建的网页和服务端。测试会复制程序，在临时目录创建专用账号，覆盖登录失败、刷新会话、密钥创建与撤销、改密和退出，并输出桌面与手机截图。不会使用正式账号。

```powershell
$env:DAYPLATTER_BIN = (Resolve-Path '../server/target/x86_64-pc-windows-msvc/release/dayplatter-server.exe').Path
npm test
```

[登录插画与生成说明](illustration.md)

## 后续的本地业务流程

1. 按 [共享协议](../common/README.md#上传和下载) 下载并解密数据。
2. 执行 [账单导入与核对](billing.md)，按需调用 [人工智能模块](../artificial-intelligence/) 获取建议。
3. 用户确认后生成账单号，校验订单关联，加密并上传快照。
4. 在本地查询、统计和绘图，饮食、观影通过账单号关联消费。
