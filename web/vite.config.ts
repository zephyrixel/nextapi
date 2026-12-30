import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// The comparison adapters only exist in explicitly selected measurement builds.
export default defineConfig(({ mode }) => {
  const comparison = (file: string) => new URL(`./tests/comparison/${file}`, import.meta.url).pathname
  const alias =
    mode === 'suite'
      ? [
          { find: '@/shared/ui/Button', replacement: comparison('Button.tsx') },
          { find: /^\.\.\/\.\.\/shared\/ui\/(Button|Field|Dialog|Radio)$/, replacement: comparison('$1.tsx') },
        ]
      : mode === 'hook'
        ? [{ find: './useAccountFields', replacement: comparison('hook.ts') }]
        : []
  return {
    plugins: [react(), tailwindcss()],
    resolve: { alias: [...alias, { find: '@', replacement: new URL('./src', import.meta.url).pathname }] },
    build: {
      target: 'es2020',
      manifest: true,
      minify: 'terser',
      terserOptions: { compress: { passes: 2 } },
    },
  }
})
