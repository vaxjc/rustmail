// vitest setup (see vite.config.ts → test.setupFiles): every test starts in English, whatever the
// machine's language is.
import { beforeEach } from "vitest";
import { setLocale } from "./core";

beforeEach(() => setLocale("en", { persist: false }));
