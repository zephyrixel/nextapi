// Generated from the server input profiles.
export const profiles = {
  "chat": [
    {
      "optional": [
        "stream",
        "max_tokens",
        "max_completion_tokens",
        "tools"
      ],
      "required": [
        "model",
        "messages"
      ],
      "transports": [
        "json",
        "sse"
      ]
    }
  ],
  "embeddings": [
    {
      "optional": [
        "encoding_format",
        "dimensions"
      ],
      "required": [
        "model",
        "input"
      ],
      "transports": [
        "json"
      ]
    }
  ],
  "generateContent": [
    {
      "optional": [
        "generationConfig.maxOutputTokens"
      ],
      "required": [
        "contents"
      ],
      "transports": [
        "json",
        "sse"
      ]
    }
  ],
  "images": [
    {
      "optional": [],
      "required": [
        "model",
        "prompt"
      ],
      "transports": [
        "json"
      ]
    }
  ],
  "live": [
    {
      "optional": [
        "setup.tools"
      ],
      "required": [
        "setup.model",
        "requestId",
        "clientContent"
      ],
      "transports": [
        "ws"
      ]
    }
  ],
  "messages": [
    {
      "optional": [
        "stream",
        "system",
        "tools",
        "thinking",
        "previous_message_id",
        "retain_history",
        "cache_control"
      ],
      "required": [
        "model",
        "messages",
        "max_tokens"
      ],
      "transports": [
        "json",
        "sse"
      ]
    }
  ],
  "responses": [
    {
      "optional": [
        "stream",
        "instructions",
        "max_output_tokens",
        "tools",
        "reasoning",
        "previous_response_id",
        "retain_history"
      ],
      "required": [
        "model",
        "input"
      ],
      "transports": [
        "json",
        "sse"
      ]
    },
    {
      "optional": [
        "response.tools"
      ],
      "required": [
        "type",
        "event_id",
        "response"
      ],
      "transports": [
        "ws"
      ]
    }
  ],
  "systemone": [
    {
      "optional": [],
      "required": [
        "model",
        "state",
        "questions"
      ],
      "transports": [
        "json"
      ]
    }
  ]
} as const
