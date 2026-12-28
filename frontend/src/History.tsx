import { useState } from 'react'
import { Alert, Button, Drawer, Empty, Table, Tabs, Tag } from 'antd'
import { ReloadOutlined } from '@ant-design/icons'
import { Link, useSearchParams } from 'react-router-dom'
import { date, numbers, type Task } from './api'
import { Downloads } from './Downloads'
import { Heading, useData } from './ui'

export function TaskView({ task: t }: { task: Task }) {
  const p = t.progress
  return (
    <div className="task">
      <h3>{t.status}</h3>
      <p>
        {t.trigger} · {date(t.started)} · {t.elapsed_ms} ms
      </p>
      {p && (
        <div className="result">
          <p>
            已播至 {p.latest ? 'E' + p.latest : '暂无'} ·{' '}
            {t.searched == null ? '未发起搜索' : '搜索结果 ' + t.searched + ' 条'}
          </p>
          {t.trigger === '预览' ? (
            <p>{t.before.length ? '已存至 E' + t.before.at(-1) : '目录为空'}</p>
          ) : (
            <>
              <p>检查前 {numbers(t.before)}</p>
              <p>检查后 {numbers(Object.keys(p.files))}</p>
            </>
          )}
          <p>待更新 {numbers(p.missing)}</p>
        </div>
      )}
      {t.matches.map((m, i) => (
        <div className="match" key={i}>
          <strong>
            E{m.episode} · {m.result}
          </strong>
          <p>
            @{m.channel} · {m.title}
          </p>
          <p>{m.share_url}</p>
          <p>
            {m.path}
            {m.file}
          </p>
          <b>→ {m.target}</b>
        </div>
      ))}
      {t.warnings.map((w, i) => (
        <Alert type="warning" key={i} title={w} showIcon />
      ))}
    </div>
  )
}

export function History() {
  const [params] = useSearchParams()
  const id = params.get('id')
  const [downloads, setDownloads] = useState(false)
  const tasks = useData<Task[]>(downloads ? null : 'tasks' + (id ? '?id=' + encodeURIComponent(id) : ''))
  const [task, setTask] = useState<Task>()
  return (
    <>
      <Heading title="任务记录" note={downloads ? '夸克网盘到 NAS 的下载任务' : '最近 100 次订阅检查'}>
        {id && <Link to="/history">查看全部</Link>}
        {!downloads && <Button onClick={tasks.reload} icon={<ReloadOutlined />}>
          刷新
        </Button>}
      </Heading>
      <Tabs activeKey={downloads ? 'nas' : 'checks'} onChange={key => setDownloads(key === 'nas')}
        items={[{ key: 'checks', label: '追番检查' }, { key: 'nas', label: '本地下载' }]} />
      {downloads ? <Downloads id={id ? Number(id) : undefined} /> : !tasks.value ? (
        tasks.placeholder
      ) : (
        <Table
          dataSource={tasks.value.map((t, i) => ({ ...t, key: i }))}
          locale={{ emptyText: <Empty description="还没有检查记录" /> }}
          pagination={{ pageSize: 15, hideOnSinglePage: true, showSizeChanger: false }}
          columns={[
            {
              title: '订阅',
              dataIndex: 'title',
              render: (name, t) => (
                <button className="text-link" onClick={() => setTask(t)}>
                  {name}
                </button>
              ),
            },
            { title: '触发', dataIndex: 'trigger', responsive: ['md'] },
            { title: '执行时间', dataIndex: 'started', render: date, responsive: ['md'] },
            { title: '耗时', dataIndex: 'elapsed_ms', render: (n) => n + ' ms', responsive: ['lg'] },
            {
              title: '结果',
              dataIndex: 'status',
              render: (s) => (
                <Tag
                  color={/失败|失效|错误/.test(s) ? 'error' : /追平|存齐$/.test(s) ? 'success' : undefined}
                >
                  {s}
                </Tag>
              ),
            },
            {
              title: '',
              width: 70,
              render: (_, t) => (
                <Button type="link" onClick={() => setTask(t)}>
                  详情
                </Button>
              ),
            },
          ]}
        />
      )}
      <Drawer title={task?.title} size={500} open={!!task} onClose={() => setTask(undefined)}>
        {task && <TaskView task={task} />}
      </Drawer>
    </>
  )
}
