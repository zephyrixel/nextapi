import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// The comparison adapters only exist in explicitly selected measurement builds.
export default defineConfig(({ mode }) => {
  const comparison = (file: string) => new URL(`./tests/comparison/${file}`, import.meta.url).pathname
  const alias =
    mode === 'suite'
      ? [{ find: /^\.\.\/\.\.\/shared\/ui\/(Button|Field|Dialog|Radio)$/, replacement: comparison('$1.tsx') }]
      : mode === 'hook'
        ? [{ find: /^\.\/useCapacity$/, replacement: comparison('hook.ts') }]
        : []
  return {
    plugins: [react(), tailwindcss()],
    resolve: { alias },
    build: {
      target: 'es2020',
      manifest: true,
      minify: 'esbuild',
    },
  }
})
