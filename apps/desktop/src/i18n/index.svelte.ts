import registry from '../../../../locales/registry.json'
import type reference from '../../../../locales/en/ui.json'

export type Language = keyof typeof registry.languages
export type Preference = 'auto' | Language
export type MessageKey = keyof typeof reference
type Message = string | Record<string, string>
type Catalog = Record<MessageKey, Message>
type Params = Record<string, string | number>

const bundles = import.meta.glob<Catalog>('../../../../locales/*/ui.json', {
  eager: true,
  import: 'default',
})
const fallback = registry.fallback as Language
const catalog = (locale: Language) => bundles['../../../../locales/' + locale + '/ui.json']
export const language = $state({
  saved: 'auto' as Preference,
  system: fallback,
  preview: null as Preference | null,
})
const active = $derived(language.preview ?? language.saved)
const locale = $derived(active === 'auto' ? language.system : active)
const messages = $derived(catalog(locale) ?? catalog(fallback))
const plurals = $derived(new Intl.PluralRules(locale))

export const currentLanguage = () => locale
export function languageOptions() {
  return [
    { value: 'auto', label: t('language.auto') },
    ...Object.entries(registry.languages).map(([value, { name }]) => ({ value, label: name })),
  ]
}
export function t(key: MessageKey, args: Params = {}) {
  const value: Message = messages[key] ?? catalog(fallback)[key]
  const phrase =
    typeof value === 'string' ? value : (value[plurals.select(Number(args.count))] ?? value.other)
  return phrase.replace(/\{(\w+)\}/g, (_, field: string) => String(args[field] ?? ''))
}

// Storage identifiers and user-created names never change with the UI.
export const groupName = (key: string, name: string) => (key === 'pending' ? t('sources.pending') : name)
