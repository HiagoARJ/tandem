import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Mesma configuração do outro app Tauri do usuário (Cleaner): porta fixa 1420 (é o `devUrl` do
// `tauri.conf.json`), nada de limpar a tela (o log do Tauri e o do Vite dividem o terminal) e
// `es2022` no build, que é o que o WebView2 do Windows 11 entende sem transpilar demais.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    // Sem isso o Vite recarrega a página a cada `cargo build` (o target/ muda muito).
    watch: { ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**", "**/ui-leptos/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: "es2022",
    sourcemap: false,
    chunkSizeWarningLimit: 1500,
  },
});
