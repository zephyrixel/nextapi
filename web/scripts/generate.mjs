import { $ } from 'bun'
import { fileURLToPath } from 'node:url'
import openapiTS, { astToString, COMMENT_HEADER } from 'openapi-typescript'

const manifest = fileURLToPath(new URL('../../crates/nextapi/Cargo.toml', import.meta.url))
const spec = await $`cargo run --locked --quiet --manifest-path ${manifest} -- export-contract`.json()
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

const supported = new Set(['model','messages','input','max_tokens','contents','prompt','setup.model','requestId',
  'clientContent','event_id','type','response','state','questions'])
const operations = spec['x-input-profiles']
for (const name of ['chat', 'embeddings', 'generateContent', 'images', 'live', 'messages', 'responses', 'systemone']) {
  if (!operations?.[name]?.length) throw new Error('Missing input profiles for ' + name)
}
for (const [name, entries] of Object.entries(operations)) {
  if (!entries.length || entries.some(entry => !entry.transports.length ||
      !entry.required.length || entry.required.some(field => !supported.has(field)))) {
    throw new Error('Unsupported required field for ' + name)
  }
}
const profiles = '// Generated from the server input profiles.\nexport const profiles = ' + JSON.stringify(operations, null, 2) + ' as const\n'
const metadata = spec['x-operation-meters']
if (!metadata?.chat || Object.values(metadata).some(({ dimension, unit, transports }) =>
  !dimension || !unit || !transports?.length)) throw new Error('Missing operation meter metadata')
const meters = '// Generated from the server operation meters.\nexport const meters = ' + JSON.stringify(metadata, null, 2) + ' as const\n'
for (const [name, source] of Object.entries({ schema, endpoints, profiles, meters })) {
  const file = Bun.file(new URL(`../src/api/generated/${name}.ts`, import.meta.url))
  if (process.argv.includes('--check')) {
    if (await file.text() !== source) throw new Error(`Outdated ${name}.ts`)
  } else {
    await Bun.write(file, source)
  }
}
