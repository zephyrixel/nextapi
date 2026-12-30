import type { operations } from '@/api/generated/schema'

// utoipa exports primitive bodies as text/plain. These three handlers use
// axum::Json and request() already JSON-encodes the body. Validate the scalar
// against the export here and expose its generated path/header parameters.
type Scalar = 'clearModelLimit' | 'renameMember' | 'showFailures'

export function scalarParams<Op extends Scalar>(
  _operation: Op,
  input: operations[NoInfer<Op>]['parameters'] & {
    body: operations[NoInfer<Op>]['requestBody']['content']['text/plain']
  },
): operations[Op]['parameters'] {
  return input
}
