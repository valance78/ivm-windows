import React, { useEffect, useState } from 'react'
import { useStore } from './store'
import { useTranslation } from 'react-i18next'
import { api } from './api'

export default function App() {
  const { t } = useTranslation()
  const { devices, refresh, selectedId, select } = useStore()
  const [profiles, setProfiles] = useState<any[]>([])
  const [osCatalog, setOsCatalog] = useState<any[]>([])
  const [showCreate, setShowCreate] = useState(false)
  const [form, setForm] = useState({ name: '', model_id: '', os_version_id: '', runtime: 'RemoteXcode' })

  useEffect(() => {
    refresh()
    api.profiles().then(setProfiles).catch(() => {})
    api.osCatalog().then(setOsCatalog).catch(() => {})
  }, [])

  const selected = devices.find((d: any) => d.id === selectedId) ?? null

  async function createDevice() {
    await api.createDevice(form)
    setShowCreate(false)
    await refresh()
  }

  return (
    <div className="min-h-screen flex">
      <aside className="w-80 border-r border-slate-800 p-4">
        <h1 className="text-xl font-bold mb-4">{t('app')}</h1>
        <div className="flex gap-2 mb-4">
          <button onClick={() => refresh()} className="px-3 py-1 bg-slate-700 rounded">Refresh</button>
          <button onClick={() => setShowCreate(true)} className="px-3 py-1 bg-blue-600 rounded">{t('newDevice')}</button>
        </div>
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
        {showCreate && (
          <div className="max-w-xl space-y-3">
            <h2 className="text-xl font-bold">{t('newDevice')}</h2>
            <input className="w-full p-2 bg-slate-900 rounded" placeholder="Name" value={form.name} onChange={e => setForm({ ...form, name: e.target.value })} />
            <select className="w-full p-2 bg-slate-900 rounded" value={form.model_id} onChange={e => setForm({ ...form, model_id: e.target.value })}>
              <option value="">Model</option>
              {profiles.map((p: any) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
            <select className="w-full p-2 bg-slate-900 rounded" value={form.os_version_id} onChange={e => setForm({ ...form, os_version_id: e.target.value })}>
              <option value="">OS</option>
              {osCatalog.map((o: any) => <option key={o.id} value={o.id}>{o.display_name} {o.exact_version}</option>)}
            </select>
            <select className="w-full p-2 bg-slate-900 rounded" value={form.runtime} onChange={e => setForm({ ...form, runtime: e.target.value })}>
              <option value="RemoteXcode">Remote Xcode</option>
              <option value="PhysicalDevice">Physical Device</option>
              <option value="LegacyHle">Legacy HLE</option>
              <option value="LocalCompatibility">Local Compatibility</option>
            </select>
            <div className="flex gap-2">
              <button onClick={createDevice} className="px-3 py-1 bg-green-600 rounded">Create</button>
              <button onClick={() => setShowCreate(false)} className="px-3 py-1 bg-slate-700 rounded">Cancel</button>
            </div>
          </div>
        )}
        {selected && !showCreate && <DeviceDetail device={selected} onRefresh={refresh} />}
        {!selected && !showCreate && <p className="text-slate-400">Select a device</p>}
      </main>
    </div>
  )
}

function DeviceDetail({ device, onRefresh }: { device: any; onRefresh: () => void }) {
  const { t } = useTranslation()
  const [screenshot, setScreenshot] = useState<string | null>(null)

  async function start() { await api.startDevice(device.id); onRefresh() }
  async function stop() { await api.stopDevice(device.id); onRefresh() }
  async function restart() { await api.restartDevice(device.id); onRefresh() }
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
