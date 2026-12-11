# i18n — translating the web UI

English is the source language. Nine languages ship: English and Spanish are **built in** (in each
catalogue's `.ts` file); German, French, Portuguese (Brazil), Italian, Dutch, Polish and Simplified
Chinese are **downloaded on demand** from `src/locales/<locale>/<id>.json` (one JSON per catalogue, plus
`docs.templates.json` and `slides.templates.json` for the document and presentation templates). The
runtime is small and in-house (`core.ts`, `catalog.ts`); there is no i18n dependency.

## Catalogue convention

One catalogue per module, owned by that module, so parallel work never touches the same file:

- `src/<module>/i18n.ts` — the default (e.g. `src/mail/i18n.ts`).
- Large modules may split by area: `src/<module>/<area>.i18n.ts` (e.g. `src/mail/compose.i18n.ts`,
  `src/admin/mailSettings.i18n.ts`). Each file is an independent catalogue with its own `t`/`useT`.
- Shared words (Save, Cancel, Delete, Close, Retry, Loading…, generic errors, module names) live in
  `src/lib/i18n/common.i18n.ts` and are reachable through **every** module's `t` — don't copy them.
  Only add to the common catalogue what is truly generic; everything else stays in your module.

A catalogue looks like this (copy it):

```ts
// src/tasks/i18n.ts
import { defineCatalog, type Translations } from "../lib/i18n";

const en = {
  "list.new": "New list",
  "list.empty": "No tasks yet",
  "task.due": "Due {date}",
  "task.count": { one: "{count} task", other: "{count, number} tasks" },
  "help.link": "Read the <a>guide</a>.",
};

// Typed: `es` must have every key of `en`, no extra keys, and the same shape (text or plural).
const es: Translations<typeof en> = {
  "list.new": "Nueva lista",
  "list.empty": "Todavía no hay tareas",
  "task.due": "Vence el {date}",
  "task.count": { one: "{count} tarea", other: "{count, number} tareas" },
  "help.link": "Lee la <a>guía</a>.",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "tasks");
```

Keys: `area.thing` in camelCase, grouped by screen/feature (`users.new`, `users.deleteConfirm`,
`domains.dns.title`). Keep keys stable and meaningful; don't use the English text as key.

The catalogue must export `messages` and `id` (the completeness test finds catalogues by file name
and reads those exports). The `id` names the JSON file of the other languages:
`src/locales/de/tasks.json` for the catalogue above.

### Adding or changing a key

Add it to `en` and `es` in the `.ts` file **and** to every `src/locales/<locale>/<id>.json`. Until a
JSON has the key the interface falls back to English, but the completeness test fails, so a change
never ships half-translated by accident. For plurals, each language uses its own `Intl.PluralRules`
categories (Polish `one`/`few`/`many`/`other`, Chinese only `other`).

### Adding a language

Add its code to `Locale`, `LOCALES` and `LOCALE_NAMES` in `core.ts` (plus `INTL_TAGS` if the `Intl`
tag differs, and `sheets/model/locale.ts` for spreadsheet number/date/currency formats), then create
`src/locales/<code>/` with every catalogue. The completeness test lists what's missing.

## Using it

In components — **always use the hook**, so the component re-renders when the language changes:

```tsx
import { useT } from "./i18n";

function TaskHeader({ n }: { n: number }) {
  const t = useT();
  return (
    <>
      <h1>{t("list.new")}</h1>
      <p>{t("task.count", { count: n })}</p>
      <button>{t("action.save")}</button>  {/* shared key */}
      <p>{t.rich("help.link", { a: (chunk) => <Link to="/help">{chunk}</Link> })}</p>
    </>
  );
}
```

Outside React (utilities, toasts built in callbacks, API helpers) import the plain `t`; it reads the
active language on every call:

```ts
import { t } from "./i18n";
toast(t("task.saved"));
throw new Error(t("errors.badFile"));
```

### Syntax

- Interpolation: `"Hello, {name}"` → `t("key", { name })`. A missing variable leaves `{name}` visible.
- Numbers: `{n, number}` formats with the active locale (`1,234` / `1234`, `12.345`). Plain `{n}`
  inserts the value as is (use it for years, ids, codes).
- Plurals: an object with `Intl.PluralRules` categories plus an optional exact `zero`:
  `{ zero: "No files", one: "{count} file", other: "{count, number} files" }`, selected by
  `vars.count`. `other` is required. Spanish uses `one`/`other` (and `many` falls back to `other`).
- Rich text: `t.rich(key, vars)` returns React nodes. Placeholders may be elements
  (`{ user: <strong>{name}</strong> }`) and `<tag>…</tag>` pairs (no nesting) call
  `vars.tag(chunk)`. Use it instead of splitting a sentence into several keys.
- Write whole sentences as one key; never concatenate translated fragments (word order differs).

### Things that don't re-render on their own

Text computed at module load is frozen in the language active at that moment. Instead of

```ts
const OPTIONS = [{ value: "30", label: "30 días" }];
```

keep keys and translate when rendering:

```ts
const OPTIONS = [{ value: "30", labelKey: "expiry.30" }] as const;
// …
{OPTIONS.map((o) => <option key={o.value}>{t(o.labelKey)}</option>)}
```

or make it a function (`const options = () => [...]`) called during render.

### Dates, numbers, currency

Never hard-code a locale. Use the helpers in `src/lib/i18n` (they follow the active language):
`formatDate`, `formatTime`, `formatDateTime`, `formatNumber`, `formatCurrency`, `formatRelative`,
`formatList`, `compareText`; or pass `getLocale()` to `toLocale*String` / `Intl.*`.
Don't create `Intl.*Format` objects at module level (they freeze the locale). Weeks start on Monday
in every language (`FIRST_DAY_OF_WEEK`). Components that only format dates should call
`useLocale()` (or `useT()`) so they re-render on a change.

### Page titles

Use `usePageTitle(t("…"), t("app.mail"))` from `src/admin/common.tsx` (module `null` = no module;
omitted = Admin). Module names: `app.mail`, `app.calendar`, `app.meet`, `app.tasks`, `app.drive`,
`app.docs`, `app.sheets`, `app.slides`, `app.vault`, `app.admin`, `app.assistant`, `app.account`,
`app.developers`. The brand is always "RustMail"; never use other vendors' product names.

### What not to translate

- Messages that come from the server (`ApiError.message`, `errMsg(e)`): shown as they come. Only the
  client-side fallback text goes through `t`: `errMsg(e, t("users.createFailed"))`.
- Identifiers, CSS classes, API values, log text, code comments.

## Style

- English: concise product copy, sentence case ("New user", "Save changes", "Couldn't load the
  domains"). Not a word-for-word rendering of the Spanish.
- Spanish: reuse the current wording **exactly** (it was written with care). Don't re-translate.
- Other languages: natural, concise UI wording in each language, consistent terms across files;
  keep product names and protocol names (SMTP, DKIM, PGP…) and search operators (`from:`) as they are.

## Language choice

- `getLocale()` / `useLocale()` → a `Locale` (`"en" | "es" | "de" | "fr" | "pt" | "it" | "nl" | "pl" |
  "zh"`); `intlLocale()` gives the tag for `Intl`/`toLocale*String` (`pt-BR`, `zh-CN`…). `setLocale(loc)`
  switches without reload (downloading the language first if it isn't built in), updates `<html lang>`,
  and saves it for this device (`localStorage["rustmail.locale"]`) and for the signed-in user
  (`localStorage["rustmail.locale.<userId>"]`, applied on sign-in by `lib/auth.tsx`).
- First visit: the first browser language RustMail supports, otherwise English. `main.tsx` waits for
  `localeReady` so a downloaded language doesn't flash English first.
- Spreadsheet formulas keep English function names in every language except Spanish.
- The selector is in Account settings (`src/account/LanguageSection.tsx`).

## Tests

- vitest always starts in English (`test-setup.ts`, wired in `vite.config.ts`), independent of the
  machine locale. Assert English strings.
- To check Spanish: `import { inSpanish, withLocale } from "../lib/i18n/test-utils";` then
  `inSpanish(() => renderToStaticMarkup(<X />))` or `await withLocale("es", async () => …)`.
- `src/lib/i18n/catalogs.test.ts` fails if any catalogue's `es`, or any `src/locales/<locale>/<id>.json`,
  misses a key of `en` (or has extra ones, a different plural/text shape, a plural without `other`,
  empty texts, or different `{placeholders}` / `<tags>`), and checks the template files' structure.
