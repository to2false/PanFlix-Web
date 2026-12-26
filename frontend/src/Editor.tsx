import { useRef, useState } from 'react'
import { Button, Checkbox, Collapse, Form, Input, InputNumber, Steps, Switch, Tag } from 'antd'
import { ArrowLeftOutlined, SaveOutlined, SearchOutlined } from '@ant-design/icons'
import { Link, useNavigate } from 'react-router-dom'
import {
  api,
  directory,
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

export function Editor({ settings, item }: { settings: Settings; item?: Entry }) {
  const navigate = useNavigate()
  const [form] = Form.useForm<Subscription>()
  const defaults = Form.useWatch('use_defaults', form)
  const [poster, setPoster] = useState(item?.poster ?? null)
  const [season, setSeason] = useState<Season>()
  const [step, setStep] = useState(item ? 1 : 0)
  const [test, setTest] = useState<Task>()
  const [hint, setHint] = useState('')
  const suggested = useRef(false)
  const { run, busy, message } = useAction()
  const missing = setupServices(settings)
    .filter((service) => !service.ready)
    .map((service) => service.name)
    .join(' 和 ')
  const ready = !missing
  const addOnly = !ready && !item
  const initial = {
    season: 1,
    enabled: ready,
    start: ready ? undefined : 1,
    use_defaults: true,
    directory: settings.directory,
    filter: settings.filter,
    template: settings.template,
    ...item,
  }
  const subscription = () => {
    const values = form.getFieldsValue()
    return {
      ...values,
      keyword: addOnly ? values.title : values.keyword,
      poster,
      start: values.start || null,
      interval_minutes: values.interval_minutes || null,
      filter: values.use_defaults ? settings.filter : values.filter || '',
      template: values.use_defaults ? settings.template : values.template,
    }
  }
  async function suggest(guide?: Season) {
    const sub = subscription()
    if (!settings.has_cookie || sub.start || !sub.tmdb_id || !sub.directory || sub.season == null) return
    const dir = await directory(sub.directory)
    if (dir.files.length) {
      setHint('目录已有文件，请手动指定起始集数。')
      return
    }
    const data = guide ?? (await api<Season>('shows/' + sub.tmdb_id + '/' + sub.season))
    const result = await api<{ suggested_start: number | null }>('preview', 'POST', {
      subscription: sub,
      episodes: data.episodes,
      ended: false,
      directory_files: [],
    })
    const now = subscription()
    if (
      !result.suggested_start ||
      now.start ||
      now.directory !== sub.directory ||
      now.tmdb_id !== sub.tmdb_id ||
      now.season !== sub.season
    )
      return
    form.setFieldValue('start', result.suggested_start)
    suggested.current = true
    setHint('空目录，已建议最新播出的集数，可手动修改。')
  }
  async function choose(show: Show, s: SeasonInfo) {
    const data = addOnly ? undefined : await api<Season>('shows/' + show.id + '/' + s.season_number)
    if (form.getFieldValue('tmdb_id') !== show.id || form.getFieldValue('season') !== s.season_number) {
      form.setFieldsValue({ start: ready ? undefined : 1, directory: settings.directory })
      suggested.current = false
    }
    form.setFieldsValue({ title: show.name, tmdb_id: show.id, keyword: show.name, season: s.season_number })
    setSeason(data)
    setPoster(show.poster_path)
    setTest(undefined)
    setHint('')
    setStep(1)
    if (ready) await suggest(data)
  }
  function changed(change: Partial<Subscription>) {
    setTest(undefined)
    setHint('')
    if ('start' in change) suggested.current = false
    if ('season' in change || 'tmdb_id' in change) {
      setSeason(undefined)
      setPoster(null)
    }
    if (suggested.current && ('directory' in change || 'season' in change || 'tmdb_id' in change)) {
      form.setFieldValue('start', undefined)
      suggested.current = false
    }
    if (change.use_defaults) form.setFieldsValue({ filter: settings.filter, template: settings.template })
  }
  const live = () =>
    run(async () => {
      setTest(undefined)
      await suggest()
      if (!(await form.validateFields().catch(() => false))) return
      setTest(await api<Task>('preview/live', 'POST', subscription()))
    })
  return (
    <>
      <Link className="back" to="/">
        <ArrowLeftOutlined /> 返回追番
      </Link>
      <Heading title={item ? '编辑追番' : '添加追番'} />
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
                navigate('/')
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
            <Form.Item
              hidden={addOnly}
              label="夸克保存目录"
              name="directory"
              rules={[{ required: true, pattern: /^\//, message: '目录需以 / 开头' }]}
            >
              {settings.has_cookie ? <DirectoryInput onPick={() => run(() => suggest())} /> : <Input />}
            </Form.Item>
            <div className={addOnly ? undefined : 'pair'}>
              <Form.Item name="start" label="起始集数" extra={hint} rules={required}>
                <InputNumber min={1} max={4294967295} precision={0} />
              </Form.Item>
              <Form.Item hidden={addOnly} name="interval_minutes" label="检查间隔（分钟）">
                <InputNumber
                  min={1}
                  max={4294967295}
                  precision={0}
                  placeholder={'跟随全局 · ' + settings.interval_minutes}
                />
              </Form.Item>
            </div>
            <Form.Item hidden={addOnly} name="use_defaults" valuePropName="checked">
              <Checkbox>跟随全局过滤与命名规则</Checkbox>
            </Form.Item>
            {!addOnly && !defaults && <Rules />}
            <Form.Item
              hidden={addOnly}
              label="启用订阅"
              name="enabled"
              valuePropName="checked"
              extra="启用后将定时搜索、转存并重命名匹配文件。"
            >
              <Switch disabled={!ready && !item?.enabled} />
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
              <p>根据 TMDB 播出记录和网盘目录检查缺集。预览不会写入网盘。</p>
              <Button onClick={live} disabled={busy} icon={<SearchOutlined />}>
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
