import { useEffect, useState } from 'react'
import {
  Alert,
  App,
  Button,
  Drawer,
  Empty,
  Form,
  Input,
  Select,
  Skeleton,
  Tree,
  type TreeDataNode,
} from 'antd'
import { CloudDownloadOutlined, FolderFilled, SearchOutlined } from '@ant-design/icons'
import { useLocation } from 'react-router-dom'
import { api, date, type DriveFile, type Resource, type Settings } from './api'
import { DirectoryInput, Heading, useAction } from './ui'

interface Results {
  resources: Resource[]
  warnings: string[]
}

function fileTree(files: DriveFile[]) {
  const root: TreeDataNode[] = []
  for (const file of files) {
    let children = root,
      path = ''
    for (const folder of file.path.split('/').filter(Boolean)) {
      path += '/' + folder
      let branch = children.find((node) => node.key === path)
      if (!branch) {
        branch = {
          title: (
            <>
              <FolderFilled /> {folder}
            </>
          ),
          key: path,
          children: [],
        }
        children.push(branch)
      }
      children = branch.children!
    }
    children.push({ title: file.file_name, key: file.fid })
  }
  return root
}

export function Resources({ settings }: { settings: Settings }) {
  const { state } = useLocation()
  const [query, setQuery] = useState<string>(state?.keyword || '')
  const [path, setPath] = useState<string>(state?.directory || settings.directory)
  const [channel, setChannel] = useState('')
  const [results, setResults] = useState<Results>()
  const [share, setShare] = useState<Resource>()
  const [files, setFiles] = useState<DriveFile[]>()
  const [ids, setIds] = useState<string[]>([])
  const { busy, run, message } = useAction()
  const { modal } = App.useApp()
  const search = () =>
    run(async () => {
      if (!query.trim()) {
        message.info('请填写关键词')
        return
      }
      setResults(undefined)
      setChannel('')
      setResults(await api<Results>('search?q=' + encodeURIComponent(query.trim())))
    })
  useEffect(() => {
    if (state?.keyword) search()
  }, [])
  const visible = results?.resources.filter((r) => !channel || r.channel === channel)
  const transfer = () =>
    modal.confirm({
      title: '转存选中的 ' + ids.length + ' 个文件？',
      content: '将保留原名，保存至夸克网盘 ' + path,
      okText: '确认转存',
      onOk: () =>
        run(async () => {
          const result = await api<{ saved: number; total: number }>('transfer', 'POST', {
            link: { share_url: share?.share_url, share_code: share?.share_code },
            directory: path,
            ids,
          })
          const text = '已转存 ' + result.saved + ' / ' + result.total + ' 个文件'
          if (result.saved === result.total) message.success(text)
          else message.warning(text)
          setShare(undefined)
        }),
    })
  return (
    <>
      <Heading title="资源搜索" note="按关键词搜索 Telegram 公开频道中的夸克分享。" />
      <div className="panel">
        <form
          className="query"
          onSubmit={(e) => {
            e.preventDefault()
            search()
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
          <Button size="large" type="primary" loading={busy && !share} htmlType="submit">
            搜索资源
          </Button>
        </form>
        <div className="search-options">
          <label>
            来源频道
            <Select
              value={channel}
              onChange={setChannel}
              options={[
                { label: '全部频道', value: '' },
                ...Array.from(
                  new Set(results?.resources.map((r) => r.channel) ?? settings.channels),
                  (c) => ({ value: c, label: '@' + c }),
                ),
              ]}
            />
          </label>
          <div>
            转存目录
            <DirectoryInput value={path} onChange={setPath} />
          </div>
        </div>
      </div>
      {results?.warnings.map((w, i) => (
        <Alert key={i} showIcon type="warning" title={w} />
      ))}
      {busy && !results ? (
        <Skeleton active />
      ) : !visible?.length ? (
        <Empty
          description={
            results
              ? '未找到夸克分享'
              : !settings.channels.length
                ? '请先在设置中添加公开频道'
                : '输入关键词查找资源'
          }
        />
      ) : (
        visible.map((r) => (
          <article className="panel resource" key={r.share_url}>
            <div className="spread">
              <h3>{r.title || '夸克分享'}</h3>
              <Button
                icon={<FolderFilled />}
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    setShare(r)
                    setFiles(undefined)
                    setIds([])
                    try {
                      setFiles(
                        await api<DriveFile[]>('files', 'POST', {
                          share_url: r.share_url,
                          share_code: r.share_code,
                        }),
                      )
                    } catch (e) {
                      setShare(undefined)
                      throw e
                    }
                  })
                }
              >
                查看分享文件
              </Button>
            </div>
            <p>
              @{r.channel} · {date(r.published_at)} · {r.drive_type}
            </p>
            <p className="description">{r.description}</p>
            <a href={r.share_url} target="_blank" rel="noreferrer">
              {r.share_url}
            </a>
          </article>
        ))
      )}
      <Drawer
        title={share?.title || '分享文件'}
        open={!!share}
        size={510}
        onClose={() => setShare(undefined)}
        footer={
          <Form layout="vertical">
            <Form.Item label="保存目录">
              <DirectoryInput value={path} onChange={setPath} />
            </Form.Item>
            <Button
              type="primary"
              icon={<CloudDownloadOutlined />}
              block
              loading={busy}
              disabled={!ids.length || !path.startsWith('/')}
              onClick={transfer}
            >
              转存选中文件（{ids.length}）
            </Button>
          </Form>
        }
      >
        {!files ? (
          <Skeleton active />
        ) : files.length ? (
          <Tree
            checkable
            defaultExpandAll
            treeData={fileTree(files)}
            onCheck={(keys) => {
              const checked = Array.isArray(keys) ? keys : keys.checked
              setIds(files.filter((f) => checked.includes(f.fid)).map((f) => f.fid))
            }}
          />
        ) : (
          <Empty description="分享中没有文件" />
        )}
      </Drawer>
    </>
  )
}
