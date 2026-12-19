import type { en } from "./en";

export type MessageKey = keyof typeof en;
export type Catalog = { [K in MessageKey]: string };
export type Locale = "en" | "ko" | "zh" | "ja" | "es";

export const LOCALES: Locale[] = ["en", "ko", "zh", "ja", "es"];

export function isLocale(value: string | null | undefined): value is Locale {
  return value === "en" || value === "ko" || value === "zh" || value === "ja" || value === "es";
}

export function htmlLang(locale: Locale): string {
  return locale === "zh" ? "zh-Hans" : locale;
}

export function detectLocale(): Locale {
  if (typeof localStorage !== "undefined") {
    const stored = localStorage.getItem("minirunner-locale");
    if (isLocale(stored)) return stored;
  }
  const nav = typeof navigator !== "undefined" ? navigator.language.toLowerCase() : "en";
  if (nav.startsWith("ko")) return "ko";
  if (nav.startsWith("zh")) return "zh";
  if (nav.startsWith("ja")) return "ja";
  if (nav.startsWith("es")) return "es";
  return "en";
}

export function fill(template: string, vars?: Record<string, string | number>): string {
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) => (name in vars ? String(vars[name]) : match));
}
