import { useEffect, useState } from 'react'
import { Alert, Button, Checkbox, Empty, Modal, Skeleton } from 'antd'
import { ArrowUpOutlined, FolderFilled, RightOutlined } from '@ant-design/icons'
import { api, type DriveFile, type Resource } from './api'
import { DirectoryInput, useAction } from './ui'

interface Selection {
  fid: string
  folder: string
  page: number
}

interface Folder {
  fid: string
  name: string
  files: (DriveFile & { page: number })[]
  next: number | null
}

function folder(fid: string, name: string): Folder {
  return { fid, name, files: [], next: 1 }
}

export function fileSize(size?: number) {
  if (size == null) return ''
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let unit = 0
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024
    unit++
  }
  return size.toFixed(unit ? 1 : 0) + ' ' + units[unit]
}

export function ShareBrowser({ share, path, setPath, onClose, onSaved }: {
  share: Resource
  path: string
  setPath: (path: string) => void
  onClose: () => void
  onSaved?: () => void
}) {
  const link = { share_url: share.share_url, share_code: share.share_code }
  const [stack, setStack] = useState([folder('0', '全部文件')])
  const current = stack[stack.length - 1]
  const [selected, setSelected] = useState(new Map<string, Selection>())
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const { busy, run, message } = useAction()

  async function load() {
    const page = current.next
    if (!page) return
    setLoading(true)
    setError('')
    try {
      const result = await api<{ files: DriveFile[]; has_more: boolean }>('files', 'POST', {
        ...link, folder: current.fid, page,
      })
      setStack([...stack.slice(0, -1), {
        ...current,
        files: current.files.concat(result.files.map((f) => ({ ...f, page }))),
        next: result.has_more ? page + 1 : null,
      }])
    } catch (e) {
      setError(e instanceof Error ? e.message : '读取分享失败')
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    setError('')
    if (current.next === 1) void load()
  }, [current.fid])

  const files = current.files.filter((f) => !f.dir)
  const checked = files.filter((f) => selected.has(f.fid)).length
  function select(items: typeof files, include: boolean) {
    const next = new Map(selected)
    for (const { fid, page } of items) {
      if (include) next.set(fid, { fid, folder: current.fid, page })
      else next.delete(fid)
    }
    setSelected(next)
  }

  function transfer() {
    return run(async () => {
      const result = await api<{ saved: number; total: number }>('transfer', 'POST', {
        link, directory: path, files: [...selected.values()],
      })
      const text = '已转存 ' + result.saved + ' / ' + result.total + ' 个文件'
      if (result.saved === result.total) message.success(text)
      else message.warning(text)
      onClose()
      if (result.saved > 0) onSaved?.()
    })
  }

  return (
    <Modal
      open
      centered
      width={620}
      title="转存资源"
      onCancel={() => { if (!busy) onClose() }}
      footer={
        <div className="spread share-footer">
          <span>已选择 {selected.size} 个文件</span>
          <div className="flex">
            <Button disabled={busy} onClick={onClose}>取消</Button>
            <Button type="primary" loading={busy} disabled={loading || !selected.size || !path.startsWith('/')} onClick={transfer}>
              确认转存
            </Button>
          </div>
        </div>
      }
    >
      <p className="share-name">{share.title}</p>
      <div className="flex path">
        <Button
          aria-label="上一级"
          icon={<ArrowUpOutlined />}
          disabled={stack.length === 1 || loading || busy}
          onClick={() => setStack(stack.slice(0, -1))}
        />
        <div>{stack.map((dir, i) => (
          <span key={dir.fid}>
            {i > 0 && ' / '}
            {dir === current ? dir.name : (
              <button className="text-link" disabled={loading || busy} onClick={() => setStack(stack.slice(0, i + 1))}>
                {dir.name}
              </button>
            )}
          </span>
        ))}</div>
      </div>
      {files.length > 0 && (
        <Checkbox
          checked={checked === files.length}
          indeterminate={checked > 0 && checked < files.length}
          disabled={busy}
          onChange={(e) => select(files, e.target.checked)}
        >
          全选已加载文件
        </Checkbox>
      )}
      <div className="folders share-files" key={current.fid}>
        {current.files.map((f) => f.dir ? (
          <button
            key={f.fid}
            disabled={loading || busy}
            onClick={() => setStack([...stack, folder(f.fid, f.file_name)])}
          >
            <FolderFilled /><span>{f.file_name}</span><RightOutlined />
          </button>
        ) : (
          <div className="spread share-file" key={f.fid}>
            <Checkbox disabled={busy} checked={selected.has(f.fid)} onChange={(e) => select([f], e.target.checked)}>
              <span>{f.file_name}</span>
            </Checkbox>
            <small>{fileSize(f.size)}</small>
          </div>
        ))}
        {error ? (
          <Alert type="error" title={error} action={<Button onClick={load}>重试</Button>} />
        ) : current.next === 1 ? (
          <Skeleton active />
        ) : current.next ? (
          <Button block type="text" loading={loading} disabled={busy} onClick={load}>加载更多</Button>
        ) : !current.files.length && (
          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="当前目录为空" />
        )}
      </div>
      <label htmlFor="save-directory">保存目录（保留原文件名）</label>
      <DirectoryInput id="save-directory" value={path} onChange={setPath} />
    </Modal>
  )
}
