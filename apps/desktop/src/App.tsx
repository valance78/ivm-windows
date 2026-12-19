import React, { useEffect } from 'react'
import { useStore } from './store'
import { useTranslation } from 'react-i18next'
import { api } from './api'

export default function App() {
  const { t } = useTranslation()
  const { devices, refresh, selectedId, select } = useStore()

  useEffect(() => {
    refresh()
  }, [])

  const selected = devices.find((d: any) => d.id === selectedId) ?? null

  return (
    <div className="min-h-screen flex">
      <aside className="w-80 border-r border-slate-800 p-4">
        <h1 className="text-xl font-bold mb-4">{t('app')}</h1>
        <button onClick={() => refresh()} className="mb-4 px-3 py-1 bg-blue-600 rounded">Refresh</button>
        {devices.length === 0 && <p className="text-slate-400">{t('noDevices')}</p>}
        <ul className="space-y-2">
          {devices.map((d: any) => (
            <li key={d.id}>
              <button
                onClick={() => select(d.id)}
                className={`w-full text-left p-2 rounded ${selectedId === d.id ? 'bg-slate-700' : 'bg-slate-900'}`}
              >
                <div className="font-medium">{d.name}</div>
                <div className="text-xs text-slate-400">{d.model_id} · {d.os_version_id}</div>
              </button>
            </li>
          ))}
        </ul>
      </aside>
      <main className="flex-1 p-6">
        {selected ? (
          <DeviceDetail device={selected} onRefresh={refresh} />
        ) : (
          <p className="text-slate-400">Select a device</p>
        )}
      </main>
    </div>
  )
}

function DeviceDetail({ device, onRefresh }: { device: any; onRefresh: () => void }) {
  const { t } = useTranslation()
  const [screenshot, setScreenshot] = React.useState<string | null>(null)

  async function start() {
    await api.startDevice(device.id)
    onRefresh()
  }
  async function stop() {
    await api.stopDevice(device.id)
    onRefresh()
  }
  async function restart() {
    await api.restartDevice(device.id)
    onRefresh()
  }
  async function shot() {
    const r = await api.screenshot(device.id)
    setScreenshot(r.png_base64 ? `data:image/png;base64,${r.png_base64}` : null)
  }

  return (
    <div>
      <h2 className="text-2xl font-bold mb-2">{device.name}</h2>
      <p className="text-slate-400 mb-4">{device.state}</p>
      <div className="flex gap-2 mb-4">
        <button onClick={start} className="px-3 py-1 bg-green-600 rounded">{t('start')}</button>
        <button onClick={stop} className="px-3 py-1 bg-red-600 rounded">{t('stop')}</button>
        <button onClick={restart} className="px-3 py-1 bg-yellow-600 rounded">{t('restart')}</button>
        <button onClick={shot} className="px-3 py-1 bg-blue-600 rounded">{t('screenshot')}</button>
      </div>
      {screenshot && <img src={screenshot} alt="screenshot" className="max-w-full border border-slate-700" />}
      <pre className="mt-4 text-xs bg-slate-900 p-4 rounded overflow-auto">{JSON.stringify(device, null, 2)}</pre>
    </div>
  )
}

