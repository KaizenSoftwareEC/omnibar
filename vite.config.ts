import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri serves the frontend in production from dist/; dev uses the Vite port 1420.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: "es2021" },
});
