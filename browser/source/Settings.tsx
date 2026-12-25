import { useEffect, useRef, useState, type FormEvent } from 'react'
import { Check, Clock3, Copy, KeyRound, LockKeyhole, LogOut, Plus, RefreshCw, ShieldCheck, Trash2 } from 'lucide-react'
import { request, RequestError, dateTime, explain, type Account, type NewKey, type ToolKey } from './api'
import { Brand, ErrorText, Modal, Password } from './shared'

type Panel = 'password' | 'create' | ToolKey | NewKey
const bytes = (text: string) => new TextEncoder().encode(text).length

function Secret({ value }: {value:string}) {
  const ref = useRef<HTMLTextAreaElement>(null)
  const [status, setStatus] = useState('')
  async function copy() {
    try { await navigator.clipboard.writeText(value); setStatus('已复制') }
    catch { ref.current?.select(); setStatus('请手动复制选中的密钥。') }
  }
  return <>
    <p>密钥只显示这一次。请复制并保存在安全的位置，关闭后无法再次查看。</p>
    <textarea aria-label="新密钥" readOnly value={value} ref={ref} onFocus={e => e.target.select()} rows={3}/>
    <button className="button primary" onClick={copy}>{status === '已复制' ? <Check/> : <Copy/>}复制密钥</button>
    <span role="status" className="copyStatus">{status}</span>
  </>
}

export function Settings({ token, user, end }: { token: string; user: Account; end: (notice:string) => void }) {
  const [keys, setKeys] = useState<ToolKey[]>()
  const [panel, setPanel] = useState<Panel>()
  const [busy, setBusy] = useState(false)
  const [loading, setLoading] = useState(false)
  const [message, setMessage] = useState('')
  const [error, setError] = useState('')
  const [loadError, setLoadError] = useState('')
  const generation = useRef(0)
  const secret = panel && typeof panel === 'object' && 'key' in panel
  function show(next?:Panel) {
    setError(''); setMessage(''); setPanel(next)
  }
  function failed(e:unknown) {
    if (e instanceof RequestError && e.status === 401) end(e.message)
    else setError(explain(e))
  }
  async function load() {
    const id = ++generation.current
    setLoading(true); setLoadError('')
    try {
      const data = await request<{keys:ToolKey[]}>('keys','GET',token)
      if (generation.current === id) setKeys(data.keys)
    } catch (e) {
      if (generation.current !== id) return
      if (e instanceof RequestError && e.status === 401) end(e.message)
      else setLoadError(explain(e))
    } finally { if (generation.current === id) setLoading(false) }
  }
  useEffect(() => {
    void load()
    const refresh = () => { if (!document.hidden) void load() }
    document.addEventListener('visibilitychange',refresh)
    return () => { generation.current++; document.removeEventListener('visibilitychange', refresh) }
  }, [token])
  async function logout() {
    setBusy(true); setError('')
    try { await request('logout','POST',token); end('已退出登录。') }
    catch (e) { failed(e) }
    finally { setBusy(false) }
  }
  async function submit(e:FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (busy || !panel) return
    const values = new FormData(e.currentTarget)
    const field = (name:string) => String(values.get(name) ?? '')
    setError(''); setBusy(true)
    try {
      if (panel === 'password') {
        const next = field('new')
        if ([...next].length < 15 || bytes(next) > 512) return setError('新密码至少需要 15 个字符，最多 512 字节。')
        if (next !== field('confirm')) return setError('两次输入的新密码不一致。')
        if (next === field('current')) return setError('新密码不能与当前密码相同。')
        await request('password','POST',token,{ current_password: field('current'), new_password: next })
        end('密码已修改，请使用新密码登录。')
      } else if (panel === 'create') {
        const name = field('name').trim()
        if (!name || bytes(name) > 128) return setError('请输入密钥名称，最多 128 字节。')
        const issued = await request<NewKey>('keys','POST',token,{
          name, expires_in_days: Number(field('days')), writable: field('permission') === 'write',
        })
        show(issued)
        void load()
      } else if (!('key' in panel)) {
        await request('keys/' + panel.id,'DELETE',token)
        setKeys(list => list?.filter(key => key.id !== panel.id))
        show(); setMessage('已撤销「' + panel.name + '」')
        void load()
      }
    } catch (e) {
      if (panel === 'password' && e instanceof RequestError && e.status === 401) {
        try {
          await request('me','GET',token)
          setError('当前密码不正确，请重新输入。')
        } catch (err) { failed(err) }
      } else if (e instanceof RequestError && e.status === 404 && typeof panel === 'object') {
        show(); setMessage('这把密钥已失效。'); void load()
      } else failed(e)
    } finally { setBusy(false) }
  }
  return <div className="settings">
    <header><div className="wrap row"><Brand/><button className="text" onClick={logout} disabled={busy}><LogOut/>退出登录</button></div></header>
    <main className="wrap">
      <h1>账号与密钥</h1>
      {!panel && <ErrorText text={error}/>}
      <section className="profile block">
        <div className="avatar">{user.username[0].toUpperCase()}</div>
        <div className="identity">
          <h2>{user.username}<ShieldCheck aria-label="已登录"/></h2>
          <p><Clock3/>登录有效期至 {dateTime(user.expires_at)}</p>
        </div>
        <button className="button" disabled={busy} onClick={() => show('password')}><LockKeyhole/>修改密码</button>
      </section>
      <section className="block keyBlock">
        <div className="row keyTitle">
          <div><h2>工具密钥</h2><p>为每个 AI 工具单独授权，可随时撤销。</p></div>
          <div className="actions">
            <button className="icon" title="刷新密钥列表" aria-label="刷新密钥列表" disabled={loading} onClick={load}><RefreshCw className={loading ? 'spin' : ''}/></button>
            <button className="button primary" disabled={busy} onClick={() => show('create')}><Plus/>创建密钥</button>
          </div>
        </div>
        <ErrorText text={loadError}/>
        {message && <p role="status" className="notice">{message}</p>}
        {!keys && loading && <p role="status">正在读取密钥…</p>}
        {keys?.length === 0 && !loadError && <div className="empty">
          <div><KeyRound/></div><strong>还没有工具密钥</strong><p>需要连接 AI 工具时，在这里创建第一把密钥。</p>
        </div>}
        {!!keys?.length && <div className="keyList">
          <div className="keyRow labels"><span>名称</span><span>权限</span><span>创建时间</span><span>到期时间</span><span>操作</span></div>
          {keys.map(key => <div className="keyRow" key={key.id}>
            <strong>{key.name}</strong>
            <span className={key.writable ? 'tag write' : 'tag'}>{key.writable ? '读写' : '只读'}</span>
            <time><small>创建</small>{dateTime(key.created_at)}</time>
            <time><small>到期</small>{dateTime(key.expires_at)}</time>
            <button className="text danger" disabled={busy} onClick={() => show(key)}><Trash2/>撤销</button>
          </div>)}
        </div>}
      </section>
    </main>
    {panel && <Modal key={secret ? 'issued' : 'editor'} title={panel === 'password' ? '修改密码' : panel === 'create' ? '创建工具密钥' : secret ? '密钥已创建' : '撤销密钥'}
      busy={busy} close={() => show()}>
      {typeof panel === 'object' && 'key' in panel ? <Secret value={panel.key}/> :
      <form onSubmit={submit}>
        {panel === 'password' ? <>
          <Password label="当前密码" name="current"/>
          <Password label="新密码" name="new" fresh/>
          <p className="hint">至少 15 个字符</p>
          <Password label="确认新密码" name="confirm" fresh/>
          <p className="warn">修改后，所有设备将退出登录，所有工具密钥也会立即失效。</p>
        </> : panel === 'create' ? <>
          <label className="field">密钥名称<input className="control" name="name" required maxLength={128} placeholder="例如 Codex" autoComplete="off"/></label>
          <label className="field">访问权限<select className="control" name="permission" defaultValue="read">
            <option value="read">只读 · 下载快照</option><option value="write">读写 · 下载及覆盖快照</option>
          </select></label>
          <label className="field">有效期（天）<input className="control" name="days" type="number" min="1" max="365" defaultValue="90" required/></label>
          <p className="hint">可设置 1 至 365 天</p>
        </> : <p>确定撤销「{panel.name}」吗？使用这把密钥的工具将立即失去访问权限。此操作无法撤回。</p>}
        <ErrorText text={error}/>
        <div className="actions modalActions"><button type="button" className="button" disabled={busy} onClick={() => show()}>取消</button>
          <button type="submit" className={typeof panel === 'object' ? 'button red' : 'button primary'} disabled={busy}>
            {busy ? '处理中…' : panel === 'create' ? '创建密钥' : panel === 'password' ? '确认修改' : '确认撤销'}
          </button>
        </div>
      </form>}
    </Modal>}
  </div>
}
