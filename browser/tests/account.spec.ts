import { test, expect } from '@playwright/test'
import { spawn, execFileSync, type ChildProcess } from 'node:child_process'
import { cpSync, mkdtempSync, rmSync } from 'node:fs'
import { once } from 'node:events'
import { resolve, join } from 'node:path'
import { tmpdir } from 'node:os'
import { randomBytes } from 'node:crypto'

const temporaryPassword = randomBytes(16).toString('hex')
const nextPassword = randomBytes(16).toString('hex')
let root: string, url: string, service: ChildProcess
test.use({channel: process.env.BROWSER_CHANNEL || 'chrome', viewport:{width:1366,height:768}})
test.beforeAll(async () => {
  root = mkdtempSync(join(tmpdir(), 'dayplatter-ui-'))
  const exe = join(root, process.platform === 'win32' ? 'server.exe' : 'server')
  cpSync(resolve(process.env.DAYPLATTER_BIN!), exe)
  cpSync('dist',join(root,'web'),{recursive:true})
  execFileSync(exe,['--init-account','demo'],{input:temporaryPassword})
  service = spawn(exe,['--console','0'],{windowsHide:true})
  const [out] = await once(service.stdout!,'data')
  url = 'http://127.0.0.1:' + out.toString().trim().split(' ').pop()
})
test.afterAll(async () => {
  if (service && service.exitCode===null) {
    const done = once(service,'exit')
    service.kill()
    await done
  }
  if (root) rmSync(root,{force:true,recursive:true})
})

test('sign in, session recovery, tool permissions, revocation, password rotation and logout', async ({page,request},testInfo) => {
  const errors:string[]=[]
  page.on('pageerror', err => errors.push(err.name))
  const snap = async (name:string) => page.screenshot({path:testInfo.outputPath(name+'.png'),fullPage:true})
  const button = (name:string) => page.getByRole('button',{name,exact:true})
  const login = async (password:string) => {
    await page.getByLabel('账号',{exact:true}).fill('demo')
    await page.getByLabel('密码',{exact:true}).fill(password)
    await button('登录').click()
  }
  for(const path of ['/server.key','/data/identity.sqlite3','/assets/identity.sqlite3','/web/index.html','/api/auth/register']) {
    expect((await request.get(url+path)).status()).toBe(404)
  }
  await page.goto(url)
  await expect(button('登录')).toBeVisible()
  await snap('login')
  await page.setViewportSize({width:390,height:844})
  await snap('phone')
  await page.getByLabel('记住账号').check()
  await login('wrong')
  await expect(page.getByRole('alert')).toContainText('账号或密码不正确')
  await login(temporaryPassword)
  await expect(page.getByText('还没有工具密钥')).toBeVisible()
  await snap('account-phone')
  await page.reload()
  await expect(page.getByText('还没有工具密钥')).toBeVisible()
  await button('创建密钥').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('密钥名称').fill('Notebook')
  await dialog.getByLabel('有效期（天）').fill('30')
  await dialog.getByRole('button',{name:'创建密钥'}).click()
  await expect(dialog.getByLabel('新密钥')).toHaveValue(/^dp_mcp_/)
  await button('关闭').click()
  await expect(page.getByText('只读',{exact:true})).toBeVisible()
  await snap('phone-keys')
  await page.setViewportSize({width:1366,height:768})
  await snap('account')
  await button('撤销').click()
  await button('取消').click()
  await button('撤销').click()
  await button('确认撤销').click()
  await expect(page.getByText('还没有工具密钥')).toBeVisible()
  await button('修改密码').click()
  await dialog.getByLabel('当前密码',{exact:true}).fill('incorrect')
  await dialog.getByLabel('新密码',{exact:true}).fill(nextPassword)
  await dialog.getByLabel('确认新密码',{exact:true}).fill('mismatch')
  await button('确认修改').click()
  await expect(dialog.getByRole('alert')).toContainText('不一致')
  await dialog.getByLabel('确认新密码',{exact:true}).fill(nextPassword)
  await button('确认修改').click()
  await expect(dialog.getByRole('alert')).toContainText('当前密码不正确')
  await dialog.getByLabel('当前密码',{exact:true}).fill(temporaryPassword)
  await button('确认修改').click()
  await expect(page.getByText(/密码已修改/)).toBeVisible()
  await expect(page.getByLabel('账号',{exact:true})).toHaveValue('demo')
  await login(nextPassword)
  await button('退出登录').click()
  await page.reload()
  await expect(button('登录')).toBeVisible()
  expect(errors).toEqual([])
})
