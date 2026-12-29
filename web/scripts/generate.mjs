import { $ } from 'bun'
import openapiTS, { astToString, COMMENT_HEADER } from 'openapi-typescript'

const spec = await $`cargo run --locked --quiet -p nextapi -- export-contract`.json()
const schema = COMMENT_HEADER + astToString(await openapiTS(spec))

// TypeScript erases operation names from the generated paths at runtime.
// Preserve method and path for dispatch and to restrict caching to reads.
const entries = []
const ids = new Set()
for (const [path, item] of Object.entries(spec.paths)) {
  for (const [method, operation] of Object.entries(item)) {
    if (!['get', 'post', 'put', 'patch', 'delete'].includes(method)) continue
    const id = operation.operationId
    if (!id || ids.has(id)) throw new Error(`Missing or duplicate operation at ${path}`)
    ids.add(id)
    entries.push(`  ${JSON.stringify(id)}: { method: '${method.toUpperCase()}', path: ${JSON.stringify(path)} },`)
  }
}

const endpoints = `// Generated from nextapi by bun run generate.
import type { operations } from './schema'

export const endpoints = {
${entries.sort().join('\n')}
} as const satisfies Record<keyof operations, { method: string; path: string }>
`

for (const [name, source] of Object.entries({ schema, endpoints })) {
  const file = Bun.file(`src/api/generated/${name}.ts`)
  if (process.argv.includes('--check')) {
    if (await file.text() !== source) throw new Error(`Outdated ${name}.ts`)
  } else {
    await Bun.write(file, source)
  }
}
