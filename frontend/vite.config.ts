import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  publicDir: false,
  server: {
    host: "127.0.0.1",
    proxy: {
      "^/api/scan$": "http://127.0.0.1:3000",
    },
  },
  build: {
    assetsInlineLimit: 0,
    modulePreload: false,
    sourcemap: false,
    license: true,
  },
});
