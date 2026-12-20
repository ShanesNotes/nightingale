import {
  type AmendmentRequest,
  type NewEntryRequest,
  parseReadModel,
  parseWriteResult,
  type ReadModel,
  type WriteResult,
} from '../chart-api.ts'
import type { PatientTime } from '../time.ts'

const TIMEOUT_MS = 3_000

async function call(path: string, init: RequestInit = {}): Promise<unknown> {
  try {
    const response = await fetch(path, { ...init, headers: { 'content-type': 'application/json' }, signal: AbortSignal.timeout(TIMEOUT_MS) })
    return response.status === 200 || response.status === 400 || response.status === 422 ? await response.json() : undefined
  } catch {
    return undefined
  }
}

const parsed = <T>(result: { readonly ok: true; readonly value: T } | { readonly ok: false }): T | undefined => (result.ok ? result.value : undefined)

export const chart = async (asOf?: PatientTime): Promise<ReadModel | undefined> =>
  parsed(parseReadModel(await call(asOf === undefined ? '/api/chart' : `/api/chart?as_of=${asOf}`)))

export const write = async (path: '/api/entries' | '/api/amendments', request: NewEntryRequest | AmendmentRequest): Promise<WriteResult | undefined> =>
  parsed(parseWriteResult(await call(path, { method: 'POST', body: JSON.stringify(request) })))
