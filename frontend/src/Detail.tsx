import { useEffect, useState } from 'react'
import { Alert, App, Button, Collapse, Drawer, Empty, Modal, Segmented, Tag } from 'antd'
import {
  ArrowLeftOutlined, CloudOutlined, EditOutlined, FileOutlined, FolderFilled,
  HistoryOutlined, PauseCircleOutlined, PlayCircleOutlined, ReloadOutlined,
  SearchOutlined, SyncOutlined, VideoCameraOutlined,
} from '@ant-design/icons'
import { Link, useNavigate } from 'react-router-dom'
import {
  api, date, title, type DriveFile, type Entry, type Episode, type EpisodeProgress,
  type Season, type Settings, type Task,
} from './api'
import { NasPanel } from './NasPanel'
import { Editor } from './Editor'
import { windowLabel } from './Schedule'
import { TaskView } from './History'
import { Resources } from './Resources'
import { fileSize } from './ShareBrowser'
import { DirectoryPicker, Poster, useAction, useData } from './ui'

type Panel = 'history' | 'files' | 'search' | 'edit' | 'directory'
const episodeBatch = 10

export function Detail({ item, settings, ready, busy, check, update }: {
  item: Entry
  settings: Settings
  ready: boolean
  busy: boolean
  check: () => void
  update: () => Promise<void>
}) {
  const navigate = useNavigate()
  const { modal } = App.useApp()
  const [panel, open] = useState<Panel>()
  const close = () => open(undefined)
  const { run, busy: refreshing, message } = useAction()
  const locked = busy || refreshing
  const path = 'subscriptions/' + item.id
  useEffect(() => {
    if (!item.plan || panel || locked) return
    const due = Date.parse(item.plan.next_check)
    const timer = setInterval(() => {
      if (!document.hidden && Date.now() >= due) {
        update().catch(e => message.error(e.message))
      }
    }, 30000)
    return () => clearInterval(timer)
  }, [item.plan, panel, locked, update, message])

  const { value, placeholder } = useData<Season | EpisodeProgress>(
    item.progress ? path + '/progress' : 'shows/' + item.tmdb_id + '/' + item.season, item,
  )
  const detail = item.progress && value && 'progress' in value ? value : undefined
  const p = detail?.progress
  const season = value && ('progress' in value ? value.progress.season : value)
  const today = new Date().toLocaleDateString('sv-SE', { timeZone: 'Asia/Shanghai' })
  const aired: Episode[] = []
  const undated: Episode[] = []
  const future: Episode[] = []
  for (const ep of season?.episodes ?? []) {
    if (!ep.air_date) undated.push(ep)
    else if (ep.air_date <= today) aired.push(ep)
    else future.push(ep)
  }
  const latest = aired.sort((a, b) => b.number - a.number)[0]?.number ?? item.progress?.latest
  const next = future.sort((a, b) => a.air_date!.localeCompare(b.air_date!))[0]
  const saved = item.progress?.latest_saved
  const pending = item.progress?.missing
  const outdated = !!latest && !!item.progress && latest > (item.progress.latest ?? 0)
  const waiting = detail?.searched != null && !detail.matches.some(
    m => p?.missing.includes(m.episode) && m.result.startsWith('转存失败'),
  )
  const status = !item.directory ? '未关联网盘'
    : detail?.stale ? '进度待刷新'
    : !item.progress ? '等待首次检查'
    : outdated ? '新集已播，待检查'
    : item.window && item.enabled && item.last?.status === '等待播出信息' && !pending && item.plan?.state !== '本轮已追平' ? '等待播出信息'
    : !latest ? '尚未开播'
    : !pending ? '已追平'
    : waiting ? '等待资源' : '待更新'
  const latestFiles = p?.recent.length ? p.recent.map(n => p.files[n])
    : Object.values(p?.files ?? {}).reverse().slice(0, 3)
  const channels = settings.telegram ? settings.channels.filter(c => c.enabled).length : 0
  const firstSetup = !!item.directory && !item.enabled && !item.last && !item.progress
  const refresh = () => run(async () => {
    await api(path + '/refresh', 'POST')
    await update()
    message.success('网盘进度已刷新')
  })
  const link = (directory: string) => run(async () => {
    await api(path + '/directory', 'PUT', { path: directory })
    await update()
    close()
    message.success('已关联目录并更新网盘进度')
  })
  const unlink = () => modal.confirm({
    title: '解除本季的网盘关联？',
    content: '将暂停追番并清除网盘进度。如已关联 NAS，也会解除存储关联并停止未完成的下载。已保存的文件、检查计划和任务记录都会保留。',
    okText: '确认解除',
    okButtonProps: { danger: true },
    cancelText: '取消',
    onOk: () => run(async () => {
      await api(path + '/directory', 'DELETE')
      await update()
      message.success('已解除关联，自动追番已暂停')
    }),
  })
  const toggle = () => run(async () => {
    await api(path, 'PUT', { ...item, enabled: !item.enabled })
    await update()
  })

  return (
    <>
      <Link className="back" to="/"><ArrowLeftOutlined /> 返回追番</Link>
      <section className="detail">
        <Poster path={item.poster} season={item.season} />
        <div className="show-info">
          <div className="actions">
            <h1>{title(item)}</h1>
            <Tag color={item.enabled ? 'processing' : undefined}>
              {item.enabled ? '追番中' : item.progress?.complete ? '已完结' : '已暂停'}
            </Tag>
          </div>
          <p><strong>{status}</strong> · 只追新集{next && <span className="next-air">E{next.number} 预计 {next.air_date} 播出</span>}</p>
        </div>
        <dl className="progress-stats">
          <div><dt>已播至</dt><dd>{latest ? 'E' + latest : '—'}</dd></div>
          <div><dt>已存至</dt><dd>{saved ? 'E' + saved : '—'}</dd></div>
          <div><dt>待追新集</dt><dd>{pending == null || outdated ? '—' : pending + ' 集'}</dd></div>
          <div><dt>下一集</dt><dd>{next ? next.air_date?.slice(5).replace('-', '/') : item.progress?.complete ? '已完结' : '待定'}</dd></div>
        </dl>
        <div className="actions detail-actions">
          {ready && item.directory && (
            <Button type={firstSetup ? 'default' : 'primary'} icon={<SyncOutlined />} loading={busy}
              disabled={refreshing} onClick={check}>立即追更</Button>
          )}
          {!ready && (item.directory || settings.has_cookie) && (
            <Button type="primary" onClick={() => navigate('/settings?setup=1')}>配置自动追番</Button>
          )}
          <Button icon={<SearchOutlined />} disabled={locked} onClick={() => open('search')}>手动搜索</Button>
          <Button icon={<HistoryOutlined />} onClick={() => open('history')}>任务记录</Button>
          <Button icon={<EditOutlined />} type={firstSetup && ready ? 'primary' : 'default'}
            disabled={locked} onClick={() => open('edit')}>{firstSetup && ready ? '编辑并启用' : '编辑配置'}</Button>
        </div>
      </section>
      {detail?.stale && <Alert type="warning" showIcon title="最近一次读取失败，当前展示上次成功读取的进度。" />}
      <div className="detail-panels">
        <section className="panel">
          <div className="spread">
            <h2><CloudOutlined /> 关联网盘</h2>
            {item.directory && (
              <div className="flex">
                <Button type="text" icon={<ReloadOutlined />} disabled={locked || !settings.has_cookie}
                  loading={refreshing && panel !== 'directory'} onClick={refresh}>刷新网盘</Button>
                <Button type="link" disabled={locked || !settings.has_cookie} onClick={() => open('files')}>查看文件</Button>
              </div>
            )}
          </div>
          {item.directory ? (
            <>
              <p className="drive-path"><FolderFilled /> 夸克网盘 · {item.directory}</p>
              <p>{!settings.has_cookie ? '请先配置夸克网盘' : item.progress
                ? '已识别 ' + item.progress.saved + ' 集' : '尚未读取目录，刷新网盘即可同步进度'}
                {p?.scanned_at && ' · 最近读取 ' + date(p.scanned_at)}
              </p>
              {latestFiles.length > 0 && (
                <div className="recent-files">
                  {latestFiles.map(file => (
                    <div className="flex" key={file.name}>
                      <VideoCameraOutlined /><span title={file.name}>{file.name}</span><small>{fileSize(file.size)}</small>
                    </div>
                  ))}
                </div>
              )}
              <div className="actions drive-actions">
                <Button disabled={locked || !settings.has_cookie} onClick={() => open('directory')}>更换目录</Button>
                <Button type="text" danger disabled={locked} onClick={unlink}>解除关联</Button>
              </div>
            </>
          ) : (
            <>
              <p>{settings.has_cookie ? '选择本季的夸克目录，自动识别已保存的集数。' : '请先配置夸克账号，再选择本季的保存目录。'}</p>
              <Button className="drive-actions" type="primary" disabled={locked}
                onClick={() => settings.has_cookie ? open('directory') : navigate('/settings?setup=1')}>
                {settings.has_cookie ? '关联网盘' : '配置夸克账号'}
              </Button>
            </>
          )}
        </section>
        <section className="panel">
          <div className="spread">
            <h2>自动追番</h2>
            {item.directory && !firstSetup && (
              <Button type="text" disabled={locked || (!ready && !item.enabled)}
                icon={item.enabled ? <PauseCircleOutlined /> : <PlayCircleOutlined />} onClick={toggle}>
                {item.enabled ? '暂停追番' : '恢复追番'}
              </Button>
            )}
          </div>
          <dl className="tracking-config">
            <dt>搜索关键词</dt><dd>{item.keyword}</dd>
            <dt>搜索来源</dt><dd>{channels ? 'Telegram · ' + channels + ' 个频道' : '未启用'}</dd>
            <dt>检查计划</dt><dd>{item.window ? windowLabel(item.window) : '定期检查'}</dd>
            <dt>检查间隔</dt><dd>{item.window
              ? item.window.interval_minutes + ' 分钟 · ' + (item.window.retry_minutes
                ? '超时后每 ' + item.window.retry_minutes + ' 分钟重试' : '结束后停止')
              : (item.interval_minutes ?? settings.interval_minutes) + ' 分钟' + (!item.interval_minutes ? ' · 跟随全局' : '')}</dd>
            <dt>下次检查</dt><dd>{item.plan ? (
              <>
                {item.window && <span className="plan-state">{item.plan.state}</span>}
                {Date.parse(item.plan.next_check) <= Date.now() ? '等待执行' : date(item.plan.next_check) + '（北京时间）'}
              </>
            ) : item.progress?.complete ? '已完结' : '已暂停'}</dd>
            <dt>上次执行</dt><dd>{item.last ? item.last.status + ' · ' + date(item.last.started) : '暂无记录'}</dd>
          </dl>
        </section>
      </div>
      <NasPanel item={item} />
      {season ? (
        <EpisodeList today={today} detail={detail} episodes={[...(next ? [next] : []), ...aired, ...undated.reverse()]} />
      ) : placeholder}
      <Drawer title="编辑配置" size={600} open={panel === 'edit'} onClose={close} destroyOnHidden>
        <div className="detail-editor">
          <Editor settings={settings} item={item} onSaved={async () => { await update(); close() }} />
        </div>
      </Drawer>
      {panel === 'directory' && (
        <DirectoryPicker title={item.directory ? '更换夸克目录' : '关联夸克目录'}
          note={item.directory ? '切换目录后会解除本季已有的 NAS 关联并停止未完成的下载。' : undefined}
          busy={refreshing} onClose={close} onSelect={link} />
      )}
      {panel && panel !== 'edit' && panel !== 'directory' && (
        <Modal open centered footer={null} width={panel === 'search' ? 1040 : 760} onCancel={close}
          className={'detail-modal ' + panel}
          title={{ history: '任务记录', files: '网盘文件', search: '手动搜索' }[panel] + ' · ' + title(item)}>
          {panel === 'history' && <TaskHistory id={item.id} />}
          {panel === 'files' && item.directory && <DirectoryFiles directory={item.directory} />}
          {panel === 'search' && <Resources settings={settings} item={item} onSaved={item.directory ? refresh : undefined} />}
        </Modal>
      )}
    </>
  )
}

function TaskHistory({ id }: { id: number }) {
  const { value, placeholder } = useData<Task[]>('tasks?id=' + id)
  if (!value) return placeholder
  if (!value.length) return <Empty description="还没有检查记录" />
  return (
    <Collapse accordion items={value.map((task, i) => {
      const before = task.before.at(-1)
      const after = task.progress && Object.keys(task.progress.files).at(-1)
      return {
        key: i,
        label: (
          <>
            <div className="spread">
              <strong>{task.trigger} · {task.status}</strong>
              <small>{task.elapsed_ms} ms</small>
            </div>
            <p>{date(task.started)}{task.progress && ' · ' + (before ? 'E' + before : '未保存') +
              ' → ' + (after ? 'E' + after : '未保存') + (task.searched == null ? ' · 未搜索' : ' · 搜索 ' + task.searched + ' 条')}</p>
          </>
        ),
        children: <TaskView task={task} />,
      }
    })} />
  )
}

function DirectoryFiles({ directory }: { directory: string }) {
  const { value, placeholder } = useData<{ files: DriveFile[] }>('directory?path=' + encodeURIComponent(directory))
  return (
    <>
      <p className="drive-path"><FolderFilled /> {directory}</p>
      {!value ? placeholder : !value.files.length ? <Empty description="当前目录为空" /> :
        value.files.map(f => (
          <div className="flex drive-file" key={f.fid}>
            {f.dir ? <FolderFilled /> : <FileOutlined />}
            <span>{f.file_name}</span><small>{fileSize(f.size)}</small>
          </div>
        ))}
    </>
  )
}

function EpisodeList({ today, detail, episodes }: { today: string; detail?: EpisodeProgress; episodes: Episode[] }) {
  const [limit, setLimit] = useState(episodeBatch)
  const [filter, setFilter] = useState('全部')
  const p = detail?.progress
  const visible = episodes.filter(ep => filter === '全部' ||
    (filter === '已保存' ? p?.files[ep.number] : p?.missing.includes(ep.number)))
  return (
    <section className="episode-panel">
      <div className="spread">
        <h2>分集进度</h2>
        <Segmented options={['全部', '已保存', '待更新']} value={filter}
          onChange={v => { setFilter(v); setLimit(episodeBatch) }} />
      </div>
      {visible.slice(0, limit).map(ep => {
        const saved = p?.files[ep.number]
        const hit = detail?.matches.findLast(m => m.episode === ep.number)
        const state = saved ? '已保存'
          : !ep.air_date ? '播出日期待定'
          : ep.air_date > today ? '待播出'
          : !p?.latest || ep.number > p.latest ? '尚未检查'
          : !p.missing.includes(ep.number) ? '不追补'
          : hit?.result.startsWith('转存失败') ? '转存失败' : '待更新'
        return (
          <div className="episode" key={ep.number}>
            <b>E{ep.number}</b>
            <div><strong>{ep.name}</strong><p>{ep.air_date || '日期待定'}</p></div>
            <div className="source">
              {saved && <p>{saved.name} · {saved.source || '目标目录'}</p>}
              {hit && <p>{hit.result}</p>}
            </div>
            <Tag color={state === '已保存' ? 'success' : state === '转存失败' ? 'error' : state === '待更新' ? 'warning' : undefined}>
              {state}
            </Tag>
          </div>
        )
      })}
      {!visible.length && <Empty description={filter === '全部' ? '暂无分集信息' : '暂无' + filter + '剧集'} />}
      {visible.length > episodeBatch && (
        <div className="episode-actions">
          {limit < visible.length && <Button type="text" onClick={() => setLimit(limit + episodeBatch)}>加载更多</Button>}
          {limit > episodeBatch && <Button type="text" onClick={() => setLimit(episodeBatch)}>收起</Button>}
        </div>
      )}
    </section>
  )
}
