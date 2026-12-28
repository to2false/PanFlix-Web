import { useEffect, useState } from 'react'
import { App, Button, Checkbox, Empty, Form, Modal, Radio, Select, Switch, Tag } from 'antd'
import { HddOutlined } from '@ant-design/icons'
import { Link } from 'react-router-dom'
import { api, type Entry } from './api'
import { useAction, useData } from './ui'
import { NasPath, protocol, type Storage } from './Storage'
import { Downloads } from './Downloads'
import { fileSize } from './ShareBrowser'

interface NasLink {
  storage_id: number
  directory: string
  enabled: boolean
  latest: number | null
  pending: number
  failed: number
}

type Mode = 'new' | 'missing' | 'selected'
type Panel = 'edit' | 'sync' | 'jobs'
const manage = <Link to="/settings?section=4">管理存储</Link>

function SyncModal({ path, stores, link, edit, close, saved }: {
  path: string
  stores: Storage[]
  link: NasLink | null
  edit: boolean
  close: () => void
  saved: () => void
}) {
  const [store, setStore] = useState(stores.find(s => s.id === link?.storage_id) ?? stores[0])
  const [directory, setDirectory] = useState(link?.directory ?? store.directory)
  const [enabled, setEnabled] = useState(link?.enabled ?? true)
  const [mode, setMode] = useState<Mode>(edit ? 'new' : 'missing')
  const [episodes, setEpisodes] = useState<number[]>([])
  const { value, placeholder } = useData<Record<string, { name: string; size?: number }>>(
    mode === 'selected' ? path + '/files' : null,
  )
  const { run, busy, message } = useAction()
  const changed = link && (link.directory !== directory || link.storage_id !== store.id)
  const submit = () => run(async () => {
    const input = { mode, episodes }
    const count = edit
      ? await api<number>(path, 'PUT', { ...input, storage_id: store.id, directory, enabled })
      : await api<number>(path + '/sync', 'POST', input)
    message.success(count ? '已加入 ' + count + ' 个下载任务' : edit ? '存储关联已保存' : '没有需要加入队列的文件')
    saved()
  })
  return (
    <Modal open title={edit ? link ? '编辑本地下载' : '关联 NAS 存储' : '下载到 NAS'}
      onCancel={() => { if (!busy) close() }} onOk={submit} confirmLoading={busy}
      okText={edit ? link ? '保存配置' : '确认关联' : '加入下载队列'}
      okButtonProps={{ disabled: !directory.startsWith('/') || (mode === 'selected' && (!value || !episodes.length)) }}>
      <Form layout="vertical" component="div" className="nas-form">
        {edit ? (
          <>
            <Form.Item label="目标存储" extra={manage}>
              <Select value={store.id} options={stores.map(s => ({ label: s.name + ' · ' + protocol(s), value: s.id }))}
                onChange={id => {
                  const next = stores.find(s => s.id === id)!
                  setStore(next)
                  setDirectory(next.directory)
                }} />
            </Form.Item>
            <Form.Item label="本季保存目录" extra="请为每一季选择独立的现有目录，避免其他剧集影响识别。">
              <NasPath value={directory} onChange={setDirectory} storage={async () => store} />
            </Form.Item>
            <div className="spread">
              <strong>自动下载新集</strong>
              <Switch aria-label="自动下载新集" checked={enabled} onChange={setEnabled} />
            </div>
            {changed && <p>更换目录会停止原关联中未完成的下载，保留已下载文件。</p>}
          </>
        ) : <p>{store.name} · {directory}</p>}
        <Form.Item label={edit ? '现有夸克文件' : '下载范围'}>
          <Radio.Group value={mode} onChange={e => setMode(e.target.value)}>
            {edit && <Radio value="new">{enabled ? '仅下载新集' : '暂不下载'}</Radio>}
            <Radio value="missing">下载缺失集数</Radio>
            <Radio value="selected">手动选择</Radio>
          </Radio.Group>
        </Form.Item>
        {mode === 'selected' && (!value ? placeholder : !Object.keys(value).length
          ? <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="未识别到本季剧集" />
          : <Checkbox.Group className="nas-choices" value={episodes} onChange={setEpisodes}>
              {Object.entries(value).reverse().map(([n, file]) => (
                <Checkbox key={n} value={Number(n)}>{file.name} <small>{fileSize(file.size)}</small></Checkbox>
              ))}
            </Checkbox.Group>)}
        <p>{mode === 'new' ? '不会下载已有剧集。' : '同名同大小的文件会跳过，大小不一致时保留已有文件并报错。'}</p>
      </Form>
    </Modal>
  )
}

export function NasPanel({ item }: { item: Entry }) {
  const path = 'subscriptions/' + item.id + '/nas'
  const { value: link, placeholder, setValue } = useData<NasLink | null>(path, item)
  const stores = useData<Storage[]>('nas/storages')
  const [panel, open] = useState<Panel>()
  const { modal } = App.useApp()
  const { run, busy } = useAction()
  const close = () => open(undefined)
  const update = () => run(async () => setValue(await api<NasLink | null>(path)))
  useEffect(() => {
    if (!link?.pending || busy) return
    const timer = setTimeout(update, 2500)
    return () => clearTimeout(timer)
  }, [link, busy])
  const store = stores.value?.find(s => s.id === link?.storage_id)
  const unlink = () => modal.confirm({
    title: '解除 NAS 存储关联？',
    content: '未完成的下载将停止。夸克、NAS 上已保存的文件及自动追番设置都会保留。',
    okText: '确认解除', cancelText: '取消', okButtonProps: { danger: true },
    onOk: () => run(async () => { await api(path, 'DELETE'); setValue(null) }),
  })
  return (
    <section className="panel nas-panel">
      <div className="spread">
        <div className="flex"><h2><HddOutlined /> 本地下载</h2>
          {link && <Tag color={link.enabled ? 'processing' : undefined}>{link.enabled ? '自动下载' : '手动下载'}</Tag>}
        </div>
        {link && <Button type="link" onClick={() => open('jobs')}>查看下载</Button>}
      </div>
      {link === undefined ? placeholder : !stores.value ? stores.placeholder : link ? (
        <>
          <p className="drive-path">{store?.name} · {link.directory}</p>
          <p>{link.latest ? 'NAS 已存至 E' + link.latest : 'NAS 尚未识别到剧集'} · 待完成 {link.pending} 集
            {link.failed > 0 && ' · 失败 ' + link.failed + ' 集'}</p>
          <div className="actions drive-actions">
            <Button onClick={() => open('sync')}>立即下载</Button>
            <Button onClick={() => open('edit')}>下载设置</Button>
            <Button type="text" danger disabled={busy} onClick={unlink}>解除存储</Button>
          </div>
        </>
      ) : (
        <div className="spread">
          <p>{!item.directory ? '关联网盘后，可将剧集下载到 NAS。' : '可将夸克网盘中的剧集下载到 NAS，网盘原文件会保留。'}</p>
          {stores.value.length ? <Button disabled={!item.directory} onClick={() => open('edit')}>关联存储</Button> : manage}
        </div>
      )}
      {panel === 'jobs' && <Modal open title="本地下载" footer={null} width={720} className="detail-modal"
        onCancel={() => { close(); void update() }}><Downloads id={item.id} /></Modal>}
      {(panel === 'edit' || panel === 'sync') && stores.value?.length && link !== undefined ? (
        <SyncModal path={path} stores={stores.value} edit={panel === 'edit'} link={link}
          close={close} saved={() => { close(); void update() }} />
      ) : null}
    </section>
  )
}
