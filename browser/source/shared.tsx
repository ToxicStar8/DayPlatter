import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { Eye, EyeOff, LockKeyhole, X, CircleAlert } from 'lucide-react'
import sunrise from './sunrise.svg'

export function Brand() {
  return <div className="brand"><img src={sunrise} alt="" />DayPlatter</div>
}

export function Password({ label, name, fresh = false }: {label: string; name: string; fresh?: boolean}) {
  const [visible, show] = useState(false)
  const id = useId()
  return <div className="field">
    <label htmlFor={id}>{label}</label>
    <div className="input">
      <LockKeyhole />
      <input id={id} name={name} required autoComplete={fresh ? 'new-password' : 'current-password'}
        type={visible ? 'text' : 'password'} placeholder={'请输入' + label} />
      <button type="button" className="icon" onClick={() => show(!visible)}
        aria-label={(visible ? '隐藏' : '显示') + label} aria-pressed={visible}>
        {visible ? <EyeOff/> : <Eye/>}
      </button>
    </div>
  </div>
}

export function ErrorText({ text }: {text: string}) {
  return text && <p role="alert" className="error"><CircleAlert/>{text}</p>
}

export function Modal({title, busy, close, children}: {
  title: string; busy: boolean; close: () => void; children: ReactNode
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const el = ref.current!
    el.showModal()
    return () => el.close()
  }, [])
  return <dialog ref={ref} aria-labelledby="modal-title" onCancel={event => {
    event.preventDefault()
    if (!busy) close()
  }}>
    <div className="modal-title"><h2 id="modal-title">{title}</h2>
      <button type="button" className="icon" onClick={close} disabled={busy} aria-label="关闭"><X/></button>
    </div>
    {children}
  </dialog>
}
