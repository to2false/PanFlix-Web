import { useState } from 'react'
import { Button, Checkbox, Form, Input, InputNumber, Switch, Tabs, Tag, Steps } from 'antd'
import {
  ArrowLeftOutlined,
  CloudOutlined,
  HddOutlined,
  ControlOutlined,
  RightOutlined,
  LinkOutlined,
  SaveOutlined,
  SendOutlined,
  SlidersOutlined,
  VideoCameraOutlined,
} from '@ant-design/icons'
import { Link, Navigate, useSearchParams } from 'react-router-dom'
import { Storages } from './Storage'
import { Channels } from './Channels'
import { api, type Settings } from './api'
import { DirectoryInput, Heading, useAction } from './ui'

export function Rules({ disabled = false }: { disabled?: boolean }) {
  return (
    <>
      <Form.Item
        label="文件过滤正则"
        name="filter"
        extra="留空不限画质。例如 (?i)4k 只匹配文件名含 4K 的视频。"
      >
        <Input disabled={disabled} placeholder="不限画质" />
      </Form.Item>
      <Form.Item
        label="重命名模板"
        name="template"
        rules={[{ required: true }]}
        extra="支持 {TASKNAME}、{S}、{SS}、{SXX}、{E} 和 {EXT}。集数变量只能出现一次，末尾需保留 .{EXT}。"
      >
        <Input disabled={disabled} />
      </Form.Item>
    </>
  )
}

type Secret = 'tmdb' | 'proxy' | 'cookie'
const secrets: Secret[] = ['tmdb', 'proxy', 'cookie']
type Config = Settings & Record<Secret, string> &
  Partial<Record<`clear_${Secret}`, boolean>>

export function setupServices(s: Settings) {
  return [
    {
      name: 'Telegram',
      section: 1,
      ready: s.telegram && s.channels.some((c) => c.enabled),
      hint: '启用公开频道搜索，添加并启用至少一个提供夸克分享的频道。',
    },
    {
      name: '夸克网盘',
      section: 2,
      ready: s.has_cookie,
      hint: '填写夸克 Cookie，用来读取目录、转存和重命名文件。',
    },
  ]
}

function SecretInput({
  field,
  label,
  stored,
  required,
}: {
  field: Secret
  label: string
  stored: boolean
  required?: boolean
}) {
  return (
    <>
      <Form.Item
        name={field}
        label={field === 'tmdb' ? label + '（选填）' : label}
        rules={required ? [{ required: true, whitespace: true, message: '请填写' + label }] : []}
      >
        <Input.Password
          autoComplete="new-password"
          placeholder={stored ? '已配置，留空保留原值' : field === 'tmdb' ? '留空使用公开网页' : '尚未配置'}
        />
      </Form.Item>
      {stored && (
        <Form.Item name={'clear_' + field} valuePropName="checked">
          <Checkbox>移除已保存的{label}</Checkbox>
        </Form.Item>
      )}
    </>
  )
}

export function Preferences({ settings: s, reload }: { settings: Settings; reload: () => void }) {
  const [params, setParams] = useSearchParams()
  const [section, setSection] = useState(params.get('section') || '0')
  const [managing, setManaging] = useState(params.has('channels'))
  const [form] = Form.useForm<Config>()
  const channels = Form.useWatch('channels', form) ?? s.channels
  const telegram = Form.useWatch('telegram', form) ?? s.telegram
  const { busy, run, message } = useAction()
  const [telegramService, quarkService] = setupServices(s)
  const services = [quarkService, telegramService]
  const next = services.findIndex((service) => !service.ready)
  const setup = params.has('setup')
  const expanded = setup || managing
  const summary = (
    <p>
      {channels.length} 个频道 · 已启用 {channels.filter((c) => c.enabled).length} 个 ·{' '}
      {s.has_proxy ? '已配置代理' : '未配置代理'}
    </p>
  )
  if (setup && next === -1) return <Navigate to="/" replace />
  const current = setup ? services[next] : undefined
  const showChannels = setup ? current === telegramService : section === '1' && managing
  const test = (type: string) =>
    !setup && (
      <Button
        disabled={busy}
        icon={<LinkOutlined />}
        onClick={() =>
          run(async () => {
            if (form.isFieldsTouched()) {
              message.warning('请先保存设置，再测试连接')
              return
            }
            const data = await api<{ warnings: string[] }>('settings/test/' + type, 'POST')
            if (data.warnings.length) message.warning(data.warnings.join('；'))
            else message.success('连接正常')
          })
        }
      >
        测试连接
      </Button>
    )
  const status = (ready: boolean) => (
    <Tag color={ready ? 'success' : undefined}>{ready ? '已配置' : '待配置'}</Tag>
  )
  const panels = [
    {
      label: 'TMDB',
      icon: <VideoCameraOutlined />,
      title: '剧集信息',
      status: <Tag>{s.has_tmdb ? '官方 API' : '公开网页'}</Tag>,
      content: (
        <>
          <p>默认使用 TMDB 公开网页。保存凭据后使用官方 API，移除凭据即可切回网页。</p>
          <SecretInput label="TMDB API Key 或读取令牌" field="tmdb" stored={s.has_tmdb} />
          {test('tmdb')}
        </>
      ),
    },
    {
      label: '搜索源',
      icon: <ControlOutlined />,
      title: '',
      content: (
        <>
          <div className={expanded ? 'source-header' : 'source-card'}>
            <div className="flex">
              {managing && !setup ? (
                <Button type="text" aria-label="返回搜索源" icon={<ArrowLeftOutlined />} onClick={() => setManaging(false)} />
              ) : (
                <SendOutlined className="telegram-symbol" />
              )}
              <div className="source-info">
                <h2>Telegram</h2>
                {expanded ? summary : <p>公开频道实时搜索</p>}
              </div>
              <Form.Item
                name="telegram"
                valuePropName="checked"
                rules={setup ? [{ type: 'enum', enum: [true], message: '请启用公开频道搜索' }] : []}
              >
                <Switch aria-label="启用 Telegram 搜索" />
              </Form.Item>
            </div>
            {!expanded && (
              <div className="spread source-summary">
                {summary}
                <div className="actions">
                  {test('telegram')}
                  <Button type="primary" onClick={() => setManaging(true)}>
                    管理频道 <RightOutlined />
                  </Button>
                </div>
              </div>
            )}
          </div>
          {!telegram && <p>Telegram 搜索已关闭，已选频道将保留。</p>}
          <div hidden={!expanded}>
            <Form.Item name="channels">
              <Channels setup={setup} />
            </Form.Item>
            <SecretInput label="代理地址（HTTP 或 SOCKS5）" field="proxy" stored={s.has_proxy} />
          </div>
        </>
      ),
    },
    {
      label: quarkService.name,
      icon: <CloudOutlined />,
      title: '网盘连接',
      status: status(quarkService.ready),
      content: (
        <>
          <SecretInput label="夸克 Cookie" field="cookie" stored={s.has_cookie} required={setup} />
          <Form.Item
            name="directory"
            label="默认保存目录"
            rules={[{ required: true, pattern: /^\//, message: '目录需以 / 开头' }]}
          >
            {setup ? <Input placeholder="/" /> : <DirectoryInput />}
          </Form.Item>
          {test('quark')}
        </>
      ),
    },
    {
      label: '追番规则',
      icon: <SlidersOutlined />,
      title: '全局默认规则',
      content: (
        <>
          <Form.Item name="interval_minutes" label="检查间隔（分钟）" rules={[{ required: true }]}>
            <InputNumber min={1} max={4294967295} precision={0} />
          </Form.Item>
          <Rules />
        </>
      ),
    },
    {
      label: '存储空间',
      icon: <HddOutlined />,
      title: '',
      content: section === '4' && !setup ? <Storages /> : null,
    },
  ]
  return (
    <div className={setup ? 'first-run' : undefined}>
      {current ? (
        <>
          <Link className="back" to="/">
            返回追番
          </Link>
          <Heading title="配置自动追番" note="完成后回到片库，核对保存目录和待更新集数，再启用订阅。" />
          <Steps
            current={next}
            responsive={false}
            size="small"
            items={services.map((service) => ({
              title: service.name,
              status: service.ready ? 'finish' : service === current ? 'process' : 'wait',
            }))}
          />
        </>
      ) : (
        <Heading title="设置" note={section === '4' ? '存储配置单独保存，测试连接会读取指定目录。' : '设置保存后生效，测试连接使用已保存的配置。'} />
      )}
      <Form
        className={'panel settings' + (showChannels ? ' managing' : '')}
        layout="vertical"
        form={form}
        initialValues={s}
        onFinish={() =>
          run(async () => {
            const data: Config = form.getFieldsValue(true)
            const { channels, telegram, filter, template, directory, interval_minutes, tmdb, cookie, proxy } =
              data
            if (current === telegramService && !channels.some((c) => c.enabled)) {
              throw new Error('请至少启用一个频道')
            }
            await api('settings', 'PUT', {
              channels,
              telegram,
              filter,
              template,
              directory,
              interval_minutes,
              tmdb: tmdb || '',
              cookie: cookie || '',
              proxy: proxy || '',
              clear: secrets.filter((key) => data[`clear_${key}`]),
            })
            if (!setup) {
              setParams(showChannels ? { section, channels: '1' } : { section }, { replace: true })
            }
            message.success('配置已保存')
            reload()
          })
        }
      >
        {current ? (
          <>
            <p className="setup-hint">{current.hint}</p>
            {panels[current.section].content}
          </>
        ) : (
          <Tabs
            activeKey={section}
            onChange={setSection}
            items={panels.map((tab, i) => ({
              key: String(i),
              label: tab.label,
              icon: tab.icon,
              forceRender: true,
              children: (
                <div className="pref-body">
                  {tab.title && (
                    <div className="flex">
                      <h2>{tab.title}</h2>
                      {tab.status}
                    </div>
                  )}
                  {tab.content}
                </div>
              ),
            }))}
          />
        )}
        {(setup || section !== '4') && <div className="foot">
          <Button type="primary" htmlType="submit" icon={setup ? undefined : <SaveOutlined />} loading={busy}>
            {setup
              ? services.filter((service) => !service.ready).length === 1
                ? '保存并完成'
                : '保存并继续'
              : '保存设置'}
          </Button>
          {current && <Link to={'/settings?section=' + current.section}>更多设置与连接测试</Link>}
        </div>}
      </Form>
    </div>
  )
}
