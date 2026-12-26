import { useState } from 'react'
import { Alert, App, Button, Checkbox, Dropdown, Empty, Form, Input, Modal, Select, Switch, Tag } from 'antd'
import {
  DeleteOutlined, EditOutlined, EllipsisOutlined, ExportOutlined, ImportOutlined,
  LinkOutlined, PlusOutlined, SearchOutlined,
} from '@ant-design/icons'
import { api, type Channel } from './api'
import { channelId, previewImport } from './channelImport'
import { useAction } from './ui'

type Dialog = 'import' | 'add' | Channel

function ChannelDialog({ dialog, channels, close, change }: {
  dialog: Dialog
  channels: Channel[]
  close: () => void
  change: (channels: Channel[]) => void
}) {
  const original = typeof dialog === 'object' ? dialog : undefined
  const [name, setName] = useState(original?.name ?? '')
  const [input, setInput] = useState(original?.id ?? '')
  const id = channelId(input)
  const preview = dialog === 'import' ? previewImport(input, channels) : null
  const duplicate = channels.some((c) => c.id === id && c.id !== original?.id)
  const valid = preview
    ? preview.channels && !preview.invalid.length && (preview.added > 0 || preview.named > 0)
    : !!id && !duplicate
  function confirm() {
    if (!valid) return
    if (preview?.channels) {
      change(preview.channels)
    } else {
      const entry = { id, name: name.trim(), enabled: original?.enabled ?? true }
      change(original ? channels.map((c) => c.id === original.id ? entry : c) : [...channels, entry])
    }
    close()
  }
  return (
    <Modal
      open
      title={preview ? '批量导入频道' : original ? '编辑频道' : '添加频道'}
      okText={preview ? '确认导入' : original ? '确认修改' : '确认添加'}
      okButtonProps={{ disabled: !valid }}
      onOk={confirm}
      onCancel={close}
    >
      <div className="channel-dialog">
        {preview ? (
          <>
            <p>每行一个频道用户名或公开链接，也可粘贴 JSON 数组。新频道默认启用，重复频道只补全空缺名称。</p>
            <Input.TextArea
              aria-label="导入内容"
              rows={7}
              placeholder={'[{"name":"频道名","id":"channel"}]'}
              value={input}
              onChange={(e) => setInput(e.target.value)}
            />
            {preview.channels ? (
              <>
                <div aria-live="polite">
                  新增 {preview.added} · 重复 {preview.duplicates} · 无效 {preview.invalid.length} · 补全名称 {preview.named}
                </div>
                {preview.invalid.length > 0 && (
                  <Alert type="error" showIcon title={'请检查第 ' + preview.invalid.join('、') + ' 项的频道 ID 或名称'} />
                )}
              </>
            ) : <Alert type="error" showIcon title={preview.error} />}
          </>
        ) : (
          <>
            <label>频道名称（选填）
              <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="留空显示频道 ID" />
            </label>
            <label>频道 ID 或公开链接
              <Input value={input} onChange={(e) => setInput(e.target.value)} placeholder="@channel 或 https://t.me/channel" />
            </label>
            {input && (!id || duplicate) && (
              <Alert type="error" showIcon title={duplicate ? '该频道已存在' : '请填写有效的公开用户名或 t.me 链接'} />
            )}
          </>
        )}
        <p>保存后生效。</p>
      </div>
    </Modal>
  )
}

export function Channels({ value: channels = [], onChange, setup }: {
  value?: Channel[]
  onChange?: (channels: Channel[]) => void
  setup: boolean
}) {
  const [query, setQuery] = useState('')
  const [status, setStatus] = useState('全部状态')
  const [selected, select] = useState<string[]>([])
  const [dialog, setDialog] = useState<Dialog>()
  const [tests, setTests] = useState<Map<string, string>>(new Map())
  const [testing, setTesting] = useState('')
  const tested = channels.filter((c) => tests.has(c.id))
  const failed = tested.filter((c) => tests.get(c.id)).length
  const { modal } = App.useApp()
  const { run, busy, message } = useAction()
  const form = Form.useFormInstance()
  const term = query.trim().toLowerCase()
  const visible = channels.filter((c) =>
    (status === '全部状态' || c.enabled === (status === '已启用')) &&
    (c.name.toLowerCase().includes(term) || ('@' + c.id).includes(term)))
  const change = (items: Channel[]) => {
    select([])
    onChange?.(items)
  }
  const toggle = (ids: string[], enabled: boolean) =>
    change(channels.map((c) => (ids.includes(c.id) ? { ...c, enabled } : c)))
  const remove = (ids: string[]) => modal.confirm({
    title: ids.length === 1 ? '删除 @' + ids[0] + '？' : '删除选中的 ' + ids.length + ' 个频道？',
    content: '保存设置后，这些频道将从列表中移除。',
    okText: '删除',
    okButtonProps: { danger: true },
    onOk: () => change(channels.filter((c) => !ids.includes(c.id))),
  })
  const test = (items: Channel[]) => run(async () => {
    if (form.isFieldsTouched()) {
      message.warning('请先保存设置，再测试连接')
      return
    }
    if (items.length > 1) setTests(new Map())
    for (const { id } of items) {
      setTesting(id)
      let error = ''
      try {
        await api('settings/test/telegram/' + encodeURIComponent(id), 'POST')
      } catch (e) {
        error = e instanceof Error ? e.message : '连接失败'
      }
      setTests((last) => new Map(last).set(id, error))
    }
    setTesting('')
  })

  return (
    <div className="channel-list">
      <div className="spread channel-tools">
        <h3>搜索频道</h3>
        <div className="actions">
          {!setup && (
            <Button
              icon={<LinkOutlined />}
              disabled={busy || !channels.length}
              title="逐个测试所有已保存的频道，含已停用频道"
              onClick={() => test(channels)}
            >
              全部测试
            </Button>
          )}
          <Button icon={<ImportOutlined />} onClick={() => setDialog('import')}>
            批量导入
          </Button>
          <Button type="primary" icon={<PlusOutlined />} onClick={() => setDialog('add')}>
            添加频道
          </Button>
        </div>
      </div>
      {tested.length > 0 && (
        <p aria-live="polite">连接测试 · 正常 {tested.length - failed} · 失败 {failed}</p>
      )}
      {channels.length > 0 && (
        <div className="flex channel-filters">
          <Input
            aria-label="搜索频道"
            allowClear
            prefix={<SearchOutlined />}
            placeholder="搜索名称或 ID"
            value={query}
            onPressEnter={(e) => e.preventDefault()}
            onChange={(e) => {
              setQuery(e.target.value)
              select([])
            }}
          />
          <Select
            aria-label="频道状态"
            value={status}
            options={['全部状态', '已启用', '已停用'].map((value) => ({ value, label: value }))}
            onChange={(value) => {
              setStatus(value)
              select([])
            }}
          />
        </div>
      )}
      {visible.length > 0 && (
        <div className="channel-selection">
          <Checkbox
            aria-label="全选筛选结果"
            checked={selected.length === visible.length}
            indeterminate={!!selected.length && selected.length < visible.length}
            onChange={(e) => select(e.target.checked ? visible.map((c) => c.id) : [])}
          />
          {selected.length ? (
            <>
              <span>已选 {selected.length}</span>
              <Button size="small" onClick={() => toggle(selected, true)}>启用</Button>
              <Button size="small" onClick={() => toggle(selected, false)}>停用</Button>
              <Button size="small" danger onClick={() => remove(selected)}>删除</Button>
            </>
          ) : <span>共 {visible.length} 个频道</span>}
        </div>
      )}
      {visible.map((c) => {
        const result = tests.get(c.id)
        return (
          <div className="channel-row" key={c.id}>
            <Checkbox
              aria-label={'选择 @' + c.id} checked={selected.includes(c.id)}
              onChange={(e) => select(e.target.checked ? [...selected, c.id] : selected.filter((id) => id !== c.id))}
            />
            <div className="channel-info">
              <strong>{c.name || '@' + c.id}</strong>
              {c.name && <small>@{c.id}</small>}
              {result && testing !== c.id && <small className="channel-error">{result}</small>}
            </div>
            {testing === c.id ? <Tag>测试中</Tag> : result !== undefined && (
              <Tag color={result ? 'error' : 'success'}>{result ? '失败' : '正常'}</Tag>
            )}
            <Switch
              aria-label={'启用 @' + c.id} checked={c.enabled}
              onChange={(enabled) => toggle([c.id], enabled)}
            />
            <Dropdown
              trigger={['click']}
              menu={{
                items: [
                  { key: 'edit', label: '编辑频道', icon: <EditOutlined />, onClick: () => setDialog(c) },
                  setup ? null : {
                    key: 'test',
                    label: '测试连接',
                    icon: <LinkOutlined />,
                    disabled: busy,
                    onClick: () => test([c]),
                  },
                  {
                    key: 'open',
                    label: <a href={'https://t.me/' + c.id} target="_blank" rel="noreferrer">打开 Telegram</a>,
                    icon: <ExportOutlined />,
                  },
                  {
                    key: 'delete',
                    label: '删除频道',
                    icon: <DeleteOutlined />,
                    danger: true,
                    onClick: () => remove([c.id]),
                  },
                ],
              }}
            >
              <Button type="text" aria-label={'管理 @' + c.id} icon={<EllipsisOutlined />} />
            </Dropdown>
          </div>
        )
      })}
      {!visible.length && (
        <Empty
          image={Empty.PRESENTED_IMAGE_SIMPLE}
          description={channels.length ? '没有符合条件的频道' : '添加一个频道，或批量导入频道列表'}
        />
      )}
      {dialog && (
        <ChannelDialog
          dialog={dialog}
          channels={channels}
          close={() => setDialog(undefined)}
          change={(items) => {
            change(items)
            setStatus('全部状态')
            setQuery('')
          }}
        />
      )}
    </div>
  )
}
