import { useState } from 'react'
import { App, Button, Dropdown, Empty, Tabs, Result } from 'antd'
import {
  CloudOutlined,
  DeleteOutlined,
  EditOutlined,
  EllipsisOutlined,
  PauseCircleOutlined,
  PlayCircleOutlined,
  PlusOutlined,
  ReloadOutlined,
  SyncOutlined,
} from '@ant-design/icons'
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom'
import {
  api,
  date,
  title,
  type Entry,
  type Settings,
  type Task,
} from './api'
import { Heading, Poster, useAction, useData } from './ui'
import { Detail } from './Detail'
import { Editor } from './Editor'
import { setupServices } from './Preferences'

export function Library({ settings }: { settings: Settings }) {
  const { id } = useParams()
  const { pathname } = useLocation()
  const navigate = useNavigate()
  const { modal } = App.useApp()
  const { value: items, placeholder, reload, setValue } = useData<Entry[]>('library')
  const { run, busy, message } = useAction()
  const [filter, setFilter] = useState('全部')
  if (!items) return placeholder
  const ready = setupServices(settings).every((service) => service.ready)
  const update = async () => setValue(await api<Entry[]>('library'))
  const check = (entry?: Entry) =>
    run(async () => {
      const tasks = await api<Task[]>('check' + (entry ? '?id=' + entry.id : ''), 'POST')
      message.info(tasks.map((t) => t.title + ' · ' + t.status).join('，') || '没有启用的订阅')
      await update()
    })
  if (id) {
    const item = items.find((i) => i.id === Number(id))
    if (!item) return <Result title="订阅不存在" extra={<Link to="/">返回追番</Link>} />
    return pathname.endsWith('/edit') ? (
      <Editor item={item} settings={settings} />
    ) : (
      <Detail item={item} settings={settings} ready={ready} busy={busy} check={() => check(item)} update={update} />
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
                    <span style={{ width: Math.min(100, (100 * (p.latest_saved ?? 0)) / (p.latest || 1)) + '%' }} />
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
                      !item.directory ? {
                        key: 'link',
                        icon: <CloudOutlined />,
                        label: '关联网盘',
                        onClick: () => navigate(path),
                      } : {
                        key: 'check',
                        icon: <ReloadOutlined />,
                        label: ready ? '立即追更' : '配置自动追番',
                        disabled: busy,
                        onClick: () => (ready ? check(item) : navigate('/settings?setup=1')),
                      },
                      {
                        key: 'edit',
                        icon: <EditOutlined />,
                        label: '编辑',
                        onClick: () => navigate(path + '/edit'),
                      },
                      !item.directory ? null : {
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
                            content: '未完成的本地下载将停止，网盘和 NAS 已保存的文件会保留。',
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
                {!item.directory ? '未关联网盘' : p ? (p.latest ? '已播至 E' + p.latest : '暂无已播集') : '等待首次检查'}
              </p>
              {p && (
                <p>
                  {p.latest_saved ? '已存至 E' + p.latest_saved : '暂无已存剧集'}
                  {p.missing > 0 && <b> · 待更新 {p.missing} 集</b>}
                </p>
              )}
              {p?.next && <p>下集 {p.next}</p>}
              {item.last && <small>{item.last.status}</small>}
              {item.last && <small>上次检查 {date(item.last.started)}</small>}
            </article>
          )
        })}
      </div>
    </>
  )
}
