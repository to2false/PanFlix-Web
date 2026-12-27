import { useState } from 'react'
import { Alert, App, Button, Empty, Input, Select, Tag } from 'antd'
import { CloudDownloadOutlined, DownOutlined, RightOutlined, SearchOutlined } from '@ant-design/icons'
import { useLocation } from 'react-router-dom'
import { api, date, type Channel, type Resource, type Settings, type Subscription } from './api'
import { Heading, useAction, useData } from './ui'
import { ShareBrowser } from './ShareBrowser'

interface Results {
  resources: Resource[]
  warnings: string[]
  next: Record<string, number>
}

const clean = (text: string) => text.replace(/https?:\/\/\S+/g, '').trim()

function keywordPattern(keyword: string) {
  const chars = Array.from(keyword.replace(/\s/gu, ''), (c) => c.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
  return new RegExp('(' + chars.join('[^\\S\\r\\n]*') + ')', 'iu')
}

function highlight(text: string, pattern: RegExp) {
  return text.split(pattern).map((part, i) => i % 2 ? <mark key={i}>{part}</mark> : part)
}

function ResourceRow({ item, pattern, onOpen }: {
  item: Resource
  pattern: RegExp
  onOpen: (item: Resource) => void
}) {
  const [expanded, setExpanded] = useState(false)
  const description = clean(item.description)
  const title = clean(item.title) || description.split('\n')[0] || '夸克分享'
  const body = description.startsWith(title) ? description.slice(title.length).trim() : description
  const hit = !expanded && !pattern.test(title) ? pattern.exec(body) : null
  const tags = [...new Set(description.match(/#[\p{L}\p{N}_]+|\b(?:4K|8K|1080P|2160P|720P)\b/giu)
    ?.map((tag) => tag.replace(/^#/, '')))].slice(0, 5)
  return (
    <article className="resource">
      <div>
        <button className="resource-title" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
          <span>{highlight(title, pattern)}</span>
          {expanded ? <DownOutlined /> : <RightOutlined />}
        </button>
        {hit && (
          <p className="resource-snippet">
            {hit.index > 24 && '…'}
            {highlight(body.slice(Math.max(0, hit.index - 24), hit.index + hit[0].length + 32), pattern)}
            {body.length > hit.index + hit[0].length + 32 && '…'}
          </p>
        )}
        <div className="resource-meta">
          <Tag color="gold">{item.drive_type}</Tag>
          {tags.map((tag) => <Tag key={tag}>{tag}</Tag>)}
          <time dateTime={item.published_at}>{date(item.published_at)}</time>
        </div>
      </div>
      <Button icon={<CloudDownloadOutlined aria-hidden />} onClick={() => onOpen({ ...item, title })}>转存</Button>
      {expanded && (
        <div className="resource-detail">
          <p>{highlight(body, pattern)}</p>
          <a href={item.share_url} target="_blank" rel="noreferrer">打开夸克分享</a>
        </div>
      )}
    </article>
  )
}

function ChannelGroup({
  channel, items, pattern, initialOpen, onMore, onOpen,
}: {
  channel: Channel
  items: Resource[]
  pattern: RegExp
  initialOpen: boolean
  onMore?: () => Promise<void>
  onOpen: (item: Resource) => void
}) {
  const [open, setOpen] = useState(initialOpen)
  const { run, busy } = useAction()
  return (
    <section className="resource-group">
      <button className="group-heading" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? <DownOutlined /> : <RightOutlined />}
        <strong>{channel.name || '@' + channel.id}</strong>
        {channel.name && <small>@{channel.id}</small>}
        <span>{items.length} 条</span>
      </button>
      {open && (
        <>
          {items.map((item) => <ResourceRow item={item} pattern={pattern} key={item.share_url} onOpen={onOpen} />)}
          {!items.length && <p>当前已加载的消息中没有新的夸克分享</p>}
          {onMore && (
            <Button type="text" block loading={busy} onClick={() => run(onMore)}>加载更多</Button>
          )}
        </>
      )}
    </section>
  )
}

function ResultList({ initial, channels, keyword, onOpen }: {
  initial: Results
  channels: Channel[]
  keyword: string
  onOpen: (item: Resource) => void
}) {
  const [filter, setFilter] = useState('')
  const [results, setResults] = useState(initial)
  const pattern = keywordPattern(keyword)
  const groups = channels.map((source) => ({
    source,
    items: results.resources
      .filter((r) => r.channel === source.id)
      .sort((a, b) =>
        Number(pattern.test(b.title)) - Number(pattern.test(a.title)) ||
        Date.parse(b.published_at) - Date.parse(a.published_at)
      ),
    before: results.next[source.id],
  })).filter((group) => group.items.length || group.before)
  groups.sort((a, b) => Number(!a.items.length) - Number(!b.items.length))
  const channel = groups.some(({ source }) => source.id === filter) ? filter : ''

  async function more(id: string, before: number) {
    const params = new URLSearchParams({ q: keyword, channel: id, before: String(before) })
    const page = await api<Results>('search?' + params)
    setResults((prev) => {
      const seen = new Set(prev.resources.map((r) => r.share_url))
      const resources = prev.resources.concat(page.resources.filter((r) => !seen.has(r.share_url)))
      const next = { ...prev.next }
      delete next[id]
      return { ...prev, resources, next: { ...next, ...page.next } }
    })
  }
  return (
    <>
      {results.warnings.map((w, i) => <Alert key={i} showIcon type="warning" title={w} />)}
      {!groups.length ? <Empty description="未找到夸克分享" /> : (
        <>
          <div className="spread result-filter">
            <p>已加载 {results.resources.length} 条分享</p>
            <Select
              aria-label="来源频道"
              value={channel}
              onChange={setFilter}
              options={[
                { label: '全部频道', value: '' },
                ...groups.map(({ source }) => ({ value: source.id, label: source.name || '@' + source.id })),
              ]}
            />
          </div>
          {groups.filter(({ source }) => !channel || channel === source.id).map(({ source, items, before }, i) => (
            <ChannelGroup
              key={channel + ':' + source.id}
              channel={source}
              initialOpen={i === 0}
              items={items}
              pattern={pattern}
              onOpen={onOpen}
              onMore={before ? () => more(source.id, before) : undefined}
            />
          ))}
        </>
      )}
    </>
  )
}

export function Resources({ settings, item, onSaved }: {
  settings: Settings
  item?: Subscription
  onSaved?: () => void
}) {
  const { state } = useLocation()
  const [query, setQuery] = useState<string>(item?.keyword || state?.keyword || '')
  const [keyword, setKeyword] = useState(query.trim())
  const [path, setPath] = useState<string>(item ? item.directory ?? '' : state?.directory || settings.directory)
  const [share, setShare] = useState<Resource>()
  const channels = settings.telegram ? settings.channels.filter((c) => c.enabled) : []
  const { message } = App.useApp()
  const { value, placeholder, reload } = useData<Results>(keyword ? 'search?q=' + encodeURIComponent(keyword) : null)
  return (
    <>
      {!item && <Heading title="资源搜索" note="按关键词搜索 Telegram 公开频道中的夸克分享。" />}
      <form
        className="panel query"
        onSubmit={(e) => {
          e.preventDefault()
          if (!query.trim()) return void message.info('请填写关键词')
          if (keyword === query.trim()) reload()
          else setKeyword(query.trim())
        }}
      >
        <Input
          size="large"
          prefix={<SearchOutlined />}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="输入剧名或资源关键词"
          aria-label="资源关键词"
          allowClear
        />
        <Button size="large" type="primary" htmlType="submit">搜索资源</Button>
      </form>
      {!keyword ? (
        <Empty description={channels.length ? '输入关键词查找资源' : '请先在设置的搜索源中启用 Telegram 和频道'} />
      ) : value ? (
        <ResultList initial={value} channels={channels} keyword={keyword} onOpen={setShare} />
      ) : placeholder}
      {share && <ShareBrowser share={share} path={path} setPath={setPath} onSaved={onSaved} onClose={() => setShare(undefined)} />}
    </>
  )
}
