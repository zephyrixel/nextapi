// Generated from the server operation meters.
export const meters = {
  "alpha_search": {
    "dimension": "search_success",
    "transports": [
      "json"
    ],
    "unit": "request"
  },
  "cachedContents": {
    "dimension": "cache_storage",
    "transports": [
      "json"
    ],
    "unit": "token_second"
  },
  "chat": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "embeddings": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "generateContent": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "images": {
    "dimension": "images",
    "transports": [
      "json"
    ],
    "unit": "image"
  },
  "interactions": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "live": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "messages": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "proxy_search": {
    "dimension": "search_success",
    "transports": [
      "json"
    ],
    "unit": "request"
  },
  "realtime": {
    "dimension": "realtime_audio",
    "transports": [
      "ws"
    ],
    "unit": "millisecond"
  },
  "responses": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "stt": {
    "dimension": "audio",
    "transports": [
      "multipart"
    ],
    "unit": "millisecond"
  },
  "systemone": {
    "dimension": "total_tokens",
    "transports": [
      "json"
    ],
    "unit": "token"
  },
  "tts": {
    "dimension": "speech",
    "transports": [
      "json"
    ],
    "unit": "character"
  },
  "video": {
    "dimension": "video",
    "transports": [
      "json"
    ],
    "unit": "millisecond"
  },
  "web_search": {
    "dimension": "search_success",
    "transports": [
      "json"
    ],
    "unit": "request"
  },
  "x_search": {
    "dimension": "search_success",
    "transports": [
      "json"
    ],
    "unit": "request"
  }
} as const
