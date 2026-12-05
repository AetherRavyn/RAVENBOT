/**
 * RAVENBOT Internationalization System
 * 
 * Provides type-safe translations with fallback support.
 * Strings are externalized from day one for easy localization.
 */

// Translation dictionaries (all 12 locales complete; parity is tested)
import en from './locales/en.json';
import es from './locales/es.json';
import fr from './locales/fr.json';
import de from './locales/de.json';
import pt from './locales/pt.json';
import it from './locales/it.json';
import ru from './locales/ru.json';
import hi from './locales/hi.json';
import tr from './locales/tr.json';
import ja from './locales/ja.json';
import ko from './locales/ko.json';
import zh from './locales/zh.json';
import { localeState, type Locale } from './state.svelte';

// Re-export so existing `import type { Locale } from '$lib/i18n'` keeps working.
export type { Locale };
export { localeState };

// Type definitions for translation keys
type NestedKeyOf<T> = T extends object
  ? { [K in keyof T & string]: K | `${K}.${NestedKeyOf<T[K]>}` }[keyof T & string]
  : never;

export type TranslationKey = NestedKeyOf<typeof en>;

// Translation dictionaries
const locales: Record<Locale, Record<string, any>> = {
  en,
  es,
  fr,
  de,
  pt,
  it,
  ru,
  hi,
  tr,
  ja,
  ko,
  zh,
};

// Current locale lives in localeState (state.svelte.ts) for template reactivity.

/**
 * Get a nested value from an object using dot notation
 */
function getNestedValue(obj: any, path: string): string | undefined {
  return path.split('.').reduce((current, key) => current?.[key], obj);
}

/**
 * Set the current locale
 */
export function setLocale(locale: Locale): void {
  localeState.current = locale;

  // Safe in non-DOM contexts (tests, workers)
  if (typeof document !== "undefined") {
    document.documentElement.lang = locale;
  }
  
  // Store preference
  if (typeof localStorage !== 'undefined') {
    localStorage.setItem('ravenbot-locale', locale);
  }
}

/**
 * Get the current locale
 */
export function getLocale(): Locale {
  return localeState.current;
}

/**
 * Get a translation by key
 */
export function t(key: TranslationKey, params?: Record<string, string | number>): string {
  // Try current locale first, fallback to English
  let translation = getNestedValue(locales[localeState.current], key)
    ?? getNestedValue(locales.en, key)
    ?? key;

  // Replace parameters (every occurrence; split/join so a value containing
  // `$` patterns such as `$&` is inserted literally, not interpreted).
  if (params) {
    Object.entries(params).forEach(([paramKey, value]) => {
      translation = translation.split(`{{${paramKey}}}`).join(String(value));
    });
  }

  return translation;
}

/**
 * Initialize i18n from stored preferences or browser language
 */
export function initI18n(): void {
  // Check localStorage first
  if (typeof localStorage !== 'undefined') {
    const stored = localStorage.getItem('ravenbot-locale') as Locale | null;
    if (stored && locales[stored]) {
      setLocale(stored);
      return;
    }
  }

  // Detect browser language
  if (typeof navigator !== 'undefined') {
    const browserLang = navigator.language.split('-')[0] as Locale;
    if (locales[browserLang]) {
      setLocale(browserLang);
      return;
    }
  }

  // Default to English
  setLocale('en');
}

/**
 * Get available locales with their display names
 */
export function getAvailableLocales(): { code: Locale; name: string; nativeName: string }[] {
  return [
    { code: 'en', name: 'English', nativeName: 'English' },
    { code: 'es', name: 'Spanish', nativeName: 'Español' },
    { code: 'fr', name: 'French', nativeName: 'Français' },
    { code: 'de', name: 'German', nativeName: 'Deutsch' },
    { code: 'pt', name: 'Portuguese', nativeName: 'Português' },
    { code: 'it', name: 'Italian', nativeName: 'Italiano' },
    { code: 'ru', name: 'Russian', nativeName: 'Русский' },
    { code: 'hi', name: 'Hindi', nativeName: 'हिन्दी' },
    { code: 'tr', name: 'Turkish', nativeName: 'Türkçe' },
    { code: 'ja', name: 'Japanese', nativeName: '日本語' },
    { code: 'ko', name: 'Korean', nativeName: '한국어' },
    { code: 'zh', name: 'Chinese', nativeName: '中文' },
  ];
}
