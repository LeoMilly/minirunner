import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { setUiLocale } from "../lib/api";
import { en } from "./en";
import { es } from "./es";
import { ja } from "./ja";
import { ko } from "./ko";
import { detectLocale, fill, htmlLang, type Locale, type MessageKey } from "./types";
import { zh } from "./zh";

const catalogs: Record<Locale, Record<MessageKey, string>> = { en, ko, zh, ja, es };

type Vars = Record<string, string | number>;

type I18nValue = {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: (key: MessageKey, vars?: Vars) => string;
};

const I18nContext = createContext<I18nValue | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [locale, setLocale] = useState<Locale>(detectLocale);

  useEffect(() => {
    document.documentElement.lang = htmlLang(locale);
    localStorage.setItem("minirunner-locale", locale);
    void setUiLocale(locale);
  }, [locale]);

  const value = useMemo<I18nValue>(
    () => ({
      locale,
      setLocale,
      t(key, vars) {
        return fill(catalogs[locale][key] ?? en[key], vars);
      },
    }),
    [locale],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nValue {
  const value = useContext(I18nContext);
  if (!value) throw new Error("useI18n must be used inside I18nProvider");
  return value;
}

export function LanguageSelect() {
  const { locale, setLocale, t } = useI18n();
  return (
    <label className="text-xs text-zinc-500">
      {t("language")}
      <select
        aria-label={t("language")}
        data-testid="language-select"
        className="ml-2 rounded-lg border border-black/10 bg-white px-2 py-1 text-sm dark:border-white/10 dark:bg-zinc-900"
        value={locale}
        onChange={(event) => setLocale(event.target.value as Locale)}
      >
        <option value="en">{t("langEn")}</option>
        <option value="ko">{t("langKo")}</option>
        <option value="zh">{t("langZh")}</option>
        <option value="ja">{t("langJa")}</option>
        <option value="es">{t("langEs")}</option>
      </select>
    </label>
  );
}
