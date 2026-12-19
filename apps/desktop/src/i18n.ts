import i18n from 'i18next'
import { initReactI18next } from 'react-i18next'

const resources = {
  en: {
    translation: {
      app: 'iVM',
      devices: 'Devices',
      newDevice: 'New device',
      start: 'Start',
      stop: 'Stop',
      restart: 'Restart',
      delete: 'Delete',
      install: 'Install',
      screenshot: 'Screenshot',
      diagnostics: 'Diagnostics',
      runtimes: 'Runtimes',
      snapshots: 'Snapshots',
      settings: 'Settings',
      unavailable: 'Unavailable',
      noDevices: 'No devices yet',
    },
  },
  ru: {
    translation: {
      app: 'iVM',
      devices: 'Устройства',
      newDevice: 'Новое устройство',
      start: 'Запустить',
      stop: 'Остановить',
      restart: 'Перезапустить',
      delete: 'Удалить',
      install: 'Установить',
      screenshot: 'Скриншот',
      diagnostics: 'Диагностика',
      runtimes: 'Среды выполнения',
      snapshots: 'Снимки данных',
      settings: 'Настройки',
      unavailable: 'Недоступно',
      noDevices: 'Устройств пока нет',
    },
  },
}

i18n.use(initReactI18next).init({
  resources,
  lng: 'en',
  fallbackLng: 'en',
  interpolation: { escapeValue: false },
})

export default i18n
