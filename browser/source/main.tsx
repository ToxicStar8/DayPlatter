import { useEffect, useState, type FormEvent } from 'react'
import { createRoot } from 'react-dom/client'
import { ArrowRight, UserRound, LoaderCircle } from 'lucide-react'
import { request, RequestError, explain, type Account, type Login } from './api'
import { Brand, ErrorText, Password } from './shared'
import { Settings } from './Settings'
import './style.css'

const sessionName = 'dayplatter.session'
const savedName = 'dayplatter.username'

function SignIn({ onLogin, notice }: { onLogin: (data: Login) => void; notice: string }) {
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const [remembered] = useState(() => localStorage.getItem(savedName) ?? '')
  async function login(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (pending) return
    const fields = new FormData(event.currentTarget)
    const username = String(fields.get('username')).trim()
    if (!username) { setError('请输入账号。'); return }
    setPending(true)
    setError('')
    try {
      const data = await request<Login>('login', 'POST', undefined, {username, password: fields.get('password')})
      if (fields.has('remember')) localStorage.setItem(savedName, username)
      else localStorage.removeItem(savedName)
      onLogin(data)
    } catch (e) { setError(explain(e)) }
    finally { setPending(false) }
  }
  return <main className="login">
    <div className="scene" aria-hidden="true"/>
    <section className="paper" aria-labelledby="welcome">
      <Brand/>
      <h1 id="welcome">欢迎回来</h1>
      <p className="intro">登录日常拼盘，继续记录你的生活。</p>
      <form onSubmit={login}>
        <div className="field">
          <label htmlFor="username">账号</label>
          <div className="input"><UserRound/>
            <input name="username" id="username" autoComplete="username" placeholder="请输入账号"
              defaultValue={remembered} required maxLength={64} spellCheck="false" autoCapitalize="none"/>
          </div>
        </div>
        <Password label="密码" name="password"/>
        <label className="remember"><input type="checkbox" name="remember" defaultChecked={!!remembered}/>记住账号</label>
        <ErrorText text={error}/>
        {!error && notice && <p role="status" className="notice">{notice}</p>}
        <button type="submit" className="button primary submit" disabled={pending}>
          {pending ? <>登录中<LoaderCircle className="spin"/></> : <>登录<ArrowRight/></>}
        </button>
      </form>
    </section>
  </main>
}

function App() {
  const [token, setToken] = useState(() => sessionStorage.getItem(sessionName))
  const [user, setUser] = useState<Account>()
  const [notice, setNotice] = useState('')
  const [checkError, setCheckError] = useState('')
  function end(message: string) {
    sessionStorage.removeItem(sessionName)
    setToken(null)
    setUser(undefined)
    setCheckError('')
    setNotice(message)
  }
  useEffect(() => {
    if (!token) return
    let active = true
    async function check() {
      try {
        const me = await request<Account>('me', 'GET', token!)
        if (active) { setUser(me); setCheckError('') }
      } catch (e) {
        if (!active) return
        if (e instanceof RequestError && e.status === 401) end(e.message)
        else setCheckError(explain(e))
      }
    }
    if (!user) void check()
    const resume = () => { if (!document.hidden) void check() }
    document.addEventListener('visibilitychange', resume)
    return () => { active = false; document.removeEventListener('visibilitychange', resume) }
  }, [token, !!user])
  useEffect(() => {
    if (!user) return
    const id = window.setTimeout(() => end('登录已过期，请重新登录。'), Math.max(0, user.expires_at * 1000 - Date.now()))
    return () => clearTimeout(id)
  }, [user?.expires_at])
  useEffect(() => {
    document.title = (user ? '账号与密钥' : '登录') + ' · 日常拼盘 DayPlatter'
  }, [!!user])
  if (!token) return <SignIn notice={notice} onLogin={data => {
    sessionStorage.setItem(sessionName, data.session_token)
    setUser({username:data.username, expires_at:data.expires_at})
    setToken(data.session_token)
  }}/>
  if (!user) return <main className="checking"><Brand/>{checkError ?
    <><ErrorText text={checkError}/><button className="button" onClick={() => location.reload()}>重新连接</button>
      <button className="button" onClick={() => end('')}>返回登录</button></> : <p role="status">正在验证登录状态…</p>}</main>
  return <Settings token={token} user={user} end={end}/>
}

createRoot(document.getElementById('root')!).render(<App/>)
