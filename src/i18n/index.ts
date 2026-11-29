import { useCallback, useSyncExternalStore } from "react";
import en from "./locales/en.json";
import ja from "./locales/ja.json";
import ko from "./locales/ko.json";
import zh from "./locales/zh.json";

export type LocaleCode = "en" | "ko" | "zh" | "ja";

export const LOCALE_LABELS: Record<LocaleCode, string> = {
  en: "English",
  ko: "한국어",
  zh: "中文",
  ja: "日本語",
};

const LOCALE_STORAGE_KEY = "pineburst-locale";

type LocaleMessages = typeof en;

type DotPaths<T> = {
  [K in keyof T & string]: T[K] extends Record<string, unknown>
    ? `${K}.${DotPaths<T[K]>}`
    : K;
}[keyof T & string];

export type TranslationKey = DotPaths<LocaleMessages>;
export type TranslationVars = Record<string, string | number>;

const LOCALE_BUNDLES: Record<LocaleCode, LocaleMessages> = {
  en,
  ko,
  zh,
  ja,
};

function isLocaleCode(value: string | null | undefined): value is LocaleCode {
  return value === "en" || value === "ko" || value === "zh" || value === "ja";
}

function matchLocaleTag(tag: string): LocaleCode | null {
  const normalized = tag.trim().toLowerCase();
  if (!normalized) return null;
  if (normalized === "ko" || normalized.startsWith("ko-")) return "ko";
  if (normalized === "zh" || normalized.startsWith("zh-")) return "zh";
  if (normalized === "ja" || normalized.startsWith("ja-")) return "ja";
  if (normalized === "en" || normalized.startsWith("en-")) return "en";
  return null;
}

export function detectOsLocale(): LocaleCode {
  if (typeof navigator === "undefined") {
    return "en";
  }
  const candidates: string[] = [];
  if (Array.isArray(navigator.languages)) {
    candidates.push(...navigator.languages);
  }
  if (typeof navigator.language === "string") {
    candidates.push(navigator.language);
  }
  for (const tag of candidates) {
    const matched = matchLocaleTag(tag);
    if (matched) return matched;
  }
  return "en";
}

let cachedLocale: LocaleCode | null = null;
const localeListeners = new Set<() => void>();

function notifyLocaleListeners(): void {
  for (const listener of localeListeners) {
    listener();
  }
}

function subscribeLocale(listener: () => void): () => void {
  localeListeners.add(listener);
  if (typeof window !== "undefined") {
    const onStorage = (event: StorageEvent) => {
      if (event.key === LOCALE_STORAGE_KEY) {
        cachedLocale = null;
        listener();
      }
    };
    window.addEventListener("storage", onStorage);
    return () => {
      localeListeners.delete(listener);
      window.removeEventListener("storage", onStorage);
    };
  }
  return () => {
    localeListeners.delete(listener);
  };
}

export function getLocale(): LocaleCode {
  if (typeof window !== "undefined" && window.localStorage) {
    try {
      const stored = window.localStorage.getItem(LOCALE_STORAGE_KEY);
      if (isLocaleCode(stored)) {
        cachedLocale = stored;
        return stored;
      }
    } catch {
      // Ignore storage read errors.
    }
  }
  if (cachedLocale) {
    return cachedLocale;
  }
  cachedLocale = detectOsLocale();
  return cachedLocale;
}

export function setLocale(locale: LocaleCode): void {
  if (!isLocaleCode(locale)) return;
  cachedLocale = locale;
  if (typeof window !== "undefined" && window.localStorage) {
    try {
      window.localStorage.setItem(LOCALE_STORAGE_KEY, locale);
    } catch {
      // Ignore storage write errors.
    }
  }
  if (typeof document !== "undefined" && document.documentElement) {
    document.documentElement.lang = locale;
  }
  notifyLocaleListeners();
}

function lookupMessage(bundle: LocaleMessages, key: TranslationKey): string | null {
  const parts = key.split(".");
  let current: unknown = bundle;
  for (const part of parts) {
    if (current && typeof current === "object" && part in current) {
      current = (current as Record<string, unknown>)[part];
    } else {
      return null;
    }
  }
  return typeof current === "string" ? current : null;
}

function interpolate(template: string, vars?: TranslationVars): string {
  if (!vars) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (match, name: string) => {
    if (Object.prototype.hasOwnProperty.call(vars, name)) {
      return String(vars[name]);
    }
    return match;
  });
}

export function translate(
  locale: LocaleCode,
  key: TranslationKey,
  vars?: TranslationVars,
): string {
  const localized = lookupMessage(LOCALE_BUNDLES[locale], key);
  const template = localized ?? lookupMessage(LOCALE_BUNDLES.en, key) ?? key;
  return interpolate(template, vars);
}

export function t(key: TranslationKey, vars?: TranslationVars): string {
  return translate(getLocale(), key, vars);
}

export function useTranslation(): {
  t: (key: TranslationKey, vars?: TranslationVars) => string;
  locale: LocaleCode;
  setLocale: (locale: LocaleCode) => void;
} {
  const locale = useSyncExternalStore<LocaleCode>(
    subscribeLocale,
    getLocale,
    () => "en",
  );

  const boundT = useCallback(
    (key: TranslationKey, vars?: TranslationVars) =>
      translate(locale, key, vars),
    [locale],
  );

  const changeLocale = useCallback((next: LocaleCode) => {
    setLocale(next);
  }, []);

  return {
    t: boundT,
    locale,
    setLocale: changeLocale,
  };
}
