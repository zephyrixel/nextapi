import { EventSourceParserStream } from 'eventsource-parser/stream'

export interface Chat {
  model: string
  message: string
  stream: boolean
}

interface Reply {
  choices: { message?: { content: string }; delta?: { content?: string } }[]
}

export async function chat(input: Chat, identity: string, signal: AbortSignal, onCall: (id: string) => void, onText: (text: string) => void) {
  const response = await fetch('/v1/chat/completions', {
    method: 'POST',
    headers: { 'x-api-key': identity, 'content-type': 'application/json' },
    body: JSON.stringify({ model: input.model, stream: input.stream, messages: [{ role: 'user', content: input.message }] }),
    credentials: 'omit', redirect: 'error', cache: 'no-store',
    signal,
  })
  const id = response.headers.get('x-call-id')
  if (id) onCall(id)
  if (!response.ok || !response.body) {
    await response.body?.cancel().catch(() => {})
    throw new Error('chat')
  }
  if (!input.stream) {
    const reply: Reply = await response.json()
    const content = reply.choices[0]?.message?.content
    if (typeof content !== 'string') throw new Error('incomplete')
    onText(content)
    return
  }
  const reader = response.body.pipeThrough(new TextDecoderStream()).pipeThrough(new EventSourceParserStream()).getReader()
  try {
    for (;;) {
      const { value, done } = await reader.read()
      if (done) throw new Error('incomplete')
      if (value.data === '[DONE]') return
      const reply: Reply = JSON.parse(value.data)
      const text = reply.choices[0]?.delta?.content
      if (text) onText(text)
    }
  } finally {
    await reader.cancel().catch(() => {})
    reader.releaseLock()
  }
}
