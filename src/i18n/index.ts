import { useSyncExternalStore } from 'react';
import { en } from './en';

/** The languages the interface is shown in (`Lang` in src-tauri/src/i18n.rs). */
export type Language = 'en' | 'ar';

/** Plural forms, picked with `Intl.PluralRules`; `other` is the fallback. */
export interface Plural {
  zero?: string;
  one?: string;
  two?: string;
  few?: string;
  many?: string;
  other: string;
}

/** The shape every language table has: `en` with its texts widened. */
export type Messages = Widen<typeof en>;
type Widen<T> = {
  [K in keyof T]: T[K] extends string
    ? string
    : T[K] extends { other: string }
      ? Plural
      : Widen<T[K]>;
};

type Paths<T, Leaf, P extends string = ''> = {
  [K in keyof T & string]: T[K] extends string | { other: string }
    ? T[K] extends Leaf
      ? `${P}${K}`
      : never
    : Paths<T[K], Leaf, `${P}${K}.`>;
}[keyof T & string];

/** A text's dotted key, such as `app.rail.terminal`. */
export type Key = Paths<typeof en, string>;
/** A key whose value has plural forms; `t` needs `count` for it. */
export type PluralKey = Paths<typeof en, { other: string }>;
type Values = Record<string, string | number>;

const tables: Partial<Record<Language, Messages>> = { en };
let language: Language = 'en';
let rules = new Intl.PluralRules('en');
const listeners = new Set<() => void>();

function lookup(table: Messages | undefined, key: string): unknown {
  let node: unknown = table;
  for (const part of key.split('.')) {
    if (typeof node !== 'object' || node === null) return undefined;
    node = (node as Record<string, unknown>)[part];
  }
  return node;
}

function fill(text: string, values?: Values) {
  if (!values) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) =>
    name in values ? String(values[name]) : whole,
  );
}

/**
 * The text for `key` in the current language, with `{name}` placeholders
 * filled from `values`. A text the language lacks falls back to English.
 */
export function t(key: Key, values?: Values): string;
export function t(key: PluralKey, values: Values & { count: number }): string;
export function t(key: Key | PluralKey, values?: Values): string {
  const found = lookup(tables[language], key) ?? lookup(en, key);
  if (typeof found === 'string') return fill(found, values);
  if (typeof found === 'object' && found !== null && 'other' in found) {
    const plural = found as Plural;
    const count = Number(values?.count ?? 0);
    const exact = count === 0 ? plural.zero : undefined;
    const form = exact ?? plural[rules.select(count)] ?? plural.other;
    return fill(form, values);
  }
  return key;
}

/** Whether `key` names a text, for keys built at run time (error codes). */
export function has(key: string) {
  return typeof lookup(en, key) === 'string';
}

export function currentLanguage() {
  return language;
}

/** Adds a language's table; Arabic is loaded by `setLanguage` when it is used. */
export function register(lang: Language, messages: Messages) {
  tables[lang] = messages;
}

/**
 * Shows the interface in `lang`: sets `lang` and `dir` on `<html>` and
 * re-renders whatever reads `useLanguage`.
 */
export async function setLanguage(lang: Language) {
  if (lang === 'ar' && !tables.ar) register('ar', (await import('./ar')).ar);
  document.documentElement.lang = lang;
  document.documentElement.dir = lang === 'ar' ? 'rtl' : 'ltr';
  if (lang === language) return;
  language = lang;
  rules = new Intl.PluralRules(lang);
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The current language; the component re-renders when it changes. */
export function useLanguage() {
  return useSyncExternalStore(subscribe, currentLanguage);
}

/**
 * The locale for `Intl` formatting: Arabic keeps Western digits and the
 * Gregorian calendar; English follows the system's own format.
 */
export function locale() {
  return language === 'ar' ? 'ar-u-nu-latn-ca-gregory' : undefined;
}

export function formatDateTime(date: Date) {
  return date.toLocaleString(locale());
}
