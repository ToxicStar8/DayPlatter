export type Account = { username: string; expires_at: number }
export type Login = Account & { session_token: string }
export type ToolKey = { id: number; name: string; writable: boolean; expires_at: number; created_at: number }
export type NewKey = Omit<ToolKey, 'created_at'> & { key: string }

export class RequestError extends Error {
  constructor(readonly status: number, message: string) { super(message) }
}

const messages: Record<number, string> = {
  400: '请检查填写的内容是否符合要求。',
  401: '登录已失效，请重新登录。',
  403: '当前凭据没有管理账号的权限。',
  404: '没有找到请求的内容，请刷新后重试。',
  409: '最多保留 32 把有效密钥，请先撤销不再使用的密钥。',
  429: '操作过于频繁，请稍等一分钟再试。',
}

export async function request<T>(path: string, method = 'GET', token?: string, body?: object): Promise<T> {
  const headers = new Headers()
  if (token) headers.set('Authorization', 'Bearer ' + token)
  if (body) headers.set('Content-Type', 'application/json')
  let res: Response
  try {
    res = await fetch('./api/auth/' + path, {
      method, headers, body: body ? JSON.stringify(body) : undefined,
      redirect: 'error', mode: 'same-origin', credentials: 'omit',
      cache: 'no-store', signal: AbortSignal.timeout(15000),
    })
  } catch {
    throw new RequestError(0, '暂时无法连接服务，请检查网络后重试。')
  }
  if (!res.ok) {
    const message = res.status === 401 && path === 'login'
      ? '账号或密码不正确，请重新输入。' : messages[res.status]
    throw new RequestError(res.status, message ?? '服务暂时不可用，请稍后重试。')
  }
  if (res.status === 204) return undefined as T
  try { return await res.json() as T }
  catch { throw new RequestError(0, '服务器响应异常，请稍后重试。') }
}

export function explain(error: unknown) {
  return error instanceof RequestError ? error.message : '操作未完成，请重试。'
}

export function dateTime(seconds: number) {
  const d = new Date(seconds * 1000)
  const two = (n: number) => String(n).padStart(2, '0')
  return d.getFullYear() + '-' + two(d.getMonth()+1) + '-' + two(d.getDate())
    + ' ' + two(d.getHours()) + ':' + two(d.getMinutes())
}
