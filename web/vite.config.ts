import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    proxy: {
      "/api": { target: "http://127.0.0.1:8090", ws: true, changeOrigin: false },
    },
  },
  build: { outDir: "dist", sourcemap: false },
  // Tests always start in English (see src/lib/i18n/test-setup.ts).
  test: { setupFiles: ["src/lib/i18n/test-setup.ts"] },
});
