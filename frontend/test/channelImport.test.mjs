import assert from 'node:assert/strict'
import test from 'node:test'
import { previewImport } from '../src/channelImport.ts'

test('重复导入只补全缺失的名称，保留别名和停用状态', () => {
  const existing = [
    { id: 'movies', name: '', enabled: false },
    { id: 'tv', name: '我的剧集', enabled: true },
  ]
  const input = JSON.stringify([
    { id: '@Movies', name: '电影' },
    { id: 'TV', name: '剧集' },
    { id: 'new', name: '新频道' },
    { id: 'https://t.me/NEW/', name: '重复项' },
  ])
  assert.deepEqual(previewImport(input, existing), {
    channels: [
      { id: 'movies', name: '电影', enabled: false },
      { id: 'tv', name: '我的剧集', enabled: true },
      { id: 'new', name: '新频道', enabled: true },
    ],
    added: 1,
    duplicates: 3,
    named: 1,
    invalid: [],
  })
  assert.equal(existing[0].name, '')
})

test('文本导入识别公开链接，标记无效项，错误 JSON 不作为用户名处理', () => {
  const result = previewImport(' https://t.me/s/News/\n@news\ninvalid!\n', [])
  assert.deepEqual(result.channels, [{ id: 'news', name: '', enabled: true }])
  assert.deepEqual(result.invalid, [3])
  assert.ok(previewImport('[{', []).error)
  assert.deepEqual(previewImport('[null,{"id":7},{"id":"  "}]', []).invalid, [1, 2, 3])
})
