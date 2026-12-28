import { useEffect, useState, type ReactNode } from 'react'
import { Alert, App, Button, Empty, Input, Modal, Skeleton, Space } from 'antd'
import {
  ArrowUpOutlined,
  FolderOpenOutlined,
  FolderFilled,
  RightOutlined,
  VideoCameraOutlined,
} from '@ant-design/icons'
import { api, posterUrl, type DriveFile } from './api'

export function useData<T>(path: string | null, revision?: unknown) {
  const [value, set] = useState<T>()
  const [error, setError] = useState('')
  const [version, update] = useState(0)
  useEffect(() => {
    let active = true
    setError('')
    set(undefined)
    if (path)
      api<T>(path)
        .then((data) => {
          if (active) set(data)
        })
        .catch((e) => {
          if (active) setError(e.message)
        })
    return () => {
      active = false
    }
  }, [path, version, revision])
  const reload = () => update((n) => n + 1)
  const placeholder = error ? (
    <Alert type="error" showIcon title={error} action={<Button onClick={reload}>重试</Button>} />
  ) : (
    <Skeleton active />
  )
  return { value, placeholder, reload, setValue: set }
}

export function useAction() {
  const { message } = App.useApp()
  const [busy, setBusy] = useState(false)
  async function run(action: () => Promise<void>) {
    setBusy(true)
    try {
      await action()
    } catch (e) {
      message.error(e instanceof Error ? e.message : '操作失败')
    } finally {
      setBusy(false)
    }
  }
  return { run, busy, message }
}

export function Heading({
  title,
  children,
  note,
}: {
  title: string
  children?: ReactNode
  note?: ReactNode
}) {
  return (
    <div className="heading">
      <div>
        <h1>{title}</h1>
        {note && <p>{note}</p>}
      </div>
      {children && <div className="actions">{children}</div>}
    </div>
  )
}

export function Poster({ path, season }: { path?: string | null; season?: number }) {
  const [failed, setFailed] = useState<string>()
  return path && path !== failed ? (
    <img className="poster" loading="lazy" alt="" src={posterUrl(path)} onError={() => setFailed(path)} />
  ) : (
    <div className="poster fallback">
      <VideoCameraOutlined />
      {season != null && 'S' + String(season).padStart(2, '0')}
    </div>
  )
}

export function DirectoryInput({
  value,
  onChange,
  id,
}: {
  value?: string
  onChange?: (path: string) => void
  id?: string
}) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <Space.Compact block>
        <Input id={id} value={value} onChange={(e) => onChange?.(e.target.value)} placeholder="/动漫/剧名/" />
        <Button icon={<FolderOpenOutlined />} onClick={() => setOpen(true)}>
          浏览目录
        </Button>
      </Space.Compact>
      {open && (
        <DirectoryPicker onClose={() => setOpen(false)} onSelect={path => {
          onChange?.(path)
          setOpen(false)
        }} />
      )}
    </>
  )
}

export function DirectoryPicker({ title = '选择夸克目录', note, busy = false, onClose, onSelect }: {
  title?: string
  note?: string
  busy?: boolean
  onClose: () => void
  onSelect: (path: string) => void
}) {
  const [path, setPath] = useState('/')
  const listing = useData<{ files: DriveFile[] }>('directory?path=' + encodeURIComponent(path))
  const folders = listing.value?.files.filter((f) => f.dir)
  return (
    <Modal
      open
      title={title}
      onCancel={() => { if (!busy) onClose() }}
      okText="选择此目录"
      okButtonProps={{ disabled: !folders }}
      cancelButtonProps={{ disabled: busy }}
      confirmLoading={busy}
      onOk={() => onSelect(path)}
    >
      {note && <p>{note}</p>}
      <div className="flex path">
        <Button
          aria-label="上一级"
          icon={<ArrowUpOutlined />}
          disabled={busy || path === '/'}
          onClick={() => setPath(path.slice(0, path.lastIndexOf('/', path.length - 2) + 1))}
        />
        {path}
      </div>
      <div className="folders">
        {!folders ? (
          listing.placeholder
        ) : folders.length ? (
          folders.map((f) => (
            <button key={f.fid} disabled={busy} onClick={() => setPath(path + f.file_name + '/')}>
              <FolderFilled />
              {f.file_name}
              <RightOutlined />
            </button>
          ))
        ) : (
          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="没有子目录" />
        )}
      </div>
    </Modal>
  )
}
