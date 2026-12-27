import { useState } from 'react'
import { Button, Checkbox, Collapse, Form, Input, InputNumber, Steps, Switch, Tag } from 'antd'
import { ArrowLeftOutlined, SaveOutlined, SearchOutlined } from '@ant-design/icons'
import { Link, useNavigate } from 'react-router-dom'
import {
  api,
  type Entry,
  type Season,
  type SeasonInfo,
  type Settings,
  type Show,
  type Subscription,
  type Task,
} from './api'
import { DirectoryInput, Heading, Poster, useAction } from './ui'
import { Rules, setupServices } from './Preferences'
import { TaskView } from './History'
import { Schedule } from './Schedule'

const required = [{ required: true, message: '请填写此项' }]

function Discover({ choose }: { choose: (show: Show, season: SeasonInfo) => Promise<void> }) {
  const [query, setQuery] = useState('')
  const [shows, setShows] = useState<Show[]>()
  const [seasons, setSeasons] = useState<SeasonInfo[]>()
  const { busy, run } = useAction()
  return (
    <div className="panel discover">
      <h2>选择剧集</h2>
      <form
        className="query"
        onSubmit={(e) => {
          e.preventDefault()
          if (query.trim())
            run(async () => {
              setSeasons(undefined)
              setShows(await api<Show[]>('shows?q=' + encodeURIComponent(query.trim())))
            })
        }}
      >
        <Input
          prefix={<SearchOutlined />}
          allowClear
          placeholder="在 TMDB 搜索中文名或原名"
          aria-label="剧名搜索"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          size="large"
        />
        <Button type="primary" size="large" htmlType="submit" loading={busy}>
          搜索剧集
        </Button>
      </form>
      {shows?.length === 0 && <p>没有找到匹配的剧集</p>}
      {shows?.map((show) => (
        <div className="show-result" key={show.id}>
          <Poster key={show.poster_path} path={show.poster_path} />
          <div>
            <h3>
              {show.name} · {show.first_air_date?.slice(0, 4) || '年份待定'}
            </h3>
            {show.original_name && <p>{show.original_name}</p>}
            {show.overview && <p>{show.overview}</p>}
            {!seasons ? (
              <Button
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    const data = await api<{ seasons: SeasonInfo[] }>('shows/' + show.id)
                    setShows([show])
                    setSeasons(data.seasons)
                  })
                }
              >
                查看季度
              </Button>
            ) : (
              <div className="actions">
                {seasons.length === 0 && <p>暂无季度</p>}
                {seasons.map((s) => (
                  <Button key={s.season_number} disabled={busy} onClick={() => run(() => choose(show, s))}>
                    {s.name} · {s.episode_count} 集
                  </Button>
                ))}
              </div>
            )}
          </div>
        </div>
      ))}
    </div>
  )
}

export function Editor({ settings, item, onSaved }: { settings: Settings; item?: Entry; onSaved?: () => Promise<void> }) {
  const navigate = useNavigate()
  const [form] = Form.useForm<Subscription & { timed: boolean; retry: boolean }>()
  const defaults = Form.useWatch('use_defaults', form)
  const [poster, setPoster] = useState(item?.poster ?? null)
  const [season, setSeason] = useState<Season>()
  const [step, setStep] = useState(item ? 1 : 0)
  const [test, setTest] = useState<Task>()
  const { run, busy, message } = useAction()
  const missing = setupServices(settings)
    .filter((service) => !service.ready)
    .map((service) => service.name)
    .join(' 和 ')
  const ready = !missing
  const addOnly = !ready && !item
  const unlinked = item?.directory === null
  const changedSeason = Form.useWatch(
    values => values.tmdb_id !== item?.tmdb_id || values.season !== item?.season, form,
  )
  const keepDirectory = item && (unlinked || !changedSeason)
  const initial = {
    season: 1,
    enabled: ready,
    use_defaults: true,
    directory: settings.directory,
    filter: settings.filter,
    template: settings.template,
    ...item,
    timed: !!item?.window,
    retry: !item?.window || item.window.retry_minutes != null,
    window: {
      days: [7], start: '18:00', end: '20:00', interval_minutes: 5,
      ...item?.window,
      retry_minutes: item?.window?.retry_minutes ?? 60,
    },
  }
  const subscription = () => {
    const { timed, retry, window, ...values } = form.getFieldsValue()
    return {
      ...values,
      window: timed && window ? { ...window, retry_minutes: retry ? window.retry_minutes : null } : null,
      directory: keepDirectory ? item.directory : addOnly ? null : values.directory,
      keyword: addOnly ? values.title : values.keyword,
      poster,
      start: item?.start ?? 1,
      interval_minutes: values.interval_minutes || null,
      filter: values.use_defaults ? settings.filter : values.filter || '',
      template: values.use_defaults ? settings.template : values.template,
    }
  }
  async function choose(show: Show, s: SeasonInfo) {
    const data = addOnly ? undefined : await api<Season>('shows/' + show.id + '/' + s.season_number)
    if (form.getFieldValue('tmdb_id') !== show.id || form.getFieldValue('season') !== s.season_number) {
      form.setFieldValue('directory', settings.directory)
    }
    form.setFieldsValue({ title: show.name, tmdb_id: show.id, keyword: show.name, season: s.season_number })
    setSeason(data)
    setPoster(show.poster_path)
    setTest(undefined)
    setStep(1)
  }
  function changed(change: Partial<Subscription>) {
    setTest(undefined)
    if ('season' in change || 'tmdb_id' in change) {
      setSeason(undefined)
      setPoster(null)
    }
    if (change.use_defaults) form.setFieldsValue({ filter: settings.filter, template: settings.template })
  }
  const live = () =>
    run(async () => {
      setTest(undefined)
      if (!(await form.validateFields().catch(() => false))) return
      setTest(await api<Task>('preview/live', 'POST', subscription()))
    })
  return (
    <>
      {!onSaved && (
        <>
          <Link className="back" to="/">
            <ArrowLeftOutlined /> 返回追番
          </Link>
          <Heading title={item ? '编辑追番' : '添加追番'} />
        </>
      )}
      <Steps
        className="steps"
        current={step}
        onChange={setStep}
        responsive={false}
        items={[{ title: '选择剧集' }, { title: addOnly ? '确认添加' : '配置与预览' }]}
      />
      <div hidden={step !== 0}>
        <Discover choose={choose} />
        <Button type="link" onClick={() => setStep(1)}>
          手动填写 TMDB ID
        </Button>
      </div>
      <div hidden={step !== 1}>
        {season && (
          <Collapse
            className="guide"
            items={[
              {
                key: 'episodes',
                label: form.getFieldValue('title') + ' · ' + season.episodes.length + ' 集 · 查看播出日期',
                children: (
                  <div className="folders">
                    {season.episodes.map((ep) => (
                      <p key={ep.number}>
                        E{ep.number} · {ep.name} · {ep.air_date || '日期待定'}
                      </p>
                    ))}
                  </div>
                ),
              },
            ]}
          />
        )}
        <div className={addOnly ? 'add-only' : 'workspace'}>
          <Form
            form={form}
            className="panel"
            layout="vertical"
            initialValues={initial}
            onValuesChange={changed}
            onFinish={() =>
              run(async () => {
                await api(
                  item ? 'subscriptions/' + item.id : 'subscriptions',
                  item ? 'PUT' : 'POST',
                  subscription(),
                )
                message.success(addOnly ? '已加入片库，自动追番已暂停' : '订阅已保存')
                if (onSaved) await onSaved()
                else navigate('/')
              })
            }
          >
            {!addOnly && <h2>订阅配置</h2>}
            <Form.Item label="剧名" name="title" rules={required}>
              <Input />
            </Form.Item>
            <div className="pair">
              <Form.Item label="TMDB 剧集 ID" name="tmdb_id" rules={required}>
                <InputNumber min={1} max={4294967295} precision={0} />
              </Form.Item>
              <Form.Item label="季度" name="season" rules={required}>
                <InputNumber min={0} max={65535} precision={0} />
              </Form.Item>
            </div>
            {!addOnly && (
              <Form.Item label="搜索关键词" name="keyword" rules={required}>
                <Input />
              </Form.Item>
            )}
            {keepDirectory ? (
              <Form.Item label="夸克保存目录" extra="在剧集详情中管理关联目录。空目录只保存最新已播集。">
                <p className="drive-path">{item.directory ?? '未关联网盘'}</p>
                {!onSaved && <Link to={'/show/' + item.id}>前往剧集详情</Link>}
              </Form.Item>
            ) : !addOnly && (
              <Form.Item
                label="夸克保存目录"
                extra="从本季最高已存集数往后追，不补旧集。空目录只保存最新已播集。"
                name="directory"
                rules={[{ required: true, pattern: /^\//, message: '目录需以 / 开头' }]}
              >
                {settings.has_cookie ? <DirectoryInput /> : <Input />}
              </Form.Item>
            )}
            {!addOnly && <Schedule interval={settings.interval_minutes} />}
            <Form.Item hidden={addOnly} name="use_defaults" valuePropName="checked">
              <Checkbox>跟随全局过滤与命名规则</Checkbox>
            </Form.Item>
            {!addOnly && !defaults && <Rules />}
            <Form.Item
              hidden={addOnly}
              label="启用订阅"
              name="enabled"
              valuePropName="checked"
              extra={unlinked ? '请先在剧集详情关联网盘。' : '启用后将定时搜索、转存并重命名匹配文件。'}
            >
              <Switch disabled={unlinked || (!ready && !item?.enabled)} />
            </Form.Item>
            {addOnly && (
              <p className="add-hint">加入后即可查看播出日期。需要自动追番时，再配置 {missing}。</p>
            )}
            <Button type="primary" htmlType="submit" loading={busy} icon={<SaveOutlined />}>
              {addOnly ? '加入片库' : '保存订阅'}
            </Button>
          </Form>
          {ready ? (
            <section className="panel preview">
              <div className="spread">
                <h2>匹配预览</h2>
                <Tag>只读</Tag>
              </div>
              <p>根据 TMDB 播出记录和网盘目录检查新集。预览不会写入网盘。</p>
              <Button onClick={live} disabled={busy || unlinked} icon={<SearchOutlined />}>
                在线测试匹配
              </Button>
              {test && <TaskView task={test} />}
            </section>
          ) : (
            !addOnly && (
              <section className="panel preview">
                <h2>自动追番</h2>
                <p>配置好 {missing} 后，即可测试匹配并启用自动追番。</p>
                <Link to="/settings?setup=1">前往配置</Link>
              </section>
            )
          )}
        </div>
      </div>
    </>
  )
}
