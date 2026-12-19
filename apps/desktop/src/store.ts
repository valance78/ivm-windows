import { create } from 'zustand'
import { api } from './api'

export type Device = any

interface State {
  devices: Device[]
  selectedId: string | null
  loading: boolean
  error: string | null
  refresh: () => Promise<void>
  select: (id: string | null) => void
}

export const useStore = create<State>((set) => ({
  devices: [],
  selectedId: null,
  loading: false,
  error: null,
  refresh: async () => {
    set({ loading: true, error: null })
    try {
      const devices = await api.listDevices()
      set({ devices, loading: false })
    } catch (e) {
      set({ error: String(e), loading: false })
    }
  },
  select: (id) => set({ selectedId: id }),
}))
