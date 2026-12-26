import { useState } from 'react'
import { App, Button, Collapse, Dropdown, Empty, Tabs, Tag, Alert, Result } from 'antd'
import {
  ArrowLeftOutlined,
  DeleteOutlined,
  EditOutlined,
  EllipsisOutlined,
  HistoryOutlined,
  PauseCircleOutlined,
  PlayCircleOutlined,
  PlusOutlined,
  ReloadOutlined,
  SearchOutlined,
  SyncOutlined,
} from '@ant-design/icons'
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom'
import {
  api,
  date,
  title,
  type Entry,
  type EpisodeProgress,
  type Settings,
  type Season,
  type Task,
} from './api'
import { Heading, Poster, useAction, useData } from './ui'
import { Editor } from './Editor'
import { setupServices } from './Preferences'

export function Library({ settings }: { settings: Settings }) {
  const { id } = useParams()
  const { pathname } = useLocation()
  const navigate = useNavigate()
  const { modal } = App.useApp()
  const { value: items, placeholder, reload } = useData<Entry[]>('library')
  const { run, busy, message } = useAction()
  const [filter, setFilter] = useState('全部')
  if (!items) return placeholder
  const ready = setupServices(settings).every((service) => service.ready)
  const check = (entry?: Entry) =>
    run(async () => {
      const tasks = await api<Task[]>('check' + (entry ? '?id=' + entry.id : ''), 'POST')
      message.info(tasks.map((t) => t.title + ' · ' + t.status).join('，') || '没有启用的订阅')
      reload()
    })
  if (id) {
    const item = items.find((i) => i.id === Number(id))
    if (!item) return <Result title="订阅不存在" extra={<Link to="/">返回追番</Link>} />
    return pathname.endsWith('/edit') ? (
      <Editor item={item} settings={settings} />
    ) : (
      <Detail item={item} ready={ready} busy={busy} check={() => check(item)} />
    )
  }
  const enabled = items.filter((i) => i.enabled).length
  const visible = items.filter((i) => filter === '全部' || i.enabled === (filter === '追番中'))
  return (
    <>
      <div className={!items.length ? 'empty-library' : undefined}>
        <Heading
          title="我的追番"
          note={
            items.length
              ? items.length + ' 个订阅 · ' + enabled + ' 个追番中'
              : '搜索剧名，选择季度，添加第一部剧集。'
          }
        >
          {items.length > 0 && ready && (
            <Button icon={<SyncOutlined />} disabled={!enabled} loading={busy} onClick={() => check()}>
              全部检查
            </Button>
          )}
          <Button type="primary" icon={<PlusOutlined />} onClick={() => navigate('/add')}>
            添加追番
          </Button>
        </Heading>
      </div>
      {items.length > 0 && (
        <Tabs
          items={['全部', '追番中', '已暂停'].map((label) => ({ key: label, label }))}
          activeKey={filter}
          onChange={setFilter}
        />
      )}
      {items.length > 0 && !visible.length && <Empty description="当前筛选下没有订阅" />}
      <div className="library">
        {visible.map((item) => {
          const p = item.progress
          const path = '/show/' + item.id
          return (
            <article key={item.id}>
              <Link to={path} className="cover" aria-label={title(item) + ' 详情'}>
                <Poster path={item.poster} season={item.season} />
                {(!item.enabled || p?.complete) && (
                  <span className="badge">{p?.complete ? '已完结' : '已暂停'}</span>
                )}
                {p && (
                  <span className="track">
                    <span style={{ width: (100 * p.saved) / (p.saved + p.missing || 1) + '%' }} />
                  </span>
                )}
              </Link>
              <div className="spread">
                <Link to={path} className="show-title">
                  {item.title}
                </Link>
                <Dropdown
                  trigger={['click']}
                  menu={{
                    items: [
                      {
                        key: 'check',
                        icon: <ReloadOutlined />,
                        label: ready ? '立即检查' : '配置自动追番',
                        disabled: busy,
                        onClick: () => (ready ? check(item) : navigate('/settings?setup=1')),
                      },
                      {
                        key: 'edit',
                        icon: <EditOutlined />,
                        label: '编辑',
                        onClick: () => navigate(path + '/edit'),
                      },
                      {
                        key: 'toggle',
                        icon: item.enabled ? <PauseCircleOutlined /> : <PlayCircleOutlined />,
                        label: item.enabled ? '暂停' : item.last ? '恢复' : '编辑并启用',
                        disabled: !item.enabled && !ready,
                        onClick: () =>
                          run(async () => {
                            if (!item.enabled && !item.last) {
                              navigate(path + '/edit')
                              return
                            }
                            await api('subscriptions/' + item.id, 'PUT', { ...item, enabled: !item.enabled })
                            reload()
                          }),
                      },
                      {
                        key: 'delete',
                        danger: true,
                        icon: <DeleteOutlined />,
                        label: '取消追番',
                        onClick: () =>
                          modal.confirm({
                            title: '取消追番《' + item.title + '》第 ' + item.season + ' 季？',
                            content: '已转存的网盘文件会保留。',
                            okText: '取消追番',
                            okButtonProps: { danger: true },
                            cancelText: '保留',
                            onOk: () =>
                              run(async () => {
                                await api('subscriptions/' + item.id, 'DELETE')
                                reload()
                              }),
                          }),
                      },
                    ],
                  }}
                >
                  <Button aria-label={item.title + ' 更多操作'} type="text" icon={<EllipsisOutlined />} />
                </Dropdown>
              </div>
              <p>
                第 {item.season} 季 ·{' '}
                {p ? (p.latest ? '已播至 E' + p.latest : '暂无已播集') : '从 E' + item.start + ' 开始'}
              </p>
              {p && (
                <p>
                  已存 {p.saved} 集{p.missing > 0 && <b> · 待补 {p.missing} 集</b>}
                </p>
              )}
              {p?.next && <p>下集 {p.next}</p>}
              {(item.last || item.enabled) && <small>{item.last?.status || '等待首次检查'}</small>}
              {item.last && <small>上次检查 {date(item.last.started)}</small>}
            </article>
          )
        })}
      </div>
    </>
  )
}

const episodeBatch = 10

function Detail({
  item,
  ready,
  check,
  busy,
}: {
  item: Entry
  ready: boolean
  check: () => void
  busy: boolean
}) {
  const navigate = useNavigate()
  const firstSetup = !item.enabled && !item.last
  return (
    <>
      <Link className="back" to="/">
        <ArrowLeftOutlined /> 返回追番
      </Link>
      <section className="detail">
        <Poster path={item.poster} season={item.season} />
        <div>
          <h1>{title(item)}</h1>
          <p>
            从 E{item.start} 开始{(ready || item.last) && ' · ' + item.directory}
          </p>
          <p>
            {item.enabled ? '追番中' : '已暂停'}
            {item.last
              ? ' · ' + item.last.status + ' · ' + date(item.last.started)
              : item.enabled && ' · 等待首次检查'}
          </p>
          <div className="actions">
            {!ready && (
              <Button type="primary" onClick={() => navigate('/settings?setup=1')}>
                配置自动追番
              </Button>
            )}
            <Button
              type={ready && firstSetup ? 'primary' : 'default'}
              icon={<EditOutlined />}
              onClick={() => navigate('/show/' + item.id + '/edit')}
            >
              {ready && firstSetup ? '编辑并启用' : '编辑配置'}
            </Button>
            {ready && (
              <Button
                type={firstSetup ? 'default' : 'primary'}
                loading={busy}
                onClick={check}
                icon={<SyncOutlined />}
              >
                立即检查
              </Button>
            )}
            <Button icon={<HistoryOutlined />} onClick={() => navigate('/history?id=' + item.id)}>
              查看记录
            </Button>
            <Button
              icon={<SearchOutlined />}
              onClick={() =>
                navigate('/resources', { state: { keyword: item.keyword, directory: item.directory } })
              }
            >
              手动搜索
            </Button>
          </div>
        </div>
      </section>
      <Collapse
        className="episode-panel"
        items={[
          {
            key: 'episodes',
            label: '分集进度',
            extra: item.progress && '待补 ' + item.progress.missing + ' 集',
            children: <EpisodeList item={item} />,
          },
        ]}
      />
    </>
  )
}

function EpisodeList({ item }: { item: Entry }) {
  const [limit, setLimit] = useState(episodeBatch)
  const { value, placeholder } = useData<Season | EpisodeProgress>(
    item.progress ? 'subscriptions/' + item.id + '/progress' : 'shows/' + item.tmdb_id + '/' + item.season,
  )
  if (!value) return placeholder
  const detail = 'progress' in value ? value : undefined
  const p = detail?.progress
  const season = 'progress' in value ? value.progress.season : value
  const episodes = season.episodes
  const now = Date.now()
  const aired = episodes.filter((ep) => ep.air_date && Date.parse(ep.air_date + 'T00:00:00') <= now)
  const undated = episodes.filter((ep) => !ep.air_date)
  const available = aired.reverse().concat(undated.reverse())
  const visibleEpisodes = available.slice(0, limit)
  return (
    <>
      <p>已播 {aired.length} 集</p>
      {detail?.stale && <Alert type="warning" title="本次读取失败，以下为上次成功读取的进度。" />}
      {visibleEpisodes.map((ep) => {
        const saved = p?.files[ep.number]
        const hit = detail?.matches.findLast((m) => m.episode === ep.number)
        const state =
          ep.number < item.start
            ? '订阅范围外'
            : saved
              ? '已保存'
              : !ep.air_date
                ? '播出日期待定'
                : !p || !p.missing.includes(ep.number)
                  ? '尚未检查'
                  : hit?.result.startsWith('转存失败')
                    ? '转存失败'
                    : '已播待补'
        return (
          <div className="episode" key={ep.number}>
            <b>E{ep.number}</b>
            <div>
              <strong>{ep.name}</strong>
              <p>{ep.air_date || '日期待定'}</p>
            </div>
            <div className="source">
              {saved && (
                <p>
                  {saved.name} · {saved.source || '目标目录'}
                </p>
              )}
              {hit && <p>{hit.result}</p>}
            </div>
            <Tag
              color={
                state === '已保存'
                  ? 'success'
                  : state === '转存失败'
                    ? 'error'
                    : state === '已播待补'
                      ? 'warning'
                      : undefined
              }
            >
              {state}
            </Tag>
          </div>
        )
      })}
      {!available.length && <Empty description={episodes.length ? '暂未开播' : '暂无分集信息'} />}
      {available.length > episodeBatch && (
        <div className="episode-actions">
          {limit < available.length && (
            <Button type="text" onClick={() => setLimit(limit + episodeBatch)}>
              加载更多
            </Button>
          )}
          {limit > episodeBatch && (
            <Button type="text" onClick={() => setLimit(episodeBatch)}>
              收起
            </Button>
          )}
        </div>
      )}
    </>
  )
}
