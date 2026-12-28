import { useEffect, useState } from 'react'
import { App, Button, Empty, Form, Input, Modal, Radio, Skeleton, Space, Tag } from 'antd'
import { ArrowUpOutlined, FolderFilled, FolderOpenOutlined, HddOutlined, PlusOutlined, RightOutlined } from '@ant-design/icons'
import { api } from './api'
import { useAction, useData } from './ui'

export interface Storage {
  id: number
  name: string
  kind: 1 | 2
  address: string
  username: string
  directory: string
}

type Draft = Omit<Storage, 'id'> & { id?: number; password?: string }
const required = [{ required: true, message: '请填写此项' }]
export const protocol = (s: Storage) => s.kind === 1 ? 'WebDAV' : 'SMB'
const browse = (storage: Draft, path: string) => api<string[]>('nas/browse', 'POST', { storage, path })

function Picker({ storage, close, select }: {
  storage: Draft
  close: () => void
  select: (path: string) => void
}) {
  const [path, setPath] = useState('/')
  const [folders, setFolders] = useState<string[]>()
  const { run, busy } = useAction()
  const load = (next: string) => run(async () => {
    const data = await browse(storage, next)
    setFolders(data)
    setPath(next)
  })
  useEffect(() => { void load('/') }, [])
  return (
    <Modal open title="选择 NAS 目录" onCancel={close} onOk={() => select(path)}
      okText="选择此目录" okButtonProps={{ disabled: busy || !folders }}>
      <div className="flex path">
        <Button aria-label="上一级" icon={<ArrowUpOutlined />} disabled={busy || path === '/'}
          onClick={() => load(path.slice(0, path.lastIndexOf('/', path.length - 2) + 1))} />
        {path}
      </div>
      <div className="folders">
        {busy ? <Skeleton active /> : !folders ? <Button onClick={() => load('/')}>重试</Button>
          : folders.length ? folders.map(name => (
            <button key={name} onClick={() => load(path + name + '/')}>
              <FolderFilled />{name}<RightOutlined />
            </button>
          )) : <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="没有子目录" />}
      </div>
    </Modal>
  )
}

export function NasPath({ value, onChange, storage, id }: {
  value?: string
  onChange?: (s: string) => void
  storage: () => Promise<Draft | undefined>
  id?: string
}) {
  const [current, setCurrent] = useState<Draft>()
  return (
    <>
      <Space.Compact block>
        <Input value={value} id={id} placeholder="/动漫/仙逆/" onChange={e => onChange?.(e.target.value)} />
        <Button icon={<FolderOpenOutlined />} onClick={async () => setCurrent(await storage())}>浏览目录</Button>
      </Space.Compact>
      {current && <Picker storage={current} close={() => setCurrent(undefined)}
        select={path => { onChange?.(path); setCurrent(undefined) }} />}
    </>
  )
}

const empty: Draft = { name: '', kind: 1, address: '', username: '', directory: '/' }

function StorageEditor({ item, close, saved }: { item: Draft; close: () => void; saved: () => void }) {
  const [form] = Form.useForm<Draft>()
  const kind = Form.useWatch('kind', form) ?? item.kind
  const { run, busy, message } = useAction()
  const values = async () => {
    if (!await form.validateFields().catch(() => false)) return
    return { ...form.getFieldsValue(), id: item.id }
  }
  return (
    <Modal open title={item.id ? '编辑存储' : '添加存储'} onCancel={close} confirmLoading={busy}
      okText="保存存储" onOk={() => run(async () => {
        const data = await values()
        if (!data) return
        await api('nas/storages', 'POST', data)
        message.success('存储已保存')
        saved()
      })}>
      <Form form={form} name="nas" layout="vertical" initialValues={item} className="nas-form">
        <Form.Item name="kind" label="连接方式">
          <Radio.Group optionType="button" buttonStyle="solid" options={[{ label: 'WebDAV', value: 1 }, { label: 'SMB', value: 2 }]} />
        </Form.Item>
        <Form.Item name="name" label="存储名称" rules={required}><Input placeholder="家庭 NAS" /></Form.Item>
        <Form.Item name="address" label="服务地址" rules={required}
          extra={kind === 1 ? '包含协议、端口和 WebDAV 根路径。建议使用 HTTPS。' : '包含共享名，默认端口 445。共享内的子目录在下方选择。'}>
          <Input placeholder={kind === 1 ? 'https://nas.example.com:5006/dav' : 'smb://192.168.1.10:445/Media'} />
        </Form.Item>
        <div className="pair">
          <Form.Item name="username" label="用户名"><Input autoComplete="off" /></Form.Item>
          <Form.Item name="password" label="密码">
            <Input.Password autoComplete="new-password" placeholder={item.id ? '留空保留' : ''} />
          </Form.Item>
        </div>
        <Form.Item name="directory" label="默认目录" rules={required}><NasPath storage={values} /></Form.Item>
        <Button disabled={busy} onClick={() => run(async () => {
          const data = await values()
          if (!data) return
          await browse(data, data.directory)
          message.success('连接正常')
        })}>测试连接</Button>
      </Form>
    </Modal>
  )
}

export function Storages() {
  const { value, placeholder, reload } = useData<Storage[]>('nas/storages')
  const [edit, setEdit] = useState<Draft>()
  const { modal } = App.useApp()
  const { run, busy, message } = useAction()
  return (
    <>
      <div className="spread"><h2>NAS 存储</h2>
        <Button type="primary" icon={<PlusOutlined />} onClick={() => setEdit(empty)}>添加存储</Button>
      </div>
      <p>添加存储后，在剧集详情中选择本季的目标目录。仅为专用账号授权需要的目录。</p>
      {!value ? placeholder : !value.length ? <Empty description="尚未添加 WebDAV 或 SMB 存储" /> : value.map(s => (
        <div className="nas-row" key={s.id}>
          <div className="flex"><HddOutlined /><strong>{s.name}</strong><Tag>{protocol(s)}</Tag></div>
          <p>{s.address} · {s.directory}</p>
          <div className="actions">
            <Button type="link" disabled={busy} onClick={() => run(async () => {
              await browse(s, s.directory)
              message.success('连接正常')
            })}>测试连接</Button>
            <Button type="text" onClick={() => setEdit(s)}>编辑</Button>
            <Button type="text" danger onClick={() => modal.confirm({
              title: '删除存储「' + s.name + '」？', content: '已下载的文件会保留。', okText: '删除', cancelText: '取消',
              onOk: () => run(async () => { await api('nas/storages/' + s.id, 'DELETE'); reload() }),
            })}>删除</Button>
          </div>
        </div>
      ))}
      {edit && <StorageEditor item={edit} close={() => setEdit(undefined)} saved={() => { setEdit(undefined); reload() }} />}
    </>
  )
}
