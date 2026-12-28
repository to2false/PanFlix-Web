import { useEffect, useState } from 'react'
import { Button, Empty, Progress, Segmented, Tag } from 'antd'
import { PauseOutlined, PlayCircleOutlined, ReloadOutlined } from '@ant-design/icons'
import { api } from './api'
import { useAction, useData } from './ui'
import { fileSize } from './ShareBrowser'

interface Download {
  id: number
  title: string
  episode: number
  name: string
  size: number | null
  transferred: number
  state: number
  directory: string
  storage_name: string
  message: string
  retry_at: string | null
}

const labels = ['等待中', '下载中', '已完成', '失败', '已暂停', '已停止']

export function Downloads({ id }: { id?: number }) {
  const path = 'nas/downloads' + (id ? '?id=' + id : '')
  const { value, placeholder, setValue } = useData<Download[]>(path)
  const [filter, setFilter] = useState('全部')
  const { run, busy } = useAction()
  const refresh = async () => setValue(await api<Download[]>(path))
  useEffect(() => {
    if (busy) return
    const timer = setTimeout(() => run(refresh), value?.some(j => j.state <= 1) ? 1500 : 10000)
    return () => clearTimeout(timer)
  }, [path, value, busy])
  const visible = value?.filter(j => filter === '全部' || labels[j.state] === filter)
  return (
    <div className="downloads">
      <div className="spread">
        <div className="nas-filters">
          <Segmented value={filter} onChange={setFilter} options={['全部', ...labels.slice(0, 5)]} />
        </div>
        <Button aria-label="刷新下载" icon={<ReloadOutlined />} disabled={busy} onClick={() => run(refresh)} />
      </div>
      {!visible ? placeholder : !visible.length ? <Empty description="暂无下载任务" /> : visible.map(j => (
        <div className="nas-row" key={j.id}>
          <div className="spread">
            <strong>{j.title} · E{j.episode}</strong>
            <Tag color={['default', 'processing', 'success', 'error'][j.state]}>{labels[j.state]}</Tag>
          </div>
          <p>{j.storage_name} · {j.directory}{j.name}</p>
          {j.state === 1 && <Progress percent={j.size ? Math.min(99, Math.floor(j.transferred * 100 / j.size)) : 0}
            showInfo={!!j.size} status="active" />}
          <div className="spread">
            <small>{fileSize(j.transferred)}{j.size != null && j.state !== 2 && ' / ' + fileSize(j.size)}
              {j.retry_at && ' · 等待自动重试'}</small>
            {[0, 1, 3, 4].includes(j.state) && (
              <Button size="small" disabled={busy} icon={j.state < 2 ? <PauseOutlined /> : <PlayCircleOutlined />}
                onClick={() => run(async () => {
                  await api('nas/downloads/' + j.id + (j.state < 2 ? '/pause' : '/resume'), 'POST')
                  await refresh()
                })}>{j.state < 2 ? '暂停' : j.state === 3 ? '重试' : '恢复'}</Button>
            )}
          </div>
          {j.message && <p>{j.message}</p>}
        </div>
      ))}
    </div>
  )
}
