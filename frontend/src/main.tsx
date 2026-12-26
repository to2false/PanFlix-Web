import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { App, Button, ConfigProvider, theme } from 'antd'
import zhCN from 'antd/locale/zh_CN'
import {
  VideoCameraOutlined,
  HistoryOutlined,
  MoonOutlined,
  SearchOutlined,
  SettingOutlined,
  SunOutlined,
} from '@ant-design/icons'
import { HashRouter, Link, NavLink, Navigate, Route, Routes, useLocation } from 'react-router-dom'
import { useData } from './ui'
import type { Settings } from './api'
import { Library } from './Library'
import { Editor } from './Editor'
import { History } from './History'
import { Resources } from './Resources'
import { Preferences } from './Preferences'
import './style.css'

const nav = [
  ['/', '我的追番', <VideoCameraOutlined />],
  ['/resources', '资源搜索', <SearchOutlined />],
  ['/history', '任务记录', <HistoryOutlined />],
  ['/settings', '设置', <SettingOutlined />],
] as const

function Shell() {
  const [dark, setDark] = useState(localStorage.getItem('theme') !== 'light')
  const { pathname, search } = useLocation()
  const settings = useData<Settings>('settings')
  const config = settings.value
  useEffect(() => {
    window.scrollTo(0, 0)
    document.title =
      'PanFlix · ' +
      (nav.find(([path]) => path === pathname)?.[1] ??
        (pathname === '/add' ? '添加追番' : pathname.endsWith('/edit') ? '编辑追番' : '剧集详情'))
  }, [pathname, search])
  useEffect(() => {
    document.documentElement.dataset.theme = dark ? 'dark' : 'light'
    localStorage.setItem('theme', dark ? 'dark' : 'light')
  }, [dark])
  return (
    <ConfigProvider
      locale={zhCN}
      button={{ autoInsertSpace: false }}
      theme={{
        algorithm: dark ? theme.darkAlgorithm : theme.defaultAlgorithm,
        token: {
          colorPrimary: dark ? '#ffb246' : '#a44d00',
          borderRadius: 8,
          controlHeight: 38,
          fontFamily: 'system-ui, "PingFang SC", "Microsoft YaHei", sans-serif',
          colorBgContainer: dark ? '#19191b' : '#fff',
          colorBgElevated: dark ? '#242426' : '#fff',
          colorBorder: dark ? '#38383a' : '#d9dae6',
          colorTextSecondary: dark ? '#a5a5a7' : '#606378',
        },
        components: {
          Button: {
            primaryShadow: 'none',
            defaultShadow: 'none',
            colorPrimary: '#ffb141',
            colorPrimaryHover: '#ffc265',
            colorPrimaryActive: '#ee9d29',
            primaryColor: '#211709',
          },
        },
      }}
    >
      <App>
        <header>
          <div className="wrap top">
            <Link to="/" className="brand">
              <svg width="34" height="34" viewBox="0 0 32 32" aria-hidden="true">
                <rect width="32" height="32" rx="10" fill="#ffb141" />
                <path
                  d="M10 7.5v17M15 10l9 6-9 6z"
                  stroke="#191817"
                  strokeWidth="2.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  fill="#191817"
                />
              </svg>
              PanFlix
            </Link>
            <nav aria-label="主导航">
              {nav.map(([path, label, icon]) => (
                <NavLink
                  key={path}
                  to={path}
                  className={({ isActive }) =>
                    isActive || (path === '/' && /^\/(add|show)/.test(pathname)) ? 'active' : ''
                  }
                >
                  {icon}
                  {label}
                </NavLink>
              ))}
            </nav>
            <Button
              type="text"
              shape="circle"
              size="large"
              aria-label={dark ? '切换浅色主题' : '切换深色主题'}
              icon={dark ? <SunOutlined /> : <MoonOutlined />}
              onClick={() => setDark(!dark)}
            />
          </div>
        </header>
        <main className="wrap">
          {!config ? (
            settings.placeholder
          ) : (
            <Routes key={pathname + search}>
              <Route path="/" element={<Library settings={config} />} />
              <Route path="/show/:id" element={<Library settings={config} />} />
              <Route path="/show/:id/edit" element={<Library settings={config} />} />
              <Route path="/add" element={<Editor settings={config} />} />
              <Route path="/resources" element={<Resources settings={config} />} />
              <Route path="/history" element={<History />} />
              <Route path="/settings" element={<Preferences settings={config} reload={settings.reload} />} />
              <Route path="*" element={<Navigate to="/" replace />} />
            </Routes>
          )}
        </main>
      </App>
    </ConfigProvider>
  )
}

createRoot(document.getElementById('root')!).render(
  <HashRouter>
    <Shell />
  </HashRouter>,
)
