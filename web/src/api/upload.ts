export type UploadState =
  | { kind: 'idle' }
  | { kind: 'uploading'; sent: number; total: number }
  | { kind: 'staged'; objectId: string; expiresAt: string }
  | { kind: 'cancelled' | 'failed' | 'unknown' }

export interface Upload {
  file: File
  purpose: 'media' | 'site' | 'backup'
  signal: AbortSignal
  onProgress(state: UploadState): void
}

export interface UploadClient {
  stage(upload: Upload): Promise<UploadState>
}
