import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./locales/en.json";
import es from "./locales/es.json";

/**
 * Centralized i18n (standard i18next pattern, see Context7 /i18next/react):
 * bundled JSON resources per language, synchronous init, fallback to English.
 * Adding a language = add locales/<lng>.json + entry below. Nothing else
 * in the UI hardcodes copy; components only call t("namespaced.key").
 */
export const SUPPORTED_LANGUAGES = ["en", "es"] as const;
export type SupportedLanguage = (typeof SUPPORTED_LANGUAGES)[number];

export function isSupportedLanguage(v: string | null | undefined): v is SupportedLanguage {
  return v != null && (SUPPORTED_LANGUAGES as readonly string[]).includes(v);
}

/** Saved preference wins; otherwise first run follows the system language. */
export function detectLanguage(): SupportedLanguage {
  const saved = typeof localStorage !== "undefined" ? localStorage.getItem("omnibar-lang") : null;
  if (isSupportedLanguage(saved)) return saved;
  const sys = typeof navigator !== "undefined" ? navigator.language?.toLowerCase() : "";
  return sys.startsWith("es") ? "es" : "en";
}

export async function setLanguage(lang: SupportedLanguage): Promise<void> {
  try {
    localStorage.setItem("omnibar-lang", lang);
  } catch {
    /* storage unavailable (privacy mode) — language still applies */
  }
  await i18n.changeLanguage(lang);
}

if (!i18n.isInitialized) {
  void i18n.use(initReactI18next).init({
    resources: {
      en: { translation: en },
      es: { translation: es },
    },
    lng: detectLanguage(),
    fallbackLng: "en",
    supportedLngs: [...SUPPORTED_LANGUAGES],
    interpolation: { escapeValue: false },
    react: { useSuspense: false },
  });
}

export default i18n;
